"""Translate an artist's event, scale and orientation into editable terrain passes."""
import json
import math
from pathlib import Path

MOTIFS = {m["id"]: m for m in json.loads(Path(__file__).with_name("motifs.json").read_text(encoding="utf-8"))}
RIGS = json.loads(Path(__file__).with_name("rigs.json").read_text(encoding="utf-8"))
PALETTES = ("lichen", "crepuscule", "porcelaine")


def number(value, low, high, name, integral=False):
    if (type(value) not in (int, float) or not low <= value <= high
            or (integral and value != int(value))):
        raise ValueError(f"{name} must be between {low} and {high}" + (" (integer)" if integral else ""))
    return int(value) if integral else value


WORLD_LIMIT = 10_000_000 + 513 * 64
MAX_MOTIF_OFFSET = math.ceil(2 * WORLD_LIMIT * math.sqrt(2) / 120)

LOCAL = {"vent", "ward", "resonance", "fault", "karst", "flood", "convergence", "rift",
         "transform", "roots", "mycelium", "giant_tree", "giant_mushroom", "forest", "herbs",
         "beach", "building", "town", "port", "ruin", "farm", "road", "crystal", "dune", "succession"}
KINDS = LOCAL | {"wind", "talus", "runoff"}
FORMS = {"giant_tree": ("windswept", "weeping"), "giant_mushroom": ("bell", "shelves"),
         "forest": ("glade", "avenue"), "herbs": ("ribbon", "ring"), "beach": ("crescent", "bars"),
         "building": ("cottage", "tower", "mill", "market", "storehouse", "workshop", "farmstead", "fishery", "refuge"),
         "farm": ("vineyard",)}
ART_FIELDS = ("muted", "resolution_m", "max_road_grade_pct", "form", "spread", "flowering", "height_m", "root_axes", "twig_length_m", "specimen_seed", "twig_focus")
SUBSTRATES = ["Fond marin", "Côte à promontoires", "Terrasses fluviales", "Plaine vierge", "Plateau stratifié"]


def words(value, limit, field):
    if not isinstance(value, str) or not value.strip() or len(value) > limit:
        raise ValueError(f"{field} needs 1–{limit} characters")
    return value.strip()


def validate_pass(op):
    if not isinstance(op, dict) or not isinstance(op.get("kind"), str) or op["kind"] not in KINDS:
        raise ValueError("Unknown terrain process")
    if not isinstance(op.get("muted", False), bool):
        raise ValueError("Muted must be a boolean")
    if op.get("caption", "") != "":
        words(op["caption"], 80, "caption")
    for field, low, high in (("x", -WORLD_LIMIT, WORLD_LIMIT), ("z", -WORLD_LIMIT, WORLD_LIMIT), ("cycles", 1, 48),
                             ("radius", 0, 1600), ("bearing", 0, 359)):
        number(op.get(field), low, high, field, True)
    number(op.get("strength"), 0.1, 8, "strength")
    if "max_road_grade_pct" in op:
        if op["kind"] not in ("road", "town", "port", "building", "farm"):
            raise ValueError("A maximum road grade requires a road or settlement process")
        number(op["max_road_grade_pct"], 1, 40, "maximum road grade (%)")
    if "resolution_m" in op:
        value = op["resolution_m"]
        if type(value) not in (int,float) or not math.isfinite(value) or value <= 0:
            raise ValueError("Local resolution must be positive and finite")
    form = op.get("form", "natural")
    if form != "natural" and form not in FORMS.get(op["kind"], ()):
        raise ValueError(f"Unknown form for {op['kind']}")
    if "root_axes" in op:
        if op["kind"] != "giant_tree":
            raise ValueError("Only giant trees have descending root axes")
        number(op["root_axes"], 1, 12, "descending root axes", True)
    for key, low, high, integer in [("twig_length_m", 0.01, 2400, False), ("specimen_seed", 0, 2147483647, True)]:
        if key in op:
            if op["kind"] != "giant_tree" and not (key == "specimen_seed" and op["kind"] == "giant_mushroom"):
                raise ValueError(f"{key} requires a supported landmark")
            number(op[key], low, high, key, integer)
    if "twig_focus" in op:
        focus = op["twig_focus"]
        if ("twig_length_m" not in op or not isinstance(focus, dict)
                or set(focus) != {"radius_m","center_m"} or not isinstance(focus["center_m"], list)
                or len(focus["center_m"]) != 3):
            raise ValueError("Twig detail needs a length, a local XYZ centre and a radius")
        number(focus["radius_m"], 0.01, 32768, "detail radius")
        for value in focus["center_m"]:
            number(value, -32768, 32768, "detail centre")
    if "height_m" in op:
        if op["kind"] not in ("giant_tree", "giant_mushroom"):
            raise ValueError("Target height requires a landmark tree or mushroom")
        number(op["height_m"], 4, 2400, "tree target height")
    spread = number(op.get("spread", 1), 0.5, 1.8, "spread")
    if spread != 1 and (op["kind"] not in FORMS or op["kind"] in ("building", "farm")):
        raise ValueError("Spread requires a planting or beach pass")
    if not isinstance(op.get("flowering", False), bool) or (op.get("flowering") and op["kind"] != "herbs"):
        raise ValueError("Flowering requires a herb pass")
    if op["radius"] < 40 and (op["radius"] or op["kind"] in LOCAL):
        raise ValueError("Local footprints need a radius of at least 40 m")


