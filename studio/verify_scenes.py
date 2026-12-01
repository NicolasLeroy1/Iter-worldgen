"""Reproduce the reference terrain outcomes with the native project runner."""

import argparse
import base64
import json
import subprocess
import sys
import time
from array import array
from pathlib import Path

from .scenes import GRID_SIZES, SCENE_IDS, load_scene


def _float_field(survey, key):
    values = array("f")
    values.frombytes(base64.b64decode(survey[key], validate=True))
    if sys.byteorder != "little":
        values.byteswap()
    return values


def _require(condition, message):
    if not condition:
        raise ValueError(message)


class Session:
    def __init__(self, binary):
        self.binary = str(binary)
        self.process = None

    def __enter__(self):
        self.process = subprocess.Popen(
            [self.binary, "project-stream"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf-8",
        )
        return self

    def __exit__(self, *_):
        self.process.stdin.close()
        try:
            self.process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait()
        self.process.stdout.close()

    def run(self, project, cycles=-1):
        request = {"project": project, "cycles": cycles}
        self.process.stdin.write(json.dumps(request, separators=(",", ":"), allow_nan=False) + "\n")
        self.process.stdin.flush()
        reply = self.process.stdout.readline()
        _require(reply, "Engine closed the project stream")
        result = json.loads(reply)
        _require("error" not in result, result.get("error", "Simulation failed"))
        survey = result["survey"]
        _require(survey["width"] == project["recipe"]["width"], "Wrong survey width")
        return survey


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


def _cavities(survey):
    sections = iter(_float_field(survey, "sections"))
    caves = {}
    for i, surface, bottom, top, material_id in zip(sections, sections, sections, sections, sections):
        if material_id == -1 and top - bottom > 1 and surface - top > 1:
            caves.setdefault(int(i), []).append((bottom, top))
    return caves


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


CHECKS = {"coastal-basin": _coast, "volcanic-ridge": _volcano, "karst-passage": _cave,
          "tectonic-grove": _grove}


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--engine", type=Path, default=Path(".build/release/iter-worldgen"))
    parser.add_argument("--size", type=int, choices=GRID_SIZES, default=513)
    parser.add_argument("--scene", choices=SCENE_IDS, action="append", dest="scenes")
    args = parser.parse_args(argv)
    if not args.engine.is_file():
        parser.error(f"Build the native engine first or specify --engine. Missing {args.engine}")
    binary = args.engine.resolve()
    reports = []
    for scene in args.scenes or SCENE_IDS:
        project = load_scene(scene, size=args.size)
        with Session(binary) as session:
            start = time.perf_counter()
            final = session.run(project)
            elapsed = time.perf_counter() - start
            metrics = CHECKS[scene](session, project)
        reports.append({
            "scene": scene, "size": args.size, "pitch_m": project["recipe"]["pitch"],
            "cycles": final["cycle"], "cold_seconds": round(elapsed, 3), **metrics,
        })
    print(json.dumps(reports, indent=2))


if __name__ == "__main__":
    main()
