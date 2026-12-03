import gzip
import io
import json
import unittest
from zipfile import ZipFile

from studio.art import catalog
from studio.engine import Host
from studio.jobs import ProjectJobs
from studio.project import FORMAT
from studio.world_mesh import browser_mesh


class ToolboxV2Tests(unittest.TestCase):
    def test_rigs_catalog_and_props_snow_exr_tiled_dcc_export(self):
        cat = catalog()
        rigs = {r["id"]: r for r in cat["rigs"]}
        self.assertGreaterEqual(len(rigs), 5)
        self.assertIn("alpine-watershed", rigs)
        self.assertIn("stratified-canyon", rigs)

        doc = {
            "format": FORMAT,
            "revision": 2,
            "total_cycles": 8,
            "recipe": {
                "model": "workbench",
                "revision": 2,
                "variation": 21,
                "width": 33,
                "height": 33,
                "pitch": 8.0,
                "substrate": 4,
                "sea_level": None,
                "passes": [],
            },
            "influences": [
                {
                    "id": "wall-1",
                    "kind": "wall",
                    "start_tick": 0,
                    "end_tick": 2,
                    "x": 0,
                    "z": 0,
                    "radius": 44,
                    "strength": 2.0,
                    "height_m": 4.0,
                },
                {
                    "id": "snow-1",
                    "kind": "snow",
                    "start_tick": 0,
                    "end_tick": 6,
                    "x": 0,
                    "z": 0,
                    "radius": 0,
                    "strength": 2.0,
                    "snowline_m": 25.0,
                },
                {
                    "id": "spring-1",
                    "kind": "spring",
                    "start_tick": 0,
                    "end_tick": 6,
                    "x": 0,
                    "z": 0,
                    "radius": 48,
                    "strength": 1.6,
                },
                {
                    "id": "scatter-1",
                    "kind": "scatter",
                    "start_tick": 4,
                    "end_tick": 8,
                    "x": 0,
                    "z": 0,
                    "radius": 160,
                    "strength": 2.0,
                    "prop_kind": "auto",
                },
            ],
        }
        host = Host()
        jobs = ProjectJobs(host)
        try:
            sim_key = jobs.submit({"kind": "simulate", "project": doc, "cycles": -1})
            raw_bytes, _, _ = jobs.wait(sim_key)
            # Also verify interactive browser_mesh handles walls and props.
            survey = json.loads(gzip.decompress(raw_bytes).decode("utf-8"))
            self.assertIn("strata_sections", survey)
            self.assertIn("snow", survey)
            self.assertIn("water_table", survey)
            self.assertGreater(len(survey.get("props", ())), 0)
            verts = browser_mesh(survey)
            self.assertGreater(len(verts), 0)

            exp_key = jobs.submit({
                "kind": "export",
                "project": doc,
                "cycles": -1,
                "geometry": "all",
                "tiles": 2,
            })
            zip_bytes, _, _ = jobs.wait(exp_key)
        finally:
            jobs.close()

        with ZipFile(io.BytesIO(zip_bytes)) as zf:
            names = set(zf.namelist())
            self.assertIn("snow-depth.exr", names)
            self.assertIn("water-table.exr", names)
            self.assertIn("props.glb", names)
            self.assertIn("settlements.glb", names)
            for r in range(2):
                for c in range(2):
                    self.assertIn(f"terrain-tile-{r}-{c}.glb", names)
            manifest = json.loads(zf.read("manifest.json"))
            self.assertEqual(len(manifest["terrain_tiles"]), 4)
            self.assertIn("props.glb", manifest["checksums"])
            self.assertIn("snow-depth.exr", manifest["checksums"])
            self.assertIn("water-table.exr", manifest["checksums"])
