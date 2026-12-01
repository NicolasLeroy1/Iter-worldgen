# Terrain models and numerical formats

## Models

| Model | Initial ground and editable domain |
| --- | --- |
| Workbench | A 193 × 129 grid at 12 m spacing. Integer `substrate` selects submerged seabed (0, default), a shelf of chalk and mudstone (1), or fluvial terraces with clay and sandstone (2). The starter replays three vents, a resonance front, runoff and talus. Clearing the sequence exposes the starting bed. Islands can emerge anywhere within the working domain. |
| Massif | Uplift and 0–32 cycles of stream erosion and slope transport on a 32 m grid. Additional operations act on the resulting mountain. Net incision compares the final surface to the original uplift and fallout. |

The workbench and massif are development models. A portable sequence uses metre coordinates in the destination model. The same source can meet different rock or fall outside the active ground.

## Iterative operations

`SculptGrid.configure` takes the world position of the northwest sample centre, grid dimensions, spacing, substrate (height, cohesion, moisture/weathering supply), an active mask, ash thickness and an erosion floor. The outermost sample ring guards neighbour reads. `replay` applies typed `SculptPass` operations in order. Transfers read the relief at the start of the cycle and settle before the next cycle. Each cell tracks the parent rock removed, the cooled lava, the mobile deposit and its ash fraction.

| Operation | Rule per cycle |
| --- | --- |
| `vent` | A fissure feeds a finite pulse. Parcels follow slope and momentum, cool along the flow and build basalt. Later pulses can divert around old levees. |
| `talus` | Loose material and weathered rock slide toward the neighbour with the greatest excess over the angle of repose. |
| `runoff` | Rebuild eight-neighbour drainage, accumulate upstream water and move sediment one reach. Local rainfall affects discharge. |
| `wind` | Carry exposed grains in the bearing direction, favouring downhill routes and shelter behind obstructions. |
| `resonance` | An expanding magical front loosens material in a moving annulus and pushes it outward. |
| `ward` | A surge carries erodible rock and loose deposits toward the exposed arc of a circular ward. Transport slows against the rim. The shielded interior stays undisturbed. Bearing points toward the incoming sea. |
| `fault` | A rupture front travels along the strike. The block on the right rises and the left subsides, carrying their lava and loose cover with them. The budget reports uplift and subsidence separately from transported sediment. |

An optional `chapter` groups adjacent operations under an artist’s title. An optional `caption` of up to 80 characters names the event behind a pass. A cycle is an authoring unit. Use up to 20 operations of 1–48 cycles each and 128 cycles total. Strength ranges from 0.1 to 8. Local radii range from 40 to 1,600 m. Zero radius covers the active domain for talus, runoff and wind. Bearings turn clockwise from north. This standalone recipe raises a fissure from the sea, then moves its debris with an outward spell.

```json
{
  "model": "workbench", "revision": 1, "variation": 824719,
  "passes": [
    {"kind":"vent","cycles":20,"strength":5,"x":0,"z":0,"radius":320,"bearing":35},
    {"kind":"resonance","cycles":12,"strength":3,"x":0,"z":0,"radius":220,"bearing":0}
  ]
}
```

Omit `passes` to use the model’s starter sequence. An explicit empty array runs zero operations. A preset contains only `{"format":"terrain-passes","revision":1,"passes":[...]}`.

## Portable motifs

A `terrain-motif` revision 1 document stores the event, visible trace, palette, substrate and its reference frame in metres. Each step stores its offset along and across the motif axis, its relative radius and its bearing offset. A reach of zero keeps a domain-wide operation. Composition projects the steps into the destination frame, checks their world bounds and writes ordinary editable passes. A captured motif reopens at its authored frame by default. Duration scales and rounds each step separately with at least one cycle per step. Later processes see the surface left by earlier ones.

## Data and exports

The sample command accepts a recipe or a JSON document containing it under `recipe`. Omit the recipe for the starter seabed. Focus −1 covers the model. A local model can expose named focus regions. `--cycles 0` samples the substrate before the editable sequence. A partial replay preserves the duration and phase of every operation.

JSON supplies the recipe, origin, metres per sample, width and height. North is decreasing Z. The origin marks the northwest cell corner. Samples are cell centres in row-major order. Sparse sections also retain the lower and upper contacts of cooled lava beneath loose deposits. Elevation, relative rain supply, initial ashfall, last-operation elevation change (`sculpt`) and optional net erosion are base64 little-endian float32 arrays. Cover interleaves four bytes per cell for habitat, soil, moisture and canopy density. The massif uses only its land mask. Each operation budget reports executed cycles, affected domain size, added and transported volume in m³, and the residual of surface-volume change minus external supply. For a fault the residual also accounts for signed bed displacement. Transport counts each hop. Budgets cover the whole model even when inspecting one region.

Sparse section records contain five float32 values each for cell index, undisturbed bed elevation, interval bottom, interval top and material ID. A material of −1 cuts a cavity. Elevations use the model’s chart datum. Region focus gives a finer section through the same geography. The browser exports the selected numerical layer as an ASCII Grid (northing = −Z, soil as a material ID), or the displayed map as PNG.

## Local terrain models

A host application can embed the solvers under `res://worldgen/` and own its geography in a separate directory. Pass that directory to the studio with `--model-dir`, before the command, to mount one trusted local model at `res://terrain_model/`. The standalone host only mounts the engine and that directory. Restart it after editing the manifest.

The directory contains `model.json` and `survey.gd`. The manifest supplies a unique `id`, a display `label` and a starter `recipe` whose `model` matches the ID. Optional `controls` edit integer recipe fields. Each declares a `key`, `label` and either `min`/`max` or a list of zero-indexed `choices`. Optional `habitats` declare a label and hex color for each cover index.

```json
{
  "id": "uplands",
  "label": "Uplands",
  "recipe": {"model":"uplands","revision":1,"variation":31,"uplift":100},
  "controls": [{"key":"uplift","label":"Uplift (%)","min":50,"max":180}]
}
```

Implement `static func sample(raw: Variant, focus: int, cycles: int) -> Dictionary` on a `RefCounted` script. Validate the recipe and focus before generating. Return an empty dictionary for unsupported input. On success, return the survey fields above, `model`, the complete normalized `recipe`, and `regions` and `places` arrays. A marker has `name`, `x` and `z`. The index in `regions` is the focus index. The built-in samplers show the field encodings and cycle budgets. HTTP and MCP clients select terrain by recipe. Model code is loaded only from the local launch configuration.
