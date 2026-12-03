"""Linear heightmap ingestion and DCC snapshots in the engine's metre frame."""

import base64
import hashlib
import io
import json
import math
import struct
from array import array
from functools import lru_cache
from pathlib import Path
from zipfile import ZIP_DEFLATED, ZIP_STORED, ZipFile, ZipInfo

import numpy as np
import OpenEXR
from PIL import Image, UnidentifiedImageError

from .plant_meshes import mesh_key, plant_meshes, specimen_mesh
from .project import _number, grid_size, validate_elevations

MAX_IMAGE_BYTES = 16 * 1024 * 1024
MAX_MESH_QUADS = 1_000_000
PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"


def _png_grayscale(data, pitch, low, high):
    if len(data) < 33 or not data.startswith(PNG_SIGNATURE) or data[8:16] != b"\x00\x00\x00\rIHDR":
        raise ValueError("Invalid PNG image")
    width, height, bits, color_type = struct.unpack_from(">IIBB", data, 16)
    grid_size({"width": width, "height": height, "pitch": pitch})
    if color_type != 0 or bits not in (8, 16):
        raise ValueError("Use an 8-bit or 16-bit grayscale PNG")
    if not _number(low) or not _number(high) or low >= high:
        raise ValueError("PNG import requires an increasing minimum and maximum elevation in metres")
    try:
        with Image.open(io.BytesIO(data), formats=("PNG",)) as image:
            if image.n_frames != 1:
                raise ValueError("Use a single-frame PNG")
            pixels = np.asarray(image, dtype=np.float64)
    except (OSError, UnidentifiedImageError) as error:
        raise ValueError("Invalid PNG image") from error
    return low + pixels * ((high - low) / ((1 << bits) - 1))


def _exr_grayscale(data, pitch):
    options = {"separate_channels": True, "num_threads": 1}
    try:
        with OpenEXR.File(io.BytesIO(data), header_only=True, **options) as exr:
            if len(exr.parts) != 1 or exr.header().get("type") not in (OpenEXR.scanlineimage, OpenEXR.tiledimage):
                raise ValueError("Use a single flat OpenEXR image")
            lo, hi = exr.header()["dataWindow"]
            width, height = (int(b) - int(a) + 1 for a, b in zip(lo, hi))
            grid_size({"width": width, "height": height, "pitch": pitch})
            if not 1 <= len(exr.header()["channels"]) <= 4:
                raise ValueError("Use up to four channels in an OpenEXR image")
        with OpenEXR.File(io.BytesIO(data), **options) as exr:
            channels = {name: channel.pixels for name, channel in exr.channels().items() if name != "A"}
            if "Y" in channels:
                pixels = channels["Y"]
            elif len(channels) == 1:
                pixels = next(iter(channels.values()))
            elif set(channels) == {"R", "G", "B"} and np.array_equal(channels["R"], channels["G"]) and np.array_equal(channels["R"], channels["B"]):
                pixels = channels["R"]
            else:
                raise ValueError("Use one OpenEXR data channel or matching grayscale RGB channels")
            if pixels.shape != (height, width) or pixels.dtype not in (np.dtype("float16"), np.dtype("float32")):
                raise ValueError("Use a full-resolution half or float OpenEXR data channel")
            return pixels.copy()
    except (RuntimeError, OSError, KeyError) as error:
        raise ValueError("Invalid OpenEXR image") from error


def _read_grayscale(data, filename, pitch, png_low, png_high):
    if not isinstance(data, bytes) or not data or len(data) > MAX_IMAGE_BYTES:
        raise ValueError("Image is empty or exceeds 16 MiB")
    extension = Path(filename).suffix.lower()
    if extension == ".png":
        return _png_grayscale(data, pitch, png_low, png_high)
    if extension == ".exr":
        return _exr_grayscale(data, pitch)
    raise ValueError("Choose a grayscale PNG or OpenEXR image")


def import_mask(data, filename, width, height):
    """Convert linear weights on the project grid into the native row-major byte mask."""
    grid_size({"width": width, "height": height})
    pixels = _read_grayscale(data, filename, 1, 0, 1)
    if pixels.shape != (height, width):
        raise ValueError(f"Mask must match the terrain grid ({width} × {height} pixels)")
    if not np.isfinite(pixels).all() or pixels.min() < 0 or pixels.max() > 1:
        raise ValueError("Mask weights must be finite values between 0 and 1")
    weights = np.rint(pixels.astype(np.float64) * 255).astype(np.uint8)
    return base64.b64encode(weights.tobytes()).decode("ascii")


def import_heightmap(data, filename, pitch, min_height=None, max_height=None):
    """Convert PNG greyscale or numeric OpenEXR elevations to a native substrate."""
    pixels = _read_grayscale(data, filename, pitch, min_height, max_height)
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


