"""Native terrain host shared by CLI, HTTP and MCP."""
from functools import lru_cache
import gzip
import json
import os
from pathlib import Path
import subprocess
import sys
from threading import Lock

from .art import BUILTIN_MODELS, PALETTES, catalog, number
from .project import FORMAT, MAX_ARCHIVE_BYTES, MAX_CYCLES, read_terrain, terrain_document
from .survey import compare, plate

PACKAGE = Path(__file__).resolve().parents[1]

def native_binary():
    configured = os.environ.get("ITER_WORLDGEN_BIN")
    if configured:
        binary = Path(configured).expanduser().resolve()
        if not binary.is_file():
            raise RuntimeError(f"Cannot find ITER_WORLDGEN_BIN at {binary}")
        return binary
    build = PACKAGE / ".build"
    binary = build / "release" / ("iter-worldgen.exe" if os.name == "nt" else "iter-worldgen")
    inputs = [PACKAGE / "Cargo.toml", PACKAGE / "Cargo.lock",
              *(path for path in (PACKAGE / "src").rglob("*") if path.is_file())]
    if not binary.exists() or any(p.stat().st_mtime_ns > binary.stat().st_mtime_ns for p in inputs):
        subprocess.run(["cargo", "build", "--release", "--locked", "--target-dir", build],
                       cwd=PACKAGE, check=True, stdout=sys.stderr)
    return binary


class Host:
    def __init__(self, model_dir=None):
        self.binary = native_binary()
        self.info = json.loads(subprocess.check_output([self.binary, "info"]))
        if self.info.get("protocol") != 1:
            raise RuntimeError("The studio requires Iter Worldgen native protocol 1")
        self.lock = Lock()
        self.print_lock = Lock()
        self.backend = os.environ.get("ITER_WORLDGEN_BACKEND", "cpu")
        self.local_model = self.provider = None
        if model_dir is not None:
            model_dir = Path(model_dir).resolve()
            self.local_model = json.loads((model_dir / "model.json").read_text(encoding="utf-8"))
            if not isinstance(self.local_model, dict):
                raise ValueError("model.json must contain an object")
            model_id = self.local_model.get("id")
            starter = self.local_model.get("recipe")
            provider = self.local_model.get("provider")
            if (not isinstance(model_id, str) or not model_id or
                    model_id in {m["id"] for m in BUILTIN_MODELS} or
                    not isinstance(starter, dict) or starter.get("model") != model_id or
                    not isinstance(self.local_model.get("label"), str) or not isinstance(provider, str)):
                raise ValueError("A local model needs a unique id, label, matching recipe and provider")
            self.provider = (model_dir / provider).resolve()
            if model_dir not in self.provider.parents or not self.provider.is_file():
                raise ValueError("The provider must be a file inside the mounted directory")

    def catalog(self):
        return dict(catalog(self.local_model), engine=self.info)

    def invoke(self, command, request):
        result = subprocess.run(command, input=json.dumps(request, allow_nan=False).encode(), capture_output=True,
                                timeout=160, env=dict(os.environ, ITER_WORLDGEN_BIN=str(self.binary)))
        if result.returncode:
            error = result.stderr.decode(errors="replace").strip()[-1400:]
            if not error or result.returncode < 0:
                raise RuntimeError(f"Terrain process failed ({result.returncode}): {error}")
            raise ValueError(error)
        return result.stdout

    def export(self, recipe, focus, out, cycles=-1):
        content = read_terrain(Path(recipe)) if recipe else None
        Path(out).write_bytes(gzip.decompress(self.encoded_fields(content, focus, cycles)))

    def sample(self, encoded, focus, cycles):
        with self.lock:
            stamp = self.binary.stat().st_mtime_ns
            return self.cached_sample(encoded, focus, cycles, stamp)

    @lru_cache(maxsize=4)
    def cached_sample(self, encoded, focus, cycles, stamp):
        recipe = json.loads(encoded)
        command = [self.binary, "sample"]
        request = dict(recipe=recipe, focus=focus, cycles=cycles, backend=self.backend)
        if recipe.get("format") == FORMAT:
            if focus != -1:
                raise ValueError("Project replay requires whole-terrain focus (-1)")
            command = [self.binary, "project-sample"]
            request = dict(project=recipe, cycles=cycles)
        elif self.local_model and recipe.get("model") == self.local_model["id"]:
            command = [sys.executable, self.provider] if self.provider.suffix == ".py" else [self.provider]
        result = self.invoke(command, request)
        return gzip.compress(result, compresslevel=3, mtime=0)

    def fields(self, recipe, focus=-1, cycles=-1):
        return json.loads(gzip.decompress(self.encoded_fields(recipe, focus, cycles)))

    def encoded_fields(self, recipe, focus=-1, cycles=-1):
        if type(focus) is not int or not -1 <= focus <= 2147483647:
            raise ValueError("Invalid region index")
        if type(cycles) is not int or not -1 <= cycles <= MAX_CYCLES:
            raise ValueError("Invalid cycle count")
        if recipe is None:
            recipe = BUILTIN_MODELS[0]["recipe"]
        _, encoded = self.prepare_document(recipe)
        return self.sample(encoded, focus, cycles)

    @staticmethod
    def prepare_document(value):
        document = terrain_document(value)
        encoded = json.dumps(document, sort_keys=True, allow_nan=False, separators=(",", ":"))
        if document.get("format") == FORMAT:
            if len(encoded.encode()) > MAX_ARCHIVE_BYTES:
                raise ValueError("Project exceeds 32 MiB")
        elif len(encoded.encode()) > 32768:
            raise ValueError("Recipe exceeds 32 KiB")
        return document, encoded

    def volume(self, recipe, **settings):
        document, _ = self.prepare_document(recipe)
        if document.get("format") == FORMAT:
            request = dict(settings, project=document)
        else:
            request = dict(settings, recipe=document, backend=self.backend)
        with self.lock:
            return self.invoke([self.binary, "volume"], request)

    def compare(self, recipe, start=0, end=-1, focus=-1, include_field=False):
        if type(start) is not int or not 0 <= start <= MAX_CYCLES:
            raise ValueError(f"Start cycle must be between 0 and {MAX_CYCLES}")
        if type(end) is not int or end != -1 and not start <= end <= MAX_CYCLES:
            raise ValueError("End cycle must follow the start (or -1 for the end)")
        if type(include_field) is not bool:
            raise ValueError("include_field must be a boolean")
        first = self.fields(recipe, focus, start)
        last = self.fields(recipe, focus, end)
        return compare(first, last, include_field)

    def plate(self, recipe, focus=-1, cycles=-1, palette="lichen", azimuth=35, exaggeration=2.4):
        if not isinstance(palette, str) or palette not in PALETTES:
            raise ValueError("Unknown palette")
        azimuth = number(azimuth, 0, 359, "azimuth")
        exaggeration = number(exaggeration, 0.5, 5, "exaggeration")
        encoded = self.encoded_fields(recipe, focus, cycles)
        # Repeated previews share the same finished print. Keep only one
        # active scan so overlapping requests cannot multiply raster memory.
        with self.print_lock:
            return self.cached_plate(encoded, palette, azimuth, exaggeration)

    @staticmethod
    @lru_cache(maxsize=3)
    def cached_plate(encoded, palette, azimuth, exaggeration):
        survey = json.loads(gzip.decompress(encoded))
        return plate(survey, palette, azimuth, exaggeration)
