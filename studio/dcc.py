"""Linear heightmap ingestion and DCC snapshots in the engine's metre frame."""

import base64
import io
import json
import struct
from array import array
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZIP_STORED, ZipFile, ZipInfo

import numpy as np
import OpenEXR
from PIL import Image, UnidentifiedImageError

from .project import _number, grid_size, validate_elevations

MAX_IMAGE_BYTES = 16 * 1024 * 1024
MAX_MESH_QUADS = 1_000_000
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"


def _png_elevations(data, pitch, low, high):
    if len(data) < 33 or not data.startswith(PNG_SIGNATURE) or data[8:16] != b"\x00\x00\x00\rIHDR":
        raise ValueError("Invalid PNG heightmap")
    width, height, bits, color_type = struct.unpack_from(">IIBB", data, 16)
    grid_size({"width": width, "height": height, "pitch": pitch})
    if color_type != 0 or bits not in (8, 16):
        raise ValueError("Use an 8-bit or 16-bit grayscale PNG heightmap")
    if not _number(low) or not _number(high) or low >= high:
        raise ValueError("PNG import requires an increasing minimum and maximum elevation in metres")
    try:
        with Image.open(io.BytesIO(data), formats=("PNG",)) as image:
            if image.n_frames != 1:
                raise ValueError("Use a single-frame PNG heightmap")
            pixels = np.asarray(image, dtype=np.float64)
    except (OSError, UnidentifiedImageError) as error:
        raise ValueError("Invalid PNG heightmap") from error
    return low + pixels * ((high - low) / ((1 << bits) - 1))


def _exr_elevations(data, pitch):
    options = {"separate_channels": True, "num_threads": 1}
    try:
        with OpenEXR.File(io.BytesIO(data), header_only=True, **options) as exr:
            if len(exr.parts) != 1 or exr.header().get("type") not in (OpenEXR.scanlineimage, OpenEXR.tiledimage):
                raise ValueError("Use a single flat OpenEXR heightmap")
            lo, hi = exr.header()["dataWindow"]
            width, height = (int(b) - int(a) + 1 for a, b in zip(lo, hi))
            grid_size({"width": width, "height": height, "pitch": pitch})
            if not 1 <= len(exr.header()["channels"]) <= 4:
                raise ValueError("Use up to four channels in an OpenEXR heightmap")
        with OpenEXR.File(io.BytesIO(data), **options) as exr:
            channels = {name: channel.pixels for name, channel in exr.channels().items() if name != "A"}
            if "Y" in channels:
                pixels = channels["Y"]
            elif len(channels) == 1:
                pixels = next(iter(channels.values()))
            elif set(channels) == {"R", "G", "B"} and np.array_equal(channels["R"], channels["G"]) and np.array_equal(channels["R"], channels["B"]):
                pixels = channels["R"]
            else:
                raise ValueError("Use one OpenEXR height channel or matching grayscale RGB channels")
            if pixels.shape != (height, width) or pixels.dtype not in (np.dtype("float16"), np.dtype("float32")):
                raise ValueError("Use a full-resolution half or float OpenEXR height channel")
            return pixels.copy()
    except (RuntimeError, OSError, KeyError) as error:
        raise ValueError("Invalid OpenEXR heightmap") from error


def import_heightmap(data, filename, pitch, min_height=None, max_height=None):
    """Convert PNG greyscale or numeric OpenEXR elevations to a native substrate."""
    if not isinstance(data, bytes) or not data or len(data) > MAX_IMAGE_BYTES:
        raise ValueError("Heightmap is empty or exceeds 16 MiB")
    extension = Path(filename).suffix.lower()
    if extension == ".png":
        pixels = _png_elevations(data, pitch, min_height, max_height)
    elif extension == ".exr":
        pixels = _exr_elevations(data, pitch)
    else:
        raise ValueError("Choose a grayscale PNG or OpenEXR heightmap")
    validate_elevations(pixels)
    elevation = np.asarray(pixels, dtype="<f4", order="C")
    height, width = elevation.shape
    return {"width": width, "height": height, "pitch": pitch,
            "origin": [-width * pitch / 2, -height * pitch / 2],
            "elevation": base64.b64encode(elevation.tobytes()).decode("ascii")}


def _raw_field(survey, key, dtype):
    try:
        return np.frombuffer(base64.b64decode(survey[key], validate=True), dtype=dtype)
    except (KeyError, ValueError, TypeError) as error:
        raise ValueError(f"Invalid survey field {key}") from error


def _write_exr(field):
    result = io.BytesIO()
    header = {"compression": OpenEXR.ZIP_COMPRESSION, "type": OpenEXR.scanlineimage}
    channel = OpenEXR.Channel("Y", np.asarray(field, dtype=np.float32, order="C"), 1, 1, True)
    with OpenEXR.File(header, {"Y": channel}, num_threads=1) as exr:
        exr.write(result)
    return result.getvalue()