def _write_exr_channels(channels):
    result = io.BytesIO()
    header = {"compression": OpenEXR.ZIP_COMPRESSION, "type": OpenEXR.scanlineimage}
    encoded = {
        name: OpenEXR.Channel(name, np.asarray(pixels, dtype=np.float32, order="C"), 1, 1, True)
        for name, pixels in channels.items()
    }
    with OpenEXR.File(header, encoded, num_threads=1) as exr:
        exr.write(result)
    return result.getvalue()


def _write_exr(field):
    return _write_exr_channels({"Y": field})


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


def _srgb_to_linear(rgb):
    return np.where(rgb <= 0.04045, rgb / 12.92, ((rgb + 0.055) / 1.055) ** 2.4).astype("<f4", copy=False)


def _glb(positions, indices, translation, name="Terrain and cavities", *, raster_bounds=None, include_normals=True):
    # GLB always uses little endian, including on hosts with big endian arrays.
    positions = np.asarray(positions, dtype="<f4").reshape(-1, 3)
    indices = np.asarray(indices, dtype="<u4").reshape(-1)
    binary = bytearray(positions.tobytes())
    binary.extend(indices.tobytes())
    attrs = {"POSITION": 0}
    document = {
        "asset": {"version": "2.0", "generator": "Iter Worldgen"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0, "name": name}],
        "meshes": [{"primitives": [{"attributes": attrs, "indices": 1, "material": 0}]}],
        "materials": [{
            "name": name,
            "pbrMetallicRoughness": {"metallicFactor": 0.0, "roughnessFactor": 0.92},
        }],
        "buffers": [{"byteLength": len(binary)}],
        "bufferViews": [
            {"buffer": 0, "byteLength": positions.nbytes, "target": 34962},
            {"buffer": 0, "byteOffset": positions.nbytes, "byteLength": indices.nbytes, "target": 34963},
        ],
        "accessors": [
            {
                "bufferView": 0,
                "componentType": 5126,
                "count": len(positions),
                "type": "VEC3",
                "min": positions.min(axis=0).tolist() if len(positions) else [0, 0, 0],
                "max": positions.max(axis=0).tolist() if len(positions) else [0, 0, 0],
            },
            {"bufferView": 1, "componentType": 5125, "count": indices.size, "type": "SCALAR"},
        ],
    }
    if translation:
        document["nodes"][0]["translation"] = translation
    if raster_bounds is not None:
        # glTF (0, 0) is the upper-left image corner. The EXRs start at the
        # northwest chart corner, with one pixel per regional control volume.
        ox, oz, sx, sz = raster_bounds
        uv = np.empty((len(positions), 2), dtype="<f4")
        uv[:, 0] = (positions[:, 0] - ox) / sx
        uv[:, 1] = (positions[:, 2] - oz) / sz
        view_idx = len(document["bufferViews"])
        attrs["TEXCOORD_0"] = len(document["accessors"])
        document["bufferViews"].append({"buffer": 0, "byteOffset": len(binary), "byteLength": uv.nbytes, "target": 34962})
        document["accessors"].append({"bufferView": view_idx, "componentType": 5126, "count": len(uv), "type": "VEC2"})
        binary.extend(uv.tobytes())
    if include_normals and len(positions) and len(indices) >= 3:
        faces = indices.reshape(-1, 3)
        tris = positions[faces]
        cross = np.cross(tris[:, 1] - tris[:, 0], tris[:, 2] - tris[:, 0])
        normals = np.zeros_like(positions, dtype="<f4")
        for corner in range(3):
            np.add.at(normals, faces[:, corner], cross)
        mag = np.linalg.norm(normals, axis=1, keepdims=True)
        normals = np.where(mag > 1e-8, normals / np.maximum(mag, 1e-8), np.array([[0.0, 1.0, 0.0]], dtype="<f4")).astype("<f4")
        view_idx = len(document["bufferViews"])
        attrs["NORMAL"] = len(document["accessors"])
        document["bufferViews"].append({"buffer": 0, "byteOffset": len(binary), "byteLength": normals.nbytes, "target": 34962})
        document["accessors"].append({"bufferView": view_idx, "componentType": 5126, "count": len(normals), "type": "VEC3"})
        binary.extend(normals.tobytes())
    if raster_bounds is not None and len(positions):
        # Secondary cliff-friendly UV channel combining horizontal run & elevation.
        uv1 = np.empty((len(positions), 2), dtype="<f4")
        uv1[:, 0] = ((positions[:, 0] - raster_bounds[0]) + (positions[:, 2] - raster_bounds[1])) / 16.0
        uv1[:, 1] = positions[:, 1] / 16.0
        view_idx = len(document["bufferViews"])
        attrs["TEXCOORD_1"] = len(document["accessors"])
        document["bufferViews"].append({"buffer": 0, "byteOffset": len(binary), "byteLength": uv1.nbytes, "target": 34962})
        document["accessors"].append({"bufferView": view_idx, "componentType": 5126, "count": len(uv1), "type": "VEC2"})
        binary.extend(uv1.tobytes())
    document["buffers"][0]["byteLength"] = len(binary)
    return _encode_glb(document, binary)


