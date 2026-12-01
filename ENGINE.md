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
| `convergence` | Orient the bearing along a plate boundary. Facing along strike, an overriding ridge rises on the right and a trench subsides on the left. The budget separates uplift and subsidence in m³. |
| `rift` | Extension lowers a central graben between two rising shoulders. The bearing sets the graben’s long axis. |
| `transform` | The right flank slips along strike and the left slips in the opposite direction. Slip accumulates in grid steps and carries solid columns with their deposits and cavities. `shifted_column_steps` counts one column moving one grid step. |
| `roots` | A giant root system grows from the placed seed into neighbouring cells. Thick axes fork into lateral roots. Moisture accelerates growth and harder ground resists it. Local thickening lifts the overlying strata. |
| `mycelium` | A spreading colony builds a finer network of embedded cords. Moist, compliant ground favours advance and local thickening heaves the terrain. |
| `flood` | Add water near a source. Neighbouring columns exchange water according to their free-surface heights. The closed domain retains the supplied volume. Inspect depth in **Eau libre**. |
| `karst` | Moisture dissolves a winding underground seam along strike. Rock properties determine the rate. Cavities merge and thin roofs can break through. Use the section view to see a surviving roof. |

Both growth processes use bearing to orient the network and radius to bound its reach. The optional survey fields `roots` and `mycelium` store the equivalent embedded thickness in metres per cell as little-endian float32. An absent field means zero thickness throughout the survey. Each growth budget reports both embedded volume (`growth_m3`) and the resulting uplift (`uplift_m3`). In this model, one cubic metre of tissue displaces one cubic metre of ground.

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

## Terrain projects

The studio project document has `format: "iter-worldgen-project"`, `revision: 1` and a native `recipe`. Optional fields include `events`, `strokes`, `masks`, `substrate` and `view`. An `.iwg` ZIP stores the metadata in `project.json` and stores numerical assets separately. JSON requests use base64 for those assets.

- `substrate.elevation` is a row-major, little-endian float32 raster in metres. Its dimensions and spacing come from the recipe. `substrate.origin` locates the northwest **corner**. The centre of column `i`, row `j` is `origin + pitch × (i + 0.5, j + 0.5)`.
- `masks.protection` and `masks.influence` contain one byte per cell. A nonzero protection byte blocks solid changes at that cell, including incoming sediment. Water remains mobile. Influence scales process strength from 0 to 255. Apply masks in the same row order as the substrate.
- `events` adds dated changes keyed by unique `id` and integer `cycle`. Rain and ash use the existing placement fields and become visible at their boundary cycle. `excavate` takes `radius` and `depth` in metres, a `path` of world X/Z points, and a `duration` in cycles. A single-point operation can use `x` and `z`. A directed cut can also use `length` and `bearing`. The first excavated state appears one cycle after the event starts. The operation reports the material removed from the terrain.
- `view.cycles` stores the active frame. A value of −1 selects the end. `view.layer` stores the map layer.
- `strokes` lists gestures in creation order. For example, `{"id":"grove-1","at":8,"process":{"kind":"roots","cycles":6,"strength":1.5,"radius":100,"x":24,"z":36,"bearing":15}}` inserts six growth cycles after displayed cycle 8. Each `at` is measured on the timeline already containing the earlier entries in the list. An interrupted pass or excavation resumes from its previous phase after the gesture. Projects support up to 32 gestures and 128 total cycles.

The Python host dispatches project simulations to the persistent CPU runner. A checkpoint holds the data and phase required for a deterministic resume on the same engine and platform. Edits invalidate the affected suffix. An optional lower-resolution preview keeps the terrain centred at the same world location. Export and comparison use authoritative full-resolution samples.

The standalone `project-sample` command accepts `{project, cycles}` and returns a survey. The `project-stream` command accepts the same request as one JSON line per sample and returns one line containing `{survey}` or `{error}`. A project survey reports `cycle`, `total_cycles`, `events_applied` and the erosion `floor` in metres. With gestures, `base_cycle` locates the playhead on the underlying recipe and `strokes_applied` reports the strokes reached so far.

The local studio exposes these HTTP routes under `/api/v2`.

| Route | Request and result |
| --- | --- |
| `GET /scenes`, `GET /scenes/{id}` | Return reference scene metadata or an editable project. |
| `POST /project/open` | Read a raw `.iwg` file, JSON recipe or portable motif. Returns `{project}`. |
| `POST /project/save` | Encode `{project}` as an `.iwg` archive. |
| `POST /heightmap?filename=...&pitch=...` | Read a raw floating-point EXR or 16-bit grayscale PNG. PNG requires `min_height` and `max_height` query parameters. Returns `{substrate}` with the decoded raster, origin and grid dimensions. |
| `POST /jobs` | Queue `{kind, project, cycles?, start?, preview?, include_field?}`. Kinds are `simulate`, `compare` and `export`. Set `start` to the comparison baseline. Set `preview` on a simulation to request a smaller grid. Comparisons include a signed change raster by default. Returns HTTP 202 and `{id}`. |
| `GET /jobs/{id}` | Read the job's `status`, `progress` and any `error`. |
| `GET /jobs/{id}/result` | Read the survey, the comparison JSON or the DCC ZIP after success. |
| `DELETE /jobs/{id}` | Request cancellation of a queued or running job. |

### Project exchange

The DCC package includes a `manifest.json` and numerical images. Treat their values as linear data. The `Y` channel stores float32 values in row-major order. Rows run from north to south. Columns run from west to east.

| Layer | Value |
| --- | --- |
| `height.exr` | Surface elevation above the project datum in metres. |
| `soil-id.exr` | Surface material index in the manifest palette. |
| `materials/NN.exr` | Binary mask for one surface material, named in the manifest. |
| `water-depth.exr` | Free-water depth in metres. |
| `change.exr` | Signed difference from the selected baseline to the exported cycle, in metres. |
| `last-operation-delta.exr` | Signed relief change during the active operation, in metres. |

The studio package includes `terrain.glb`. Its terrain and cavity faces share the raster reference frame. X points east, Y points up and Z points south. Units are metres. The geometry follows the faces of the simulation columns and retains their horizontal sampling step. The manifest identifies the assets and records the baseline, exported cycle and engine.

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
