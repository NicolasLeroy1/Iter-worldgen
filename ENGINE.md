# Terrain models and numerical formats

## Models

| Model | Initial ground and editable domain |
| --- | --- |
| Workbench | Defaults to 193 × 129 samples at 12 m spacing. Integer `substrate` selects submerged seabed (0, default), a shelf of chalk and mudstone (1), or fluvial terraces with clay and sandstone (2). The starter replays three vents, a resonance front, runoff and talus. Clearing the sequence exposes the starting bed. Islands can emerge anywhere within the working domain. |
| Massif | Uplift and 0–32 cycles of stream erosion and slope transport on a default 193 × 193 grid at 32 m spacing. Additional operations act on the resulting mountain. Net incision compares the final surface to the original uplift and fallout. |

Both models accept `width` and `height` of 17–513 samples and a floating-point `pitch` of 1–64 metres. Physical extent is sample count × pitch on each axis. North is decreasing Z. The studio exposes these controls under **Climat**. The material panel sets per-recipe `cohesion` (0–1) and `weathering` (0–4) on a named parent rock. For example, `"materials":{"chalk":{"cohesion":0.38,"weathering":1.8}}` makes chalk easier to dissolve. `iter-worldgen info` lists the stable material names and the executable's capabilities.

## Iterative operations

The Rust crate owns the sampled substrate, displaced bed, cooled lava, mobile sediment, ash tracer, water depth and cavity intervals. Both built-in recipes and a host-supplied bank call `process::replay`. Each transport cycle reads a snapshot and settles transfers before the next cycle. An inactive outer ring closes the bank. Cell fields are float32. Reported volume sums use float64. The flood solver can dispatch its flux and gather steps to wgpu. The other processes execute on CPU.

| Operation | Rule per cycle |
| --- | --- |
| `vent` | A fissure feeds a finite pulse. Parcels follow slope and momentum, cool along the flow and build basalt. Later pulses can divert around old levees. |
| `talus` | Loose material and weathered rock slide toward the neighbour with the greatest excess over the angle of repose. |
| `runoff` | Rebuild eight-neighbour drainage, accumulate upstream water and move sediment one reach. Local rainfall affects discharge. |
| `wind` | Carry exposed grains in the bearing direction, favouring downhill routes and shelter behind obstructions. |
| `resonance` | An expanding magical front loosens material in a moving annulus and pushes it outward. |
| `ward` | A surge carries erodible rock and loose deposits toward the exposed arc of a circular ward. Transport slows against the rim. The shielded interior stays undisturbed. Bearing points toward the incoming sea. |
| `fault` | A rupture front travels along the strike. The block on the right rises and the left subsides, carrying their lava and loose cover with them. The budget reports uplift and subsidence separately from transported sediment. |
| `flood` | Add water near a source. Neighbouring columns exchange water according to their free-surface heights. The closed domain retains the supplied volume. Inspect depth in **Eau libre**. |
| `karst` | Moisture dissolves a winding underground seam along strike. Rock properties determine the rate. Cavities merge and thin roofs can break through. Use the section view to see a surviving roof. |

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

JSON supplies the recipe, origin, metres per sample, width and height. North is decreasing Z. The origin marks the northwest cell corner. Samples are cell centres in row-major order. Sparse sections also retain the lower and upper contacts of cooled lava beneath loose deposits. Elevation, relative rain supply, initial ashfall, last-operation elevation change (`sculpt`) and optional net erosion are base64 little-endian float32 arrays. Cover interleaves four bytes per cell for habitat, soil, moisture and canopy density. Native models fill the first two cover channels. `water` gives free water depth and `mobile_ash` gives current ash thickness. Each operation budget reports executed cycles, affected domain size, added and transported volume in m³, and the residual of solid-volume change against external supply. Void growth and dissolved rock are accounted for separately. For a fault the residual also accounts for signed bed displacement. Transport counts each hop. Budgets cover the whole model even when inspecting one region.