def _surface_water_glb(survey, elevation):
    width, height, pitch = (survey[k] for k in ("width", "height", "pitch"))
    water = _raw_field(survey, "water", "<f4")
    if water.size != width * height:
        return None
    head = _raw_field(survey, "water_head", "<f4") if "water_head" in survey else (elevation + water)
    wet = water > 0.01
    if not wet.any():
        return None
    indices_flat = np.flatnonzero(wet)
    col, row = indices_flat % width, indices_flat // width
    x0, x1 = col * pitch, (col + 1) * pitch
    z0, z1 = row * pitch, (row + 1) * pitch
    y = head[indices_flat]
    pts = np.stack([
        np.column_stack((x, y, z))
        for x, z in ((x0, z0), (x0, z1), (x1, z1), (x1, z0))
    ], axis=1).reshape(-1, 3).astype("<f4")
    idx = (np.arange(len(indices_flat), dtype="<u4")[:, None] * 4 + np.array([0, 1, 2, 0, 2, 3], dtype="<u4")).reshape(-1)
    norms = np.tile(np.array([[0.0, 1.0, 0.0]], dtype="<f4"), (len(pts), 1))
    binary = bytearray(pts.tobytes())
    idx_off = len(binary)
    binary.extend(idx.tobytes())
    nrm_off = len(binary)
    binary.extend(norms.tobytes())
    ox, oz = survey["origin"]
    doc = {
        "asset": {"version": "2.0", "generator": "Iter Worldgen"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"mesh": 0, "name": "Surface water", "translation": [ox, 0, oz]}],
        "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 2}, "indices": 1, "material": 0}]}],
        "materials": [{
            "name": "Surface Water",
            "doubleSided": True,
            "alphaMode": "BLEND",
            "pbrMetallicRoughness": {
                "baseColorFactor": [0.16, 0.44, 0.56, 0.78],
                "metallicFactor": 0.05,
                "roughnessFactor": 0.12,
            },
        }],
        "buffers": [{"byteLength": len(binary)}],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": pts.nbytes, "target": 34962},
            {"buffer": 0, "byteOffset": idx_off, "byteLength": idx.nbytes, "target": 34963},
            {"buffer": 0, "byteOffset": nrm_off, "byteLength": norms.nbytes, "target": 34962},
        ],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": len(pts), "type": "VEC3",
             "min": pts.min(axis=0).tolist(), "max": pts.max(axis=0).tolist()},
            {"bufferView": 1, "componentType": 5125, "count": idx.size, "type": "SCALAR"},
            {"bufferView": 2, "componentType": 5126, "count": len(norms), "type": "VEC3"},
        ],
    }
    return _encode_glb(doc, binary)


def _cave_water(survey):
    """Horizontal tops of roofed water compartments in the terrain reference frame."""
    width, height, pitch = (survey[k] for k in ("width", "height", "pitch"))
    records = _raw_field(survey, "water_detail", "<f4")
    if records.size % 8 or not np.isfinite(records).all():
        raise ValueError("Invalid water compartment records")
    cell, x0, z0, x1, z1, floor, head, sky = records.reshape(-1, 8).T
    if not ((cell == np.floor(cell)) & (cell >= 0) & (cell < width*height)
            & (x0 >= 0) & (z0 >= 0) & (x0 <= x1) & (z0 <= z1) & (x1 <= pitch) & (z1 <= pitch)
            & (floor <= head) & ((sky == 0) | (sky == 1))).all():
        raise ValueError("Water compartments exceed their terrain bounds")
    wet = (sky == 0) & (head > floor) & (x1 > x0) & (z1 > z0)
    if not wet.any():
        return None
    col, row = cell[wet] % width, np.floor(cell[wet] / width)
    left, right = col*pitch + x0[wet], col*pitch + x1[wet]
    near, far = row*pitch + z0[wet], row*pitch + z1[wet]
    y = head[wet]
    vertices = np.stack([np.column_stack((x, y, z))
                         for x, z in ((left, near), (left, far), (right, far), (right, near))], axis=1)
    indices = np.arange(len(y), dtype="<u4")[:, None]*4 + np.array([0, 1, 2, 0, 2, 3], dtype="<u4")
    ox, oz = survey["origin"]
    return _glb(vertices, indices, [ox, 0, oz], name="Cave water")


def _encode_glb(document, binary):
    encoded = json.dumps(document, separators=(",", ":"), allow_nan=False).encode()
    encoded += b" " * (-len(encoded) % 4)
    return (struct.pack("<4sII", b"glTF", 2, 28 + len(encoded) + len(binary))
            + struct.pack("<I4s", len(encoded), b"JSON") + encoded
            + struct.pack("<I4s", len(binary), b"BIN\x00") + binary)


