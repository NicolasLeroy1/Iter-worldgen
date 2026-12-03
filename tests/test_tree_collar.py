import base64
import json
import struct
import unittest

import numpy as np

from studio.dcc import _plant_glb
from studio.engine import Host
from studio.scenes import load_scene
from studio.tree_mesh import mesh


class TreeCollar(unittest.TestCase):
    def test_basal_mesh_uses_the_measured_collar_and_renders_in_physical_metres(self):
        rows = np.array([[0, 0, 0, 0, 7, 0, 0], [0, 0, 10, 0, 2, 0, 0]], dtype="<f4")
        plant = dict(radius=20, height=10, joints=base64.b64encode(rows.tobytes()).decode())
        vertices = mesh(plant)
        metres = vertices[:, :3] * [20, 10, 20]
        for ring, radius in [(metres[metres[:, 1] < 0], 7), (metres[metres[:, 1] == 10], 2)]:
            distances = np.linalg.norm(ring[:, (0, 2)], axis=1)
            self.assertGreater(distances.min(), 0.85 * radius)
            self.assertLess(distances.max(), 1.15 * radius)

    def test_world_tree_has_a_continuous_trunk_and_matching_dcc_mesh(self):
        survey = Host().fields(load_scene("world-tree"), cycles=44)
        plant = next(plant for plant in survey["plants"] if "joints" in plant)
        rows = np.frombuffer(base64.b64decode(plant["joints"]), "<f4").reshape(-1, 7)
        stem = rows[rows[:, 6] == 0]
        self.assertGreaterEqual(len(stem), 4)
        self.assertTrue(np.all(np.diff(stem[:4, 4]) <= 0))
        self.assertEqual(plant["descending_axes"], 6)
        self.assertGreater(plant["root_depth"], 1000)

        vertices = mesh(plant)
        self.assertTrue(np.isfinite(vertices).all())
        np.testing.assert_allclose(np.linalg.norm(vertices[:, 3:6], axis=1), 1, atol=1e-6)
        elevation = np.frombuffer(base64.b64decode(survey["elevation"]), "<f4")
        glb = _plant_glb(dict(survey, plants=[plant]), elevation, lambda: None)
        json_length = struct.unpack_from("<I", glb, 12)[0]
        doc = json.loads(glb[20:20 + json_length])
        node = doc["nodes"][0]
        self.assertEqual(node["extras"]["iwg_id"], plant["id"])
        self.assertEqual(node["scale"], [plant["radius"], plant["height"], plant["radius"]])
        data = glb[28 + json_length:]
        v_view, i_view = doc["bufferViews"][:2]
        indexed_verts = np.frombuffer(data, "<f4", count=v_view["byteLength"] // 4, offset=v_view["byteOffset"]).reshape(-1, 9)
        indices = np.frombuffer(data, "<u4", count=i_view["byteLength"] // 4, offset=i_view["byteOffset"])
        reconstructed = indexed_verts[indices]
        np.testing.assert_allclose(reconstructed[:, :6], vertices[:, :6], atol=1e-6)
        linear_expected = np.where(vertices[:, 6:] <= .04045, vertices[:, 6:] / 12.92, ((vertices[:, 6:] + .055) / 1.055) ** 2.4)
        np.testing.assert_allclose(reconstructed[:, 6:], linear_expected, atol=1e-6)
