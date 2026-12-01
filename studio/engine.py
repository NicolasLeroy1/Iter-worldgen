"""Isolated Godot host shared by CLI, HTTP and MCP."""
from functools import lru_cache
import gzip
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
from threading import Lock

from .art import BUILTIN_MODELS, PALETTES, catalog, number
from .survey import compare, plate

PACKAGE = Path(__file__).resolve().parents[1]
ENGINE_DIRS = ("processes", "massif", "cli", "checks")
PROJECT = 'config_version=5\n[application]\nconfig/name="Iter Worldgen"\n[rendering]\nrenderer/rendering_method="gl_compatibility"\n'


class Host:
    def __init__(self, path, model_dir=None):
        self.path = path
        self.lock = Lock()
        self.print_lock = Lock()
        bin_path = os.pathsep.join((str(Path(sys.executable).parent), os.environ.get("PATH", "")))
        self.godot = os.environ.get("GODOT_BIN") or shutil.which("godot", path=bin_path) or shutil.which("godot4", path=bin_path)
        if not self.godot:
            raise RuntimeError("Set GODOT_BIN to a Godot 4.4+ executable.")
        (path / "project.godot").write_text(PROJECT)
        root = path / "worldgen"
        root.mkdir()
        self.mounts = [(PACKAGE / name, root / name) for name in ENGINE_DIRS]
        self.local_model = None
        if model_dir is not None:
            model_dir = Path(model_dir).resolve()
            self.local_model = json.loads((model_dir / "model.json").read_text(encoding="utf-8"))
            if not isinstance(self.local_model, dict):
                raise ValueError("model.json must contain an object")
            model_id = self.local_model.get("id")
            starter = self.local_model.get("recipe")
            if (not isinstance(model_id, str) or not model_id or
                    model_id in {m["id"] for m in BUILTIN_MODELS} or
                    not isinstance(starter, dict) or starter.get("model") != model_id or
                    not isinstance(self.local_model.get("label"), str) or
                    not (model_dir / "survey.gd").is_file()):
                raise ValueError("A local model needs a unique id, label, matching recipe and survey.gd")
            self.mounts.append((model_dir, path / "terrain_model"))
        for source, dest in self.mounts:
            try:
                dest.symlink_to(source, target_is_directory=True)
            except OSError:
                shutil.copytree(source, dest)
        for name in ("data", "config"):
            (path / name).mkdir()
            (path / name / ".gdignore").touch()
        self.run("--editor", "--import", "--quit")
        self.stamp = self.source_stamp()

    def catalog(self):
        return catalog(self.local_model)

    def source_stamp(self):
        return tuple((p, p.stat().st_mtime_ns) for source, _ in self.mounts
                     for p in sorted(source.rglob("*")) if p.suffix in {".gd", ".json"})

    def run(self, *args):
        env = dict(os.environ, XDG_DATA_HOME=str(self.path / "data"), XDG_CONFIG_HOME=str(self.path / "config"))
        proc = subprocess.run([self.godot, "--headless", "--path", str(self.path), *map(str, args)],
                              capture_output=True, text=True, timeout=160, env=env)
        if proc.returncode and "Invalid map recipe or focus" in proc.stderr:
            raise ValueError("Invalid map recipe or focus")
        if proc.returncode or "SCRIPT ERROR:" in proc.stderr:
            raise RuntimeError((proc.stderr or proc.stdout).strip()[-1400:])

    def export(self, recipe, focus, out, cycles=-1):
        self.run("--script", "res://worldgen/cli/sample.gd", "--", recipe or "default", focus, out, cycles)

    def sample(self, encoded, focus, cycles):
        with self.lock:
            # Developers can modify a process while comparing maps in the open lab.
            stamp = self.source_stamp()
            if stamp != self.stamp:
                for source, dest in self.mounts:
                    if not dest.is_symlink():
                        shutil.rmtree(dest)
                        shutil.copytree(source, dest)
                self.run("--editor", "--import", "--quit")
                self.cached_sample.cache_clear()
                self.stamp = stamp
            return self.cached_sample(encoded, focus, cycles)

    @lru_cache(maxsize=8)
    def cached_sample(self, encoded, focus, cycles):
        recipe = None
        if encoded != "null":
            recipe = self.path / "request.json"
            recipe.write_text(encoded, encoding="utf-8")
        out = self.path / "survey.json"
        self.export(recipe, focus, out, cycles)
        return gzip.compress(out.read_bytes(), compresslevel=3, mtime=0)

    def fields(self, recipe, focus=-1, cycles=-1):
        return json.loads(gzip.decompress(self.encoded_fields(recipe, focus, cycles)))

    def encoded_fields(self, recipe, focus=-1, cycles=-1):
        if type(focus) is not int or not -1 <= focus <= 2147483647:
            raise ValueError("Invalid region index")
        if type(cycles) is not int or not -1 <= cycles <= 128:
            raise ValueError("Invalid cycle count")
        encoded = json.dumps(recipe, sort_keys=True, allow_nan=False)
        if len(encoded.encode()) > 32768:
            raise ValueError("Recipe exceeds 32 KiB")
        return self.sample(encoded, focus, cycles)

    def compare(self, recipe, start=0, end=-1, focus=-1, include_field=False):
        if type(start) is not int or not 0 <= start <= 128:
            raise ValueError("Start cycle must be between 0 and 128")
        if type(end) is not int or end != -1 and not start <= end <= 128:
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