def _append_colored_mesh(vertices, name, meshes, views, accessors, binary, *, material=0):
    verts = np.ascontiguousarray(vertices, dtype="<f4").reshape(-1, 9)
    # Deduplicate shared corners and preserve appearance order for indexed glTF primitives.
    row_view = verts.view(np.dtype((np.void, 36))).ravel()
    _, first_idx, inverse = np.unique(row_view, return_index=True, return_inverse=True)
    order = np.argsort(first_idx)
    remap = np.empty_like(order)
    remap[order] = np.arange(len(order))
    unique_verts = np.ascontiguousarray(verts[first_idx[order]], dtype="<f4")
    indices = np.ascontiguousarray(remap[inverse], dtype="<u4")

    v_view = len(views)
    views.append(dict(buffer=0, byteOffset=len(binary), byteLength=unique_verts.nbytes, byteStride=36, target=34962))
    binary.extend(unique_verts.tobytes())

    i_view = len(views)
    views.append(dict(buffer=0, byteOffset=len(binary), byteLength=indices.nbytes, target=34963))
    binary.extend(indices.tobytes())

    attrs = {}
    for offset, semantic in enumerate(("POSITION", "NORMAL", "COLOR_0")):
        attrs[semantic] = len(accessors)
        accessor = dict(bufferView=v_view, byteOffset=12 * offset, componentType=5126, count=len(unique_verts), type="VEC3")
        if semantic == "POSITION":
            accessor.update(min=unique_verts[:, :3].min(axis=0).tolist(), max=unique_verts[:, :3].max(axis=0).tolist())
        accessors.append(accessor)
    idx_accessor = len(accessors)
    accessors.append(dict(bufferView=i_view, byteOffset=0, componentType=5125, count=int(indices.size), type="SCALAR"))
    meshes.append(dict(name=name, primitives=[dict(attributes=attrs, indices=idx_accessor, material=material)]))


def _world_feature_glb(survey, category, builder, check_cancel):
    nodes, meshes, views, accessors = [], [], [], []
    binary = bytearray()
    ox, oz = survey["origin"]
    berths = {b["vessel_id"]: b for b in (survey.get("settlements") or {}).get("berths", ())}
    for record, (x, y, z), vertices in builder(survey, check_cancel):
        # glTF vertex COLOR_0 is linear; mesh pigments are shared display sRGB.
        vertices = np.array(vertices, dtype="<f4", copy=True)
        vertices[:, 6:] = _srgb_to_linear(vertices[:, 6:])
        name = f'{record["kind"]} {record["id"]}'
        extras = {
            k: record[k]
            for k in ("kind", "centre_id", "stage", "damage", "width_m", "length_m",
                      "height_m", "bearing", "base_m", "accessible", "crop", "grading")
            if k in record
        }
        extras["iwg_id"] = record["id"]
        if record["id"] in berths:
            berth = berths[record["id"]]
            extras.update({k: berth[k] for k in ("pier_id", "navigable", "depth_m", "draft_m")})
        material_idx = 0
        if category == "minerals":
            material_idx = 1
        elif record.get("kind") in ("field", "reed"):
            material_idx = 2
        elif record.get("kind") in ("quay", "pier", "fishing_boat", "cargo_boat", "refuge", "deadwood"):
            material_idx = 3
        nodes.append(dict(name=name, mesh=len(meshes), translation=[x - ox, y, z - oz], extras=extras))
        _append_colored_mesh(vertices, name, meshes, views, accessors, binary, material=material_idx)
    if not nodes:
        return None
    root = len(nodes)
    nodes.append(dict(name=category, translation=[ox, 0, oz], children=list(range(root))))
    materials = [
        dict(name=f"{category}-masonry", doubleSided=True, pbrMetallicRoughness=dict(metallicFactor=0.0, roughnessFactor=0.88)),
        dict(name=f"{category}-mineral", doubleSided=True, pbrMetallicRoughness=dict(metallicFactor=0.12, roughnessFactor=0.35)),
        dict(name=f"{category}-crops", doubleSided=True, pbrMetallicRoughness=dict(metallicFactor=0.0, roughnessFactor=0.85)),
        dict(name=f"{category}-timber", doubleSided=True, pbrMetallicRoughness=dict(metallicFactor=0.0, roughnessFactor=0.78)),
    ]
    doc = dict(asset=dict(version="2.0", generator="Iter Worldgen"), scene=0, scenes=[dict(nodes=[root])],
               nodes=nodes, meshes=meshes, materials=materials, buffers=[dict(byteLength=len(binary))],
               bufferViews=views, accessors=accessors)
    return _encode_glb(doc, binary)


