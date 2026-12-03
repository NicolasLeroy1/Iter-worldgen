"""Single-gesture visual studies on reproducible, metre-scale starting terrain."""

import base64
import math
import sys
from array import array
from functools import lru_cache


_SURFACES = {
    "plain": ("Level ground at 28 m", lambda x, z: 28.0),
    "hillside": ("An open hillside rising 22 m per 100 m towards the east", lambda x, z: 144 + .22*x),
    "plateau": ("Level ground at 140 m, with room for dry faulting above sea level", lambda x, z: 140.0),
    "seabed": ("Level seabed at −3 m", lambda x, z: -3.0),
    "shore": ("A straight shore rising gently inland", lambda x, z: 0.065 * z),
    "ridge": ("A single north–south ridge", lambda x, z: 22 + 52 * math.exp(-(x / 48)**2)),
    "scarp": ("A 76 m escarpment above a level apron", lambda x, z: 54 + 38 * math.tanh(z / 22)),
    "valley": ("A shallow V-shaped valley descending north", lambda x, z: 20 + 0.045 * z + 0.19 * abs(x - z / 5)),
    "basin": ("A closed, saucer-shaped basin", lambda x, z: 8 + 27 * (1 - math.exp(-(x*x + z*z) / 180**2))),
}


def _case(title, prompt, surface, *, cycles, strength, radius=310, bearing=60, x=0, z=0,
          ash=False, layer="relief", view="terrain", preparation=(), **parameters):
    setup = _SURFACES[surface][0] + (" with a pre-existing lobe of loose ash." if ash else ".")
    setup += "".join(" " + op["chapter"] + "." for op in preparation)
    return {"title": title, "prompt": prompt, "setup": setup, "layer": layer, "view": view,
            "preparation": preparation,
            "surface": surface, "ash": ash,
            "gesture": dict(cycles=cycles, strength=strength, radius=radius, bearing=bearing,
                            x=x, z=z, **parameters)}


