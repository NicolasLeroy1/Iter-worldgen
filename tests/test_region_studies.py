import json
from pathlib import Path
import tempfile
import unittest

from PIL import Image

from studio.regions import REGIONS
from studio.regions.tools import TOOL_CASES, tool_project
from studio.engine import native_binary
from studio.scene_checks import Session
from studio.scenes import load_scene
from studio.settlement_mesh import Ground
from studio.survey import floats
from studio.verify_regions import main


class VisualStudies(unittest.TestCase):
    def test_high_pass_opens_a_supported_road_before_the_rockfall(self):
        project = load_scene("high-pass", size=513)
        with Session(native_binary()) as engine:
            opening = engine.run(project, project["view"]["bookmarks"][-2]["cycle"])
            rockfall = engine.run(project)
        road, = (r for r in opening["settlements"]["routes"] if r["id"].startswith("road/"))
        self.assertEqual((road["stage"],road["grading"]["ready"],road["damage"]), (2,True,0.))
        damaged = next(r for r in rockfall["settlements"]["routes"] if r["id"]==road["id"])
        self.assertGreater(damaged["damage"],.5)

    def test_fen_road_has_two_supported_approaches_before_the_flood(self):
        project = load_scene("lantern-fen", size=513)
        with Session(native_binary()) as engine:
            survey = engine.run(project, project["view"]["bookmarks"][1]["cycle"])
        ground = Ground(survey)
        spans = [r for r in survey["settlements"]["routes"] if r["id"].startswith("road/")]
        self.assertEqual([r["kind"] for r in spans], ["road","bridge","road"])
        self.assertTrue(all(r["stage"]==2 and r["damage"]==0 for r in spans))
        for approach in (spans[0],spans[-1]):
            self.assertTrue(approach["grading"]["ready"])
            for x,y,z in approach["points"][1:-1]:
                self.assertAlmostEqual(ground.native(x,z), y-.12, delta=.25)

    def test_tool_cases_each_exercise_one_named_primitive(self):
        for kind in TOOL_CASES:
            with self.subTest(kind=kind):
                project, start, end = tool_project(kind, 129)
                *preparation, gesture = project["recipe"]["passes"]
                self.assertEqual(start, sum(p["cycles"] for p in preparation))
                self.assertEqual((gesture["kind"], end - start), (kind, gesture["cycles"]))
        self.assertGreaterEqual(len(REGIONS), 10)

    def test_artist_can_render_and_open_one_tool_benchmark(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp)
            self.assertEqual(main(["--tool", "karst", "--out", tmp]), 0)
            row, = json.loads((out / "timings.json").read_text())["studies"]
            self.assertEqual([s["label"] for s in row["stages"]], ["Before", "Midway", "After"])
            self.assertGreater(row["sim_seconds"], 0)
            self.assertGreater(row["render_seconds"], 0)
            self.assertIn(row["strip"], (out / "index.html").read_text())
            with Image.open(out / row["strip"]) as strip:
                strip.verify()

    def test_twinbank_joins_opposite_banks_before_damaging_the_same_bridge(self):
        project = load_scene("twinbank")
        first, second = project["view"]["bookmarks"][:2]
        with Session(native_binary()) as engine:
            west = engine.run(project, first["cycle"])["settlements"]
            both = engine.run(project, second["cycle"])["settlements"]
            winter = engine.run(project)["settlements"]
        self.assertEqual(len(west["centres"]), 1)
        self.assertEqual(len(both["centres"]), 2)
        bridge = next(r for r in both["routes"] if r["kind"] == "bridge")
        self.assertEqual((bridge["stage"],bridge["damage"]), (2,0))
        damaged = next(r for r in winter["routes"] if r["id"] == bridge["id"])
        self.assertGreater(damaged["damage"], .7)
        self.assertTrue({b["id"] for b in west["structures"]} <= {b["id"] for b in winter["structures"]})

    def test_city_wards_grow_connected_streets_and_completed_waterfront(self):
        project = load_scene("harbour-city")
        with Session(native_binary()) as engine:
            port = engine.run(project, project["view"]["bookmarks"][0]["cycle"])["settlements"]
            city = engine.run(project)["settlements"]
        self.assertTrue({"quay", "pier", "fishery", "storehouse"} <=
                        {b["kind"] for b in port["structures"] if b["stage"] == 2})
        self.assertEqual(len(city["centres"]), 5)
        self.assertGreaterEqual(sum(b["stage"] == 2 for b in city["structures"]), 65)
        centres = {c["id"] for c in city["centres"]}
        connected = {port["centres"][0]["id"]}
        edges = [(r["centre_id"], r["target_centre_id"]) for r in city["routes"]
                 if r.get("target_centre_id") and r["stage"] == 2]
        for _ in centres:
            for first, second in edges:
                if first in connected or second in connected:
                    connected.update((first, second))
        self.assertEqual(connected, centres)

    def test_chalk_refuge_reaches_a_dry_roofed_chamber_from_daylight(self):
        project = load_scene("chalk-sanctuary")
        with Session(native_binary()) as engine:
            survey = engine.run(project)
        refuge, = survey["settlements"]["structures"]
        path, = survey["settlements"]["routes"]
        self.assertEqual((refuge["kind"], refuge["stage"], refuge["accessible"]), ("refuge",2,True))
        self.assertEqual((path["kind"], path["centre_id"]), ("cave_path",refuge["centre_id"]))
        def sample(x, z):
            ox, oz = survey["origin"]
            return int((z-oz)//survey["pitch"])*survey["width"] + int((x-ox)//survey["pitch"])
        entrance_x, entrance_y, entrance_z = path["points"][0]
        self.assertLess(abs(floats(survey["elevation"])[sample(entrance_x,entrance_z)]-entrance_y), .6)
        room = sample(refuge["x"],refuge["z"])
        sections = iter(floats(survey["sections"]))
        self.assertTrue(any(cell == room and material == -1 and abs(lo-refuge["base_m"]) < .6 and
                            hi >= refuge["base_m"]+refuge["height_m"] and roof > hi
                            for cell,roof,lo,hi,material in zip(*[sections]*5)))

    def test_vines_follow_the_ash_benches_and_grain_fields_experience_different_floods(self):
        with Session(native_binary()) as engine:
            vineyard = engine.run(load_scene("ash-vineyard"))["settlements"]["structures"]
            mill = load_scene("millvale")
            before = engine.run(mill, mill["view"]["bookmarks"][-2]["cycle"])["settlements"]["structures"]
            after = engine.run(mill)["settlements"]["structures"]
        self.assertGreaterEqual(sum(b.get("crop",{}).get("kind") == "vine" for b in vineyard), 3)
        initial = {b["id"]:min(b["crop"]["health"]) for b in before if b.get("crop")}
        health = {b["id"]:sum(b["crop"]["health"])/5 for b in after if b.get("crop")}
        self.assertEqual(initial.keys(), health.keys())
        self.assertTrue(all(h == 1 for h in initial.values()))
        self.assertLess(min(health.values()), .4)
        self.assertGreater(max(health.values()), .9)
