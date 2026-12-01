"""Translate an artist's event, scale and orientation into editable terrain passes."""
import json
import math
from pathlib import Path

MOTIFS = {m["id"]: m for m in json.loads(Path(__file__).with_name("motifs.json").read_text(encoding="utf-8"))}
PALETTES = ("lichen", "crepuscule", "porcelaine")


def number(value, low, high, name, integral=False):
    if (type(value) not in (int, float) or not low <= value <= high
            or (integral and value != int(value))):
        raise ValueError(f"{name} must be between {low} and {high}" + (" (integer)" if integral else ""))
    return int(value) if integral else value


def compose(motif, variation=824719, x=0, z=0, radius=550, bearing=0, intensity=1.0):
    """Expand a motif at world X/Z. Distances are metres. North is decreasing Z."""
    if not isinstance(motif, str) or motif not in MOTIFS:
        raise ValueError("Unknown motif")
    variation = number(variation, 0, 2147483647, "variation", True)
    x = number(x, -4096, 4096, "x", True)
    z = number(z, -4096, 4096, "z", True)
    radius = number(radius, 120, 1100, "radius", True)
    angle = math.radians(number(bearing, 0, 359, "bearing", True))
    intensity = number(intensity, 0.25, 1.25, "intensity")
    east, north = math.sin(angle), math.cos(angle)
    passes = []
    for step in MOTIFS[motif]["steps"]:
        px = round(x + radius * (step["along"] * east + step["across"] * north))
        pz = round(z + radius * (-step["along"] * north + step["across"] * east))
        if max(abs(px), abs(pz)) > 4096:
            raise ValueError("The motif extends beyond the coordinate limit")
        passes.append(dict(kind=step["kind"], caption=step["caption"], cycles=step["cycles"],
                           strength=round(step["strength"] * intensity, 3), x=px, z=pz,
                           radius=round(radius * step["reach"]), bearing=(int(bearing) + step["turn"]) % 360))
    return dict(model="workbench", revision=1, variation=variation, title=MOTIFS[motif]["title"], passes=passes)


BUILTIN_MODELS = [
    {"id": "workbench", "label": "Fond marin libre",
     "recipe": {"model": "workbench", "revision": 1, "variation": 824719}},
    {"id": "massif", "label": "Massif d’érosion",
     "recipe": {"model": "massif", "revision": 1, "variation": 824719, "uplift": 100, "steps": 14},
     "controls": [{"key": "uplift", "label": "Soulèvement (%)", "min": 50, "max": 180},
                  {"key": "steps", "label": "Cycles d’érosion", "min": 0, "max": 32}]},
]


def catalog(local_model=None):
    models = [*BUILTIN_MODELS, local_model] if local_model else BUILTIN_MODELS
    return {"motifs": list(MOTIFS.values()), "palettes": PALETTES,
            "models": [m["id"] for m in models], "terrain_models": models,
            "coordinates": "Metres. North = -Z. Bearings clockwise from north.",
            "limits": {"passes": 20, "cycles": 128, "motif_radius_m": [120, 1100], "intensity": [0.25, 1.25]}}
