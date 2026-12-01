import base64
import io
import json
import struct
import unittest
from zipfile import ZipFile
from unittest.mock import Mock

import numpy as np
import OpenEXR
from PIL import Image

from studio.art import capture, compose
from studio.dcc import export_terrain, import_heightmap
from studio.project import FORMAT, pack_project, unpack_project, validate_project


def encoded(pixels, dtype="<f4"):
    return base64.b64encode(np.asarray(pixels, dtype=dtype).tobytes()).decode("ascii")


def read_exr(data):
    with OpenEXR.File(io.BytesIO(data), num_threads=1) as image:
        return image.channels()["Y"].pixels.copy()


class ProjectFiles(unittest.TestCase):
    def setUp(self):
        self.recipe = {"model": "workbench", "revision": 1, "variation": 41,
                       "width": 19, "height": 17, "pitch": 4, "passes": []}

    def test_round_trip_binary_assets_and_view(self):
        grid = np.arange(19 * 17, dtype=np.float32)
        project = {"format": FORMAT, "revision": 1, "recipe": self.recipe,
                   "substrate": {"origin": [-31, -59], "elevation": encoded(grid)},
                   "events": [{"id": "cut", "kind": "excavate", "cycle": 2}],
                   "strokes": [{"id": "oak", "at": 0, "process": {"kind": "roots", "cycles": 2,
                                "strength": 1.5, "x": 4, "z": 8, "bearing": 30, "radius": 40}}],
                   "masks": {"protection": encoded(grid % 2, "u1"), "influence": encoded(grid % 256, "u1")},
                   "view": {"cycles": 2, "focus": -1, "layer": "water"}}
        data = pack_project(project)
        with ZipFile(io.BytesIO(data)) as archive:
            self.assertEqual(set(archive.namelist()), {"project.json", "assets/elevation.f32", "assets/protection.u8", "assets/influence.u8"})
            self.assertEqual(archive.read("assets/elevation.f32"), grid.astype("<f4").tobytes())
        self.assertEqual(unpack_project(data), project)

    def test_legacy_recipe_and_motif(self):
        self.assertEqual(unpack_project(json.dumps({"recipe": self.recipe}).encode())["recipe"], self.recipe)
        recipe = compose("broken-ford")
        motif = capture(recipe["passes"], recipe["title"], recipe["event"], recipe["trace"])
        self.assertEqual(unpack_project(json.dumps(motif).encode())["recipe"], compose(motif))

    def test_rejects_incompatible_revision_and_asset_shapes(self):
        project = {"format": FORMAT, "revision": 1, "recipe": self.recipe, "masks": {"influence": "AAAA"}}
        with self.assertRaisesRegex(ValueError, "match the terrain grid"):
            validate_project(project)
        with self.assertRaisesRegex(ValueError, "revision"):
            pack_project({"format": FORMAT, "revision": 2, "recipe": self.recipe})
        project.pop("masks")
        grid = np.zeros(19 * 17, dtype=np.float32)
        grid[-1] = np.inf
        project["substrate"] = {"elevation": encoded(grid)}
        with self.assertRaisesRegex(ValueError, "finite"):
            pack_project(project)
        grid[-1] = -32769
        project["substrate"]["elevation"] = encoded(grid)
        with self.assertRaisesRegex(ValueError, "±32768"):
            pack_project(project)

    def test_substrate_default_origin_and_explicit_origin_bounds(self):
        grid = np.zeros(19 * 17, dtype=np.float32)
        project = {"format": FORMAT, "revision": 1, "recipe": self.recipe,
                   "substrate": {"elevation": encoded(grid)}}
        self.assertEqual(unpack_project(pack_project(project)), project)
        project["substrate"]["origin"] = None
        self.assertEqual(unpack_project(pack_project(project)), project)
        project["substrate"]["origin"] = [0, 10_000_001]
        with self.assertRaisesRegex(ValueError, "origin"):
            pack_project(project)

    def test_rejects_unexpected_archive_entries(self):
        data = io.BytesIO()
        with ZipFile(data, "w") as archive:
            archive.writestr("project.json", json.dumps({"format": FORMAT, "revision": 1, "recipe": self.recipe}))
            archive.writestr("../outside", "unexpected")
        with self.assertRaisesRegex(ValueError, "Unexpected"):
            unpack_project(data.getvalue())


class Heightmaps(unittest.TestCase):
    def test_png_16_bit_and_explicit_range(self):
        pixels = np.zeros((17, 19), dtype=np.uint16)
        pixels[0, 0], pixels[0, 1], pixels[-1, -1] = 0, 32768, 65535
        data = io.BytesIO()
        Image.fromarray(pixels).save(data, format="PNG")
        result = import_heightmap(data.getvalue(), "relief.png", 4, -12, 118)
        self.assertEqual((result["width"], result["height"], result["origin"]), (19, 17, [-38, -34]))
        fields = np.frombuffer(base64.b64decode(result["elevation"]), dtype="<f4").reshape(17, 19)
        self.assertEqual((fields[0, 0], fields[-1, -1]), (-12, 118))
        self.assertAlmostEqual(fields[0, 1], -12 + 130 * 32768 / 65535, places=5)
        with self.assertRaisesRegex(ValueError, "minimum and maximum"):
            import_heightmap(data.getvalue(), "relief.png", 4)
        import_heightmap(data.getvalue(), "relief.png", 4, -32768, 32768)
        with self.assertRaisesRegex(ValueError, "±32768"):
            import_heightmap(data.getvalue(), "relief.png", 4, -12, 32769)

    def test_exr_grayscale_rgb_transports_signed_metres(self):
        source = (np.arange(19 * 17, dtype="float32") / 8 - 21.75).reshape(17, 19)
        data = io.BytesIO()
        with OpenEXR.File({"compression": OpenEXR.PIZ_COMPRESSION}, {c: source for c in "RGB"}, num_threads=1) as image:
            image.write(data)
        result = import_heightmap(data.getvalue(), "relief.EXR", 2.5)
        self.assertEqual(result["elevation"], encoded(source))
        self.assertEqual(result["origin"], [-23.75, -21.25])


