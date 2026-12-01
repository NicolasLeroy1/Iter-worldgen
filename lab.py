#!/usr/bin/env python3
"""Run the portable world generator and its local atlas with the native Iter Worldgen engine."""
import argparse
import gzip
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import subprocess
from tempfile import NamedTemporaryFile
from urllib.parse import parse_qs, urlsplit

from studio.art import capture, catalog, compose
from studio.engine import Host, PACKAGE
from studio.jobs import JobQueueFull, ProjectJobs, json_bytes
from studio.scenes import SCENE_IDS
from studio.survey import inspect, chart

ASSETS = {"/": ("index.html", "text/html"), "/atlas.css": ("atlas.css", "text/css"),
          "/story.js": ("story.js", "text/javascript"), "/sculpt.js": ("sculpt.js", "text/javascript"), "/atlas.js": ("atlas.js", "text/javascript"), "/map.js": ("map.js", "text/javascript")}
ASSETS.update({"/project.js": ("project.js", "text/javascript"),
               "/project.css": ("project.css", "text/css"),
               "/terrain3d.js": ("terrain3d.js", "text/javascript")})


for motif in catalog()["motifs"]:
    name = "gallery/" + motif["id"] + ".webp"
    ASSETS["/" + name] = (name, "image/webp")

for scene_id in SCENE_IDS:
    name = "gallery/" + scene_id + ".webp"
    ASSETS["/" + name] = (name, "image/webp")


