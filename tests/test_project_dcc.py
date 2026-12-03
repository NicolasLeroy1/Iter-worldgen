import base64
import io
import json
import struct
import unittest
from zipfile import ZipFile
from collections import Counter
from unittest.mock import Mock

import numpy as np
import OpenEXR
from PIL import Image

from studio.art import capture, compose
from studio.dcc import export_terrain, import_heightmap, import_mask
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
            pack_project({"format": FORMAT, "revision": 99, "recipe": self.recipe})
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
    def test_mask_import_preserves_png_16_bit_linear_weights_and_orientation(self):
        source = np.zeros((17, 19), dtype=np.uint16)
        source[0, :3] = 128, 257, 32768
        source[-1, -1] = 65535
        data = io.BytesIO()
        Image.fromarray(source).save(data, format="PNG")
        weights = np.frombuffer(base64.b64decode(import_mask(data.getvalue(), "mask.png", 19, 17)), dtype="u1")
        self.assertEqual(list(weights[:3]), [0, 1, 128])
        self.assertEqual(weights[-1], 255)
        with self.assertRaisesRegex(ValueError, "match the terrain grid"):
            import_mask(data.getvalue(), "mask.png", 17, 19)

    def test_exr_mask_import_rejects_nonfinite_and_out_of_range_data(self):
        for value in (float("nan"), -0.01, 1.01):
            with self.subTest(value=value):
                source = np.full((17, 19), value, dtype=np.float32)
                data = io.BytesIO()
                with OpenEXR.File({}, {"Y": source}, num_threads=1) as image:
                    image.write(data)
                with self.assertRaisesRegex(ValueError, "finite values between 0 and 1"):
                    import_mask(data.getvalue(), "mask.EXR", 19, 17)

    def test_stacked_water_mesh_uses_the_two_roofed_heads_and_world_registration(self):
        survey = dict(width=2, height=2, pitch=8, origin=[10001, -20002],
                      elevation=encoded([20]*4), cover=encoded([0]*16, "u1"), cave_water_m3=6,
                      water_detail=encoded([[3, 1, 2, 3, 4, 4, 4.5, 0],
                                            [3, 1, 2, 3, 4, 8, 9, 0],
                                            [0, 0, 0, 8, 8, 20, 21, 1]]))
        with ZipFile(io.BytesIO(export_terrain(survey, ["rock"]))) as archive:
            asset = json.loads(archive.read("manifest.json"))["cave_water"]
            self.assertEqual(asset["volume_m3"], 6)
            data = archive.read(asset["file"])
            length = struct.unpack_from("<I", data, 12)[0]
            geometry = json.loads(data[20:20+length])
            self.assertEqual(geometry["nodes"][0]["translation"], [10001, 0, -20002])
            vertices = np.frombuffer(data, dtype="<f4", count=24, offset=28+length).reshape(-1, 3)
            self.assertEqual(set(vertices[:, 1]), {4.5, 9})
            self.assertEqual(set(vertices[:, 0]), {9, 11})
            self.assertEqual(set(vertices[:, 2]), {10, 12})

    def test_registered_vegetation_and_ground_layers(self):
        from studio.plant_meshes import plant_meshes
        shapes = plant_meshes()
        self.assertEqual(len(shapes), 36)
        for mesh in shapes.values():
            self.assertEqual(len(mesh) % 3, 0)
            self.assertTrue(np.isfinite(mesh).all())
            self.assertAlmostEqual(mesh[:, 1].max(), 1)
            self.assertAlmostEqual(np.linalg.norm(mesh[:, (0, 2)], axis=1).max(), 1, places=5)
            np.testing.assert_allclose(np.linalg.norm(mesh[:, 3:6], axis=1), 1, atol=1e-6)
        stem = dict(cell=1, species="tree", variant=0, stage=2, bearing=90, radius=8, height=28)
        plants = [dict(stem, id="15,3/12/0"), dict(stem, cell=3), dict(stem, cell=2, species="mushroom", stage=0, form="shelves")]
        survey = dict(width=2, height=2, pitch=4, origin=[100000, 220000], plants=plants,
                      elevation=encoded([4, 5, 6, 8]), cover=encoded([0]*16, "u1"),
                      herbs=encoded([1, 0.5, 0, 0.25]), flowers=encoded([.5,.25,0,0]), beach_sand=encoded([0.75, 0, 0, 0]))
        with ZipFile(io.BytesIO(export_terrain(survey, ["rock"], cave_geometry=False))) as archive:
            manifest = json.loads(archive.read("manifest.json"))
            self.assertEqual(manifest["vegetation"]["instances"], 3)
            np.testing.assert_array_equal(read_exr(archive.read("herb-cover.exr")), [[1, .5], [0, .25]])
            np.testing.assert_array_equal(read_exr(archive.read("flower-cover.exr")), [[.5,.25], [0,0]])
            np.testing.assert_array_equal(read_exr(archive.read("beach-sand.exr")), [[.75, 0], [0, 0]])
            glb = archive.read("vegetation.glb")
        self.assertEqual(struct.unpack_from("<4sII", glb), (b"glTF", 2, len(glb)))
        length = struct.unpack_from("<I", glb, 12)[0]
        doc = json.loads(glb[20:20+length])
        tree, duplicate, mushroom, root = doc["nodes"]
        self.assertEqual(root["translation"], [100000, 0, 220000])
        self.assertEqual(tree["translation"], [6, 5, 2])
        self.assertEqual(tree["scale"], [8, 28, 8])
        self.assertEqual(tree["extras"]["iwg_id"], "15,3/12/0")
        self.assertEqual(tree["name"], "tree 15,3-12-0")
        self.assertEqual(tree["mesh"], duplicate["mesh"])
        self.assertNotEqual(tree["mesh"], mushroom["mesh"])
        self.assertEqual(doc["meshes"][mushroom["mesh"]]["name"], "mushroom0-0-shelves")

    def test_export_checks_for_cancellation_during_work(self):
        survey = {"width": 1, "height": 1, "pitch": 3, "origin": [0, 0],
                  "elevation": encoded([1]), "cover": encoded([0, 0, 0, 0], "u1")}
        check_cancel = Mock(side_effect=(None, RuntimeError("cancelled")))
        with self.assertRaisesRegex(RuntimeError, "cancelled"):
            export_terrain(survey, ["rock"], check_cancel=check_cancel)

    def test_refined_sill_and_lintel_form_a_closed_mesh_at_coarse_fine_seams(self):
        from studio.dcc import _terrain_mesh
        # A metre-wide strip across three 8 m parents, a 3 m opening with a
        # 1 m sill, and a nearby small excavation have independent contact planes.
        records=[]
        for row in range(3):
            strip=[(0,8,[])] if row != 1 else [(0,2,[]),(2,5,[(1,6)]),(5,8,[])]
            for a,b,gaps in strip:
                records.extend([row*3+1,3.5,a,4.5,b,10,len(gaps)])
                for gap in gaps:
                    records.extend(gap)
        records.extend([0,2,1.25,2.5,1.75,-1,0])
        survey=dict(width=3,height=3,pitch=8,origin=[1200000.25,-3200000.5],floor=-5,
                    terrain_detail=encoded(records))
        glb,base=_terrain_mesh(survey,np.zeros(9),lambda:None)
        n=struct.unpack_from("<I",glb,12)[0]
        doc=json.loads(glb[20:20+n])
        self.assertEqual(doc["nodes"][0]["translation"],[1200000.25,0,-3200000.5])
        data=glb[28+n:]
        offset=doc["bufferViews"][1]["byteOffset"]
        vertices=np.frombuffer(data,"<f4",count=offset//4).reshape(-1,3)
        views=doc["bufferViews"]
        faces=np.frombuffer(data,"<u4",count=views[1]["byteLength"]//4,offset=offset).reshape(-1,3)
        uv=np.frombuffer(data,"<f4",count=views[2]["byteLength"]//4,offset=views[2]["byteOffset"]).reshape(-1,2)
        np.testing.assert_allclose(uv,vertices[:,[0,2]]/24)
        triangles=vertices[faces]
        edges=Counter((a,b) for face in faces for a,b in zip(face,np.roll(face,-1)))
        self.assertTrue(all(n==1 and edges[b,a]==1 for (a,b),n in edges.items()))
        normal=np.cross(triangles[:,1]-triangles[:,0],triangles[:,2]-triangles[:,0])
        self.assertTrue((np.linalg.norm(normal,axis=1)>0).all())
        volume=(triangles[:,0]*normal).sum()/6
        self.assertAlmostEqual(volume, -base*24**2 + 24*10 - 3*5 - .25,places=3)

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
        position, indices, coords = document["bufferViews"][:3]
        vertices = np.frombuffer(data, dtype="<f4", count=position["byteLength"] // 4).reshape(-1, 3)
        faces = np.frombuffer(data, dtype="<u4", count=indices["byteLength"] // 4, offset=indices["byteOffset"]).reshape(-1, 3)
        uv = np.frombuffer(data, dtype="<f4", count=coords["byteLength"] // 4, offset=coords["byteOffset"]).reshape(-1, 2)
        np.testing.assert_allclose(uv, (vertices[:, [0,2]] - [-15,20]) / [20,15])
        self.assertEqual(document["meshes"][0]["primitives"][0]["attributes"]["TEXCOORD_0"], 2)
        triangles = vertices[faces]
        np.testing.assert_array_equal(vertices.min(axis=0), [-15, -15, 20])
        np.testing.assert_array_equal(vertices.max(axis=0), [5, 6.25, 35])
        crosses = np.cross(triangles[:, 1] - triangles[:, 0], triangles[:, 2] - triangles[:, 0])
        self.assertTrue((np.linalg.norm(crosses, axis=1) > 0).all())
        edges = Counter((int(a), int(b)) for face in faces for a, b in zip(face, np.roll(face, -1)))
        self.assertTrue(all(count == 1 and edges[b, a] == 1 for (a, b), count in edges.items()))
        signed_volume = (triangles[:, 0] * crosses).sum() / 6
        expected_volume = ((surface + 15).sum() - 2 * 3) * pitch ** 2
        self.assertAlmostEqual(signed_volume, expected_volume)
        self.assertTrue((triangles[:, :, 1] == -2).all(axis=1).any())
        self.assertTrue((triangles[:, :, 1] == 1).all(axis=1).any())
        shared_wall = (triangles[:, :, 0] == -5).all(axis=1) & ((triangles[:, :, 1] >= -2) & (triangles[:, :, 1] <= 1)).all(axis=1)
        self.assertFalse(shared_wall.any())
        with ZipFile(io.BytesIO(export_terrain(survey, ["rock", "clay"], cave_geometry=False))) as archive:
            self.assertNotIn("terrain.glb", archive.namelist())


if __name__ == "__main__":
    unittest.main()