def sequence(steps):
    if not isinstance(steps, list) or not 1 <= len(steps) <= 20:
        raise ValueError("Choose between 1 and 20 operations")
    return steps


def capture(passes, title, event, trace, x=0, z=0, radius=550, bearing=0, palette="lichen", substrate=0):
    """Express an authored sequence in a local coordinate frame for later placement."""
    x, z, radius, bearing = placement(x, z, radius, bearing)
    if not isinstance(palette, str) or palette not in PALETTES:
        raise ValueError("Unknown palette")
    motif = dict(format="terrain-motif", revision=1, title=words(title, 80, "title"),
                 event=words(event, 500, "event"), trace=words(trace, 500, "trace"),
                 frame=dict(x=x, z=z, radius=radius, bearing=bearing),
                 palette=palette, substrate=number(substrate, 0, 4, "substrate", True), steps=[])
    sine, cosine = math.sin(math.radians(bearing)), math.cos(math.radians(bearing))
    for op in sequence(passes):
        validate_pass(op)
        dx, dz = (op["x"] - x) / radius, (op["z"] - z) / radius
        motif["steps"].append(dict(kind=op["kind"], caption=op.get("caption", ""),
                                   along=dx*sine-dz*cosine, across=dx*cosine+dz*sine,
                                   reach=op["radius"]/radius, turn=op["bearing"]-bearing,
                                   cycles=op["cycles"], strength=op["strength"],
                                   **{key: op[key] for key in ART_FIELDS if key in op}))
    if sum(op["cycles"] for op in passes) > 128:
        raise ValueError("A sequence can contain up to 128 cycles")
    return motif


def placement(x, z, radius, bearing):
    return (number(x, -WORLD_LIMIT, WORLD_LIMIT, "x", True), number(z, -WORLD_LIMIT, WORLD_LIMIT, "z", True),
            number(radius, 120, 1100, "radius", True), number(bearing, 0, 359, "bearing", True))


