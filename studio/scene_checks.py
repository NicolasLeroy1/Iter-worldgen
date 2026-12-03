"""Native project-stream sampling and survey fields shared by the scene test suites."""

import base64
import json
import subprocess
import sys
from array import array


def _float_field(survey, key):
    values = array("f")
    values.frombytes(base64.b64decode(survey[key], validate=True))
    if sys.byteorder != "little":
        values.byteswap()
    return values


def _require(condition, message):
    if not condition:
        raise ValueError(message)


class Session:
    def __init__(self, binary):
        self.binary = str(binary)
        self.process = None

    def __enter__(self):
        self.process = subprocess.Popen(
            [self.binary, "project-stream"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf-8",
        )
        return self

    def __exit__(self, *_):
        self.process.stdin.close()
        try:
            self.process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait()
        self.process.stdout.close()

    def run(self, project, cycles=-1):
        request = {"project": project, "cycles": cycles}
        self.process.stdin.write(json.dumps(request, separators=(",", ":"), allow_nan=False) + "\n")
        self.process.stdin.flush()
        reply = self.process.stdout.readline()
        _require(reply, "Engine closed the project stream")
        result = json.loads(reply)
        _require("error" not in result, result.get("error", "Simulation failed"))
        survey = result["survey"]
        _require(survey["width"] == project["recipe"]["width"], "Wrong survey width")
        return survey


def _cavities(survey):
    sections = iter(_float_field(survey, "sections"))
    caves = {}
    for i, surface, bottom, top, material_id in zip(sections, sections, sections, sections, sections):
        if material_id == -1 and top - bottom > 1 and surface - top > 1:
            caves.setdefault(int(i), []).append((bottom, top))
    return caves
