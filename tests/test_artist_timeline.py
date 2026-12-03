import unittest

from studio.art import capture, compose
from studio.project import pack_project, unpack_project


class TimelineArchiveTests(unittest.TestCase):
    def test_project_and_reusable_motif_keep_operation_visibility(self):
        tree = dict(kind="giant_tree", muted=True, root_axes=5, cycles=10, strength=3, x=0, z=0,
                    radius=80, bearing=14)
        rain = dict(kind="rain", muted=True, x=2, z=8, radius=80, strength=2, bearing=18)
        project = dict(format="iter-worldgen-project", revision=1,
                       recipe=dict(model="workbench", revision=1, variation=29, width=17, height=17, pitch=8,
                                   passes=[tree], events=[rain]),
                       events=[dict(rain, cycle=2, id="storm")],
                       strokes=[dict(id="grove", at=4, process=tree)],
                       view=dict(cycles=9))
        self.assertEqual(unpack_project(pack_project(project)), project)
        motif = capture([tree], "Grove", "Planting", "Rising roots", radius=120)
        placed, = compose(motif, x=400, z=800)["passes"]
        self.assertIs(placed["muted"], True)
        self.assertEqual((placed["x"], placed["z"], placed["root_axes"], placed["cycles"]), (400, 800, 5, 10))
        motif["steps"][0]["muted"] = 1
        with self.assertRaisesRegex(ValueError, "boolean"):
            compose(motif)