def _plant_glb(survey, elevation, check_cancel):
    """Reuse each botanical mesh across all its rooted placements."""
    shapes = plant_meshes()
    nodes, meshes, views, accessors = [], [], [], []
    binary = bytearray()
    mesh_ids = {}
    width, pitch = survey["width"], survey["pitch"]
    ox, oz = survey["origin"]
    for plant in survey["plants"]:
        check_cancel()
        key = mesh_key(plant)
        if key not in mesh_ids:
            vertices = np.array(specimen_mesh(plant, shapes), dtype="<f4", copy=True)
            vertices[:, 6:] = _srgb_to_linear(vertices[:, 6:])
            mesh_ids[key] = len(meshes)
            _append_colored_mesh(vertices, key, meshes, views, accessors, binary, material=0 if plant["species"] == "tree" else 1)
        cell = plant["cell"]
        angle = math.radians(plant["bearing"]) / 2
        row, col = divmod(cell, width)
        # Specimens keep this ID through growth and plate motion. Older
        # surveys carry placements only, so give those nodes a local label.
        identifier = plant.get("id")
        label = str(identifier).replace("/", "-") if identifier is not None else str(len(nodes) + 1)
        properties = {"species": plant["species"], "stage": plant["stage"], "form": plant.get("form", "natural")}
        if identifier is not None:
            properties["iwg_id"] = identifier
        nodes.append({
            "name": f'{plant["species"]} {label}',
            "extras": properties,
            "mesh": mesh_ids[key],
            "translation": [(col + .5) * pitch + plant.get("offset_m", [0, 0])[0],
                            float(plant.get("ground_m", elevation[cell])),
                            (row + .5) * pitch + plant.get("offset_m", [0, 0])[1]],
            "rotation": [0, math.sin(angle), 0, math.cos(angle)],
            "scale": [plant["radius"], plant["height"], plant["radius"]],
        })
    root = len(nodes)
    nodes.append(dict(name="Vegetation", translation=[ox, 0, oz], children=list(range(root))))
    materials = [
        {"name": "Vegetation Wood & Canopy", "doubleSided": True, "pbrMetallicRoughness": {"metallicFactor": 0.0, "roughnessFactor": 0.88}},
        {"name": "Vegetation Fungi", "doubleSided": True, "pbrMetallicRoughness": {"metallicFactor": 0.0, "roughnessFactor": 0.72}},
    ]
    doc = dict(asset=dict(version="2.0", generator="Iter Worldgen"), scene=0, scenes=[dict(nodes=[root])],
               nodes=nodes, meshes=meshes, materials=materials, buffers=[dict(byteLength=len(binary))],
               bufferViews=views, accessors=accessors)
    return _encode_glb(doc, binary)


def _contact_records(survey):
    from .contact_mesh import contact_records
    width, height, pitch = (survey[k] for k in ("width","height","pitch"))
    data = _raw_field(survey, "terrain_detail", "<f4")
    return contact_records(width,height,pitch,data)