class AtlasHandler(BaseHTTPRequestHandler):
    def send(self, code, data, mime, compressed=False):
        self.send_response(code)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(data)))
        if compressed:
            self.send_header("Content-Encoding", "gzip")
        if self.path.startswith("/api/v2/"):
            self.send_header("Cache-Control", "no-store")
        self.end_headers()
        try:
            self.wfile.write(data)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def send_json(self, code, payload):
        self.send(code, json_bytes(payload), "application/json")

    def same_origin(self):
        origin = self.headers.get("Origin")
        return not origin or urlsplit(origin).netloc.casefold() == self.headers.get("Host", "").casefold()

    def read_body(self, limit):
        size = int(self.headers.get("Content-Length", 0))
        if not 0 < size <= limit:
            raise ValueError(f"Request must contain between 1 and {limit} bytes")
        return self.rfile.read(size)

    def do_GET(self):
        path = urlsplit(self.path).path
        if path.startswith("/api/v2/"):
            self.get_project_api(path)
            return
        if path == "/api/v1/catalog":
            self.send(200, json.dumps(self.server.host.catalog(), ensure_ascii=False).encode(), "application/json")
            return
        asset = ASSETS.get(path)
        if not asset:
            self.send_error(404)
            return
        name, mime = asset
        self.send(200, (PACKAGE / "lab" / name).read_bytes(), mime + "; charset=utf-8" if mime.startswith("text/") else mime)

    def do_POST(self):
        target = urlsplit(self.path)
        path = target.path
        if path.startswith("/api/v2/"):
            self.post_project_api(path, target.query)
            return
        if path not in ("/sample", "/api/v1/sample", "/api/v1/compose", "/api/v1/capture", "/api/v1/compare", "/api/v1/inspect", "/api/v1/plate", "/api/v1/volume"):
            self.send_error(404)
            return
        origin = self.headers.get("Origin")
        if origin and urlsplit(origin).netloc != self.headers.get("Host"):
            self.send_error(403)
            return
        try:
            size = int(self.headers.get("Content-Length", 0))
            if not 0 < size <= 32768:
                raise ValueError("Requête trop grande ou vide.")
            request = json.loads(self.rfile.read(size))
            if not isinstance(request, dict):
                raise ValueError("Objet JSON attendu.")
            if path == "/api/v1/compose":
                allowed = {"motif", "variation", "x", "z", "radius", "bearing", "intensity", "duration", "substrate"}
                if "motif" not in request or request.keys() - allowed:
                    raise ValueError("Expected motif and its placement parameters")
                result = compose(**request)
                self.send(200, json.dumps(result, ensure_ascii=False).encode(), "application/json")
                return
            if path == "/api/v1/capture":
                allowed = {"passes", "title", "event", "trace", "x", "z", "radius", "bearing", "palette", "substrate"}
                if request.keys() - allowed or not {"passes", "title", "event", "trace"} <= request.keys():
                    raise ValueError("Supply the sequence, title, event and visible trace")
                self.send(200, json.dumps(capture(**request), ensure_ascii=False).encode(), "application/json")
                return
            if path == "/api/v1/compare":
                if request.keys() - {"recipe", "focus", "start", "end", "include_field"} or "recipe" not in request:
                    raise ValueError("Supply a recipe and comparison cycles")
                self.send(200, json.dumps(self.server.host.compare(**request)).encode(), "application/json")
                return
            host = self.server.host
            args = (request.get("recipe"), request.get("focus", -1), request.get("cycles", -1))
            if path in ("/sample", "/api/v1/sample"):
                result = host.encoded_fields(*args)
                self.send(200, result, "application/json", compressed=True)
            elif path == "/api/v1/volume":
                if request.keys() - {"recipe","bottom","top","vertical_pitch","cycles"} or "recipe" not in request:
                    raise ValueError("Supply a recipe and voxel export bounds")
                with host.lock:
                    result = host.invoke([host.binary, "volume"], dict(request, backend=host.backend))
                self.send(200, result, "application/octet-stream")
            elif path == "/api/v1/inspect":
                result = inspect(host.fields(*args), request.get("probes", []))
                self.send(200, json.dumps(result).encode(), "application/json")
            else:
                result = host.plate(*args, palette=request.get("palette", "lichen"),
                                    azimuth=request.get("azimuth", 35), exaggeration=request.get("exaggeration", 2.4))
                self.send(200, result, "image/png")
        except (ValueError, RecursionError) as error:
            self.send(422 if str(error) == "Invalid map recipe or focus" else 400, str(error).encode(), "text/plain; charset=utf-8")
            return
        except RuntimeError as error:
            self.log_error("%s", error)
            self.send(503, str(error).encode(), "text/plain; charset=utf-8")
            return
        except (OSError, subprocess.TimeoutExpired) as error:
            self.log_error("%s", error)
            self.send(503, "Le moteur de terrain est indisponible.".encode(), "text/plain; charset=utf-8")
            return

    def get_project_api(self, path):
        if path == "/api/v2/scenes":
            from studio.scenes import catalog as scene_catalog

            self.send_json(200, {"scenes": scene_catalog()})
            return
        parts = path.split("/")[3:]
        try:
            if len(parts) == 2 and parts[0] == "scenes":
                from studio.scenes import load_scene

                self.send_json(200, {"project": load_scene(parts[1])})
            elif len(parts) == 2 and parts[0] == "jobs":
                self.send_json(200, self.server.project_jobs.get(parts[1]))
            elif len(parts) == 3 and parts[0] == "jobs" and parts[2] == "result":
                result = self.server.project_jobs.result(parts[1])
                if result is None:
                    self.send_json(409, {"error": "The terrain job has no result"})
                else:
                    data, mime, compressed = result
                    self.send(200, data, mime, compressed)
            else:
                self.send_json(404, {"error": "Unknown project route"})
        except (KeyError, ValueError):
            self.send_json(404, {"error": "Terrain job or scene not found"})

    def post_project_api(self, path, query):
        if not self.same_origin():
            self.send_json(403, {"error": "Cross-origin project requests are disabled"})
            return
        try:
            if path == "/api/v2/project/open":
                from studio.project import unpack_project

                self.send_json(200, {"project": unpack_project(self.read_body(32 * 1024 * 1024))})
            elif path == "/api/v2/project/save":
                from studio.project import pack_project

                request = json.loads(self.read_body(8 * 1024 * 1024))
                project = request["project"] if isinstance(request, dict) and request.keys() == {"project"} else request
                archive = pack_project(project)
                self.send(200, archive, "application/zip")
            elif path == "/api/v2/heightmap":
                from studio.dcc import import_heightmap

                options = parse_qs(query, keep_blank_values=True, max_num_fields=4)
                if (options.keys() - {"filename", "pitch", "min_height", "max_height"}
                        or not {"filename", "pitch"} <= options.keys()
                        or any(len(values) != 1 for values in options.values())):
                    raise ValueError("Supply filename, pitch and optional min_height and max_height")
                height_options = {key: float(options[key][0]) for key in ("min_height", "max_height") if key in options}
                self.send_json(200, {"substrate": import_heightmap(self.read_body(32 * 1024 * 1024),
                               options["filename"][0], float(options["pitch"][0]), **height_options)})
            elif path == "/api/v2/jobs":
                key = self.server.project_jobs.submit(json.loads(self.read_body(8 * 1024 * 1024)))
                self.send_json(202, {"id": key})
            else:
                self.send_json(404, {"error": "Unknown project route"})
        except JobQueueFull as error:
            self.send_json(429, {"error": str(error)})
        except (ValueError, RecursionError) as error:
            self.send_json(400, {"error": str(error)})
        except (OSError, RuntimeError) as error:
            self.log_error("%s", error)
            self.send_json(503, {"error": str(error)})

    def do_DELETE(self):
        parts = urlsplit(self.path).path.split("/")
        if len(parts) != 5 or parts[1:4] != ["api", "v2", "jobs"]:
            self.send_json(404, {"error": "Unknown project route"})
            return
        if not self.same_origin():
            self.send_json(403, {"error": "Cross-origin project requests are disabled"})
            return
        try:
            key = parts[4]
            self.server.project_jobs.cancel(key)
            self.send_json(200, self.server.project_jobs.get(key))
        except KeyError:
            self.send_json(404, {"error": "Terrain job not found"})


