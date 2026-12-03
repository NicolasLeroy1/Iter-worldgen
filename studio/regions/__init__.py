"""Editable medieval studies and the simulation outcomes each one exercises."""

from copy import deepcopy
from itertools import accumulate

from . import fantasy, frontier, island, settled


_GROUPS = {"settled": settled.CASES, "frontier": frontier.CASES,
           "fantasy": fantasy.CASES, "isle": island.CASES,
           "port-city": (settled.HARBOUR_CITY,)}
CONCEPT_FILES = {group: f"regions-{group}.webp" for group in _GROUPS}
REGIONS = {case["id"]: case for cases in _GROUPS.values() for case in cases}
_ART = {case["id"]: (group, panel if len(cases) > 1 else None)
        for group, cases in _GROUPS.items() for panel, case in enumerate(cases)}


def intervention_count(case):
    return len(case["gestures"]) + len(case.get("constraints", {})) + len(case["terrain"].get("weather", ()))


def region_scene(region_id):
    case = REGIONS[region_id]
    terrain = case["terrain"]
    passes = deepcopy(list(case["gestures"]))
    cycles = list(accumulate(p["cycles"] for p in passes))
    marks = []
    for p, end in zip(passes, cycles):
        point = list(case.get("section_point", [p["x"], p["z"]]))
        view = {"mode": "section"} if "section_point" in case else {"mode": "map", "map": {"center": point, "zoom": 1}}
        marks.append({"name": p["chapter"], "cycle": end, "layer": "relief", "point": point, **view})
    group, panel = _ART[region_id]
    scene = {
        "id": region_id, "title": case["title"], "description": case["story"],
        "study": {"concept": f"/gallery/{CONCEPT_FILES[group]}", "panel": panel,
                  "gestures": intervention_count(case), "question": case["question"],
                  "pending": list(case["ambitions"])},
        "probe": marks[-1]["point"], "compare": {"start": cycles[-2], "end": cycles[-1]},
        "view": {"cycles": -1, "focus": -1, "layer": "relief", "bookmarks": marks},
        "recipe": {"model": "workbench", "revision": 1, "variation": terrain["variation"],
                   "substrate": terrain.get("substrate", 2), "passes": passes},
        "events": [],
        **{k: terrain[k] for k in ("extent_m", "surface") if k in terrain},
        **deepcopy(case.get("constraints", {})),
    }
    if "weather" in terrain:
        scene["recipe"]["events"] = deepcopy(terrain["weather"])
    if "section_point" in case:
        scene["opening_view"] = "section"
    return scene
