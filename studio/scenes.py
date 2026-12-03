"""Editable reference terrains, including fixed voxel projects and scalable scene recipes."""

import base64
import json
import math
import struct
from pathlib import Path

from .art import WORLD_LIMIT
from .project import FORMAT as PROJECT_FORMAT
from .regions import REGIONS, region_scene

SCENE_DIRECTORY = Path(__file__).with_name("examples")
SCENE_FILES = {
    filename.split(".", 1)[0]: SCENE_DIRECTORY / filename for filename in (
        "coastal-basin.json", "volcanic-ridge.json", "karst-passage.json", "tectonic-grove.json",
        "living-shore.json", "amber-gate.json", "world-tree.json", "stacked-caves.iwg.json",
    )
}
SCENE_IDS = (*SCENE_FILES, *REGIONS)
SCENE_FORMAT = "iter-worldgen-scene"
GRID_SIZES = (129, 257, 513)


def _read_scene(scene_id):
    if scene_id in REGIONS:
        return region_scene(scene_id)
    return json.loads(SCENE_FILES[scene_id].read_text(encoding="utf-8"))


def catalog():
    """Return small display records without decoding any raster."""
    records = []
    for scene_id in SCENE_IDS:
        scene = _read_scene(scene_id)
        if scene.get("format") == PROJECT_FORMAT:
            scene = {"title": scene["recipe"]["title"], **scene["view"]["gallery"]}
        records.append({
            "id": scene_id,
            "title": scene["title"],
            "description": scene["description"],
            "compare": scene["compare"],
            "probe": scene["probe"],
            **({"study": scene["study"]} if scene_id in REGIONS else {"thumbnail": f"/gallery/{scene_id}.webp"}),
            **({"opening_view": scene["opening_view"]} if "opening_view" in scene else {}),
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
    centre_origin = -(size-1)*pitch/2
    coords = [centre_origin + i * pitch for i in range(size)]
    raster = bytearray() if surface else None
    protection = bytearray() if protected else None
    influence = bytearray() if influenced else None
    if raster is None and protection is None and influence is None:
        return {}, None
    for z in coords:
        for x in coords:
            if raster is not None:
                elevation = -2.0 if surface == "level-seabed" else _estuary_elevation(x, z)
                raster.extend(struct.pack("<f", elevation))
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


def load_scene(scene_id, *, size=None):
    """Expand a scene recipe at the requested size or open a project's original registered assets."""
    scene = _read_scene(scene_id)
    if scene.get("format") == PROJECT_FORMAT:
        return scene
    if size is None:
        size = 129 if scene_id in REGIONS else 513
    return scene_project(scene, size)


def is_scene(document):
    return document.get("format") == SCENE_FORMAT or (
        "format" not in document and {"id", "recipe", "events", "probe", "compare", "view"} <= document.keys()
    )


def scene_project(scene, size=513):
    if scene.get("format", SCENE_FORMAT) != SCENE_FORMAT or type(scene.get("revision", 1)) is not int or scene.get("revision", 1) != 1:
        raise ValueError("Unsupported reference scene revision")
    if not isinstance(scene.get("recipe"), dict) or not isinstance(scene.get("title"), str):
        raise ValueError("A scene requires a recipe and title")
    if not isinstance(scene.get("events"), list) or not isinstance(scene.get("view"), dict):
        raise ValueError("A scene requires events and view settings")
    if scene.get("surface") not in (None, "coastal-estuary", "level-seabed"):
        raise ValueError("Unknown reference surface")
    for key, radii in (("protection", ["radius"]), ("influence", ["full_radius", "fade_radius"])):
        if key not in scene:
            continue
        zone = scene[key]
        if not isinstance(zone, dict) or not isinstance(zone.get("centre"), list) or len(zone["centre"]) != 2:
            raise ValueError(f"Invalid {key} centre")
        if not all(type(v) in (float, int) and abs(v) <= WORLD_LIMIT for v in zone["centre"]):
            raise ValueError(f"Invalid {key} coordinates")
        if not all(type(zone.get(r)) in (float, int) and 0 <= zone[r] <= WORLD_LIMIT for r in radii):
            raise ValueError(f"Invalid {key} radius")
        if key == "influence" and zone["fade_radius"] <= zone["full_radius"]:
            raise ValueError("Influence fade radius must exceed its full radius")
    if size not in GRID_SIZES:
        raise ValueError(f"Reference scene size must be one of {GRID_SIZES}")
    extent = scene.get("extent_m", 2048)
    if type(extent) not in (int, float) or not 512 <= extent <= 8192:
        raise ValueError("Invalid reference extent")
    pitch = extent / (size - 1)
    masks, substrate = _raster_assets(scene, size, pitch)
    project = {
        "format": PROJECT_FORMAT,
        "revision": 1,
        "recipe": dict(scene["recipe"], title=scene["title"], width=size, height=size, pitch=pitch),
        "events": scene["events"],
        "masks": masks,
        "view": scene["view"],
    }
    if "voxel_bricks" in scene:
        project["voxel_bricks"] = scene["voxel_bricks"]
    if substrate is not None:
        project["substrate"] = substrate
    return project
