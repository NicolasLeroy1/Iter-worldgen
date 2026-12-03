import base64
import gzip
import hashlib
import io
import json
import struct
import threading
import time
import unittest
from zipfile import ZipFile

import numpy as np
import OpenEXR

from studio.dcc import export_terrain
from studio.engine import Host
from studio.jobs import ProjectJobs
from studio.project import FORMAT, pack_project, unpack_project
from studio.survey import inspect


def _encoded(values, dtype="<f4"):
    return base64.b64encode(np.asarray(values, dtype=dtype).tobytes()).decode("ascii")


class OverhaulV2Tests(unittest.TestCase):
    def test_v2_archive_stores_voxel_bricks_in_assets_voxels_json(self):
        project = {
            "format": FORMAT,
            "revision": 2,
            "total_cycles": 6,
            "recipe": {
                "model": "workbench",
                "revision": 2,
                "variation": 17,
                "width": 17,
                "height": 17,
                "pitch": 4,
                "substrate": 1,
                "sea_level": None,
                "passes": [],
            },
            "influences": [{
                "id": "oro-1",
                "kind": "orographic_rain",
                "start_tick": 0,
                "end_tick": 6,
                "radius": 60,
                "strength": 1.2,
                "bearing": 90,
                "field_mask": {"field": "elevation", "min": 0.0, "frozen": False},
            }],
            "voxel_bricks": [{
                "origin": [-2.0, 4.0, -2.0],
                "extent_m": 4.0,
                "octree": 7,
            }],
        }
        packed = pack_project(project)
        with ZipFile(io.BytesIO(packed)) as archive:
            self.assertIn("assets/voxels.json", archive.namelist())
            manifest_json = json.loads(archive.read("project.json"))
            self.assertEqual(manifest_json["voxel_bricks"], "assets/voxels.json")
        restored = unpack_project(packed)
        self.assertEqual(restored, project)

    def test_queued_cancel_releases_slot_and_job_mesh_cache_works(self):
        host = Host()
        jobs = ProjectJobs(host)
        self.addCleanup(jobs.close)

        project = {
            "format": FORMAT,
            "revision": 2,
            "total_cycles": 3,
            "recipe": {
                "model": "workbench",
                "revision": 2,
                "variation": 12,
                "width": 17,
                "height": 17,
                "pitch": 8,
                "substrate": 1,
                "sea_level": 0.0,
                "passes": [],
            },
            "influences": [{
                "id": "forest-1",
                "kind": "forest",
                "start_tick": 0,
                "end_tick": 3,
                "x": 0,
                "z": 0,
                "radius": 64,
                "strength": 1.2,
            }],
        }
        key = jobs.submit({"project": project, "kind": "simulate", "cycles": 3})
        payload, media, compressed = jobs.wait(key)
        self.assertEqual((media, compressed), ("application/json", True))
        survey = json.loads(gzip.decompress(payload))
        report = inspect(survey)
        self.assertEqual(report["sea_level_m"], 0.0)
        self.assertIn("influence_reports", report)
        self.assertEqual(report["influence_reports"][0]["id"], "forest-1")

        # Job caches decoded survey for surface-mesh queries
        surface = jobs.surface_mesh(key)
        self.assertIsNotNone(surface)

        # Queued cancellation immediately frees active queue slot without leak
        gate = threading.Event()
        orig_sample = jobs.stream.sample

        def slow_sample(doc, cycles, cancel_file):
            gate.wait(2.0)
            return orig_sample(doc, cycles, cancel_file)

        jobs.stream.sample = slow_sample
        first = jobs.submit({"project": project, "kind": "simulate", "cycles": 0})
        queued = jobs.submit({"project": project, "kind": "simulate", "cycles": 1})
        jobs.cancel(queued)
        gate.set()
        jobs.wait(first)
        time.sleep(0.05)
        with jobs.lock:
            self.assertEqual(jobs.active, 0)

    def test_dcc_v2_exports_exrs_water_normals_and_sha256_checksums(self):
        w, h, pitch = 4, 4, 4
        elev = np.array([
            [-2, -1, 2, 5],
            [-2, 0, 4, 8],
            [-1, 1, 6, 10],
            [0, 3, 8, 12],
        ], dtype=np.float32)
        water = np.where(elev < 1, 1.5 - elev, 0.0).astype(np.float32)
        cover = np.zeros((h, w, 4), dtype=np.uint8)
        cover[:, :, 1] = 2  # clay
        cover[0, :, 1] = 1  # sand
        survey = {
            "model": "workbench",
            "width": w,
            "height": h,
            "pitch": pitch,
            "origin": [-8.0, -8.0],
            "floor": -10.0,
            "recipe": {"model": "workbench", "revision": 2, "sea_level": 0.5},
            "elevation": _encoded(elev),
            "water": _encoded(water),
            "cover": _encoded(cover, "u1"),
            "cycle": 4,
        }
        pkg = export_terrain(survey, ["loam", "sand", "clay", "peat", "gravel"])
        with ZipFile(io.BytesIO(pkg)) as archive:
            manifest = json.loads(archive.read("manifest.json"))
            self.assertEqual(manifest["revision"], 2)
            self.assertEqual(manifest["sea_level_m"], 0.5)
            names = set(archive.namelist())
            for required in ("normal.exr", "slope.exr", "splat-0.exr", "splat-1.exr", "surface-water.glb", "terrain.glb"):
                self.assertIn(required, names)
                self.assertEqual(
                    manifest["checksums"][required],
                    hashlib.sha256(archive.read(required)).hexdigest(),
                )
            with OpenEXR.File(io.BytesIO(archive.read("normal.exr")), separate_channels=True, num_threads=1) as exr:
                channels = exr.channels()
                self.assertEqual(set(channels), {"R", "G", "B"})
                mag = np.sqrt(channels["R"].pixels**2 + channels["G"].pixels**2 + channels["B"].pixels**2)
                np.testing.assert_allclose(mag, 1.0, atol=1e-5)
            with OpenEXR.File(io.BytesIO(archive.read("splat-0.exr")), separate_channels=True, num_threads=1) as exr:
                channels = exr.channels()
                self.assertEqual(set(channels), {"R", "G", "B", "A"})
                np.testing.assert_array_equal(channels["G"].pixels[0], 1.0)
                np.testing.assert_array_equal(channels["B"].pixels[1], 1.0)

            terrain_glb = archive.read("terrain.glb")
            json_len = struct.unpack_from("<I", terrain_glb, 12)[0]
            gltf = json.loads(terrain_glb[20:20 + json_len])
            attrs = gltf["meshes"][0]["primitives"][0]["attributes"]
            self.assertIn("NORMAL", attrs)
            self.assertIn("TEXCOORD_0", attrs)
            self.assertIn("TEXCOORD_1", attrs)


if __name__ == "__main__":
    unittest.main()
