import base64
import gzip
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from zipfile import ZipFile

from studio.art import capture, compose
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

    def pipeline(self, source, out, *, check=True):
        return subprocess.run(
            [sys.executable, PACKAGE / "lab.py", "pipeline", source, "--out", out],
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
