#!/usr/bin/env python3
"""Run the portable world generator and its local atlas with the native Iter Worldgen engine."""
import argparse
import base64
import gzip
import hmac
import ipaddress
import os
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import subprocess
from tempfile import NamedTemporaryFile
from urllib.parse import parse_qs, unquote, urlsplit

from studio.art import capture, catalog, compose
from studio.engine import Host, PACKAGE
from studio.jobs import EXPORT_GEOMETRY, JobQueueFull, ProjectJobs, json_bytes
from studio.scenes import SCENE_FILES
from studio.regions import CONCEPT_FILES
from studio.project import FORMAT, MAX_ARCHIVE_BYTES, read_terrain
from studio.survey import inspect, chart

ASSETS = {"/": ("index.html", "text/html"), "/sculpt.js": ("sculpt.js", "text/javascript"), "/map.js": ("map.js", "text/javascript")}
ASSETS.update({"/voxels.js": ("voxels.js", "text/javascript"), "/brushes.js": ("brushes.js", "text/javascript"),
               "/gallery/plant-forms.webp": ("gallery/plant-forms.webp", "image/webp"),
               "/terrain-masks.js": ("terrain-masks.js", "text/javascript"),
               "/project.js": ("project.js", "text/javascript"),
               "/recovery.js": ("recovery.js", "text/javascript"),
               "/map-navigation.js": ("map-navigation.js", "text/javascript"),
               "/project-views.js": ("project-views.js", "text/javascript"),
               "/project.css": ("project.css", "text/css"),
               "/terrain3d.js": ("terrain3d.js", "text/javascript"),
               "/ui/state.js": ("ui/state.js", "text/javascript"),
               "/ui/api.js": ("ui/api.js", "text/javascript"),
               "/ui/timeline.js": ("ui/timeline.js", "text/javascript"),
               "/ui/inspector.js": ("ui/inspector.js", "text/javascript"),
               "/ui/dock.js": ("ui/dock.js", "text/javascript"),
               "/ui/viewport.js": ("ui/viewport.js", "text/javascript")})


for motif in catalog()["motifs"]:
    name = "gallery/" + motif["id"] + ".webp"
    ASSETS["/" + name] = (name, "image/webp")

for scene_id in SCENE_FILES:
    name = "gallery/" + scene_id + ".webp"
    ASSETS["/" + name] = (name, "image/webp")

for filename in CONCEPT_FILES.values():
    name = "gallery/" + filename
    ASSETS["/" + name] = (name, "image/webp")


