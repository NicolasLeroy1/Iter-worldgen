import base64
import gzip
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from zipfile import ZipFile

import numpy as np
import OpenEXR

from studio.art import capture, compose
from studio.dcc import import_mask
from studio.engine import Host, PACKAGE
from studio.jobs import ProjectJobs
from studio.project import FORMAT, pack_project


class PipelineCLI(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.host = Host()

    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.directory = Path(directory.name)

    def pipeline(self, source, out, *options, check=True):
        return subprocess.run(
            [sys.executable, PACKAGE / "lab.py", "pipeline", source, "--out", out, *options],
            env=dict(os.environ, ITER_WORLDGEN_BIN=str(self.host.binary)),
            capture_output=True, check=check, timeout=60,
        )

    def test_completed_pipeline_matches_stepwise_editor_with_imported_substrate(self):
        size = 161
        project = {
            "format": FORMAT, "revision": 1, "view": {"cycles": 1},
            "recipe": {"model": "workbench", "revision": 1, "variation": 19,
                       "width": size, "height": size, "pitch": 4, "passes": []},
            "substrate": {"elevation": base64.b64encode(bytes(size * size * 4)).decode("ascii")},
            "events": [{"id": "cut", "kind": "excavate", "cycle": 0, "duration": 3,
                        "x": 0, "z": 0, "radius": 20, "depth": 2}],
        }
        jobs = ProjectJobs(self.host)
        self.addCleanup(jobs.close)
        for cycle in (1, 2, 3):
            run = jobs.submit({"kind": "simulate", "project": project, "cycles": cycle})
            data, _, _ = jobs.wait(run)
            interactive = json.loads(gzip.decompress(data))
            self.assertEqual(interactive["cycle"], cycle)
        out = self.directory / "result.json"
        for suffix, data in (("iwg", pack_project(project)), ("json", json.dumps(project).encode())):
            with self.subTest(suffix=suffix):
                source = self.directory / ("project." + suffix)
                source.write_bytes(data)
                self.pipeline(source, out)
                self.assertTrue(interactive == json.loads(out.read_bytes()), "CLI and editor surveys differ")
                self.assertEqual(source.read_bytes(), data)

    def test_legacy_recipe_exports_final_dcc_and_failure_preserves_previous_result(self):
        source = self.directory / "recipe.json"
        recipe = {"model": "workbench", "revision": 1, "variation": 12, "width": 17,
                  "height": 17, "pitch": 4, "passes": []}
        source.write_text(json.dumps(recipe))
        target = self.directory / "terrain.zip"
        self.pipeline(source, target)
        with ZipFile(target) as package:
            manifest = json.loads(package.read("manifest.json"))
            self.assertEqual(manifest["cycle"], 0)
            self.assertIn("terrain.glb", package.namelist())
        before = target.read_bytes()
        recipe["variation"] = -1
        source.write_text(json.dumps(recipe))
        result = self.pipeline(source, target, check=False)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(before, target.read_bytes())

    def test_portable_motif_runs_to_its_last_cycle(self):
        recipe = compose("broken-ford")
        motif = capture(recipe["passes"], recipe["title"], recipe["event"], recipe["trace"])
        source = self.directory / "motif.json"
        source.write_text(json.dumps(motif))
        target = self.directory / "survey.json"
        self.pipeline(source, target)
        survey = json.loads(target.read_bytes())
        self.assertEqual(survey["cycle"], sum(operation["cycles"] for operation in recipe["passes"]))
        self.assertGreater(survey["cycle"], 0)

    def test_masked_project_exports_registered_rasters_at_selected_cycle(self):
        source = self.directory / "painted.iwg"
        n = 17
        influence = np.arange(n * n, dtype=np.uint8).reshape(n, n)
        protection = influence.copy()
        protection[:, ::2] = 0
        masks = {key: base64.b64encode(values.tobytes()).decode("ascii")
                 for key, values in (("protection", protection), ("influence", influence))}
        recipe = {"model": "workbench", "revision": 1, "variation": 5, "width": n, "height": n, "pitch": 4,
                  "passes": [{"kind": "flood", "cycles": 4, "strength": 1, "radius": 40,
                              "x": 10024, "z": 2040, "bearing": 0}]}
        project = {"format": FORMAT, "revision": 1, "recipe": recipe, "masks": masks,
                   "substrate": {"origin": [10003.25, 2007.5],
                                 "elevation": base64.b64encode(bytes(n * n * 4)).decode("ascii")}}
        source.write_bytes(pack_project(project))
        target = self.directory / "frame.zip"
        self.pipeline(source, target, "--cycles", "3", "--start", "1", "--geometry", "none")
        with ZipFile(target) as package:
            manifest = json.loads(package.read("manifest.json"))
            self.assertEqual((manifest["comparison_start"], manifest["cycle"]), (1, 3))
            self.assertEqual(manifest["size_xz_m"], [68, 68])
            self.assertEqual(manifest["center_xz_m"], [10037.25, 2041.5])
            self.assertFalse(any(name.endswith(".glb") for name in package.namelist()))
            units = {layer["file"]: layer["units"] for layer in manifest["layers"]}
            self.assertEqual(units["rain-supply.exr"], "relative")
            self.assertEqual(units["ashfall.exr"], "m")
            self.assertEqual(units["mobile-ash.exr"], "m")
            for key, expected in (("protection", protection), ("influence", influence)):
                data = package.read(f"masks/{key}.exr")
                with OpenEXR.File(io.BytesIO(data), num_threads=1) as image:
                    np.testing.assert_array_equal(image.channels()["Y"].pixels, expected.astype(np.float32)/255)
                self.assertEqual(import_mask(data, key + ".exr", n, n), masks[key])
