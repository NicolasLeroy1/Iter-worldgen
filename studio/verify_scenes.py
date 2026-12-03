"""Reproduce the reference terrain outcomes with the native project runner."""

import argparse
import base64
import json
import struct
import time
from pathlib import Path

from .scene_checks import Session, _cavities, _float_field, _require
from .scenes import GRID_SIZES, SCENE_FILES, load_scene


def _coast(session, project):
    substrate = _float_field(session.run(project, 0), "elevation")
    fault = session.run(project, 22)
    flood = session.run(project, 38)
    final = session.run(project)
    before = _float_field(flood, "elevation")
    after = _float_field(final, "elevation")
    mask = base64.b64decode(project["masks"]["protection"], validate=True)
    protected = [i for i, value in enumerate(mask) if value]
    _require(protected, "Empty terrace protection mask")
    for survey in (fault, flood, final):
        heights = _float_field(survey, "elevation")
        _require(all(heights[i] == substrate[i] for i in protected), "The terrace lost protected material")
    water_depth = max(_float_field(flood, "water"))
    _require(water_depth > 0.1, "The flood did not leave water in the basin")
    lowering = sum(pre - post > 0.1 for pre, post in zip(before, after))
    raising = sum(post - pre > 0.1 for pre, post in zip(before, after))
    _require(lowering and raising, "Runoff failed to erode and deposit measurable material")
    water = flood["budgets"][-1]
    _require(abs(water["water_balance_m3"]) <= 0.001 * water["water_added_m3"],
             "Flood volume balance exceeds 0.1 percent")
    return {"protected_cells": len(protected), "max_water_m": round(water_depth, 2),
            "eroded_cells": lowering, "deposited_cells": raising}


def _volcano(session, project):
    first = _float_field(session.run(project, 24), "elevation")
    second = _float_field(session.run(project, 44), "elevation")
    weathered = _float_field(session.run(project), "elevation")
    control_recipe = dict(project["recipe"], passes=[project["recipe"]["passes"][1]])
    control = dict(project, recipe=control_recipe, events=[])
    flat = _float_field(session.run(control, 0), "elevation")
    control_flow = _float_field(session.run(control), "elevation")
    second_deposit = [new - old for old, new in zip(first, second)]
    control_deposit = [new - old for old, new in zip(flat, control_flow)]
    base = sum(control_deposit)
    _require(base > 0, "Control vent did not produce lava")
    moved_fraction = sum(abs(a - b) for a, b in zip(second_deposit, control_deposit)) / (2 * base)
    _require(moved_fraction >= 0.05, "The old basalt ridge did not measurably divert the second flow")
    incised = sum(a - b > 0.1 for a, b in zip(second, weathered))
    _require(incised, "Runoff did not visibly incise the volcanic site")
    return {"rerouted_fraction": round(moved_fraction, 3), "incised_cells": incised}


def _cave(session, project):
    buried = session.run(project, 20)
    midway = session.run(project, 26)
    opened = session.run(project)
    old_surface = _float_field(buried, "elevation")
    intermediate = _float_field(midway, "elevation")
    new_surface = _float_field(opened, "elevation")
    before = _cavities(buried)
    after = _cavities(opened)
    _require(before and after, "Karst failed to preserve covered cavities")
    partial_cuts = sum(a - b > 0.1 for a, b in zip(old_surface, intermediate))
    full_cuts = sum(a - b > 0.1 for a, b in zip(old_surface, new_surface))
    _require(0 < partial_cuts < full_cuts, "The excavation front did not advance gradually")
    width = opened["width"]
    height = opened["height"]
    connections = 0
    for i, cavities in after.items():
        row, column = divmod(i, width)
        for dx, dz in ((-1, 0), (1, 0), (0, -1), (0, 1)):
            if not (0 <= column + dx < width and 0 <= row + dz < height):
                continue
            neighbor = i + dx + dz * width
            if any(new_surface[neighbor] + 0.5 < top < old_surface[neighbor] - 0.5
                   for _, top in cavities):
                connections += 1
    _require(connections, "The excavation did not meet an accessible covered gallery")
    return {"covered_cells": len(after), "cut_cells": full_cuts, "open_connections": connections}


def _grove(session, project):
    baseline = _float_field(session.run(project, 0), "elevation")
    rift = _float_field(session.run(project, 20), "elevation")
    fault_motion = [b - a for a, b in zip(baseline, rift)]
    _require(min(fault_motion) < -1 and max(fault_motion) > 1, "Expected a trough and raised shoulders")
    rooted = session.run(project, 44)
    final = session.run(project)
    roots = _float_field(rooted, "roots")
    fungus = _float_field(final, "mycelium")
    _require("mycelium" not in rooted and roots == _float_field(final, "roots"),
             "The two growth passes must preserve independent colony fields")
    surface = _float_field(final, "elevation")
    _require(max(abs(h - old - r - m) for h, old, r, m in zip(surface, rift, roots, fungus)) < 0.01,
             "The colonies' measured thickness must account for the rise since the rift opened")
    _require(sum(r > 0.1 for r in roots) > 5 and sum(m > 0.1 for m in fungus) > 5,
             "Both colonies must extend beyond their source")
    return {"rift_depth_m": round(-min(fault_motion), 2), "max_root_heave_m": round(max(roots), 2),
            "max_mycelium_heave_m": round(max(fungus), 2)}


