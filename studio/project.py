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
SUPPORTED_REVISIONS = (1, 2)
MAX_CYCLES = 512
MAX_EVENTS = 128
MIN_SAMPLES, MAX_SAMPLES = 17, 513
MAX_ABS_ELEVATION = 32768
MAX_ABS_ORIGIN = 10_000_000
MAX_JSON_BYTES = 4 * 1024 * 1024
MAX_ARCHIVE_BYTES = 32 * 1024 * 1024
RECORD = "project.json"
VOXEL_ASSET = "assets/voxels.json"
MAX_VOXEL_ASSET_BYTES = 16 * 1024 * 1024
ASSETS = {
    ("substrate", "elevation"): ("assets/elevation.f32", 4),
    ("masks", "protection"): ("assets/protection.u8", 1),
    ("masks", "influence"): ("assets/influence.u8", 1),
}


def _number(value):
    return type(value) in (int, float) and abs(value) <= 3.402823466e38 and math.isfinite(value)


def _validate_bookmarks(bookmarks):
    def vector(value, length):
        return isinstance(value, list) and len(value) == length and all(_number(v) for v in value)

    if not isinstance(bookmarks, list):
        raise ValueError("Saved views must be a list")
    names = set()
    for view in bookmarks:
        if not isinstance(view, dict):
            raise ValueError("Invalid saved view")
        name, mode, cycle, layer = (view.get(key) for key in ("name", "mode", "cycle", "layer"))
        if not isinstance(name, str) or not name.strip() or len(name) > 80 or name in names:
            raise ValueError("Saved views need unique names of 1–80 characters")
        names.add(name)
        if (mode not in ("map", "section", "3d", "caves", "voxels") or type(cycle) is not int
                or not 0 <= cycle <= 128 or not vector(view.get("point"), 2)
                or not isinstance(layer, str) or not 0 < len(layer) <= 64):
            raise ValueError("Invalid saved view mode, cycle, layer or probe")
        if mode == "map":
            chart = view.get("map")
            if (not isinstance(chart, dict) or not vector(chart.get("center"), 2)
                    or not _number(chart.get("zoom")) or not 1 <= chart["zoom"] <= 128):
                raise ValueError("Invalid saved map framing")
        if mode == "section" and "elevation_range" in view:
            heights = view["elevation_range"]
            if not vector(heights, 2) or not heights[0] < heights[1]:
                raise ValueError("Invalid saved section elevation range")
        if mode == "section" and "span_m" in view:
            if not _number(view["span_m"]) or view["span_m"] <= 0:
                raise ValueError("Invalid saved section width")
        if mode in ("3d", "caves", "voxels"):
            camera = view.get("camera")
            if (not isinstance(camera, dict) or not vector(camera.get("target"), 3)
                    or not _number(camera.get("distance")) or camera["distance"] <= 0
                    or not _number(camera.get("yaw")) or not _number(camera.get("tilt"))
                    or abs(camera["tilt"]) >= math.pi / 2):
                raise ValueError("Invalid saved orbit camera")
        if mode == "voxels":
            tile = view.get("tile")
            if (not isinstance(tile, dict) or not vector(tile.get("center"), 3)
                    or not _number(tile.get("pitch")) or tile["pitch"] <= 0):
                raise ValueError("Invalid saved voxel window")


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
    if not isinstance(project, dict) or project.get("format") != FORMAT or type(project.get("revision")) is not int or project["revision"] not in SUPPORTED_REVISIONS:
        raise ValueError("Expected an Iter Worldgen project at revision 1 or 2")
    allowed_keys = {
        "format", "revision", "recipe", "substrate", "events", "strokes",
        "influences", "total_cycles", "floor", "masks", "view", "voxel_bricks",
    }
    if project.keys() - allowed_keys:
        raise ValueError("Unknown project fields")
    recipe = project.get("recipe")
    if not isinstance(recipe, dict) or not isinstance(recipe.get("model"), str):
        raise ValueError("A project requires a terrain recipe")
    sea_level = recipe.get("sea_level")
    if sea_level is not None and (not _number(sea_level) or not -MAX_ABS_ELEVATION <= sea_level <= MAX_ABS_ELEVATION):
        raise ValueError(f"Recipe sea_level must be null or within ±{MAX_ABS_ELEVATION} metres")
    floor = project.get("floor")
    if floor is not None and (not _number(floor) or not -MAX_ABS_ELEVATION <= floor <= MAX_ABS_ELEVATION):
        raise ValueError(f"Project floor must be within ±{MAX_ABS_ELEVATION} metres")
    total_cycles = project.get("total_cycles")
    if total_cycles is not None and (type(total_cycles) is not int or not 0 <= total_cycles <= MAX_CYCLES):
        raise ValueError(f"Project total_cycles must be between 0 and {MAX_CYCLES}")
    width, height, _ = grid_size(recipe)
    cells = width * height
    record = dict(project)
    view = project.get("view", {})
    if not isinstance(view, dict):
        raise ValueError("Project view must be an object")
    cycles, focus, layer = view.get("cycles", -1), view.get("focus", -1), view.get("layer", "relief")
    if type(cycles) is not int or not -1 <= cycles <= MAX_CYCLES or type(focus) is not int or not -1 <= focus <= 2147483647:
        raise ValueError("Invalid project view cycle or region")
    if not isinstance(layer, str) or not 0 < len(layer) <= 64:
        raise ValueError("Invalid project view layer")
    _validate_bookmarks(view.get("bookmarks", []))
    events = project.get("events", [])
    if not isinstance(events, list) or len(events) > MAX_EVENTS or not all(isinstance(event, dict) for event in events):
        raise ValueError(f"Project events must be a list of at most {MAX_EVENTS} objects")
    strokes = project.get("strokes", [])
    if not isinstance(strokes, list) or len(strokes) > MAX_EVENTS:
        raise ValueError(f"A project supports up to {MAX_EVENTS} brush strokes")
    stroke_ids = set()
    for stroke in strokes:
        if not isinstance(stroke, dict):
            raise ValueError("Expected a brush stroke")
        key, at, process = stroke.get("id"), stroke.get("at"), stroke.get("process")
        if not isinstance(key, str) or not key.strip() or len(key) > 80 or key in stroke_ids:
            raise ValueError("Brush strokes need unique identifiers of 1–80 characters")
        if type(at) is not int or not 0 <= at <= MAX_CYCLES:
            raise ValueError(f"Brush insertion cycle must be between 0 and {MAX_CYCLES}")
        if not isinstance(process, dict) or not isinstance(process.get("kind"), str) or not process["kind"]:
            raise ValueError("A brush stroke needs a terrain process")
        stroke_ids.add(key)
    influences = project.get("influences", [])
    if not isinstance(influences, list) or len(influences) > MAX_EVENTS:
        raise ValueError(f"A project supports up to {MAX_EVENTS} concurrent influences")
    for inf in influences:
        if not isinstance(inf, dict):
            raise ValueError("Expected an influence object")
        key, kind = inf.get("id"), inf.get("kind")
        start_tick = inf.get("start_tick", 0)
        if not isinstance(key, str) or not key.strip() or len(key) > 80 or key in stroke_ids:
            raise ValueError("Influences require unique identifiers of 1–80 characters")
        if not isinstance(kind, str) or not kind:
            raise ValueError("An influence needs a process kind")
        if type(start_tick) is not int or not 0 <= start_tick <= MAX_CYCLES:
            raise ValueError(f"Influence start_tick must be between 0 and {MAX_CYCLES}")
        stroke_ids.add(key)
    bricks = project.get("voxel_bricks", [])
    if not isinstance(bricks, list) or len(bricks) > 64:
        raise ValueError("A substrate supports up to 64 voxel bricks")
    total = 0
    for b in bricks:
        if not isinstance(b, dict):
            raise ValueError("A voxel block must be an object")
        origin = b.get("origin")
        if not isinstance(origin, list) or len(origin) != 3 or not all(_number(v) for v in origin):
            raise ValueError("Invalid voxel block origin")
        if set(b) == {"origin", "extent_m", "octree"}:
            size_m = b["extent_m"]
            if not _number(size_m) or size_m <= 0 or any(not math.isfinite(v + size_m) for v in origin):
                raise ValueError("Invalid octree extent")
            pending = [(b["octree"], size_m, 0)]
            while pending:
                node, edge, depth = pending.pop()
                total += 1
                if depth > 52 or total > 4*1024*1024 or any(v + edge == v or v + size_m + edge == v + size_m for v in origin):
                    raise ValueError("Octree exceeds the storage budget or coordinate precision")
                if isinstance(node, list) and len(node) == 8:
                    pending.extend((child, edge/2, depth+1) for child in node)
                elif type(node) is not int or node not in (*range(13), 255):
                    raise ValueError("An octant needs a material or eight children")
            continue
        if set(b) != {"origin", "size", "pitch", "runs"}:
            raise ValueError("A brick needs origin, size, pitch and material runs")
        size, step = b["size"], b["pitch"]
        if (not isinstance(size, list) or len(size) != 3 or any(type(n) is not int or not 1 <= n <= 128 for n in size)
                or not _number(step) or step <= 0 or any(v+step == v for v in origin)):
            raise ValueError("Invalid voxel brick dimensions")
        count = math.prod(size)
        total += count
        if total > 4*1024*1024 or not isinstance(b["runs"], list) or any(
                not isinstance(run, list) or len(run) != 2 or type(run[0]) is not int or run[0] <= 0
                or type(run[1]) is not int or run[1] not in (*range(13),255) for run in b["runs"]
        ) or sum(run[0] for run in b["runs"]) != count:
            raise ValueError("Invalid voxel brick materials or size")
    assets = {}
    if bricks:
        record["voxel_bricks"] = VOXEL_ASSET
        assets[VOXEL_ASSET] = json.dumps(bricks, ensure_ascii=False, allow_nan=False, separators=(",", ":")).encode("utf-8")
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
            known_sizes[VOXEL_ASSET] = MAX_VOXEL_ASSET_BYTES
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
            if project.get("voxel_bricks") == VOXEL_ASSET:
                if VOXEL_ASSET not in entries_by_name:
                    raise ValueError("Missing or invalid asset for voxel_bricks")
                project["voxel_bricks"] = json.loads(archive.read(VOXEL_ASSET))
                referenced.add(VOXEL_ASSET)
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


