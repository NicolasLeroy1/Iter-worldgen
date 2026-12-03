import base64
import gzip
import json
from pathlib import Path
import threading
import time
from types import SimpleNamespace
import unittest

import numpy as np

from studio.jobs import ProjectJobs, preview_project


def project(size=17):
    return {"format": "iter-worldgen-project", "revision": 1,
            "recipe": {"model": "workbench", "revision": 1, "variation": 10,
                       "width": size, "height": size, "pitch": 4, "passes": []}}


def encoded(array):
    return base64.b64encode(array.tobytes()).decode("ascii")


class PreviewTests(unittest.TestCase):
    def test_preview_registers_height_centres_and_conserves_mask_footprints(self):
        document = project(513)
        samples = np.arange(513 * 513, dtype="<f4").reshape(513, 513)
        mask = np.zeros(samples.shape,dtype="u1")
        mask[:, 33] = 255
        document["substrate"] = {"origin": [80, -1100], "elevation": encoded(samples)}
        document["masks"] = {"protection": encoded(mask), "influence": encoded(mask)}

        preview, reduced = preview_project(document)

        self.assertTrue(reduced)
        self.assertEqual(preview["recipe"]["width"], 129)
        self.assertEqual(preview["recipe"]["pitch"], 16)
        self.assertEqual(preview["substrate"]["origin"], [74, -1106])
        self.assertEqual(preview["substrate"]["elevation"], encoded(samples[::4, ::4]))
        expected = np.zeros((129,129),dtype="u1")
        expected[:,8] = 255
        self.assertEqual(preview["masks"]["protection"], encoded(expected))
        expected[:,8] = 64
        self.assertEqual(preview["masks"]["influence"], encoded(expected))
        self.assertEqual(document["recipe"]["width"], 513)


class JobTests(unittest.TestCase):
    def setUp(self):
        host = SimpleNamespace(binary=Path("unused"), info={"version": "test", "materials": []})
        self.jobs = ProjectJobs(host)
        self.addCleanup(self.jobs.close)

    def wait_for(self, key, status):
        deadline = time.monotonic() + 3
        while time.monotonic() < deadline:
            job = self.jobs.get(key)
            if job["status"] == status:
                return
            if job["status"] in {"failed", "cancelled", "succeeded"}:
                self.fail(f"Expected {status}, got {job}")
            time.sleep(0.01)
        self.fail(f"Timed out waiting for {status}: {self.jobs.get(key)}")

    def test_cancelled_execution_discards_result_and_allows_next_job(self):
        running = threading.Event()
        completed = threading.Event()

        def sample(document, cycle, cancel_file):
            if cycle == 0:
                running.set()
                deadline = time.monotonic() + 3
                while not cancel_file.is_file() and time.monotonic() < deadline:
                    time.sleep(0.01)
                if not cancel_file.is_file():
                    raise ValueError("Cancellation did not reach the worker")
                completed.set()
            return {"cycle": cycle}

        self.jobs.stream.sample = sample
        first = self.jobs.submit({"project": project(), "kind": "simulate", "cycles": 0})
        self.assertTrue(running.wait(3))
        self.jobs.cancel(first)
        second = self.jobs.submit({"project": project(), "kind": "simulate", "cycles": 1})

        self.wait_for(second, "succeeded")
        self.assertTrue(completed.is_set())
        self.assertEqual(self.jobs.get(first)["status"], "cancelled")
        self.assertIsNone(self.jobs.result(first))
        result, media, compressed = self.jobs.result(second)
        self.assertEqual((media, compressed), ("application/json", True))
        self.assertEqual(json.loads(gzip.decompress(result)), {"cycle": 1, "preview": False})

    def test_compare_reports_authored_cycles_when_budgets_are_empty(self):
        def sample(document, cycle, cancel_file):
            return {"cycle": cycle, "width": 17, "height": 17, "pitch": 4,
                    "origin": [-34, -34], "budgets": [],
                    "elevation": encoded(np.full(17 * 17, cycle, dtype="<f4"))}

        self.jobs.stream.sample = sample
        key = self.jobs.submit({"project": project(), "kind": "compare", "start": 1, "cycles": 3})
        self.wait_for(key, "succeeded")
        result = json.loads(gzip.decompress(self.jobs.result(key)[0]))
        self.assertEqual((result["start"], result["end"]), (1, 3))
        self.assertEqual(result["raised_m3"], 17 * 17 * 4 * 4 * 2)


if __name__ == "__main__":
    unittest.main()
