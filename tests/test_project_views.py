import copy
import unittest

from studio.project import pack_project, unpack_project

from tests.test_project_jobs import project


class ViewArchiveTests(unittest.TestCase):
    def setUp(self):
        self.map_view = dict(name="Estuary", mode="map", point=[-3, 5], cycle=4, layer="roots",
                             map=dict(zoom=12, center=[0, 3]))
        self.orbit = dict(name="Collar", mode="voxels", point=[-3, 5], cycle=8, layer="relief",
                          camera=dict(target=[4, 33, -2], yaw=1.1, tilt=-.22, distance=140),
                          tile=dict(center=[4, 35, -2], pitch=.125))
        section = dict(name="Refuge", mode="section", point=[-3, 5], cycle=4, layer="relief",
                       span_m=80, elevation_range=[45,62])
        self.doc = dict(project(), view=dict(bookmarks=[self.map_view, self.orbit, section]))

    def test_world_space_views_survive_exchange(self):
        self.assertEqual(unpack_project(pack_project(self.doc)), self.doc)

    def test_invalid_framing_is_rejected(self):
        for index, key, value in [(0, "name", "Collar"), (0, "map", {"zoom":0, "center":[0, 0]}),
                                  (1, "tile", {"pitch":-1, "center":[1, 2, 3]}),
                                  (1, "camera", dict(self.orbit["camera"], target=[0, None, 2])),
                                  (2, "span_m", 0)]:
            with self.subTest(key=key):
                doc = copy.deepcopy(self.doc)
                doc["view"]["bookmarks"][index][key] = value
                with self.assertRaises(ValueError):
                    pack_project(doc)