def _terrain_mesh(survey, surface, check_cancel, *, raster_bounds_override=None):
    width, height, pitch = (survey[k] for k in ("width", "height", "pitch"))
    ox, oz = survey["origin"]
    translation = None
    if max(abs(ox), abs(oz)) > 32768:
        translation = [ox, 0, oz]
        ox = oz = 0.
    caves = _cavity_columns(survey, surface)
    minimum = float(surface.min())
    floor = survey.get("floor", minimum)
    if not _number(floor):
        raise ValueError("Invalid terrain base elevation")
    if survey.get("terrain_detail"):
        from .contact_mesh import mesh
        pts,faces,base = mesh(width,height,pitch,surface.tolist(),caves,_contact_records(survey),
                              floor,MAX_MESH_QUADS,check_cancel)
        # Keep small features in local coordinates even on georeferenced imports.
        bounds = raster_bounds_override or (0, 0, width * pitch, height * pitch)
        return _glb(pts, faces, [survey["origin"][0], 0, survey["origin"][1]],
                    raster_bounds=bounds), base
    deepest_cavity = min((intervals[0][0] for intervals in caves.values()), default=minimum)
    base = min(floor, min(minimum, deepest_cavity) - pitch)
    positions, indices = array("f"), array("I")
    # Only two rows of corners can be shared with a future cell.
    rows = {}
    surfaces = surface.tolist()
    face_count = 0

    def vertex(x, z, y, owner=None):
        row = rows.setdefault(z, {})
        key = (x, y, owner)
        if key not in row:
            row[key] = len(positions) // 3
            positions.extend((ox + x*pitch, y, oz + z*pitch))
        return row[key]

    def count_face():
        nonlocal face_count
        face_count += 1
        if face_count > MAX_MESH_QUADS:
            raise ValueError("Terrain mesh exceeds one million faces")

    def horizontal(x0, x1, z0, z1, elevation, up):
        count_face()
        a, b = vertex(x0, z0, elevation), vertex(x0, z1, elevation)
        c, d = vertex(x1, z1, elevation), vertex(x1, z0, elevation)
        indices.extend((a, b, c, a, c, d) if up else (a, c, b, a, d, c))

    @lru_cache(maxsize=3 * (width + 1))
    def corner_levels(x, z):
        levels = {base}
        columns = []
        for row, col in ((z-1, x-1), (z-1, x), (z, x), (z, x-1)):
            if not (0 <= row < height and 0 <= col < width):
                columns.append(None)
                continue
            index = row * width + col
            columns.append(index)
            levels.add(surfaces[index])
            for interval in caves.get(index, ()):
                levels.update(interval)
        levels = sorted(levels)
        contacts = [(y, False) for y in levels]
        # At a diagonal contact two separate walls occupy the same vertical line.
        # Give each solid column its own midpoint so the sheets own distinct edges.
        for bottom, top in zip(levels, levels[1:]):
            middle = (bottom + top) / 2
            occupied = [i is not None and middle < surfaces[i] and
                        not any(a < middle < b for a, b in caves.get(i, ())) for i in columns]
            if occupied[0] == occupied[2] and occupied[1] == occupied[3] and occupied[0] != occupied[1]:
                contacts.append((middle, True))
        return sorted(contacts)

    def wall(a, b, low, high, owner):
        # Split both vertical edges at every adjoining contact to avoid T-junctions.
        count_face()
        a_prev, b_low = vertex(*a, low), vertex(*b, low)
        for level, split in corner_levels(*a):
            if low < level < high:
                a_next = vertex(*a, level, owner if split else None)
                indices.extend((a_prev, a_next, b_low))
                a_prev = a_next
        a_high = vertex(*a, high)
        indices.extend((a_prev, a_high, b_low))
        b_prev = b_low
        for level, split in corner_levels(*b):
            if low < level < high:
                b_next = vertex(*b, level, owner if split else None)
                indices.extend((a_high, b_next, b_prev))
                b_prev = b_next
        indices.extend((a_high, vertex(*b, high), b_prev))

    # Each bottom triangle shares its perimeter edge with one exterior wall.
    bottom_centre = len(positions) // 3
    positions.extend((ox + width*pitch / 2, base, oz + height*pitch / 2))
    for index, ceiling in enumerate(surfaces):
        x, z = index % width, index // width
        if x == 0:
            check_cancel()
            rows.pop(z - 1, None)
        x0, x1, z0, z1 = x, x + 1, z, z + 1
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
                neighbour_ceiling = surfaces[neighbour]
                if intervals:
                    neighbour_caves = caves.get(neighbour, ())
                    for bottom, top in intervals:
                        for low, high in _solid_intervals(bottom, min(top, neighbour_ceiling), neighbour_caves):
                            wall(a, b, low, high, neighbour)
                exterior_bottom = neighbour_ceiling
            else:
                exterior_bottom = base
                indices.extend((bottom_centre, vertex(*b, base), vertex(*a, base)))
            if exterior_bottom < ceiling:
                for low, high in _solid_intervals(exterior_bottom, ceiling, intervals):
                    wall(b, a, low, high, index)
    check_cancel()
    bounds = raster_bounds_override or (ox, oz, width * pitch, height * pitch)
    return _glb(positions, indices, translation, raster_bounds=bounds), base


def _slice_tile_survey(survey, elevation_2d, col0, col1, row0, row1):
    width = survey["width"]
    pitch = survey["pitch"]
    ox, oz = survey["origin"]
    tw, th = col1 - col0, row1 - row0
    tile_survey = {
        "width": tw,
        "height": th,
        "pitch": pitch,
        "origin": [ox + col0 * pitch, oz + row0 * pitch],
        "floor": survey.get("floor", float(elevation_2d.min())),
    }
    if "sections" in survey:
        recs = _raw_field(survey, "sections", "<f4").reshape(-1, 5)
        keep = []
        for cell, surf, lo, hi, mat in recs:
            ci = int(cell)
            cx, cz = ci % width, ci // width
            if col0 <= cx < col1 and row0 <= cz < row1:
                keep.append([float((cz - row0) * tw + (cx - col0)), surf, lo, hi, mat])
        if keep:
            arr = np.asarray(keep, dtype="<f4")
            tile_survey["sections"] = base64.b64encode(arr.tobytes()).decode("ascii")
    return tile_survey, elevation_2d[row0:row1, col0:col1].reshape(-1)


