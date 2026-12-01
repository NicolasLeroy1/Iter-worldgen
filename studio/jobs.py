"""Bounded local project jobs backed by the persistent Rust simulation worker."""

from collections import OrderedDict
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass, field
import base64
import gzip
import json
import math
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
from threading import Event, Lock, Timer
from uuid import uuid4

from .project import grid_size, validate_project
from .survey import compare


PROJECT_INPUTS = ("recipe", "substrate", "events", "strokes", "masks")
ACTIVE_LIMIT = 6
RESULT_LIMIT = 6
RESULT_BYTES = 96 * 1024 * 1024
TERMINAL = {"succeeded", "failed", "cancelled"}


def json_bytes(value):
    return json.dumps(value, ensure_ascii=False, allow_nan=False, separators=(",", ":")).encode()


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

    reduced = dict(project, recipe=dict(recipe, width=new_width, height=new_height, pitch=new_pitch))
    if substrate := project.get("substrate"):
        ox, oz = substrate.get("origin") or [-width * pitch / 2, -height * pitch / 2]
        reduced["substrate"] = dict(substrate, elevation=resample(substrate["elevation"], "<f4"),
                                    origin=[ox + (width * pitch - new_width * new_pitch) / 2,
                                            oz + (height * pitch - new_height * new_pitch) / 2])
    if masks := project.get("masks"):
        reduced["masks"] = {key: resample(value, "u1") for key, value in masks.items()}
    return reduced, True


class ProjectStream:
    def __init__(self, binary):
        self.binary = binary
        self.process = None
        self.lock = Lock()
        self.closed = False

    def sample(self, project, cycles, cancel_file):
        with self.lock:
            if self.closed:
                raise RuntimeError("The simulation worker is closed")
            if self.process is not None and self.process.poll() is not None:
                self._dispose(self.process)
                self.process = None
            if self.process is None:
                self.process = subprocess.Popen([self.binary, "project-stream"], stdin=subprocess.PIPE,
                                                stdout=subprocess.PIPE)
            process = self.process
        timed_out = Event()

        def expire():
            timed_out.set()
            self._kill(process)

        deadline = Timer(180, expire)
        deadline.daemon = True
        deadline.start()
        try:
            process.stdin.write(json_bytes(dict(project=project, cycles=cycles, cancel_file=str(cancel_file))) + b"\n")
            process.stdin.flush()
            line = process.stdout.readline(48 * 1024 * 1024 + 1)
            if not line.endswith(b"\n") or len(line) > 48 * 1024 * 1024:
                raise RuntimeError("The simulation worker stopped before returning a survey")
            answer = json.loads(line)
        except (OSError, ValueError, RuntimeError) as error:
            with self.lock:
                self._dispose(process)
                self.process = None
            if timed_out.is_set():
                raise RuntimeError("The simulation exceeded its 180-second limit") from error
            raise RuntimeError("Unable to read a survey from the simulation worker") from error
        finally:
            deadline.cancel()
        if "error" in answer:
            raise ValueError(answer["error"])
        survey = answer.get("survey")
        if not isinstance(survey, dict):
            raise RuntimeError("The simulation worker returned an invalid survey")
        return survey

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
        process.stdin.close()
        process.stdout.close()

    def close(self):
        with self.lock:
            self.closed = True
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
        self.lock = Lock()
        self.jobs = OrderedDict()
        self.active = 0
        self.closed = False
        self.executor = ThreadPoolExecutor(max_workers=1, thread_name_prefix="terrain")
        self.scratch = TemporaryDirectory(prefix="iter-worldgen-jobs-")

    def submit(self, request):
        if not isinstance(request, dict) or request.keys() - {"project", "kind", "cycles", "start", "preview", "include_field"}:
            raise ValueError("Invalid terrain job request")
        kind = request.get("kind")
        if kind not in ("simulate", "compare", "export"):
            raise ValueError("Expected a simulate, compare or export job")
        project = validate_project(request.get("project"))
        if project.get("strokes") and self.project_protocol < 2:
            raise RuntimeError("Brush strokes require project protocol 2. Rebuild the native engine or update ITER_WORLDGEN_BIN.")
        cycles = request.get("cycles", project.get("view", {}).get("cycles", -1))
        start = request.get("start", 0)
        preview = request.get("preview", False)
        include_field = request.get("include_field", True)
        if type(cycles) is not int or not -1 <= cycles <= 128:
            raise ValueError("Cycle must be -1 or between 0 and 128")
        if type(start) is not int or not 0 <= start <= 128 or kind != "simulate" and 0 <= cycles < start:
            raise ValueError("The comparison start must precede the selected cycle")
        if type(preview) is not bool or preview and kind != "simulate":
            raise ValueError("Only simulations support reduced previews")
        if type(include_field) is not bool:
            raise ValueError("include_field must be a boolean")
        project = {key: project[key] for key in PROJECT_INPUTS if key in project}
        with self.lock:
            if self.closed or self.active >= ACTIVE_LIMIT:
                raise JobQueueFull("The terrain queue is full. Cancel a job or wait for it to finish.")
            key = uuid4().hex
            job = Job(Path(self.scratch.name) / key)
            self.jobs[key] = job
            self.active += 1
            self.executor.submit(self._run, job, kind, project, cycles, start, preview, include_field)
        return key

    def get(self, key):
        with self.lock:
            job = self.jobs[key]
            return dict(id=key, status=job.status, progress=job.progress, error=job.error)

    def result(self, key):
        with self.lock:
            return self.jobs[key].result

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
            job.cancelled.set()
            job.status = "cancelled"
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
            del self.jobs[key]

    def _run(self, job, kind, project, cycles, start, preview, include_field):
        result = None
        error = None
        try:
            self._advance(job, 0.05)
            if preview:
                project, preview = preview_project(project)
            last = self.stream.sample(project, cycles, job.cancel_file)
            self._advance(job, 0.55)
            if kind == "simulate":
                last["preview"] = preview
                result = self._json_result(last)
            else:
                final = last["cycle"]
                if start > final:
                    raise ValueError("The comparison start follows the last available cycle")
                first = last if final == start else self.stream.sample(project, start, job.cancel_file)
                change = compare(first, last, include_field=kind == "export" or include_field)
                change.update(start=first["cycle"], end=final)
                self._advance(job, 0.8)
                if kind == "compare":
                    result = self._json_result(change)
                else:
                    from .dcc import export_terrain

                    last.update(delta=change["delta"], comparison_start=first["cycle"],
                                engine_version=self.engine_version, engine_backend="cpu")

                    def check_export():
                        if job.cancelled.is_set():
                            raise JobCancelled()

                    package = export_terrain(last, self.materials, check_cancel=check_export)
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
                        job.status, job.progress, job.result = "succeeded", 1, result
                job.finished.set()
                job.cancel_file.unlink(missing_ok=True)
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
        self.stream.close()
        self.executor.shutdown(wait=True)
        self.stream.dispose()
        self.scratch.cleanup()