def terrain_document(value):
    """Resolve authoring formats, retaining a full project whenever replay needs it."""
    from .scenes import is_scene, scene_project

    if not isinstance(value, dict):
        raise ValueError("Expected a terrain document")
    if value.get("format") == FORMAT:
        return validate_project(value)
    if is_scene(value):
        return validate_project(scene_project(value))
    if value.get("format") == "terrain-motif":
        from .art import compose
        return compose(value)
    if "format" in value and "model" not in value:
        raise ValueError("Unknown terrain document format")
    if "recipe" in value and ("events_applied" in value or "strokes_applied" in value):
        raise ValueError("A project survey contains computed fields. Supply the original project for replay.")
    if "recipe" in value and any(key in value for key in ("masks", "strokes", "events", "substrate", "voxel_bricks")):
        raise ValueError("Authoring documents require a project or scene format")
    recipe = value.get("recipe", value)
    if not isinstance(recipe, dict) or not isinstance(recipe.get("model"), str):
        raise ValueError("Expected a terrain recipe")
    return recipe


def read_terrain(path):
    """Read CLI inputs, including legacy survey JSON containing a nested recipe."""
    with path.open("rb") as source:
        if source.read(2) == b"PK":
            source.seek(0)
            return unpack_project(source.read(MAX_ARCHIVE_BYTES + 1))
        source.seek(0)
        return terrain_document(json.load(source))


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
        if legacy.get("format") != FORMAT and len(data) > MAX_JSON_BYTES:
            raise ValueError("Legacy recipe file is too large")
        document = terrain_document(legacy)
        if document.get("format") == FORMAT:
            return document
        return validate_project({"format": FORMAT, "revision": REVISION, "recipe": document})
    except (UnicodeError, json.JSONDecodeError, RecursionError) as error:
        raise ValueError("Invalid project JSON") from error
