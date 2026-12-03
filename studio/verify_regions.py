"""Render simple toolbox studies and regional art references for visual review."""

import argparse
from io import BytesIO
from itertools import accumulate
import json
import math
from pathlib import Path
import platform
import sys
from time import perf_counter

from PIL import Image, ImageDraw

from .engine import PACKAGE, native_binary
from .project import pack_project
from .regions import REGIONS, region_scene
from .regions.tools import TOOL_CASES, tool_project
from .scene_checks import Session
from .scenes import GRID_SIZES, load_scene
from .survey import _SurveyRoof, framed_section_series, plate_series, section_series
from .regions.road_study import longitudinal_profiles, measure_road
from .visual_review import write_review


_TOOL_REFERENCES = {
    "convergence": "high-pass", "rift": "crystal-delving", "roots": "crownwell",
    "mycelium": "lantern-fen", "giant_tree": "crownwell", "giant_mushroom": "lantern-fen",
    "forest": "coppice-border", "herbs": "saint-orras-isle", "beach": "salt-haven",
    "talus": "high-pass", "vent": "saint-orras-isle", "wind": "dune-pilgrimage",
    "flood": "millvale", "karst": "chalk-sanctuary", "resonance": "dragon-caldera",
    "building": "high-pass", "town": "twinbank", "road": "twinbank", "ruin": "twinbank",
    "farm": "millvale", "port": "salt-haven", "dune": "dune-pilgrimage",
    "crystal": "crystal-delving", "succession": "coppice-border",
}


def _painting(study):
    return {"concept": str(PACKAGE / "lab" / study["concept"].lstrip("/")), "panel": study["panel"]}


