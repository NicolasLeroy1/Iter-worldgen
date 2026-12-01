#!/usr/bin/env python3
"""Run the portable world generator and its local atlas with the native Iter Worldgen engine."""
import argparse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import subprocess
from urllib.parse import urlsplit

from studio.art import capture, catalog, compose
from studio.engine import Host, PACKAGE
from studio.survey import inspect, chart

ASSETS = {"/": ("index.html", "text/html"), "/atlas.css": ("atlas.css", "text/css"),
          "/story.js": ("story.js", "text/javascript"), "/sculpt.js": ("sculpt.js", "text/javascript"), "/atlas.js": ("atlas.js", "text/javascript"), "/map.js": ("map.js", "text/javascript")}


for motif in catalog()["motifs"]:
    name = "gallery/" + motif["id"] + ".webp"
    ASSETS["/" + name] = (name, "image/webp")


class AtlasHandler(BaseHTTPRequestHandler):
    def send(self, code, data, mime, compressed=False):
        self.send_response(code)
        self.send_header("Content-Type", mime)
        self.send_header("Content-Length", str(len(data)))
        if compressed:
            self.send_header("Content-Encoding", "gzip")
        self.end_headers()
        try:
            self.wfile.write(data)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def do_GET(self):
        path = urlsplit(self.path).path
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
        path = urlsplit(self.path).path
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=8765, help="Local lab port (default 8765)")
    parser.add_argument("--model-dir", type=Path, help="Mount a trusted local terrain model")
    commands = parser.add_subparsers(dest="mode")
    commands.add_parser("check", help="Check replay, material conservation and directional shelter")
    commands.add_parser("mcp", help="Serve agent tools over stdio")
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
    with ThreadingHTTPServer(("127.0.0.1", args.port), AtlasHandler) as server:
        server.host = host
        print(f"Iter Worldgen · http://127.0.0.1:{server.server_port}", flush=True)
        server.serve_forever()

if __name__ == "__main__":
    try:
        main()
    except KeyboardInterrupt:
        pass
    except (OSError, ValueError, RuntimeError, subprocess.TimeoutExpired) as exc:
        raise SystemExit(str(exc))