def export_terrain(survey, material_names, *, project_masks=None, cave_geometry=True, vegetation_geometry=True, tiles=1, check_cancel=None):
    """Package registered float32 EXRs and optional geometry. A cancellation callback may raise."""
    if check_cancel is None:
        def check_cancel():
            pass
    if type(tiles) is not int or not 1 <= tiles <= 8:
        raise ValueError("Terrain export tiles must be an integer between 1 and 8")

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
    grid_h = elevation.reshape(height, width)
    gz, gx = np.gradient(grid_h, pitch, edge_order=1 if min(height, width) >= 2 else 0) if height > 1 and width > 1 else (np.zeros_like(grid_h), np.zeros_like(grid_h))
    ny = (1.0 / np.sqrt(gx * gx + gz * gz + 1.0)).astype(np.float32)
    nx = (-gx * ny).astype(np.float32)
    nz = (-gz * ny).astype(np.float32)
    slope_deg = np.degrees(np.arccos(np.clip(ny, -1.0, 1.0))).astype(np.float32)
    layers.append(("slope.exr", slope_deg, "terrain_slope_deg", "deg", {}))
    for key, name, semantic in (("water", "water-depth.exr", "water_depth"),
                                ("water_head", "water-head.exr", "free_surface_elevation"),
                                ("ash", "ashfall.exr", "ashfall_thickness"),
                                ("mobile_ash", "mobile-ash.exr", "mobile_ash_thickness"),
                                ("erosion", "net-erosion.exr", "net_surface_erosion"),
                                ("uplifted", "uplifted.exr", "original_uplifted_elevation"),
                                ("roots", "root-thickness.exr", "embedded_root_thickness"),
                                ("mycelium", "mycelium-thickness.exr", "embedded_mycelium_thickness"),
                                ("beach_sand", "beach-sand.exr", "mobile_beach_sand_thickness"),
                                ("snow", "snow-depth.exr", "snow_depth"),
                                ("water_table", "water-table.exr", "subsurface_water_table"),
                                ("delta", "change.exr", "elevation_change_from_baseline"),
                                ("sculpt", "last-operation-delta.exr", "last_operation_elevation_change")):
        if key in survey:
            layers.append((name, _raw_field(survey, key, "<f4"), semantic, "m", {}))
    if "rain" in survey:
        layers.append(("rain-supply.exr", _raw_field(survey, "rain", "<f4"), "rain_supply", "relative", {}))
    for key in ("protection", "influence"):
        if project_masks is not None and key in project_masks:
            values = _raw_field(project_masks, key, "u1").astype(np.float32) / 255
            details = {"source": "project_mask", "interpolation": "nearest",
                       "rule": "nonzero_protects" if key == "protection" else "process_strength_multiplier"}
            layers.append((f"masks/{key}.exr", values, key, "0_to_1", details))
    if "herbs" in survey:
        layers.append(("herb-cover.exr", _raw_field(survey, "herbs", "<f4"), "herb_ground_cover", "0_to_1", {}))
    if "flowers" in survey:
        layers.append(("flower-cover.exr", _raw_field(survey, "flowers", "<f4"), "flower_ground_cover", "0_to_1", {}))
    for index, material in enumerate(materials):
        layers.append((f"materials/{index:02}.exr", soil == index, "surface_material_mask", "0_to_1",
                       {"material_id": index, "material": material, "interpolation": "nearest"}))
    sea_level = (survey.get("recipe") or {}).get("sea_level", 0)
    manifest = {"format": "iter-worldgen-dcc", "revision": 2, "model": survey.get("model"),
                "units": "m", "up_axis": "+Y", "north_axis": "-Z", "east_axis": "+X",
                "width": width, "height": height, "pitch_m": pitch, "origin_xz_m": [ox, oz],
                "size_xz_m": [width*pitch, height*pitch], "center_xz_m": [ox+width*pitch/2, oz+height*pitch/2],
                "origin_kind": "northwest_cell_corner", "pixel_order": "north_to_south_rows_west_to_east_columns",
                "sample_location": "cell_center", "sea_level_m": sea_level,
                "cycle": survey.get("cycle", sum(budget.get("cycles", 0) for budget in survey.get("budgets", ()))),
                "materials": materials, "layers": [], "checksums": {}}
    for key in ("comparison_start", "engine_version", "engine_backend"):
        if key in survey:
            manifest[key] = survey[key]
    result = io.BytesIO()
    with ZipFile(result, "w") as archive:
        def record_file(fname, payload, compress_type=ZIP_STORED):
            manifest["checksums"][fname] = hashlib.sha256(payload).hexdigest()
            archive.writestr(ZipInfo(fname), payload, compress_type=compress_type)

        for name, pixels, semantic, units, details in layers:
            check_cancel()
            if pixels.size != width * height or not np.isfinite(pixels).all():
                raise ValueError(f"Invalid raster for {name}")
            image = _write_exr(pixels.reshape(height, width))
            check_cancel()
            record_file(name, image, ZIP_STORED)
            manifest["layers"].append({"file": name, "semantic": semantic, "units": units,
                                       "channel": "Y", "sample_type": "float32", "color_space": "linear_data", **details})
        normal_exr = _write_exr_channels({"R": nx, "G": ny, "B": nz})
        record_file("normal.exr", normal_exr, ZIP_STORED)
        manifest["layers"].append({"file": "normal.exr", "semantic": "world_normal", "units": "unit_vector",
                                   "channel": "RGB", "sample_type": "float32", "color_space": "linear_data"})
        soil_2d = soil.reshape(height, width)
        for pack_idx in range((len(materials) + 3) // 4):
            ch_names = ("R", "G", "B", "A")
            pack_channels = {
                ch_names[c]: (soil_2d == (pack_idx * 4 + c)).astype(np.float32)
                if pack_idx * 4 + c < len(materials) else np.zeros((height, width), dtype=np.float32)
                for c in range(4)
            }
            splat_name = f"splat-{pack_idx}.exr"
            record_file(splat_name, _write_exr_channels(pack_channels), ZIP_STORED)
            manifest["layers"].append({
                "file": splat_name,
                "semantic": "packed_material_splat",
                "units": "0_to_1",
                "channel": "RGBA",
                "sample_type": "float32",
                "color_space": "linear_data",
                "materials": materials[pack_idx * 4: pack_idx * 4 + 4],
            })
        if vegetation_geometry and survey.get("plants"):
            check_cancel()
            plant_bytes = _plant_glb(survey, elevation, check_cancel)
            record_file("vegetation.glb", plant_bytes, ZIP_DEFLATED)
            manifest["vegetation"] = {"file": "vegetation.glb", "instances": len(survey["plants"]), "coordinates": "world_m"}
        if cave_geometry and "water" in survey:
            check_cancel()
            sw = _surface_water_glb(survey, elevation)
            if sw:
                record_file("surface-water.glb", sw, ZIP_DEFLATED)
                manifest["surface_water"] = {"file": "surface-water.glb", "semantic": "open_water_surface", "coordinates": "world_m"}
        if cave_geometry and survey.get("water_detail"):
            check_cancel()
            water = _cave_water(survey)
            if water:
                record_file("cave-water.glb", water, ZIP_DEFLATED)
                manifest["cave_water"] = {"file": "cave-water.glb", "semantic": "roofed_water_tops",
                                          "coordinates": "world_m", "volume_m3": survey.get("cave_water_m3")}
        if cave_geometry:
            from .settlement_mesh import features as settlement_features
            from .world_mesh import mineral_features, prop_features
            for category, builder in (("settlements", settlement_features),
                                      ("minerals", mineral_features),
                                      ("props", prop_features)):
                if survey.get(category):
                    geometry = _world_feature_glb(survey, category, builder, check_cancel)
                    if geometry:
                        filename = category + ".glb"
                        record_file(filename, geometry, ZIP_DEFLATED)
                        manifest[category] = {"file": filename, "coordinates": "world_m"}
                        if category == "settlements":
                            manifest[category]["centres"] = survey[category].get("centres", [])
                            manifest[category]["berths"] = survey[category].get("berths", [])
            if tiles > 1:
                full_bounds = (ox, oz, width * pitch, height * pitch)
                col_edges = [round(width * c / tiles) for c in range(tiles + 1)]
                row_edges = [round(height * r / tiles) for r in range(tiles + 1)]
                tile_entries = []
                for r in range(tiles):
                    for c in range(tiles):
                        c0, c1 = col_edges[c], col_edges[c + 1]
                        r0, r1 = row_edges[r], row_edges[r + 1]
                        if c1 <= c0 or r1 <= r0:
                            continue
                        t_survey, t_elev = _slice_tile_survey(survey, grid_h, c0, c1, r0, r1)
                        t_mesh, t_base = _terrain_mesh(t_survey, t_elev, check_cancel, raster_bounds_override=full_bounds)
                        t_name = f"terrain-tile-{r}-{c}.glb"
                        record_file(t_name, t_mesh, ZIP_DEFLATED)
                        tile_entries.append({
                            "file": t_name, "row": r, "col": c,
                            "origin_xz_m": t_survey["origin"],
                            "size_xz_m": [(c1 - c0) * pitch, (r1 - r0) * pitch],
                            "base_elevation_m": t_base,
                        })
                manifest["terrain_tiles"] = tile_entries
            else:
                mesh, base = _terrain_mesh(survey, elevation, check_cancel)
                manifest["checksums"]["terrain.glb"] = hashlib.sha256(mesh).hexdigest()
                entry = ZipInfo("terrain.glb")
                entry.compress_type = ZIP_DEFLATED
                data = memoryview(mesh)
                chunk_size = 1024 * 1024
                with archive.open(entry, "w") as target:
                    for start in range(0, len(data), chunk_size):
                        check_cancel()
                        target.write(data[start:start + chunk_size])
                manifest["mesh"] = {"file": "terrain.glb", "semantic": "solid_air_interface",
                                    "coordinates": "world_m", "base_elevation_m": base, "representation": "column_faces",
                                    "raster_uv": {"attribute": "TEXCOORD_0", "origin": "northwest_cell_corner",
                                                  "u_axis": "+X", "v_axis": "+Z", "projection": "planar_xz"}}
        check_cancel()
        archive.writestr(ZipInfo("manifest.json"), json.dumps(manifest, ensure_ascii=False, allow_nan=False, indent=2) + "\n",
                         compress_type=ZIP_DEFLATED)
    check_cancel()
    return result.getvalue()