Sparse section records contain five float32 values each for cell index, local surface elevation, interval bottom, interval top and material ID. A material of −1 cuts a cavity. Elevations use the model’s chart datum. Region focus gives a finer section through the same geography. The browser exports the selected numerical layer as an ASCII Grid (northing = −Z, soil as a material ID), or the displayed map as PNG.

## Native protocol

Build with `cargo build --release --locked`. The library also exposes `protocol::simulate` for direct access to material columns and water, and `Grid::voxel` for sampling a solid. The CLI accepts `iter-worldgen COMMAND [input.json|-] [output|-]`. Input and output default to standard streams. Failures write to stderr and return a nonzero exit code.

| Command | Input and output |
| --- | --- |
| `info` | Engine and protocol versions, material palette and compiled GPU support. |
| `sample` | An object containing `recipe`, optional `cycles` and `backend`. Returns the survey. |
| `volume` | The same request, with optional `bottom`, `top` and `vertical_pitch` in metres. Produces a raw uint8 NRRD in X, Y, Z order, with X fastest and Y upward. Air is 0 and solid IDs are the palette index plus one. The header includes origin, sample spacing and material names. Default vertical range is −128 to 256 m at 4 m spacing. Limit 64 Mi voxels. |
| `bank` | `width`, `height`, `pitch`, northwest sample centre `origin:[x,z]`, erosion `floor`, `variation`, `passes` and optional `cycles`. Supply `bed` as triples of surface height, cohesion and rain supply in little-endian float32, `mask` as bytes and initial `ash` in float32. All binary fields use Base64. Returns surface, erosion, displacement, sediment, lava, ash, water, intervals and budgets. |
| `ash`, `rain`, `coast` | Airborne parcels settle or leave the chart, moist air crosses a supplied DEM, and coastal storms move material between angular shore sections. The input structs live in [environment.rs](src/environment.rs) and [rain.rs](src/rain.rs). |
| `acoustic` | Propagate a sustained source through a supplied stiffness field. Returns cumulative rock fatigue. |
| `rock`, `support` | Sample stratified and tide-scoured contacts into sparse vertical density profiles and settle unsupported spans against a supplied floor. [Rock inputs](src/rock.rs) |
| `surge` | Solve a 63 × 24 × 29 marker-and-cell tank with 7 m cells against a spherical boundary. Supply radius, incident direction, seed in `variation`, relief, strength and a Base64 float32 bed (63 × 29, X fastest). Returns frozen occupancy, contact load, run-up height, tracers and pressure diagnostics. [Tank geometry](src/surge.rs) |

The recipe grid stores columns and sparse void intervals. It materializes a regular three-dimensional grid on export. The surge uses its own dense 3D tank. Chunk streaming, arbitrary volumetric brush edits and adaptive octrees are deferred.

To accelerate floods, build with `cargo build --locked --release --features gpu --target-dir .build` and send `"backend":"gpu"`. For the studio, set `ITER_WORLDGEN_BIN` to that executable and `ITER_WORLDGEN_BACKEND=gpu`. A requested GPU flood reports an error if no compute adapter is available.

## Local terrain models

Pass `--model-dir /path/to/model` before the studio command to register a trusted host model. Its manifest supplies a unique ID, label, starter recipe and provider path. Optional controls expose recipe fields, operations limit the process menu, and habitats supply map colours. Restart the studio after changing the local provider.

```json
{
  "id": "uplands",
  "label": "Uplands",
  "provider": "survey.py",
  "recipe": {"model":"uplands","variation":31,"uplift":100},
  "controls": [{"key":"uplift","label":"Uplift (%)","min":50,"max":180}]
}
```

The provider reads one JSON object with `recipe`, `focus`, `cycles` and `backend` from stdin and writes one survey to stdout. Python providers run under the studio interpreter. Other providers must be executable. The environment supplies the studio’s absolute `ITER_WORLDGEN_BIN`. Host code can send custom substrate to `bank`, invoke an environmental process or call the Rust crate. Provider filenames are resolved from the launch manifest. Recipes carry data. The optional [Godot bindings](bindings/godot) handle field transfer, cached queries and mesh construction.
