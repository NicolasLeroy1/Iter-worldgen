"""Editable reference terrains at a common physical scale."""

import base64
import json
import math
import struct
from pathlib import Path

SCENE_DIRECTORY = Path(__file__).with_name("examples")
SCENE_IDS = ("coastal-basin", "volcanic-ridge", "karst-passage", "tectonic-grove")
GRID_SIZES = (129, 257, 513)


def _read_scene(scene_id):
    if scene_id not in SCENE_IDS:
        raise KeyError(scene_id)
    return json.loads((SCENE_DIRECTORY / f"{scene_id}.json").read_text(encoding="utf-8"))


def catalog():
    """Return small display records without decoding any raster."""
    records = []
    for scene_id in SCENE_IDS:
        scene = _read_scene(scene_id)
        records.append({
            "id": scene_id,
            "title": scene["title"],
            "description": scene["description"],
            "compare": scene["compare"],
            "probe": scene["probe"],
            "thumbnail": f"/gallery/{scene_id}.webp",
        })
    return records


def _estuary_elevation(x, z):
    coast = -280 + 82 * math.sin(x / 290) + 32 * math.sin(x / 98)
    inland = z - coast
    shore_profile = 37 * math.tanh(inland / 255)
    channel = 82 * math.sin((z + 120) / 250) + 88 * math.sin(z / 520)
    distance = x - channel
    tributary = x - channel - 0.56 * (z - 36)
    channels = (
        34 * math.exp(-(distance / 77) ** 2)
        + 9 * math.exp(-(distance / 195) ** 2)
        + 12 * math.exp(-(tributary / 54) ** 2) * math.exp(-((z - 420) / 315) ** 2)
    )
    western_ridge = 100 * math.exp(-((x + 505) / 383) ** 2 - ((z - 574) / 473) ** 2)
    eastern_ridge = 76 * math.exp(-((x - 604) / 301) ** 2 - ((z - 456) / 373) ** 2)
    ridge_detail = 4 * math.sin((x + z) / 160) + 2.5 * math.sin((2 * x - z) / 109)
    return shore_profile + western_ridge + eastern_ridge + ridge_detail - channels


def _distance(x, z, zone):
    return math.hypot(x - zone["centre"][0], z - zone["centre"][1])


def _raster_assets(scene, size, pitch):
    surface = scene.get("surface")
    protected = scene.get("protection")
    influenced = scene.get("influence")
    centre_origin = -1024.0
    coords = [centre_origin + i * pitch for i in range(size)]
    raster = bytearray() if surface else None
    protection = bytearray() if protected else None
    influence = bytearray() if influenced else None
    if raster is None and protection is None and influence is None:
        return {}, None
    for z in coords:
        for x in coords:
            if raster is not None:
                raster.extend(struct.pack("<f", _estuary_elevation(x, z)))
            if protection is not None:
                protection.append(255 if _distance(x, z, protected) <= protected["radius"] else 0)
            if influence is not None:
                distance = _distance(x, z, influenced)
                fade = (distance - influenced["full_radius"]) / (
                    influenced["fade_radius"] - influenced["full_radius"]
                )
                fade = min(1.0, max(0.0, fade))
                influence.append(round(255 * (1 - fade * fade * (3 - 2 * fade))))
    masks = {
        key: base64.b64encode(values).decode("ascii")
        for key, values in (("protection", protection), ("influence", influence))
        if values is not None
    }
    substrate = None if raster is None else {
        "origin": [centre_origin - pitch / 2, centre_origin - pitch / 2],
        "elevation": base64.b64encode(raster).decode("ascii"),
    }
    return masks, substrate


def load_scene(scene_id, *, size=513):
    """Return a self-contained project. Preview sizes keep world positions fixed."""
    if size not in GRID_SIZES:
        raise ValueError(f"Reference scene size must be one of {GRID_SIZES}")
    scene = _read_scene(scene_id)
    pitch = 2048 / (size - 1)
    masks, substrate = _raster_assets(scene, size, pitch)
    project = {
        "format": "iter-worldgen-project",
        "revision": 1,
        "recipe": dict(scene["recipe"], title=scene["title"], width=size, height=size, pitch=pitch),
        "events": scene["events"],
        "masks": masks,
        "view": scene["view"],
    }
    if substrate is not None:
        project["substrate"] = substrate
    return project