class AtlasHandler(BaseHTTPRequestHandler):
    def setup(self):
        if hasattr(self.request, "settimeout"):
            self.request.settimeout(60)
        super().setup()

    def parse_request(self):
        if not super().parse_request():
            return False
        credential = self.server.credential
        if credential:
            supplied = self.headers.get("Authorization", "").encode("latin1")
            if not hmac.compare_digest(supplied, credential):
                self.send_response(401)
                self.send_header("WWW-Authenticate", 'Basic realm="Iter Worldgen", charset="UTF-8"')
                self.send_header("Content-Length", "0")
                self.end_headers()
                return False
        else:
            try:
                host = urlsplit("//" + self.headers.get("Host", "")).hostname
                loopback = host == "localhost" or ipaddress.ip_address(host).is_loopback
            except ValueError:
                loopback = False
            if not loopback:
                self.send_error(403, "Use the local studio address")
                return False
        return True

    def send(self, code, data, mime, compressed=False):
        self.send_response(code)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(data)))
        if compressed:
            self.send_header("Content-Encoding", "gzip")
        if self.path.startswith("/api/"):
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
        try:
            return not origin or urlsplit(origin).netloc.casefold() == self.headers.get("Host", "").casefold()
        except ValueError:
            return False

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
        if not self.same_origin():
            self.send_error(403)
            return
        try:
            limit = 32768 if path in ("/api/v1/capture", "/api/v1/compose") else MAX_ARCHIVE_BYTES + 8192
            body = self.read_body(limit)
            request = json.loads(body)
            if not isinstance(request, dict):
                raise ValueError("Objet JSON attendu.")
            if path not in ("/api/v1/compose", "/api/v1/capture"):
                if "format" in request or "model" in request:
                    request = {"recipe": request}
                elif "project" in request:
                    if "recipe" in request:
                        raise ValueError("Supply either project or recipe")
                    request["recipe"] = request.pop("project")
                elif any(key in request for key in ("events", "strokes", "masks", "substrate", "voxel_bricks")):
                    raise ValueError("Supply the complete versioned project in the project field")
                value = request.get("recipe")
                if len(body) > 32768 and not (isinstance(value, dict) and value.get("format") == FORMAT):
                    raise ValueError("Recipe requests exceed the 32 KiB limit")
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
                if request.keys() - {"recipe", "bottom", "top", "vertical_pitch", "cycles", "window"} or "recipe" not in request:
                    raise ValueError("Supply a recipe and voxel export bounds")
                doc = request["recipe"]
                jobs = getattr(self.server, "project_jobs", None)
                window = request.get("window")
                if (
                    isinstance(jobs, ProjectJobs)
                    and isinstance(doc, dict)
                    and doc.get("format") == FORMAT
                    and isinstance(window, dict)
                    and all(k in window for k in ("origin", "size", "pitch"))
                ):
                    payload = jobs.stream.volume(doc, request.get("cycles", -1), window)
                    nx, ny, nz = window["size"]
                    ox, oy, oz = window["origin"]
                    dp = window["pitch"]
                    palette = ",".join(self.server.host.info.get("voxel_materials", []))
                    header = (
                        f"NRRD0005\ntype: uint8\ndimension: 3\nspace dimension: 3\n"
                        f"sizes: {nx} {ny} {nz}\nspace directions: ({dp},0,0) (0,{dp},0) (0,0,{dp})\n"
                        f"space origin: ({ox},{oy},{oz})\nencoding: raw\nmaterials:={palette}\n\n"
                    ).encode()
                    result = header + payload
                else:
                    result = host.volume(**request)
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
        if path == "/api/v2/plant-meshes":
            from studio.plant_meshes import browser_meshes
            self.send(200, browser_meshes(), "application/json", compressed=True)
            return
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
            elif len(parts) == 3 and parts[0] == "jobs" and parts[2] == "surface-mesh":
                mesh_bytes = self.server.project_jobs.surface_mesh(parts[1])
                if mesh_bytes is None:
                    self.send_json(409, {"error": "The terrain job has no cached survey"})
                else:
                    self.send(200, mesh_bytes, "application/octet-stream", True)
            elif len(parts) == 4 and parts[0] == "jobs" and parts[2] == "tree-mesh":
                mesh_bytes = self.server.project_jobs.tree_mesh(parts[1], unquote(parts[3]))
                if mesh_bytes is None:
                    self.send_json(409, {"error": "The terrain job has no cached survey"})
                else:
                    self.send(200, mesh_bytes, "application/octet-stream", True)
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

                project = unpack_project(self.read_body(MAX_ARCHIVE_BYTES))
                host = self.server.host
                with host.lock:
                    host.invoke([host.binary, "project-validate"], project)
                self.send_json(200, {"project": project})
            elif path == "/api/v2/project/save":
                from studio.project import pack_project

                request = json.loads(self.read_body(8 * 1024 * 1024))
                project = request["project"] if isinstance(request, dict) and request.keys() == {"project"} else request
                archive = pack_project(project)
                self.send(200, archive, "application/zip")
            elif path == "/api/v2/tree-mesh":
                from studio.tree_mesh import mesh
                plant = json.loads(self.read_body(8 * 1024 * 1024))
                if not isinstance(plant, dict):
                    raise ValueError("Expected a tree")
                self.send(200, gzip.compress(mesh(plant).tobytes(), compresslevel=2, mtime=0),
                          "application/octet-stream", compressed=True)
            elif path == "/api/v2/surface-mesh":
                from studio.world_mesh import browser_mesh
                survey = json.loads(self.read_body(24 * 1024 * 1024))
                geometry = browser_mesh(survey)
                self.send(200, gzip.compress(geometry.tobytes(), compresslevel=2, mtime=0),
                          "application/octet-stream", compressed=True)
            elif path == "/api/v2/mask":
                from studio.dcc import MAX_IMAGE_BYTES, import_mask

                options = parse_qs(query, keep_blank_values=True, max_num_fields=3)
                if options.keys() != {"filename", "width", "height"} or any(len(v) != 1 for v in options.values()):
                    raise ValueError("Supply the mask filename and the project grid width and height")
                mask = import_mask(self.read_body(MAX_IMAGE_BYTES), options["filename"][0],
                                   int(options["width"][0]), int(options["height"][0]))
                self.send_json(200, {"mask": mask})
            elif path == "/api/v2/heightmap":
                from studio.dcc import MAX_IMAGE_BYTES, import_heightmap

                options = parse_qs(query, keep_blank_values=True, max_num_fields=4)
                if (options.keys() - {"filename", "pitch", "min_height", "max_height"}
                        or not {"filename", "pitch"} <= options.keys()
                        or any(len(values) != 1 for values in options.values())):
                    raise ValueError("Supply filename, pitch and optional min_height and max_height")
                height_options = {key: float(options[key][0]) for key in ("min_height", "max_height") if key in options}
                self.send_json(200, {"substrate": import_heightmap(self.read_body(MAX_IMAGE_BYTES),
                               options["filename"][0], float(options["pitch"][0]), **height_options)})
            elif path == "/api/v2/jobs":
                key = self.server.project_jobs.submit(json.loads(self.read_body(8 * 1024 * 1024)))
                self.send_json(202, {"id": key})
            elif len(parts) == 3 and parts[0] == "jobs" and parts[2] == "surface-mesh":
                mesh_bytes = self.server.project_jobs.surface_mesh(parts[1])
                if mesh_bytes is None:
                    self.send_json(409, {"error": "The terrain job has no cached survey"})
                else:
                    self.send(200, mesh_bytes, "application/octet-stream", True)
            elif len(parts) == 4 and parts[0] == "jobs" and parts[2] == "tree-mesh":
                mesh_bytes = self.server.project_jobs.tree_mesh(parts[1], unquote(parts[3]))
                if mesh_bytes is None:
                    self.send_json(409, {"error": "The terrain job has no cached survey"})
                else:
                    self.send(200, mesh_bytes, "application/octet-stream", True)
            else:
                self.send_json(404, {"error": "Unknown project route"})
        except JobQueueFull as error:
            self.send_json(429, {"error": str(error)})
        except (ValueError, RecursionError) as error:
            self.send_json(400, {"error": str(error)})
        except (OSError, RuntimeError, subprocess.TimeoutExpired) as error:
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