def _study(group, key, size):
    if group == "tool":
        case = TOOL_CASES[key]
        project, start, end = tool_project(key, size)
        intermediate = (start + (end-start)//3, "Roadworks") if key=="road" else (start + (end-start)//2, "Midway")
        stages = [(start, "Before"), intermediate, (end, "After")]
        info = dict(title=case["title"], prompt=case["prompt"], context=case["setup"],
                    view={"section":"Rock section","grading":"Terrain and earthworks"}.get(case["view"],"Terrain"))
        if key in _TOOL_REFERENCES:
            info.update(_painting(region_scene(_TOOL_REFERENCES[key])["study"]))
        return project, stages, info

    scene = region_scene(key)
    project = load_scene(key, size=size)
    operations = project["recipe"]["passes"]
    ends = accumulate(p["cycles"] for p in operations)
    stages = [(0, "Starting ground"), *((end, p["chapter"]) for end, p in zip(ends, operations))]
    study = scene["study"]
    return project, stages, dict(title=scene["title"], prompt=study["question"], context=scene["description"],
                                 view={"chalk-sanctuary":"Rock section","crystal-delving":"Terrain and rock section"}.get(key,"Terrain"),
                                 **_painting(study))


def _settlement_bounds(frames, include_route, include_canopy):
    features = frames[-1].get("settlements", {})
    points = []
    for lot in features.get("structures", ()):
        r = (lot["width_m"]**2 + lot["length_m"]**2)**0.5 / 2
        points.extend([(lot["x"]-r,lot["z"]-r), (lot["x"]+r,lot["z"]+r)])
    for route in features.get("routes", ()):
        if include_route or route["kind"] == "bridge":
            points.extend((x,z) for x,_,z in route["points"])
    if not points:
        return None
    if include_canopy:
        frame = frames[-1]
        ox, oz = frame["origin"]
        pitch = frame["pitch"]
        for plant in frame.get("plants", ()):
            if plant["height"] >= 40:
                row, col = divmod(plant["cell"],frame["width"])
                dx,dz = plant.get("offset_m",(0,0))
                points.append((ox+(col+0.5)*pitch+dx,oz+(row+0.5)*pitch+dz))
    xs, zs = zip(*points)
    pad = max(10,frames[0]["pitch"]*1.1)
    return min(xs)-pad,min(zs)-pad,max(xs)+pad,max(zs)+pad


def _berth_detail(frames):
    features = frames[-1].get("settlements", {})
    berths = features.get("berths", ())
    if not berths:
        return None
    # Keep one identifiable mooring in view before construction and after a storm.
    berth = max(berths,key=lambda b:b["draft_m"])
    pier = next(s for s in features["structures"] if s["id"]==berth["pier_id"])
    half = max(22.,0.75*pier["length_m"],1.75*frames[-1]["pitch"])
    return (pier["x"]-half,pier["z"]-half,pier["x"]+half,pier["z"]+half)


def _earthworks_transect(frames, bounds):
    """Compare one cultivated parcel or a street frontage at readable metre scale."""
    import numpy as np
    lots = frames[-1].get("settlements",{}).get("structures",())
    if not lots or not bounds:
        return None
    first, *later = [_SurveyRoof(f) for f in frames]
    xmin = max(bounds[0], first.ox)
    xmax = min(bounds[2], first.ox+first.width*first.pitch)
    fields = [s for s in lots if s["kind"]=="field"]
    def candidate(s):
        x,z = s["x"],s["z"]
        if fields:
            # At the parcel centreline the east/west span stops at whichever
            # rotated rectangle edge it reaches first. Leave both shoulders visible.
            a = math.radians(s["bearing"])
            span = min(s["width_m"]/max(1e-8,abs(math.cos(a))),
                       s["length_m"]/max(1e-8,abs(math.sin(a))))
            half = span/2 + max(first.pitch*.6, span*.4)
        else:
            half = (xmax-xmin)*.30
        west,east = max(xmin,x-half),min(xmax,x+half)
        xs = np.linspace(west,east,512,endpoint=False)
        initial = first(xs,z)
        # Favour a line with measurable ground work in the intermediate frame.
        score = sum(float(np.mean(abs(roof(xs,z)-initial))) for roof in later)
        bands = len((s.get("grading") or {}).get("targets",()))
        return (min(2,bands) if fields else 0,score), (z,(west,east))
    return max(map(candidate, fields or lots),key=lambda entry:entry[0])[1]


def _render_strip(frames, stages, view, path, group="tool", key=None, road_transect=None):
    bookmarks = []
    bounds = _settlement_bounds(frames,
                                include_route=key in ("road","high-pass","dune-pilgrimage","lantern-fen"),
                                include_canopy=key in ("crownwell","lantern-fen"))
    if view == "Rock section":
        rows = [("Rock section",section_series(frames))]
        refuge = next((s for s in frames[-1].get("settlements",{}).get("structures",())
                       if s["kind"]=="refuge"),None)
        if refuge:
            x = refuge["x"]
            half = max(refuge["length_m"]*2.7,8.)
            ox = frames[-1]["origin"][0]
            xmax = ox+frames[-1]["pitch"]*frames[-1]["width"]
            base = refuge["base_m"]
            rows.append(("Refuge detail",section_series(frames,z=refuge["z"],
                        x_bounds=(max(ox,x-half),min(xmax,x+half)),
                        elevation_bounds=(base-2,base+refuge["height_m"]*2+2))))
    else:
        crop = bounds if group=="tool" else None
        grading = view=="Terrain and earthworks"
        transect = road_transect
        if grading and key!="road":
            transect = _earthworks_transect(frames,bounds)
        terrain_label = "Terrain  ·  dashed line marks the section" if transect else "Terrain"
        rows = [(terrain_label,plate_series(frames,bounds=crop,azimuth=-32 if grading else 35,
                                            exaggeration=1.0,native_ground=grading,transect=transect))]
        if transect:
            z,x_range = transect
            sections, framing = framed_section_series(frames,z=z,x_bounds=x_range,earthworks=True)
            rows.append(("Earthworks",sections))
            bookmarks = [dict(framing, name=label, cycle=cycle) for cycle,label in stages]
        if group=="tool" and key=="road":
            profiles=longitudinal_profiles(frames)
            if profiles:
                rows.append(("Road profile",profiles))
        if group=="region" and bounds:
            rows.append(("Settlement detail",plate_series(frames,bounds=bounds,exaggeration=1.0)))
        berth = _berth_detail(frames)
        if berth:
            rows.append(("Working berth",plate_series(frames,bounds=berth,exaggeration=1.0)))
        if view == "Terrain and rock section":
            rows.append(("Rock section",section_series(frames)))
    # Keep the original frame resolution available on click, including fine gills and rock openings.
    with Image.open(BytesIO(rows[0][1][0])) as first:
        width, height = first.size
    frame_height = height * len(rows)
    sheet = Image.new("RGB", (width * len(frames), frame_height + 32), "#f5f0e5")
    labels = ImageDraw.Draw(sheet)
    for i, (cycle, _) in enumerate(stages):
        for j,(name,pictures) in enumerate(rows):
            with Image.open(BytesIO(pictures[i])) as img:
                sheet.paste(img,(i*width,j*height))
            if len(rows)>1 and name not in ("Rock section","Earthworks","Road profile"):
                labels.text((i*width+15,j*height+8),name,fill="#323a30")
        labels.text((i * width + 15, frame_height + 8), f"Cycle {cycle}", fill="#323a30")
    sheet.save(path, quality=91)
    return bookmarks


def render_study(group, key, size, binary, directory, road_grade=None):
    project, stages, info = _study(group, key, size)
    if group=="tool" and key=="road" and road_grade is not None:
        project["recipe"]["passes"][-1]["max_road_grade_pct"] = road_grade
        info["context"] += f" The maximum road grade is {road_grade:g}%."
    row = dict(id=key, group=group, grid=size, pitch_m=project["recipe"]["pitch"], **info)
    start = perf_counter()
    with Session(binary) as session:
        frames = [session.run(project, stages[0][0])]
        row["setup_seconds"] = perf_counter() - start
        start = perf_counter()
        frames.extend(session.run(project, cycle) for cycle, _ in stages[1:])
        row["sim_seconds"] = perf_counter() - start
    for frame, (cycle, _) in zip(frames, stages, strict=True):
        if frame["cycle"] != cycle:
            raise ValueError(f"Requested cycle {cycle}, received {frame['cycle']}")
    row["stages"] = [dict(cycle=cycle, label=label) for cycle, label in stages]
    row["strip"] = f"{key}.webp"
    start = perf_counter()
    road_transect = None
    if group=="tool" and key=="road":
        row["road"], road_transect = measure_road(frames)
    bookmarks = _render_strip(frames, stages, row["view"], directory / row["strip"],group,key,road_transect)
    if bookmarks:
        project["view"]["bookmarks"] = bookmarks
    row["render_seconds"] = perf_counter() - start
    row["engine_version"] = frames[-1]["engine_version"]
    row["project_file"] = f"{key}.iwg"
    (directory / row["project_file"]).write_bytes(pack_project(project))
    return row


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tool", choices=TOOL_CASES, action="append", help="render one primitive (repeatable)")
    parser.add_argument("--region", choices=REGIONS, action="append", help="render a regional art brief (repeatable)")
    parser.add_argument("--all", action="store_true", help="include all tools and all regional compositions")
    parser.add_argument("--size", choices=GRID_SIZES, type=int, default=129, help="horizontal samples per side")
    parser.add_argument("--road-grade", type=float, metavar="PERCENT", help="set the valley road study’s maximum grade (1–40%%)")
    parser.add_argument("--out", "--plates", type=Path, help="directory for the offline board, strips and timings")
    parser.add_argument("--engine", type=Path, help="override the studio's native engine")
    parser.add_argument("--json", action="store_true", help="also print the benchmark data as JSON")
    args = parser.parse_args(argv)
    if args.all and (args.tool or args.region):
        parser.error("Choose --all or select individual tools and regions")
    if args.road_grade is not None and not 1 <= args.road_grade <= 40:
        parser.error("--road-grade must be between 1 and 40 percent")
    binary = args.engine.resolve() if args.engine else native_binary()
    if not binary.is_file():
        parser.error(f"Missing native engine at {binary}")

    tools = args.tool or (TOOL_CASES if args.all or not args.region else ())
    if args.road_grade is not None and not (args.tool or args.region or args.all):
        tools = ["road"]
    if args.road_grade is not None and "road" not in tools:
        parser.error("--road-grade applies to the road tool study")
    regions = REGIONS if args.all else (args.region or ())
    selected = [("tool", key) for key in dict.fromkeys(tools)] + [("region", key) for key in dict.fromkeys(regions)]
    batch = "all" if args.all else ("tools" if not (args.tool or args.region) else "selection")
    if len(selected) == 1:
        batch = selected[0][1]
    if args.road_grade is not None:
        batch += f"-grade-{args.road_grade:g}"
    directory = args.out or Path("output") / "visual-benchmarks" / f"{batch}-{args.size}"
    directory.mkdir(parents=True, exist_ok=True)
    rows = []
    for group, key in selected:
        try:
            row = render_study(group, key, args.size, binary, directory,args.road_grade)
        except (OSError, ValueError, RuntimeError, KeyError) as exc:
            case = TOOL_CASES[key] if group == "tool" else REGIONS[key]
            row = dict(group=group, id=key, title=case["title"], grid=args.size, error=str(exc))
        rows.append(row)
        if not args.json:
            result = row.get("error") or f"replay {row['sim_seconds']:.3f} s, render {row['render_seconds']:.3f} s"
            print(f"{key} — {result}", flush=True)

    index = write_review(directory, rows)
    report = {"system": platform.system(), "machine": platform.machine(), "python": platform.python_version(),
              "measurement": "Wall time for a fresh local project-stream worker per study. Setup includes the initial survey. "
                             "Replay includes subsequent native steps, survey transfer and decoding. Render includes WebP encoding.",
              "studies": [{k: v for k, v in row.items() if k != "concept"} for row in rows]}
    data = json.dumps(report, indent=2, ensure_ascii=False)
    (directory / "timings.json").write_text(data + "\n", encoding="utf-8")
    print(data if args.json else f"Visual review: {index}")
    return int(any("error" in row for row in rows))


if __name__ == "__main__":
    sys.exit(main())
