import base64
import gzip
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock, patch

import numpy as np

from lab import AtlasHandler, run_pipeline
from studio.art import capture, compose
from studio.engine import Host, PACKAGE
from studio.project import FORMAT, pack_project, read_terrain, unpack_project
from studio.scenes import load_scene
from studio.survey import inspect


class ProjectInterfaces(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.host = Host()
        cls.project = {"format": FORMAT, "revision": 1,
                       "recipe": {"model": "workbench", "revision": 1, "variation": 5,
                                  "width": 81, "height": 81, "pitch": 2, "passes": []},
                       "substrate": {"origin": [100000, 100000], "elevation": base64.b64encode(
                           np.full(81 * 81, 10, dtype="<f4").tobytes()).decode()},
                       "events": [{"id": "cut", "kind": "excavate", "cycle": 2, "duration": 4,
                                   "x": 100081, "z": 100081, "depth": 16, "radius": 4}]}

    def request(self, route, payload=None, credential=None, authorization=None, host="localhost", method="POST"):
        request = Mock()
        body = payload if isinstance(payload, bytes) else json.dumps(payload).encode()
        headers = [f"{method} {route} HTTP/1.0", f"Host: {host}", f"Content-Length: {len(body)}"]
        if authorization:
            headers.append("Authorization: " + authorization)
        request.makefile.return_value = io.BytesIO("\r\n".join(headers).encode() + b"\r\n\r\n" + body)
        server = Mock(host=self.host, credential=credential)
        with patch.object(AtlasHandler, "log_message"):
            AtlasHandler(request, ("127.0.0.1", 1), server)
        response = b"".join(bytes(call.args[0]) for call in request.sendall.call_args_list)
        head, data = response.split(b"\r\n\r\n", 1)
        return int(head.split()[1]), data

    def test_project_brick_archive_and_http_cut_at_fractional_pitch(self):
        brick = {"origin":[100001.125,7.25,100001.375],"size":[3,1,1],"pitch":.1875,
                 "runs":[[1,6],[1,0],[1,7]]}
        project = dict(self.project, voxel_bricks=[brick])
        self.assertEqual(unpack_project(pack_project(project)), project)
        window = {"origin":[100001.21875,7.34375,100001.46875], "size":[3,1,1],"pitch":.1875}
        code, data = self.request("/api/v1/volume", {"project":project,"window":window,"cycles":0})
        self.assertEqual(code, 200, data)
        self.assertEqual(data.split(b"\n\n",1)[1], bytes([6,0,7]))

    def test_octant_water_and_rock_survive_archive_and_http_replay(self):
        block = {"origin": [100001, 4, 100001], "extent_m": 2,
                 "octree": [12, 7, 0, 7, 255, 255, 255, 255]}
        project = dict(self.project, voxel_bricks=[block])
        restored = unpack_project(pack_project(project))
        self.assertEqual(restored, project)
        window = {"origin": [100001.5, 4.5, 100001.5], "size": [2, 2, 1], "pitch": 1}
        code, data = self.request("/api/v1/volume", {"project": restored, "window": window, "cycles": 0})
        self.assertEqual(code, 200, data)
        self.assertEqual(data.split(b"\n\n", 1)[1], bytes([12, 7, 0, 7]))

    def test_api_authorization_and_loopback_host(self):
        credential = b"Basic " + base64.b64encode(b"studio:test-only")
        self.assertEqual(self.request("/api/v1/inspect", {}, credential)[0], 401)
        self.assertEqual(self.request("/api/v1/inspect", {}, credential, "Basic wrong")[0], 401)
        self.assertEqual(self.request("/api/v1/inspect", {"project": self.project}, credential, credential.decode())[0], 200)
        self.assertEqual(self.request("/api/v1/sample", {}, host="unknown.invalid")[0], 403)

    def test_http_and_file_tools_replay_the_same_project(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "study.iwg"
            path.write_bytes(pack_project(self.project))
            out = path.with_suffix(".json")
            run_pipeline(self.host, path, out)
            expected = json.loads(out.read_bytes())
            self.assertIs(expected.pop("preview"), False)
            self.host.export(path, -1, out)
            self.assertEqual(json.loads(out.read_bytes()), expected)
            self.assertEqual(read_terrain(path), self.project)
        code, data = self.request("/api/v1/sample", {"recipe": self.project})
        self.assertEqual(code, 200)
        self.assertEqual(expected, json.loads(gzip.decompress(data)))
        self.assertEqual(inspect(expected)["cycles"], 6)
        for route, fields in (("compare", {"start": 2, "end": 6}), ("inspect", {"probes": [[100081, 100081]]})):
            code, data = self.request("/api/v1/" + route, {"project": self.project, **fields})
            self.assertEqual(code, 200)
            result = json.loads(data)
            if route == "compare":
                self.assertEqual([result["start"], result["end"]], [2, 6])
                self.assertGreater(result["lowered_m3"], 0)
            else:
                self.assertEqual(result["cycles"], 6)
                self.assertEqual(result["events_applied"][0]["id"], "cut")
                self.assertEqual(result["probes"][0]["elevation_m"], -6)
        code, data = self.request("/api/v1/volume", {"project": self.project, "bottom": 0, "top": 1, "vertical_pitch": 1})
        self.assertEqual(code, 200)
        self.assertEqual(data.split(b"\n\n", 1)[1][40*81+40], 0)
        with self.assertRaisesRegex(ValueError, "original project"):
            self.host.fields(expected)

    def test_open_rejects_an_invalid_native_timeline(self):
        invalid = dict(self.project, strokes=[{"id": "bad", "at": 50, "process": {"kind": "unknown"}}])
        code, result = self.request("/api/v2/project/open", invalid)
        self.assertEqual(code, 400)
        self.assertIn("insertion", json.loads(result)["error"])

    def test_fixed_cistern_study_keeps_registered_assets_across_gallery_file_and_archive(self):
        code, result = self.request("/api/v2/scenes", method="GET")
        self.assertEqual(code, 200)
        card, = (record for record in json.loads(result)["scenes"] if record["id"] == "stacked-caves")
        self.assertEqual((card["title"], card["probe"], card["opening_view"]), ("Les deux citernes", [0, 0], "section"))
        code, thumbnail = self.request(card["thumbnail"], method="GET")
        self.assertEqual((code, thumbnail[8:12]), (200, b"WEBP"))
        code, result = self.request("/api/v2/scenes/stacked-caves", method="GET")
        self.assertEqual(code, 200)
        project = json.loads(result)["project"]
        path = PACKAGE / "studio/examples/stacked-caves.iwg.json"
        self.assertEqual(project, read_terrain(path))
        for size in (129, 257, 513):
            self.assertEqual(load_scene("stacked-caves", size=size), project)
        self.assertEqual(unpack_project(pack_project(project)), project)
        self.assertEqual((project["recipe"]["width"], project["recipe"]["height"], project["recipe"]["pitch"]), (17, 17, 8))
        self.assertEqual(project["view"]["bookmarks"][0], dict(name="Coupe des citernes", mode="section", cycle=0,
                                                               point=[0, 0], layer="relief"))
        self.assertEqual(project["voxel_bricks"][2]["pitch"], 0.125)
        code, result = self.request("/api/v2/project/open", project)
        self.assertEqual(code, 200)
        self.assertEqual(json.loads(result)["project"], project)

    def test_twinbank_study_opens_from_gallery_and_round_trips_its_stage_bookmarks(self):
        code, result = self.request("/api/v2/scenes", method="GET")
        self.assertEqual(code, 200)
        card, = (record for record in json.loads(result)["scenes"] if record["id"] == "twinbank")
        study = card["study"]
        self.assertEqual((study["concept"], study["panel"]), ("/gallery/regions-settled.webp", 0))
        code, concept = self.request(study["concept"], method="GET")
        self.assertEqual((code, concept[:4], concept[8:12]), (200, b"RIFF", b"WEBP"))
        code, result = self.request("/api/v2/scenes/twinbank", method="GET")
        self.assertEqual(code, 200)
        project = json.loads(result)["project"]
        recipe = project["recipe"]
        self.assertEqual((recipe["width"], recipe["height"], recipe["title"]), (129, 129, card["title"]))
        self.assertTrue(study["question"].strip())
        self.assertEqual(project["view"]["bookmarks"][-1]["cycle"], sum(p["cycles"] for p in recipe["passes"]))
        code, archive = self.request("/api/v2/project/save", {"project": project})
        self.assertEqual((code, archive[:2]), (200, b"PK"))
        code, reopened = self.request("/api/v2/project/open", archive)
        self.assertEqual(code, 200)
        self.assertEqual(json.loads(reopened)["project"], project)

    def test_versioned_and_original_scene_descriptors(self):
        scene = json.loads((PACKAGE / "studio/examples/coastal-basin.json").read_text())
        expected = load_scene("coastal-basin")
        self.assertEqual(unpack_project(json.dumps(scene).encode()), expected)
        del scene["format"], scene["revision"]
        scene["events"][0]["strength"] = 4
        expected["events"][0]["strength"] = 4
        self.assertEqual(unpack_project(json.dumps(scene).encode()), expected)
        scene["influence"]["fade_radius"] = 0
        with self.assertRaisesRegex(ValueError, "fade"):
            unpack_project(json.dumps(scene).encode())

    def test_capture_composition_round_trips_far_from_anchor(self):
        op = dict(kind="roots", x=1_000_000, z=-800_000, radius=80, cycles=3, strength=1, bearing=13)
        motif = capture([op], "Grove", "Plant", "Raised soil", x=-900_000, z=800_000, radius=120, bearing=37)
        recovered, = compose(motif)["passes"]
        self.assertEqual(op, {key: recovered[key] for key in op})

    def test_artistic_brushes_survive_rotated_motif_placement_and_project_archives(self):
        project = load_scene("amber-gate", size=129)
        passes = project["recipe"]["passes"]
        tree = next(op for op in passes if op["kind"] == "giant_tree")
        tree.update(specimen_seed=0, twig_length_m=0.25, twig_focus={"center_m":[12,30,-15],"radius_m":21})
        motif = capture(passes, "Gate", "A procession", "Flower path", radius=220, bearing=13)
        spun = compose(motif, bearing=103)
        for before, after in zip(passes, spun["passes"]):
            self.assertEqual(after["bearing"], (before["bearing"] + 90) % 360)
            for key in ("form", "spread", "flowering", "specimen_seed", "twig_length_m", "twig_focus"):
                self.assertEqual(before.get(key), after.get(key))
        self.assertEqual(unpack_project(pack_project(project)), project)