def _cavity_columns(survey, surface):
    if not survey.get("sections"):
        return {}
    records = _raw_field(survey, "sections", "<f4")
    if records.size % 5 or not np.isfinite(records).all():
        raise ValueError("Invalid survey sections")
    caves = {}
    for cell, _, bottom, top, material in records.reshape(-1, 5):
        if material != -1:
            continue
        index = int(cell)
        if index != cell or not 0 <= index < surface.size or bottom >= top:
            raise ValueError("Invalid cavity interval")
        ceiling = min(float(top), float(surface[index]))
        if bottom < ceiling:
            caves.setdefault(index, []).append((float(bottom), ceiling))
    for index, intervals in caves.items():
        merged = []
        for bottom, top in sorted(intervals):
            if merged and bottom <= merged[-1][1]:
                merged[-1] = merged[-1][0], max(top, merged[-1][1])
            else:
                merged.append((bottom, top))
        caves[index] = merged
    return caves


def _solid_intervals(bottom, top, caves):
    for air_bottom, air_top in caves:
        if air_top <= bottom:
            continue
        if air_bottom >= top:
            break
        if bottom < air_bottom:
            yield bottom, air_bottom
        bottom = max(bottom, air_top)
    if bottom < top:
        yield bottom, top


def _glb(positions, normals, indices):
    # GLB always uses little endian, including on hosts with big endian arrays.
    positions = np.asarray(positions, dtype="<f4").reshape(-1, 3)
    normals = np.asarray(normals, dtype="<f4")
    indices = np.asarray(indices, dtype="<u4")
    binary = positions.tobytes() + normals.tobytes() + indices.tobytes()
    document = {"asset": {"version": "2.0", "generator": "Iter Worldgen"},
                "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0, "name": "Terrain and cavities"}],
                "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1}, "indices": 2}]}],
                "buffers": [{"byteLength": len(binary)}],
                "bufferViews": [{"buffer": 0, "byteLength": positions.nbytes, "target": 34962},
                                {"buffer": 0, "byteOffset": positions.nbytes, "byteLength": normals.nbytes, "target": 34962},
                                {"buffer": 0, "byteOffset": positions.nbytes + normals.nbytes, "byteLength": indices.nbytes, "target": 34963}],
                "accessors": [{"bufferView": 0, "componentType": 5126, "count": len(positions), "type": "VEC3",
                               "min": positions.min(axis=0).tolist(), "max": positions.max(axis=0).tolist()},
                              {"bufferView": 1, "componentType": 5126, "count": len(positions), "type": "VEC3"},
                              {"bufferView": 2, "componentType": 5125, "count": indices.size, "type": "SCALAR"}]}
    encoded = json.dumps(document, separators=(",", ":")).encode()
    encoded += b" " * (-len(encoded) % 4)
    return (struct.pack("<4sII", b"glTF", 2, 28 + len(encoded) + len(binary))
            + struct.pack("<I4s", len(encoded), b"JSON") + encoded
            + struct.pack("<I4s", len(binary), b"BIN\x00") + binary)


def _terrain_mesh(survey, surface, check_cancel):
    width, height, pitch = (survey[k] for k in ("width", "height", "pitch"))
    ox, oz = survey["origin"]
    caves = _cavity_columns(survey, surface)
    minimum = float(surface.min())
    floor = survey.get("floor", minimum)
    if not _number(floor):
        raise ValueError("Invalid terrain base elevation")
    deepest_cavity = min((intervals[0][0] for intervals in caves.values()), default=minimum)
    base = min(floor, min(minimum, deepest_cavity) - pitch)
    positions, normals, indices = array("f"), array("f"), array("I")

    def quad(vertices, normal):
        start = len(positions) // 3
        if start >= MAX_MESH_QUADS * 4:
            raise ValueError("Terrain mesh exceeds one million faces")
        for vertex in vertices:
            positions.extend(vertex)
            normals.extend(normal)
        indices.extend((start, start + 1, start + 2, start, start + 2, start + 3))

    def horizontal(x0, x1, z0, z1, elevation, up):
        vertices = ((x0, elevation, z0), (x0, elevation, z1), (x1, elevation, z1), (x1, elevation, z0))
        quad(vertices if up else vertices[::-1], (0, 1 if up else -1, 0))

    def wall(a, b, low, high, dx, dz):
        quad(((a[0], low, a[1]), (a[0], high, a[1]), (b[0], high, b[1]), (b[0], low, b[1])), (dx, 0, dz))

    horizontal(ox, ox + width * pitch, oz, oz + height * pitch, base, False)
    for index, ceiling in enumerate(surface.tolist()):
        x, z = index % width, index // width
        if x == 0:
            check_cancel()
        x0, x1 = ox + x * pitch, ox + (x + 1) * pitch
        z0, z1 = oz + z * pitch, oz + (z + 1) * pitch
        intervals = caves.get(index, ())
        if not intervals or intervals[-1][1] < ceiling:
            horizontal(x0, x1, z0, z1, ceiling, True)
        for bottom, top in intervals:
            horizontal(x0, x1, z0, z1, bottom, True)
            if top < ceiling:
                horizontal(x0, x1, z0, z1, top, False)
        for dx, dz, a, b in ((-1, 0, (x0, z0), (x0, z1)), (1, 0, (x1, z1), (x1, z0)),
                             (0, -1, (x1, z0), (x0, z0)), (0, 1, (x0, z1), (x1, z1))):
            if 0 <= x + dx < width and 0 <= z + dz < height:
                neighbour = index + dx + width * dz
                neighbour_ceiling = float(surface[neighbour])
                if intervals:
                    neighbour_caves = caves.get(neighbour, ())
                    for bottom, top in intervals:
                        for low, high in _solid_intervals(bottom, min(top, neighbour_ceiling), neighbour_caves):
                            wall(a, b, low, high, -dx, -dz)
                exterior_bottom = neighbour_ceiling
            else:
                exterior_bottom = base
            if exterior_bottom < ceiling:
                for low, high in _solid_intervals(exterior_bottom, ceiling, intervals):
                    wall(b, a, low, high, dx, dz)
    check_cancel()
    return _glb(positions, normals, indices), base


