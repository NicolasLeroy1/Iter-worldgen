"""Bounded local project jobs backed by the persistent Rust simulation worker."""

from collections import OrderedDict, deque
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field
import base64
import gzip
import json
import math
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from threading import Event, Lock, Thread, Timer
from uuid import uuid4

from .project import MAX_CYCLES, grid_size, validate_project
from .survey import compare


PROJECT_INPUTS = (
    "recipe",
    "substrate",
    "events",
    "strokes",
    "influences",
    "total_cycles",
    "floor",
    "masks",
    "voxel_bricks",
)
ACTIVE_LIMIT = 6
RESULT_LIMIT = 6
RESULT_BYTES = 96 * 1024 * 1024
TERMINAL = {"succeeded", "failed", "cancelled"}
EXPORT_GEOMETRY = ("all", "vegetation", "none")
CANCEL_GRACE_SECONDS = 3.0


def json_bytes(value):
    return json.dumps(value, ensure_ascii=False, allow_nan=False, separators=(",", ":")).encode()


def _drain_stderr(pipe, sink):
    try:
        for line in iter(pipe.readline, b""):
            text = line.decode("utf-8", errors="replace").rstrip()
            if text:
                sink.append(text)
    except OSError:
        pass
    finally:
        try:
            pipe.close()
        except OSError:
            pass