def run_pipeline(host, source, output, *, cycles=-1, start=0, geometry=None, tiles=None):
    """Run the same authoritative survey or export job as the project editor."""
    from studio.project import MAX_ARCHIVE_BYTES, unpack_project

    kinds = {".json": "simulate", ".zip": "export"}
    kind = kinds.get(output.suffix.lower())
    if kind is None:
        raise ValueError("Choose .json for a survey or .zip for a DCC package")
    if kind != "export" and (geometry is not None or start != 0 or tiles is not None):
        raise ValueError("--geometry, --start and --tiles apply to DCC packages ending in .zip")
    if source.resolve() == output.resolve():
        raise ValueError("Choose an output path distinct from the input recipe")
    with source.open("rb") as recipe_file:
        project = unpack_project(recipe_file.read(MAX_ARCHIVE_BYTES + 1))

    jobs = ProjectJobs(host)
    try:
        request = {"project": project, "kind": kind, "cycles": cycles, "start": start}
        if geometry is not None:
            request["geometry"] = geometry
        if tiles is not None:
            request["tiles"] = tiles
        key = jobs.submit(request)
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
    check = commands.add_parser("check", help="Test the engine, studio and full-resolution reference scenes")
    check.add_argument("--browser", action="store_true", help="Also test editor draft recovery in headless Chrome")
    check.add_argument("--godot", metavar="EXECUTABLE", help="Also test the Godot 4 binding with this executable")
    commands.add_parser("mcp", help="Serve agent tools over stdio")
    pipeline = commands.add_parser("pipeline", help="Run an entire recipe at project resolution")
    pipeline.add_argument("source", type=Path, help=".iwg project, project JSON, legacy recipe or motif JSON")
    pipeline.add_argument("--out", type=Path, required=True, help="Final survey (.json) or DCC package (.zip)")
    pipeline.add_argument("--cycles", type=int, default=-1, help="Cycle to deliver (default: final cycle)")
    pipeline.add_argument("--start", type=int, default=0, help="Baseline cycle for change.exr in a DCC package")
    pipeline.add_argument("--geometry", choices=EXPORT_GEOMETRY, help="DCC geometry to include alongside the EXRs (default: all)")
    pipeline.add_argument("--tiles", type=int, help="Split terrain.glb into N x N world tiles (1-8)")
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
    capture_cmd.add_argument("--base-passes", action="store_true", help="Extract only the base recipe passes from a full project")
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
        cmd.add_argument("--recipe", type=Path, help="Recipe, scene, project JSON or .iwg archive")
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
    volume.add_argument("--bottom", type=float)
    volume.add_argument("--top", type=float)
    volume.add_argument("--vertical-pitch", type=float)
    volume.add_argument("--origin", nargs=3, type=float, metavar=("X","Y","Z"), help="World position of the first voxel centre")
    volume.add_argument("--size", nargs=3, type=int, metavar=("NX","NY","NZ"))
    volume.add_argument("--voxel-pitch", type=float, help="Isotropic sample spacing in metres")
    volume.add_argument("--cycles", type=int, default=-1)
    args = parser.parse_args()
    if args.mode == "capture":
        recipe = read_terrain(args.recipe)
        if recipe.get("format") == FORMAT:
            if not args.base_passes:
                raise ValueError("Motifs contain base passes only. Use --base-passes to extract them from this project.")
            recipe = recipe["recipe"]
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
            run_pipeline(host, args.source, args.out, cycles=args.cycles, start=args.start, geometry=args.geometry, tiles=args.tiles)
        except KeyboardInterrupt:
            raise SystemExit(130)
        return
    if args.mode == "volume":
        if any(v is not None for v in (args.origin, args.size, args.voxel_pitch)):
            if any(v is None for v in (args.origin, args.size, args.voxel_pitch)):
                parser.error("A voxel window needs --origin, --size and --voxel-pitch")
            if any(v is not None for v in (args.bottom,args.top,args.vertical_pitch)):
                parser.error("Choose a voxel window or full terrain bounds")
            bounds = {"window": {"origin": args.origin, "size": args.size, "pitch": args.voxel_pitch}}
        else:
            bounds = {k:getattr(args,k) for k in ("bottom","top","vertical_pitch") if getattr(args,k) is not None}
        args.out.write_bytes(host.volume(read_terrain(args.recipe), cycles=args.cycles, **bounds))
        return
    if args.mode == "compare":
        recipe = read_terrain(args.recipe)
        print(json.dumps(host.compare(recipe, args.start, args.end, args.focus), indent=2))
        return
    if args.mode == "check":
        subprocess.run(["cargo", "test", "--locked", "--manifest-path", PACKAGE / "Cargo.toml", "--target-dir", PACKAGE / ".build"], check=True)
        subprocess.run([sys.executable, "-m", "unittest", "discover", "-s", "tests"], cwd=PACKAGE, check=True)
        subprocess.run([sys.executable, "-m", "studio.verify_scenes", "--engine", host.binary], cwd=PACKAGE, check=True)
        if args.browser:
            subprocess.run([sys.executable, "-m", "tests.browser_recovery"], cwd=PACKAGE, check=True)
        if args.godot:
            from tests.godot_smoke import run
            run(args.godot)
        print("Terrain checks passed.")
        return
    if args.mode == "mcp":
        from studio.agent import serve
        serve(host)
        return
    if args.mode == "plate":
        recipe = read_terrain(args.recipe) if args.recipe else None
        args.out.write_bytes(host.plate(recipe, args.focus, args.cycles, args.palette, args.azimuth, args.exaggeration))
        return
    if args.mode == "chart":
        recipe = read_terrain(args.recipe) if args.recipe else None
        args.out.write_text(chart(host.fields(recipe, args.focus, args.cycles)), encoding="utf-8")
        return
    if args.mode == "sample":
        host.export(args.recipe.resolve() if args.recipe else None, args.focus, args.out.resolve(), args.cycles)
        return
    with ThreadingHTTPServer((args.host, args.port), AtlasHandler) as server:
        password = os.environ.get("ITER_WORLDGEN_PASSWORD")
        if not ipaddress.ip_address(server.server_address[0]).is_loopback and not password:
            raise ValueError("A shared listen address requires ITER_WORLDGEN_PASSWORD (username studio)")
        server.credential = (b"Basic " + base64.b64encode(("studio:" + password).encode())) if password else None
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