def _living_shore(session, project):
    sapling = session.run(project, 2)["plants"][0]
    mature = session.run(project, 24)["plants"][0]
    final = session.run(project)
    trees = [plant for plant in final["plants"] if plant["species"] == "tree"]
    caps = [plant for plant in final["plants"] if plant["species"] == "mushroom"]
    _require(sapling["stage"] == 0 and mature["stage"] == 2 and
             mature["height"] > 4 * sapling["height"] and mature["radius"] > 4 * sapling["radius"],
             "Expected the planted giant to grow a taller trunk and a broader crown")
    _require(len(trees) > 10 and len(caps) > 1, "Expected a forest stand and a fruiting cluster")
    _require(max(_float_field(final, "herbs")) > 0.3 and max(_float_field(final, "beach_sand")) > 0.1,
             "Expected measurable ground cover and shore deposition")
    budgets = {b["kind"]: b for b in final["budgets"]}
    return {"trees": len(trees), "mushrooms": len(caps), "giant_tree_m": round(mature["height"], 2),
            "max_cap_height_m": round(max(p["height"] for p in caps), 2),
            "herb_cover_m2": round(budgets["herbs"]["cover_gain_m2"]),
            "sand_supplied_m3": round(budgets["beach"]["added_m3"])}


def _amber_gate(session, project):
    final = session.run(project)
    trees = {p.get("form"): p for p in final["plants"] if p["species"] == "tree"}
    _require(trees["weeping"]["height"] > trees["windswept"]["height"] > 10, "Lost the two landmark silhouettes")
    _require(sum(p.get("form") == "bell" for p in final["plants"]) > 1, "Missing opal bells")
    budget = {b["kind"]: b for b in final["budgets"]}
    _require(budget["forest"]["plants_established"] >= 4, "Missing avenue trees")
    blooms = _float_field(final, "flowers")
    _require(max(blooms) > .3 and budget["beach"]["added_m3"] > 0, "Missing flowers or sand")
    return {"willow_height_m": round(trees["weeping"]["height"], 1),
            "avenue_trees": budget["forest"]["plants_established"],
            "flower_cover_m2": round(sum(blooms) * final["pitch"]**2)}


def _world_tree(session, project):
    early = session.run(project, 3)["plants"][0]
    final = session.run(project)
    tree = final["plants"][0]
    count = len(base64.b64decode(tree["joints"])) // 28
    uplift = max(_float_field(final, "roots"))
    _require(early["height"] < 250 and tree["height"] > 900 and count > 500, "The tree did not develop a regional crown")
    _require(uplift > 30, "The root system failed to heave the substrate")
    _require(early["descending_axes"] == tree["descending_axes"] == 6 and
             0 < early["root_depth"] < tree["root_depth"] and tree["root_depth"] > 500,
             "The descending roots did not develop alongside the crown")
    return {"height_m": round(tree["height"],1), "joints": count, "descending_axes":tree["descending_axes"], "depth_m":round(tree["root_depth"],1), "max_root_heave_m": round(uplift,1)}


def _stacked_caves(session, project):
    def storage(survey):
        bands = struct.iter_unpack("<8f", base64.b64decode(survey["water_detail"], validate=True))
        lower = sum((x1-x0)*(z1-z0)*(top-floor) for _, x0, z0, x1, z1, floor, top, sky in bands
                    if not sky and floor < 40)
        _require(abs(survey["cave_water_m3"] - 160) < 1e-5, "Water escaped the two roofed cisterns")
        return lower

    initial = storage(session.run(project, 0))
    early = storage(session.run(project, 1))
    drained = session.run(project, 16)
    lower = storage(drained)
    _require(abs(initial - 32) < 1e-4 and abs(early - initial) < .001 and lower > initial + 1,
             "The cisterns must stay separate until growing roots breach their septum")
    return {"lower_initial_m3": round(initial, 3), "lower_after_breach_m3": round(lower, 3),
            "root_depth_m": round(drained["plants"][0]["root_depth"], 2)}


CHECKS = {"stacked-caves": _stacked_caves, "world-tree": _world_tree,"coastal-basin": _coast, "volcanic-ridge": _volcano, "karst-passage": _cave,
          "tectonic-grove": _grove, "living-shore": _living_shore, "amber-gate": _amber_gate}


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--engine", type=Path, default=Path(".build/release/iter-worldgen"))
    parser.add_argument("--size", type=int, choices=GRID_SIZES, default=513,
                        help="samples per side for scene recipes; fixed projects keep their authored dimensions")
    parser.add_argument("--scene", choices=SCENE_FILES, action="append", dest="scenes")
    args = parser.parse_args(argv)
    if not args.engine.is_file():
        parser.error(f"Build the native engine first or specify --engine. Missing {args.engine}")
    binary = args.engine.resolve()
    reports = []
    for scene in args.scenes or SCENE_FILES:
        project = load_scene(scene, size=args.size)
        with Session(binary) as session:
            start = time.perf_counter()
            final = session.run(project)
            elapsed = time.perf_counter() - start
            metrics = CHECKS[scene](session, project)
        reports.append({
            "scene": scene, "size": final["width"], "pitch_m": project["recipe"]["pitch"],
            "cycles": final["cycle"], "cold_seconds": round(elapsed, 3), **metrics,
        })
    print(json.dumps(reports, indent=2))


if __name__ == "__main__":
    main()