def compose(motif, variation=824719, x=None, z=None, radius=None, bearing=None, intensity=1.0,
            duration=1.0, substrate=None):
    """Place a library event or a portable authored motif in world metres."""
    if isinstance(motif, str) and motif in MOTIFS:
        motif = MOTIFS[motif]
    elif not isinstance(motif, dict) or motif.get("format") != "terrain-motif" or motif.get("revision") != 1:
        raise ValueError("Expected a catalogue ID or a terrain-motif document")
    title = words(motif.get("title"), 80, "title")
    event = words(motif.get("event"), 500, "event")
    trace = words(motif.get("trace"), 500, "trace")
    if motif.get("palette") not in PALETTES:
        raise ValueError("Unknown palette")
    variation = number(variation, 0, 2147483647, "variation", True)
    frame = motif.get("frame", {})
    if not isinstance(frame, dict) or frame.keys() - {"x", "z", "radius", "bearing"}:
        raise ValueError("Invalid motif reference frame")
    x, z, radius, bearing = placement(frame.get("x", 0) if x is None else x,
                                      frame.get("z", 0) if z is None else z,
                                      frame.get("radius", 550) if radius is None else radius,
                                      frame.get("bearing", 0) if bearing is None else bearing)
    intensity = number(intensity, 0.25, 1.25, "intensity")
    duration = number(duration, 0.25, 1, "duration")
    substrate = number(motif.get("substrate", 0) if substrate is None else substrate, 0, 4, "substrate", True)
    east, north = math.sin(math.radians(bearing)), math.cos(math.radians(bearing))
    passes = []
    for step in sequence(motif.get("steps")):
        if not isinstance(step, dict):
            raise ValueError("Each motif step must be an object")
        along = number(step.get("along"), -MAX_MOTIF_OFFSET, MAX_MOTIF_OFFSET, "along")
        across = number(step.get("across"), -MAX_MOTIF_OFFSET, MAX_MOTIF_OFFSET, "across")
        reach = number(step.get("reach"), 0, 14, "reach")
        heading = number(step.get("turn"), -359, 359, "turn", True)
        cycles = number(step.get("cycles"), 1, 48, "cycles", True)
        strength = number(step.get("strength"), 0.1, 8, "strength")
        op = dict(kind=step.get("kind"), chapter=title, cycles=max(1, math.floor(cycles*duration + 0.5)),
                  strength=strength*intensity, x=round(x+radius*(along*east+across*north)),
                  z=round(z+radius*(-along*north+across*east)), radius=round(radius*reach),
                  bearing=(bearing+heading) % 360)
        op.update({key: step[key] for key in ART_FIELDS if key in step})
        if step.get("caption", "") != "":
            op["caption"] = words(step["caption"], 80, "caption")
        validate_pass(op)
        passes.append(op)
    if sum(op["cycles"] for op in passes) > 128:
        raise ValueError("Shorten the duration to fit the 128-cycle budget")
    return dict(model="workbench", revision=1, variation=variation, substrate=substrate,
                title=title, event=event, trace=trace, passes=passes)


BUILTIN_MODELS = [
    {"id": "workbench", "label": "Terrain libre",
     "recipe": {"model": "workbench", "revision": 1, "variation": 824719, "substrate": 0},
     "controls": [{"key":"substrate", "label":"Substrat", "choices":SUBSTRATES}]},
    {"id": "massif", "label": "Massif d’érosion",
     "recipe": {"model": "massif", "revision": 1, "variation": 824719, "uplift": 100, "steps": 14},
     "controls": [{"key": "uplift", "label": "Soulèvement (%)", "min": 50, "max": 180},
                  {"key": "steps", "label": "Cycles d’érosion", "min": 0, "max": 32}]},
]


for model in BUILTIN_MODELS:
    width, height, pitch = (193, 129, 12) if model["id"] == "workbench" else (193, 193, 32)
    model["coordinate_limit"] = WORLD_LIMIT
    model["native_volume"] = True
    model["operations"] = sorted(KINDS)
    model["recipe"].update(width=width, height=height, pitch=pitch)
    model["controls"].extend([
        {"key":"width", "label":"Colonnes", "min":17, "max":513},
        {"key":"height", "label":"Lignes", "min":17, "max":513},
        {"key":"pitch", "label":"Maille (m)", "min":1, "max":64, "step":"any"},
    ])


def catalog(local_model=None):
    models = [*BUILTIN_MODELS, local_model] if local_model else BUILTIN_MODELS
    return {"motifs": list(MOTIFS.values()), "rigs": RIGS, "palettes": PALETTES,
            "models": [m["id"] for m in models], "terrain_models": models,
            "coordinates": "Metres. North = -Z. Bearings clockwise from north.",
            "limits": {"passes": 20, "cycles": 128, "motif_radius_m": [120, 1100], "intensity": [0.25, 1.25]}}