class DCCExport(unittest.TestCase):
    def test_export_checks_for_cancellation_during_work(self):
        survey = {"width": 1, "height": 1, "pitch": 3, "origin": [0, 0],
                  "elevation": encoded([1]), "cover": encoded([0, 0, 0, 0], "u1")}
        check_cancel = Mock(side_effect=(None, RuntimeError("cancelled")))
        with self.assertRaisesRegex(RuntimeError, "cancelled"):
            export_terrain(survey, ["rock"], check_cancel=check_cancel)

    def test_registered_layers_signed_values_and_cavity_topology(self):
        width, height, pitch = 4, 3, 5
        surface = np.full((height, width), 5, dtype=np.float32)
        surface[0, 0], surface[-1, -1] = -3, 6.25
        water = np.arange(width * height, dtype=np.float32).reshape(height, width) / 8
        delta = water - 0.5
        cover = np.zeros((height, width, 4), dtype=np.uint8)
        cover[0, 1, 1] = 1
        survey = {"model": "workbench", "width": width, "height": height, "pitch": pitch, "origin": [-15, 20],
                  "floor": -15, "elevation": encoded(surface), "water": encoded(water), "delta": encoded(delta),
                  "roots": encoded(water / 2), "mycelium": encoded(water / 5),
                  "sculpt": encoded(-delta), "cover": encoded(cover, "u1"), "cycle": 12, "comparison_start": 4,
                  "sections": encoded([[5, 5, -2, 1, -1], [6, 5, -2, 1, -1]]), "engine_backend": "cpu"}
        data = export_terrain(survey, ["rock", "clay"])
        with ZipFile(io.BytesIO(data)) as archive:
            manifest = json.loads(archive.read("manifest.json"))
            self.assertEqual((manifest["origin_xz_m"], manifest["cycle"], manifest["comparison_start"]), ([-15, 20], 12, 4))
            self.assertEqual(manifest["mesh"]["base_elevation_m"], -15)
            layers = {layer["file"]: layer for layer in manifest["layers"]}
            for name in ("root-thickness.exr", "mycelium-thickness.exr"):
                self.assertEqual(layers[name]["units"], "m")
            for name, pixels in (("height.exr", surface), ("water-depth.exr", water), ("change.exr", delta),
                                 ("root-thickness.exr", water / 2), ("mycelium-thickness.exr", water / 5),
                                 ("soil-id.exr", cover[:, :, 1]), ("materials/01.exr", cover[:, :, 1] == 1)):
                np.testing.assert_array_equal(read_exr(archive.read(name)), pixels)
            glb = archive.read("terrain.glb")
        self.assertEqual(struct.unpack_from("<4sII", glb), (b"glTF", 2, len(glb)))
        json_length, kind = struct.unpack_from("<I4s", glb, 12)
        self.assertEqual(kind, b"JSON")
        document = json.loads(glb[20:20 + json_length])
        data = glb[28 + json_length:]
        position, normal, indices = document["bufferViews"]
        vertices = np.frombuffer(data, dtype="<f4", count=position["byteLength"] // 4).reshape(-1, 3)
        normals = np.frombuffer(data, dtype="<f4", count=normal["byteLength"] // 4, offset=normal["byteOffset"]).reshape(-1, 3)
        faces = np.frombuffer(data, dtype="<u4", offset=indices["byteOffset"]).reshape(-1, 3)
        triangles = vertices[faces]
        np.testing.assert_array_equal(vertices.min(axis=0), [-15, -15, 20])
        np.testing.assert_array_equal(vertices.max(axis=0), [5, 6.25, 35])
        crosses = np.cross(triangles[:, 1] - triangles[:, 0], triangles[:, 2] - triangles[:, 0])
        self.assertTrue(((crosses * normals[faces[:, 0]]).sum(axis=1) > 0).all())
        self.assertTrue((triangles[:, :, 1] == -2).all(axis=1).any())
        self.assertTrue((triangles[:, :, 1] == 1).all(axis=1).any())
        shared_wall = (triangles[:, :, 0] == -5).all(axis=1) & ((triangles[:, :, 1] >= -2) & (triangles[:, :, 1] <= 1)).all(axis=1)
        self.assertFalse(shared_wall.any())
        with ZipFile(io.BytesIO(export_terrain(survey, ["rock", "clay"], cave_geometry=False))) as archive:
            self.assertNotIn("terrain.glb", archive.namelist())


if __name__ == "__main__":
    unittest.main()