def preview_project(project):
    """Reduce the sampling grid without changing the authored world-space inputs."""
    import numpy as np

    recipe = project["recipe"]
    width, height, pitch = grid_size(recipe)
    stride = min(math.ceil(max(width, height) / 129), (min(width, height) - 1) // 16, int(64 / pitch))
    if stride < 2:
        return project, False
    new_width, new_height = (width - 1) // stride + 1, (height - 1) // stride + 1
    new_pitch = pitch * stride
    columns = (np.arange(new_width) * stride + (width - 1 - (new_width - 1) * stride) / 2).round().astype(int)
    rows = (np.arange(new_height) * stride + (height - 1 - (new_height - 1) * stride) / 2).round().astype(int)

    def resample(data, dtype):
        full = np.frombuffer(base64.b64decode(data), dtype=dtype).reshape(height, width)
        return base64.b64encode(full[np.ix_(rows, columns)].tobytes()).decode("ascii")

    def footprints(old, new):
        start = (old - new * stride) / 2
        for j in range(new):
            lo, hi = max(0., start + j * stride), min(old, start + (j + 1) * stride)
            indices = np.arange(math.floor(lo), math.ceil(hi))
            yield indices, np.minimum(indices + 1, hi) - np.maximum(indices, lo)

    def reduce_mask(data, protection):
        field = np.frombuffer(base64.b64decode(data), dtype="u1").reshape(height, width)
        for old, new in ((width, new_width), (height, new_height)):
            slices = []
            for index, areas in footprints(old, new):
                strip = field[:, index]
                slices.append(strip.max(axis=1) if protection else np.average(strip, axis=1, weights=areas))
            field = np.stack(slices)
        return base64.b64encode(field.round().astype("u1").tobytes()).decode("ascii")

    reduced = dict(project, recipe=dict(recipe, width=new_width, height=new_height, pitch=new_pitch))
    if substrate := project.get("substrate"):
        ox, oz = substrate.get("origin") or [-width * pitch / 2, -height * pitch / 2]
        reduced["substrate"] = dict(
            substrate,
            elevation=resample(substrate["elevation"], "<f4"),
            origin=[ox + (width * pitch - new_width * new_pitch) / 2,
                    oz + (height * pitch - new_height * new_pitch) / 2],
        )
    if masks := project.get("masks"):
        reduced["masks"] = {key: reduce_mask(value, key == "protection") for key, value in masks.items()}
    return reduced, True


class ProjectStream:
    def __init__(self, binary):
        self.binary = Path(binary)
        self.process = None
        self.running_file = None
        self.lock = Lock()
        self.rpc_lock = Lock()
        self.closed = False
        self.binary_mtime = None
        self.stderr_tail = deque(maxlen=64)

    def _current_mtime(self):
        try:
            return self.binary.stat().st_mtime_ns
        except OSError:
            return None

    def _ensure_process(self, cancel_file):
        with self.lock:
            if self.closed:
                raise RuntimeError("The simulation worker is closed")
            mtime = self._current_mtime()
            stale = self.binary_mtime is not None and mtime is not None and mtime != self.binary_mtime
            if self.process is not None and (self.process.poll() is not None or stale):
                self._dispose(self.process)
                self.process = None
            if self.process is None:
                self.stderr_tail.clear()
                self.binary_mtime = mtime
                self.process = subprocess.Popen(
                    [self.binary, "project-stream"],
                    stdin=subprocess.PIPE,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                )
                Thread(
                    target=_drain_stderr,
                    args=(self.process.stderr, self.stderr_tail),
                    daemon=True,
                ).start()
            self.running_file = cancel_file
            return self.process

    def _exchange(self, payload, cancel_file=None, limit=48 * 1024 * 1024):
        with self.rpc_lock:
            process = self._ensure_process(cancel_file)
            try:
                process.stdin.write(json_bytes(payload) + b"\n")
                process.stdin.flush()
                line = process.stdout.readline(limit + 1)
                if not line.endswith(b"\n") or len(line) > limit:
                    raise RuntimeError("The simulation worker stopped before returning a response")
                answer = json.loads(line)
            except (OSError, ValueError, RuntimeError) as error:
                with self.lock:
                    self._dispose(process)
                    if self.process is process:
                        self.process = None
                    tail = " | ".join(list(self.stderr_tail)[-4:])
                detail = f": {tail}" if tail else ""
                raise RuntimeError(f"Unable to read a response from the simulation worker{detail}") from error
            finally:
                with self.lock:
                    self.running_file = None
        if "error" in answer:
            raise ValueError(answer["error"])
        return answer

    def sample(self, project, cycles, cancel_file):
        answer = self._exchange(dict(project=project, cycles=cycles, cancel_file=str(cancel_file)), cancel_file)
        survey = answer.get("survey")
        if not isinstance(survey, dict):
            raise RuntimeError("The simulation worker returned an invalid survey")
        return survey

    def volume(self, project, cycles, window, cancel_file=None):
        payload = dict(project=project, cycles=cycles, window=window)
        if cancel_file is not None:
            payload["cancel_file"] = str(cancel_file)
        answer = self._exchange(payload, cancel_file)
        encoded = answer.get("voxels")
        if not isinstance(encoded, str):
            raise RuntimeError("The simulation worker returned an invalid voxel block")
        return base64.b64decode(encoded)

    def interrupt(self, cancel_file):
        # Allow a clean cycle-boundary cancellation for up to CANCEL_GRACE_SECONDS before force-killing.
        def stop():
            with self.lock:
                if self.running_file == cancel_file and self.process is not None:
                    self._kill(self.process)

        grace = Timer(CANCEL_GRACE_SECONDS, stop)
        grace.daemon = True
        grace.start()

    @staticmethod
    def _kill(process):
        try:
            process.kill()
        except ProcessLookupError:
            pass

    @classmethod
    def _dispose(cls, process):
        cls._kill(process)
        process.wait()
        for pipe in (process.stdin, process.stdout, process.stderr):
            if pipe is not None:
                try:
                    pipe.close()
                except OSError:
                    pass

    def close(self):
        with self.lock:
            self.closed = True
            self.running_file = None
            if self.process is not None:
                self._kill(self.process)

    def dispose(self):
        with self.lock:
            if self.process is not None:
                self._dispose(self.process)
                self.process = None


@dataclass
class Job:
    cancel_file: Path
    status: str = "queued"
    progress: float = 0
    error: str | None = None
    result: tuple[bytes, str, bool] | None = None
    survey: dict | None = None
    released: bool = False
    cancelled: Event = field(default_factory=Event)
    finished: Event = field(default_factory=Event)


class JobCancelled(Exception):
    pass


class JobQueueFull(ValueError):
    pass


class ProjectJobs:
    def __init__(self, host):
        self.stream = ProjectStream(host.binary)
        self.engine_version = host.info["version"]
        self.project_protocol = host.info.get("project_protocol", 0)
        self.materials = host.info["materials"]
        self.voxel_materials = host.info.get("voxel_materials", [])
        self.lock = Lock()
        self.jobs = OrderedDict()
        self.active = 0
        self.closed = False
        self.sim_executor = ThreadPoolExecutor(max_workers=1, thread_name_prefix="terrain-sim")
        self.export_executor = ThreadPoolExecutor(max_workers=1, thread_name_prefix="terrain-export")
        self.scratch = TemporaryDirectory(prefix="iter-worldgen-jobs-")

    def submit(self, request):
        if not isinstance(request, dict) or request.keys() - {
            "project", "kind", "cycles", "start", "preview", "include_field", "geometry", "tiles"
        }:
            raise ValueError("Invalid terrain job request")
        kind = request.get("kind")
        if kind not in ("simulate", "compare", "export"):
            raise ValueError("Expected a simulate, compare or export job")
        project = validate_project(request.get("project"))
        if (project.get("strokes") or project.get("influences")) and self.project_protocol < 2:
            raise RuntimeError("Brush strokes and influences require project protocol 2. Rebuild the native engine.")
        cycles = request.get("cycles", project.get("view", {}).get("cycles", -1))
        start = request.get("start", 0)
        preview = request.get("preview", False)
        include_field = request.get("include_field", True)
        if type(cycles) is not int or not -1 <= cycles <= MAX_CYCLES:
            raise ValueError(f"Cycle must be -1 or between 0 and {MAX_CYCLES}")
        if type(start) is not int or not 0 <= start <= MAX_CYCLES or (kind != "simulate" and 0 <= cycles < start):
            raise ValueError("The comparison start must precede the selected cycle")
        if type(preview) is not bool or (preview and kind != "simulate"):
            raise ValueError("Only simulations support reduced previews")
        if type(include_field) is not bool:
            raise ValueError("include_field must be a boolean")
        geometry = request.get("geometry", "all")
        if "geometry" in request and (kind != "export" or geometry not in EXPORT_GEOMETRY):
            raise ValueError("Choose all, vegetation or none for an export job's geometry")
        tiles = request.get("tiles", 1)
        if "tiles" in request and (kind != "export" or type(tiles) is not int or not 1 <= tiles <= 8):
            raise ValueError("Export tiles must be an integer between 1 and 8")
        project = {key: project[key] for key in PROJECT_INPUTS if key in project}
        with self.lock:
            if self.closed or self.active >= ACTIVE_LIMIT:
                raise JobQueueFull("The terrain queue is full. Cancel a job or wait for it to finish.")
            key = uuid4().hex
            job = Job(Path(self.scratch.name) / key)
            self.jobs[key] = job
            self.active += 1
            pool = self.export_executor if kind == "export" else self.sim_executor
            pool.submit(self._run, job, kind, project, cycles, start, preview, include_field, geometry, tiles)
        return key

    def get(self, key):
        with self.lock:
            job = self.jobs[key]
            return dict(id=key, status=job.status, progress=job.progress, error=job.error)

    def result(self, key):
        with self.lock:
            return self.jobs[key].result

    def surface_mesh(self, key):
        from .world_mesh import browser_mesh
        with self.lock:
            job = self.jobs[key]
            survey = job.survey
        if survey is None:
            return None
        return gzip.compress(browser_mesh(survey).tobytes(), compresslevel=2, mtime=0)

    def tree_mesh(self, key, plant_id):
        from .tree_mesh import mesh
        with self.lock:
            job = self.jobs[key]
            survey = job.survey
        if survey is None:
            return None
        plant = next(
            (
                p for p in survey.get("plants", ())
                if str(p.get("id")) == plant_id or str(p.get("id", "")).replace("/", "-") == plant_id
            ),
            None,
        )
        if plant is None:
            raise KeyError(plant_id)
        return gzip.compress(mesh(plant).tobytes(), compresslevel=2, mtime=0)

    def wait(self, key):
        """Return the completed job result, or raise its failure to the caller."""
        with self.lock:
            job = self.jobs[key]
        job.finished.wait()
        if job.result is None:
            raise ValueError(job.error or "The terrain job was cancelled")
        return job.result

    def cancel(self, key):
        with self.lock:
            job = self.jobs[key]
            if job.status in TERMINAL:
                return
            job.cancel_file.touch()
            self.stream.interrupt(job.cancel_file)
            job.cancelled.set()
            job.status = "cancelled"
            if not job.released:
                job.released = True
                self.active -= 1
            job.finished.set()
            self._trim()

    def _advance(self, job, progress):
        with self.lock:
            if job.cancelled.is_set():
                raise JobCancelled()
            job.status = "running"
            job.progress = progress

    def _trim(self):
        completed = [(key, job) for key, job in self.jobs.items() if job.status in TERMINAL]
        size = sum(len(job.result[0]) for _, job in completed if job.result is not None)
        for index, (key, job) in enumerate(completed):
            if len(completed) - index <= RESULT_LIMIT and size <= RESULT_BYTES:
                break
            size -= len(job.result[0]) if job.result is not None else 0
            job.survey = None
            del self.jobs[key]

    def _run(self, job, kind, project, cycles, start, preview, include_field, geometry, tiles=1):
        result = None
        error = None
        survey_cache = None
        try:
            self._advance(job, 0.05)
            if preview:
                project, preview = preview_project(project)
            last = self.stream.sample(project, cycles, job.cancel_file)
            self._advance(job, 0.55)
            if kind == "simulate":
                last["preview"] = preview
                survey_cache = last
                result = self._json_result(last)
            else:
                final = last["cycle"]
                if start > final:
                    raise ValueError("The comparison start follows the last available cycle")
                first = last if final == start else self.stream.sample(project, start, job.cancel_file)
                change = compare(first, last, include_field=kind == "export" or include_field)
                self._advance(job, 0.8)
                if kind == "compare":
                    result = self._json_result(change)
                else:
                    from .dcc import export_terrain

                    last.update(
                        delta=change["delta"],
                        comparison_start=first["cycle"],
                        engine_version=self.engine_version,
                        engine_backend="cpu",
                    )

                    def check_export():
                        if job.cancelled.is_set():
                            raise JobCancelled()

                    package = export_terrain(
                        last,
                        self.materials,
                        project_masks=project.get("masks"),
                        cave_geometry=geometry == "all",
                        vegetation_geometry=geometry != "none",
                        tiles=tiles,
                        check_cancel=check_export,
                    )
                    if len(package) > RESULT_BYTES:
                        raise ValueError("The terrain package exceeds the 96 MiB result limit")
                    result = package, "application/zip", False
        except JobCancelled:
            pass
        except (ValueError, RuntimeError, OSError) as exc:
            error = str(exc)
        except Exception as exc:
            error = f"Unexpected terrain job failure: {exc}"
        finally:
            with self.lock:
                if not job.cancelled.is_set():
                    if error is not None:
                        job.status, job.error = "failed", error
                    else:
                        job.survey = survey_cache
                        job.status, job.progress, job.result = "succeeded", 1, result
                job.finished.set()
                job.cancel_file.unlink(missing_ok=True)
                if not job.released:
                    job.released = True
                    self.active -= 1
                self._trim()

    @staticmethod
    def _json_result(value):
        return gzip.compress(json_bytes(value), compresslevel=3, mtime=0), "application/json", True

    def close(self):
        with self.lock:
            self.closed = True
            for job in self.jobs.values():
                if job.status not in TERMINAL:
                    job.cancelled.set()
                    job.status = "cancelled"
                    if not job.released:
                        job.released = True
                        self.active -= 1
        self.stream.close()
        self.sim_executor.shutdown(wait=True)
        self.export_executor.shutdown(wait=True)
        self.stream.dispose()
        self.scratch.cleanup()