def export_terrain(survey, material_names, *, cave_geometry=True, check_cancel=None):
    """Package registered float32 EXRs and optional geometry. A cancellation callback may raise."""
    if check_cancel is None:
        def check_cancel():
            pass

    check_cancel()
    width, height, pitch = (survey[k] for k in ("width", "height", "pitch"))
    ox, oz = survey["origin"]
    if type(width) is not int or type(height) is not int or min(width, height) <= 0 or not _number(pitch) or pitch <= 0 or not all(_number(v) for v in (ox, oz)):
        raise ValueError("Invalid export terrain grid")
    elevation = _raw_field(survey, "elevation", "<f4")
    cover = _raw_field(survey, "cover", "u1")
    if cover.size != width * height * 4:
        raise ValueError("Cover does not match the terrain grid")
    soil = cover[1::4]
    materials = list(material_names)
    layers = [("height.exr", elevation, "elevation", "m", {}),
              ("soil-id.exr", soil, "surface_material_id", "material_index", {"interpolation": "nearest"})]
    for key, name, semantic in (("water", "water-depth.exr", "water_depth"),
                                ("roots", "root-thickness.exr", "embedded_root_thickness"),
                                ("mycelium", "mycelium-thickness.exr", "embedded_mycelium_thickness"),
                                ("delta", "change.exr", "elevation_change_from_baseline"),
                                ("sculpt", "last-operation-delta.exr", "last_operation_elevation_change")):
        if key in survey:
            layers.append((name, _raw_field(survey, key, "<f4"), semantic, "m", {}))
    for index, material in enumerate(materials):
        layers.append((f"materials/{index:02}.exr", soil == index, "surface_material_mask", "0_to_1",
                       {"material_id": index, "material": material, "interpolation": "nearest"}))
    manifest = {"format": "iter-worldgen-dcc", "revision": 1, "model": survey.get("model"),
                "units": "m", "up_axis": "+Y", "north_axis": "-Z", "east_axis": "+X",
                "width": width, "height": height, "pitch_m": pitch, "origin_xz_m": [ox, oz],
                "origin_kind": "northwest_cell_corner", "pixel_order": "north_to_south_rows_west_to_east_columns",
                "sample_location": "cell_center", "sea_level_m": 0,
                "cycle": survey.get("cycle", sum(budget.get("cycles", 0) for budget in survey.get("budgets", ()))),
                "materials": materials, "layers": []}
    for key in ("comparison_start", "engine_version", "engine_backend"):
        if key in survey:
            manifest[key] = survey[key]
    result = io.BytesIO()
    with ZipFile(result, "w") as archive:
        for name, pixels, semantic, units, details in layers:
            check_cancel()
            if pixels.size != width * height or not np.isfinite(pixels).all():
                raise ValueError(f"Invalid raster for {name}")
            image = _write_exr(pixels.reshape(height, width))
            check_cancel()
            archive.writestr(ZipInfo(name), image, compress_type=ZIP_STORED)
            manifest["layers"].append({"file": name, "semantic": semantic, "units": units,
                                       "channel": "Y", "sample_type": "float32", "color_space": "linear_data", **details})
        if cave_geometry:
            mesh, base = _terrain_mesh(survey, elevation, check_cancel)
            entry = ZipInfo("terrain.glb")
            entry.compress_type = ZIP_DEFLATED
            data = memoryview(mesh)
            chunk_size = 1024 * 1024
            with archive.open(entry, "w") as target:
                for start in range(0, len(data), chunk_size):
                    check_cancel()
                    target.write(data[start:start + chunk_size])
            manifest["mesh"] = {"file": "terrain.glb", "semantic": "solid_air_interface",
                                "coordinates": "world_m", "base_elevation_m": base, "representation": "column_faces"}
        check_cancel()
        archive.writestr(ZipInfo("manifest.json"), json.dumps(manifest, ensure_ascii=False, allow_nan=False, indent=2) + "\n",
                         compress_type=ZIP_DEFLATED)
    check_cancel()
    return result.getvalue()
