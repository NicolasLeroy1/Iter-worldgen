import math
import unittest

from studio.engine import native_binary
from studio.regions.road_study import measure_road
from studio.regions.tools import tool_project
from studio.scene_checks import Session
from studio.settlement_mesh import Ground


class HillsideGrading(unittest.TestCase):
    def test_valley_road_cuts_a_level_track_and_preserves_its_profile_on_replay(self):
        project, start, end = tool_project("road", 129)
        with Session(native_binary()) as engine:
            initial = engine.run(project, start)
            first = engine.run(project, start+1)
            final = engine.run(project, end)
            engine.run(project, start+2)
            repeated = engine.run(project, end)

        self.assertEqual(final["settlements"], repeated["settlements"])
        self.assertEqual(final.get("terrain_detail"), repeated.get("terrain_detail"))
        self.assertEqual(final["elevation"], repeated["elevation"])
        self.assertEqual(final["budgets"], repeated["budgets"])
        road, transect = measure_road([initial, final])
        self.assertIsNotNone(transect)
        self.assertGreater(road["moved_m3"], first["budgets"][-1]["moved_m3"])
        self.assertLess(abs(final["budgets"][-1]["balance_m3"]), .1)
        self.assertLessEqual(road["max_grade_pct"], 16.001)
        self.assertLess(road["final_cross_rise_m"], road["initial_cross_rise_m"]*.5)
        spans = [r for r in final["settlements"]["routes"] if r["id"].startswith("road/")]
        self.assertTrue(all(r["grading"]["ready"] and r["stage"]==2 for r in spans))
        project["recipe"]["passes"][-1].update(max_road_grade_pct=8, cycles=40)
        with Session(native_binary()) as engine:
            gentler = engine.run(project, -1)
        alternative, _ = measure_road([initial,gentler])
        self.assertGreater(alternative["length_m"], road["length_m"])
        self.assertLessEqual(alternative["max_grade_pct"], 8.001)

    def test_completed_floors_and_crop_benches_exist_in_the_voxel_terrain(self):
        for tool in ("town", "farm"):
            with self.subTest(tool=tool):
                project, start, end = tool_project(tool, 129)
                with Session(native_binary()) as engine:
                    before = Ground(engine.run(project, start))
                    middle = engine.run(project, (start + end) // 2)
                    final = engine.run(project, end)
                after = Ground(final)
                budget = final["budgets"][-1]
                self.assertGreater(budget["moved_m3"], middle["budgets"][-1]["moved_m3"])
                self.assertLess(abs(budget["balance_m3"]), 0.1)
                plots = [s for s in final["settlements"]["structures"] if s["stage"] == 2
                         and (tool == "town" or s["kind"] == "field")]
                self.assertGreaterEqual(len(plots), 2)
                levels, changes = [], []
                for plot in plots:
                    angle = math.radians(plot["bearing"])
                    targets = plot["grading"]["targets"]
                    self.assertTrue(plot["grading"]["ready"])
                    for band, level in enumerate(targets):
                        across = ((band + .5) / len(targets) - .5) * plot["width_m"]
                        for fraction in (-.22, 0, .22):
                            along = fraction * plot["length_m"]
                            x = plot["x"] + across * math.cos(angle) + along * math.sin(angle)
                            z = plot["z"] + across * math.sin(angle) - along * math.cos(angle)
                            floor = after.native(x, z)
                            self.assertAlmostEqual(floor, level, delta=.10, msg=plot["id"])
                            changes.append(floor - before.native(x, z))
                    levels.extend(targets)
                self.assertGreater(max(levels) - min(levels), 1)
                self.assertLess(min(changes), -.10)
                self.assertGreater(max(changes), .10)
                if tool == "farm":
                    self.assertTrue(any(len(s["grading"]["targets"]) > 1 for s in plots))
