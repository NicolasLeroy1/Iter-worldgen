"""Versioned, portable authoring documents for the landscape studio."""

import base64
import binascii
import io
import json
import math
from zipfile import ZIP_DEFLATED, ZIP_STORED, BadZipFile, ZipFile, ZipInfo
from zlib import error as ZlibError

import numpy as np

FORMAT = "iter-worldgen-project"
REVISION = 1
MIN_SAMPLES, MAX_SAMPLES = 17, 513
MAX_ABS_ELEVATION = 32768
MAX_ABS_ORIGIN = 10_000_000
MAX_JSON_BYTES = 128 * 1024
MAX_ARCHIVE_BYTES = 4 * 1024 * 1024
RECORD = "project.json"
ASSETS = {
    ("substrate", "elevation"): ("assets/elevation.f32", 4),
    ("masks", "protection"): ("assets/protection.u8", 1),
    ("masks", "influence"): ("assets/influence.u8", 1),
}


def _number(value):
    return type(value) in (int, float) and abs(value) <= 3.402823466e38 and math.isfinite(value)


def grid_size(recipe):
    """Return the sample grid dimensions and spacing using the native defaults."""
    massif = recipe.get("model") == "massif"
    width, height, pitch = (recipe.get(key) if recipe.get(key) is not None else fallback
                            for key, fallback in (("width", 193), ("height", 193 if massif else 129), ("pitch", 32 if massif else 12)))
    if any(type(n) is not int or not MIN_SAMPLES <= n <= MAX_SAMPLES for n in (width, height)):
        raise ValueError(f"Use {MIN_SAMPLES}–{MAX_SAMPLES} samples per side")
    if not _number(pitch) or not 1 <= pitch <= 64:
        raise ValueError("Pitch must be between 1 and 64 metres")
    return width, height, pitch


def validate_elevations(elevation):
    """Apply native imported-substrate bounds to decoded samples in metres."""
    if not np.isfinite(elevation).all():
        raise ValueError("Imported elevations must be finite")
    if (elevation < -MAX_ABS_ELEVATION).any() or (elevation > MAX_ABS_ELEVATION).any():
        raise ValueError(f"Imported elevations must be within ±{MAX_ABS_ELEVATION} metres")