def run_pipeline(host, source, output):
    """Run the same final-resolution job as the project editor."""
    from studio.project import MAX_ARCHIVE_BYTES, unpack_project

    kinds = {".json": "simulate", ".zip": "export"}
    kind = kinds.get(output.suffix.lower())
    if kind is None:
        raise ValueError("Choose .json for a survey or .zip for a DCC package")
    if source.resolve() == output.resolve():
        raise ValueError("Choose an output path distinct from the input recipe")
    with source.open("rb") as recipe_file:
        project = unpack_project(recipe_file.read(MAX_ARCHIVE_BYTES + 1))

    jobs = ProjectJobs(host)
    try:
        key = jobs.submit({"project": project, "kind": kind, "cycles": -1})
        data, _, compressed = jobs.wait(key)
    finally:
        jobs.close()

    temporary = NamedTemporaryFile(dir=output.parent, delete=False)
    try:
        with temporary:
            temporary.write(gzip.decompress(data) if compressed else data)
        Path(temporary.name).replace(output)
    finally:
        Path(temporary.name).unlink(missing_ok=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=8765, help="Local lab port (default 8765)")
    parser.add_argument("--host", default="127.0.0.1", help="Listen address (default 127.0.0.1)")
    parser.add_argument("--model-dir", type=Path, help="Mount a trusted local terrain model")
    commands = parser.add_subparsers(dest="mode")
    commands.add_parser("check", help="Check replay, material conservation and directional shelter")
    commands.add_parser("mcp", help="Serve agent tools over stdio")
    pipeline = commands.add_parser("pipeline", help="Run an entire recipe at project resolution")
    pipeline.add_argument("source", type=Path, help=".iwg project, project JSON, legacy recipe or motif JSON")
    pipeline.add_argument("--out", type=Path, required=True, help="Final survey (.json) or DCC package (.zip)")
    create = commands.add_parser("compose", help="Write an editable recipe from an event")
    create.add_argument("motif", help="Catalogue ID or path to a terrain-motif JSON file")
    create.add_argument("--out", type=Path, required=True)
    for name, default in (("x",None), ("z",None), ("bearing",None), ("radius",None), ("variation",824719)):
        create.add_argument("--"+name, type=int, default=default)
    create.add_argument("--intensity", type=float, default=1.0)
    create.add_argument("--substrate", type=int, choices=range(3))
    create.add_argument("--duration", type=float, default=1.0)
    capture_cmd = commands.add_parser("capture", help="Export the passes of a recipe as a portable motif")
    capture_cmd.add_argument("--recipe", type=Path, required=True)
    capture_cmd.add_argument("--out", type=Path, required=True)
    for field in ("title", "event", "trace"):
        capture_cmd.add_argument("--"+field, required=True)
    for name, default in (("x",0), ("z",0), ("bearing",0), ("radius",550)):
        capture_cmd.add_argument("--"+name, type=int, default=default)
    capture_cmd.add_argument("--palette", choices=catalog()["palettes"], default="lichen")
    compare_cmd = commands.add_parser("compare", help="Measure the traces left between two cycles")
    compare_cmd.add_argument("--recipe", type=Path, required=True)
    compare_cmd.add_argument("--start", type=int, default=0)
    compare_cmd.add_argument("--end", type=int, default=-1)
    compare_cmd.add_argument("--focus", type=int, default=-1)
    for mode, help_text in (("sample", "Export measured fields (JSON)"),
                            ("chart", "Export a north-up relief chart (SVG)"),
                            ("plate", "Render an oblique landscape (PNG)")):
        cmd = commands.add_parser(mode, help=help_text)
        cmd.add_argument("--recipe", type=Path, help="Recipe JSON or a document containing a recipe")
        cmd.add_argument("--out", type=Path, required=True)
        cmd.add_argument("--cycles", type=int, default=-1, help="Stop after this many sculpt cycles")
        cmd.add_argument("--focus", type=int, default=-1, help="Region index, or -1 for the whole terrain")
        if mode == "plate":
            cmd.add_argument("--palette", choices=catalog()["palettes"], default="lichen")
            cmd.add_argument("--azimuth", type=int, default=35)
            cmd.add_argument("--exaggeration", type=float, default=2.4)
    volume = commands.add_parser("volume", help="Export a material volume in NRRD format")
    volume.add_argument("--recipe", type=Path, required=True)
    volume.add_argument("--out", type=Path, required=True)
    volume.add_argument("--bottom", type=float, default=-128)
    volume.add_argument("--top", type=float, default=256)
    volume.add_argument("--vertical-pitch", type=float, default=4)
    volume.add_argument("--cycles", type=int, default=-1)
    args = parser.parse_args()
    if args.mode == "capture":
        recipe = json.loads(args.recipe.read_text(encoding="utf-8"))
        if isinstance(recipe, dict):
            recipe = recipe.get("recipe", recipe)
        if not isinstance(recipe, dict):
            raise ValueError("Expected a terrain recipe")
        motif = capture(recipe.get("passes"), args.title, args.event, args.trace, args.x, args.z,
                       args.radius, args.bearing, args.palette, recipe.get("substrate", 0))
        args.out.write_text(json.dumps(motif, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
        return
    if args.mode == "compose":
        motif = json.loads(Path(args.motif).read_text(encoding="utf-8")) if args.motif.endswith(".json") else args.motif
        recipe = compose(motif, args.variation, args.x, args.z, args.radius, args.bearing, args.intensity, args.duration, args.substrate)
        args.out.write_text(json.dumps(recipe, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
        return
    host = Host(args.model_dir)
    if args.mode == "pipeline":
        try:
            run_pipeline(host, args.source, args.out)
        except KeyboardInterrupt:
            raise SystemExit(130)
        return
    if args.mode == "volume":
        recipe = json.loads(args.recipe.read_text(encoding="utf-8"))
        args.out.write_bytes(host.invoke([host.binary, "volume"], dict(recipe=recipe.get("recipe", recipe),
            cycles=args.cycles, bottom=args.bottom, top=args.top, vertical_pitch=args.vertical_pitch, backend=host.backend)))
        return
    if args.mode == "compare":
        recipe = json.loads(args.recipe.read_text(encoding="utf-8"))
        print(json.dumps(host.compare(recipe, args.start, args.end, args.focus), indent=2))
        return
    if args.mode == "check":
        subprocess.run(["cargo", "test", "--locked", "--manifest-path", PACKAGE / "Cargo.toml", "--target-dir", PACKAGE / ".build"], check=True)
        print("Terrain checks passed.")
        return
    if args.mode == "mcp":
        from studio.agent import serve
        serve(host)
        return
    if args.mode == "plate":
        recipe = json.loads(args.recipe.read_text(encoding="utf-8")) if args.recipe else None
        args.out.write_bytes(host.plate(recipe, args.focus, args.cycles, args.palette, args.azimuth, args.exaggeration))
        return
    if args.mode == "chart":
        recipe = json.loads(args.recipe.read_text(encoding="utf-8")) if args.recipe else None
        args.out.write_text(chart(host.fields(recipe, args.focus, args.cycles)), encoding="utf-8")
        return
    if args.mode == "sample":
        host.export(args.recipe.resolve() if args.recipe else None, args.focus, args.out.resolve(), args.cycles)
        return
    with ThreadingHTTPServer((args.host, args.port), AtlasHandler) as server:
        server.host = host
        server.project_jobs = ProjectJobs(host)
        print(f"Iter Worldgen · http://{args.host}:{server.server_port}", flush=True)
        try:
            server.serve_forever()
        finally:
            server.project_jobs.close()

if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        pass
    except (OSError, ValueError, RuntimeError, subprocess.TimeoutExpired) as exc:
        raise SystemExit(str(exc))