TOOL_CASES = {
    "fault": _case("Fault scarp", "Does the break leave a step with a readable high lip and low foot, like the alpine pass?",
                   "plateau", cycles=25, strength=4.8, bearing=90),
    "convergence": _case("Converging plates", "Where does the ridge crest sharpen and taper back into the foothills?",
                         "plain", cycles=28, strength=5.8),
    "rift": _case("Rift valley", "Can you follow both shoulders of the sunken belt that would host the crystal delvings?",
                  "plateau", cycles=20, strength=5, bearing=37),
    "transform": _case("Strike-slip offset", "Can you match the two halves of the ridge across the sliding fault?",
                       "ridge", cycles=28, strength=5.8, bearing=90),
    "roots": _case("Embedded roots", "Do separate roots heave the ground beside the collar, as beneath the Crownwell tree?",
                   "plain", cycles=26, strength=5.5, layer="roots"),
    "mycelium": _case("Mycelial bed", "Does the fungal bed spread into irregular banks like the ground beneath the lantern caps?",
                      "plain", cycles=25, strength=3.5, layer="mycelium"),
    "giant_tree": _case("World tree", "Where do the buttresses meet the ground beneath the overhanging Crownwell crown?",
                        "plain", cycles=34, strength=6.5, radius=375, bearing=28,
                        height_m=240, root_axes=5, spread=1.35),
    "giant_mushroom": _case("Bell mushroom colony", "Are individual bell caps and their narrow supports distinct above the fen margin?",
                            "shore", x=0, z=110, cycles=27, strength=5, radius=210,
                            height_m=75, form="bell"),
    "forest": _case("Woodland clearing", "Does the stand leave a legible opening framed by trunks, as in the wood pasture?",
                    "plain", cycles=25, strength=3.5, radius=270, form="glade"),
    "herbs": _case("Flowering ground cover", "Does the golden ribbon of flowers follow the slope above the skerry's shore?",
                   "shore", x=0, z=135, cycles=25, strength=4.5, radius=230, bearing=85,
                   form="ribbon", flowering=True, layer="flowers"),
    "beach": _case("Crescent beach", "Where does the pale sand tongue thicken and where do its tips meet the waterline?",
                   "shore", cycles=14, strength=4, radius=255, bearing=0, form="crescent", layer="beach_sand"),
    "talus": _case("Talus apron", "Where does the steep face lose material and where does the apron thicken below it?",
                   "scarp", cycles=26, strength=4.5, ash=True),
    "runoff": _case("Runoff incision", "Do converging slopes feed a continuous incised channel into the lower valley?",
                    "valley", cycles=20, strength=3.7, radius=380),
    "vent": _case("Basalt fissure", "Does basalt emerge as a low island with a distinct rock-to-water contact, like Saint Orra's?",
                  "seabed", cycles=15, strength=5, radius=290, bearing=45),
    "wind": _case("Wind transport", "Which side loses loose material and where does the advancing tongue gather, as on the pilgrimage dunes?",
                  "plain", cycles=26, strength=5, radius=390, bearing=90, ash=True),
    "resonance": _case("Expanding ring", "Is there a continuous depressed ring and raised lip like the dragon caldera's rim?",
                       "plain", cycles=24, strength=6, radius=280),
    "ward": _case("Sheltering crescent", "Does the curved ridge leave a sheltered opening like the lee side of the harbour?",
                  "plain", cycles=30, strength=6, radius=290, bearing=55),
    "flood": _case("Basin flood", "Does water collect on the basin floor and leave visible dry margins like the fen's raised banks?",
                   "basin", cycles=16, strength=1.5, x=-70, radius=175, layer="water"),
    "karst": _case("Chalk galleries", "In section, where does the rock roof thin above the long hollow seen in the quarry cliff?",
                   "plain", cycles=20, strength=1.2, radius=250, bearing=90, view="section"),
    "building": _case("A single building site", "Can you read the footprint, then the frame and roof of the same building?",
                      "plain", cycles=9, strength=1, radius=50, bearing=25, form="tower"),
    "town": _case("Hillside market town", "Do the lanes connect buildings on distinct, level sites as the town climbs?",
                  "hillside", cycles=28, strength=4, radius=180, bearing=65, view="grading"),
    "port": _case("First landing", "Can you follow a dry route from the shore buildings onto a landing over water?",
                  "shore", x=8, z=20, cycles=24, strength=3, radius=175, bearing=0),
    "ruin": _case("The damaged quarter", "Which buildings lose their roofs, and which streets and foundations can you still recognise?",
                  "plain", cycles=10, strength=2, x=40, radius=95,
                  preparation=(dict(kind="town", cycles=22, strength=3, x=0, z=0,
                                    radius=165, bearing=70, chapter="A small market town has already grown"),)),
    "road": _case("The valley cart road", "Where does the road traverse the hillside, and can you see the uphill cut and downhill fill supporting its width?",
                  "valley", x=70, z=145, cycles=24, strength=3, radius=360, bearing=45, view="grading",
                  preparation=(dict(kind="town", cycles=12, strength=2, x=-130, z=0,
                                    radius=90, bearing=25, chapter="A hamlet stands on the western slope"),)),
    "farm": _case("Hillside farm terraces", "Where do the fields cut into the slope and build up their downhill edges?",
                  "hillside", cycles=25, strength=3, radius=170, bearing=35, view="grading"),
    "crystal": _case("Crystal-bearing fracture", "Does a coherent mineral seam continue through the rock and emerge along an opening?",
                     "plain", cycles=24, strength=4, radius=225, bearing=90, view="section",
                     preparation=(dict(kind="karst", cycles=18, strength=1.2, x=0, z=0,
                                       radius=250, bearing=90, chapter="An enclosed gallery intersects the fracture"),)),
    "dune": _case("A migrating sand ridge", "Can you see deposited sand leave the windward beach and accumulate farther inland?",
                  "shore", cycles=27, strength=5, radius=280, bearing=180,
                  preparation=(dict(kind="beach", cycles=18, strength=4, x=0, z=0,
                                    radius=240, bearing=0, chapter="A finite sand supply lies on the shore"),)),
    "succession": _case("The closing glade", "Do younger trees spread inward from the mature stand around the clearing?",
                        "plain", cycles=28, strength=4, radius=215,
                        preparation=(dict(kind="forest", cycles=22, strength=3, x=0, z=0,
                                          radius=200, bearing=0, form="glade",
                                          chapter="A ring of woodland surrounds the open ground"),)),
}


@lru_cache(maxsize=8)
def _substrate(surface, size):
    # First and last sample centres stay 1024 m apart at every supported size.
    pitch = 1024 / (size - 1)
    centers = [i * pitch - 512 for i in range(size)]
    height = _SURFACES[surface][1]
    samples = array("f", (height(x, z) for z in centers for x in centers))
    if sys.byteorder != "little":
        samples.byteswap()
    return base64.b64encode(samples.tobytes()).decode("ascii")


def tool_project(tool_id, size=129):
    """Return an independently editable project and the two cycles to compare."""
    if type(size) is not int or not 17 <= size <= 513:
        raise ValueError("Choose 17–513 samples per side")
    case = TOOL_CASES[tool_id]
    pitch = 1024 / (size - 1)
    gesture = dict(case["gesture"], kind=tool_id, chapter=case["title"])
    preparation = [dict(p) for p in case["preparation"]]
    start = sum(p["cycles"] for p in preparation)
    recipe = dict(model="workbench", revision=1, variation=31857, substrate=2,
                  title=case["title"], width=size, height=size, pitch=pitch, passes=[*preparation, gesture])
    if case["ash"]:
        # Initial weather loads loose ash before cycle zero, including on imported relief.
        recipe["events"] = [dict(kind="ash", x=-90, z=35, radius=150, strength=3, bearing=90)]
    project = {"format": "iter-worldgen-project", "revision": 1, "recipe": recipe,
               "substrate": {"origin": [-size*pitch/2, -size*pitch/2],
                             "elevation": _substrate(case["surface"], size)},
               "events": [], "masks": {}, "view": {"cycles": -1, "focus": -1, "layer": case["layer"]}}
    return project, start, start + gesture["cycles"]