def _decode(value, size, name):
    if not isinstance(value, str) or len(value) != 4 * ((size + 2) // 3):
        raise ValueError(f"{name} must match the terrain grid")
    try:
        raw = base64.b64decode(value, validate=True)
    except (binascii.Error, ValueError) as error:
        raise ValueError(f"Invalid base64 for {name}") from error
    if len(raw) != size:
        raise ValueError(f"{name} must match the terrain grid")
    return raw


def _json(project):
    try:
        content = json.dumps(project, ensure_ascii=False, allow_nan=False, sort_keys=True, separators=(",", ":")).encode()
    except (TypeError, ValueError, RecursionError, UnicodeError) as error:
        raise ValueError("Project metadata must be valid JSON") from error
    if len(content) > MAX_JSON_BYTES:
        raise ValueError("Project metadata is too large")
    return content


def _validated_parts(project):
    if not isinstance(project, dict) or project.get("format") != FORMAT or type(project.get("revision")) is not int or project["revision"] != REVISION:
        raise ValueError("Expected an Iter Worldgen project at revision 1")
    if project.keys() - {"format", "revision", "recipe", "substrate", "events", "strokes", "masks", "view"}:
        raise ValueError("Unknown project fields")
    recipe = project.get("recipe")
    if not isinstance(recipe, dict) or not isinstance(recipe.get("model"), str):
        raise ValueError("A project requires a terrain recipe")
    width, height, _ = grid_size(recipe)
    cells = width * height
    record = dict(project)
    view = project.get("view", {})
    if not isinstance(view, dict):
        raise ValueError("Project view must be an object")
    cycles, focus, layer = view.get("cycles", -1), view.get("focus", -1), view.get("layer", "relief")
    if type(cycles) is not int or not -1 <= cycles <= 128 or type(focus) is not int or not -1 <= focus <= 2147483647:
        raise ValueError("Invalid project view cycle or region")
    if not isinstance(layer, str) or not 0 < len(layer) <= 64:
        raise ValueError("Invalid project view layer")
    events = project.get("events", [])
    if not isinstance(events, list) or len(events) > 32 or not all(isinstance(event, dict) for event in events):
        raise ValueError("Project events must be a list of at most 32 objects")
    strokes = project.get("strokes", [])
    if not isinstance(strokes, list) or len(strokes) > 32:
        raise ValueError("A project supports up to 32 brush strokes")
    stroke_ids = set()
    for stroke in strokes:
        if not isinstance(stroke, dict):
            raise ValueError("Expected a brush stroke")
        key, at, process = stroke.get("id"), stroke.get("at"), stroke.get("process")
        if not isinstance(key, str) or not key.strip() or len(key) > 80 or key in stroke_ids:
            raise ValueError("Brush strokes need unique identifiers of 1–80 characters")
        if type(at) is not int or not 0 <= at <= 128:
            raise ValueError("Brush insertion cycle must be between 0 and 128")
        if not isinstance(process, dict) or not isinstance(process.get("kind"), str) or not process["kind"]:
            raise ValueError("A brush stroke needs a terrain process")
        stroke_ids.add(key)
    assets = {}
    for group, allowed in (("substrate", {"elevation", "origin"}), ("masks", {"protection", "influence"})):
        if group not in project:
            continue
        content = project[group]
        if not isinstance(content, dict) or content.keys() - allowed:
            raise ValueError(f"Invalid project {group}")
        if group == "substrate":
            if "elevation" not in content:
                raise ValueError("Substrate requires elevation samples")
            # Missing or null origins use the native centred grid.
            origin = content.get("origin")
            if origin is not None and (not isinstance(origin, list) or len(origin) != 2
                                       or not all(_number(v) and abs(v) <= MAX_ABS_ORIGIN for v in origin)):
                raise ValueError(f"Substrate origin must be [x, z] within ±{MAX_ABS_ORIGIN} metres")
        record[group] = dict(content)
        for field in content.keys() - {"origin"}:
            name, stride = ASSETS[group, field]
            raw = _decode(content[field], cells * stride, field)
            if field == "elevation":
                validate_elevations(np.frombuffer(raw, dtype="<f4"))
            record[group][field] = name
            assets[name] = raw
    return _json(record), assets


def validate_project(project):
    """Validate the authoring envelope and assets, leaving process validation to Rust."""
    _validated_parts(project)
    return project


def pack_project(project):
    """Write a self-contained .iwg ZIP with JSON metadata and raw raster assets."""
    record, assets = _validated_parts(project)
    result = io.BytesIO()
    with ZipFile(result, "w") as archive:
        archive.writestr(ZipInfo(RECORD), record, compress_type=ZIP_DEFLATED)
        for name, data in sorted(assets.items()):
            archive.writestr(ZipInfo(name), data, compress_type=ZIP_DEFLATED)
    return result.getvalue()


def _read_archive(data):
    try:
        with ZipFile(io.BytesIO(data)) as archive:
            entries = archive.infolist()
            entries_by_name = {entry.filename: entry for entry in entries}
            known_sizes = {name: MAX_SAMPLES * MAX_SAMPLES * stride for name, stride in ASSETS.values()}
            known_sizes[RECORD] = MAX_JSON_BYTES
            if len(entries_by_name) != len(entries) or RECORD not in entries_by_name or entries_by_name.keys() - known_sizes.keys():
                raise ValueError("Unexpected or duplicate .iwg archive entries")
            for entry in entries:
                if entry.file_size > known_sizes[entry.filename] or entry.flag_bits & 1:
                    raise ValueError("Oversized or encrypted .iwg entry")
                if entry.compress_type not in (ZIP_STORED, ZIP_DEFLATED):
                    raise ValueError("Unsupported .iwg compression method")
            project = json.loads(archive.read(RECORD))
            if not isinstance(project, dict):
                raise ValueError("Expected project metadata")
            referenced = {RECORD}
            for (group, field), (name, _) in ASSETS.items():
                candidate = project.get(group)
                if isinstance(candidate, dict) and field in candidate:
                    if candidate[field] != name or name not in entries_by_name:
                        raise ValueError(f"Missing or invalid asset for {field}")
                    candidate[field] = base64.b64encode(archive.read(name)).decode("ascii")
                    referenced.add(name)
            if entries_by_name.keys() != referenced:
                raise ValueError("Unreferenced .iwg assets")
            return project
    except (BadZipFile, NotImplementedError, RuntimeError, EOFError, ZlibError) as error:
        raise ValueError("Invalid .iwg archive") from error


def unpack_project(data):
    """Load a versioned archive or wrap an existing JSON recipe as a project."""
    if not isinstance(data, bytes) or not data or len(data) > MAX_ARCHIVE_BYTES:
        raise ValueError("Project file is empty or too large")
    try:
        if data.startswith(b"PK"):
            return validate_project(_read_archive(data))
        legacy = json.loads(data)
        if not isinstance(legacy, dict):
            raise ValueError("Expected a JSON recipe")
        if legacy.get("format") == FORMAT:
            return validate_project(legacy)
        if len(data) > MAX_JSON_BYTES:
            raise ValueError("Legacy recipe file is too large")
        if legacy.get("format") == "terrain-motif":
            from .art import compose

            recipe = compose(legacy)
        elif "format" in legacy and "model" not in legacy:
            raise ValueError("Unknown terrain document format")
        else:
            recipe = legacy.get("recipe", legacy)
        return validate_project({"format": FORMAT, "revision": REVISION, "recipe": recipe})
    except (UnicodeError, json.JSONDecodeError, RecursionError) as error:
        raise ValueError("Invalid project JSON") from error
