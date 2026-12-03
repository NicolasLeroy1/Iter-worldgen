# Iter Worldgen Engine & Protocol Reference

## World Representation & Coordinates

- **Coordinate frame**: Right-handed metres where `+X` is east, `+Y` is up, and `-Z` is north (`origin` locates the northwest sample cell corner; sample centres lie at `origin + pitch * (i + 0.5, j + 0.5)`). Grids span 17–513 samples per axis at 1–64 m pitch, up to `±10,000,000 m` horizontal origin and `±32,768 m` elevation.
- **Hybrid substrate (`src/grid.rs`, `src/voxel/`)**: Combines regional float32 fields with per-column ordered stratigraphic horizons (`strata`), locally refined surface cells, sparse adaptive material octrees (`voxel_bricks`, up to 64 blocks / 52 depth levels, inheriting via material `255` and carving air via `0`), and copy-on-write fracture octrees.
- **Hydrology (`src/water.rs`, `src/water/compartments.rs`, `src/influence/tools.rs`)**: Both open-sky sheets and stacked roofed cave compartments exchange volume through shared open faces above sill height and maintain consistent drainage across coarse and refined footprints (`water::after_edit`). Persistent `spring` and `drain` influences support open-rim outlets, `evaporation`, `water_table` recharge, and alluvial delta deposition. Optional GPU flood acceleration builds with `--features gpu`.
- **Sea level (`recipe.sea_level`)**: Explicit `Option<f32>` chart datum (`0.0` by default; `null` for dry/alpine basins) shared across beach deposition, coastal drift, storm surge, voxel sea sampling, surveys, and DCC manifests.
- **Persistent state**: Landmark trees retain branching shoot/root skeletons (`src/tree.rs`) and habitat `biome_type` classification; settlements track centres, lot/route grading targets, structures (including masonry `"wall"` armor), routes (`traffic` + emergent washout detours), and navigable berths (`src/settlement.rs`); `Grid::props` stores procedural physical scatter (`boulder`, `deadwood`, `reed`, `outcrop`); strike-slip transform faults track sub-cell fractional shear in `Grid::transform_accum` before shifting full columns, settlements, props, strata, and seams.

## Operations & Concurrent Markovian Engine

Each project tick advances deterministically as `S(t+1) = F(S(t), I(t))`:

| Domain | Operations / Processes |
| --- | --- |
| Geology & surface | `vent`, `talus`, `runoff` (Priority-Flood depression filling), `wind`, `dune`, `resonance`, `ward`, `beach` |
| Tectonics | `fault`, `convergence`, `rift`, `transform` |
| Subsurface & minerals | `flood`, `karst`, `crystal`, `excavate` |
| Growth & ecology | `roots`, `mycelium`, `giant_tree`, `giant_mushroom`, `forest`, `herbs`, `succession` |
| Settlements | `building` (cottage, tower, mill, market, storehouse, workshop, farmstead, vineyard, fishery, refuge), `town`, `port`, `farm`, `road`, `ruin` |
| Coupled influences (v2) | `orographic_rain`, `coastal_drift`, `rock_collapse`, `spring`, `drain`, `dam`, `weather`, `snow`, `glacier`, `wildfire`, `storm_surge`, `seismic_fatigue`, `quarry`, `wall`, `scatter`, plus dated `rain`, `ash`, `excavate` |
| Starters (`recipe.substrate`) | `0` seabed, `1` coastal shelf, `2` fluvial terraces, `3` flat plain (`0 m`), `4` stratified mesa plateau |

### Revision 1 & 2 Project Limits & Semantics

- **Schema (`format: "iter-worldgen-project"`, `revision: 1 | 2`)**: Revision 2 adds concurrent `influences`, explicit `total_cycles`, `recipe.sea_level`, and `floor`. Both revisions support up to **512 cycles** and **128** operations, dated events, inserted strokes, or concurrent influences (`max_json_bytes: 4 MiB`, `.iwg` archive limit **32 MiB** with `voxel_bricks` stored in `assets/voxels.json`).
- **Concurrent scheduling (`src/influence.rs`, `src/project.rs`)**: Each influence defines `id`, `kind`, `start_tick`, `end_tick`, `cadence`, optional `phase_order`, `priority` (`0..1`), optional painted `mask`, optional `evaporation` / `snowline_m` / `prop_kind`, and optional `field_mask` (`{field, min?, max?, feather?, invert?, frozen?}` over `elevation`, `slope`, `water_depth`, `moisture`, `habitat`, `canopy_shade`, `soil_thickness`, `lava_thickness`, `regolith`, `insolation`, `snow_depth`, or `wetness`).
- **Diagnostics**: Active influences run deterministically by `(phase_order, index)`. `survey.influence_reports` logs executed ticks, delta volume, and stall/no-op reasons (`muted`, `outside_schedule`, `empty_mask`, `equilibrium`). All operations support `muted: true` and checkpoint prefix reuse on replay (`World::open`, `World::seek`, `World::voxels`).

## Native CLI & IPC (`iter-worldgen`)

Build with `cargo build --release --locked --target-dir .build`. JSON requests arrive on stdin or file path; surveys return base64 float32 fields, sparse sections/cavities, water compartments, plant/settlement/mineral records, and operation/influence budgets.

| Command | Purpose |
| --- | --- |
| `info` | Engine/protocol versions (`protocol: 1`, `project_protocol: 2`), materials, voxel palette, capabilities. |
| `sample`, `bank` | Replay a recipe or raw caller substrate + `voxel_bricks` and emit a survey. |
| `volume` | Sample a world-space XYZ window (`max 64 Mi voxels`) or full vertical slice as uint8 `NRRD0005`. |
| `project-validate`, `project-sample`, `project-tile`, `project-stream` | Validate, sample surveys, sample voxel tiles, or run persistent line-delimited project streaming. |
| `rain`, `ash`, `coast`, `rock`, `support`, `acoustic`, `surge` | Standalone physical solvers reused by the project and bindings. |

## Studio HTTP API (`lab.py` & `studio/`)

The local studio server separates lightweight simulation workers from heavy geometry/DCC export workers (`studio/jobs.py`), with persistent native subprocess management and stderr ring-buffer diagnostics (`studio/engine.py`).

- **API v1 (`/api/v1/*`)**: `GET /catalog`, and `POST` routes for `/compose`, `/capture`, `/compare`, `/inspect`, `/plate`, `/volume`, and `/sample` (32 KiB limit on compose/capture; 32 MiB+ on project payloads).
- **API v2 (`/api/v2/*`)**:
  - `GET /scenes`, `GET /scenes/{id}`, `GET /plant-meshes`
  - `POST /project/open`, `POST /project/save`, `POST /heightmap`, `POST /mask`
  - `POST /jobs` (`kind`: `simulate` | `compare` | `export`), `GET /jobs/{id}`, `GET /jobs/{id}/result`, `DELETE /jobs/{id}`
  - `GET /jobs/{id}/surface-mesh`, `GET /jobs/{id}/tree-mesh/{plant_id}` — streamed/cached WebGL2 float32 meshes without survey re-upload (`POST /surface-mesh` & `POST /tree-mesh` remain supported).

## DCC Exchange, Godot 4 & Local Models

- **DCC v2 ZIP (`studio/dcc.py`)**: Writes linear float32 `Y`-channel OpenEXRs (`height.exr`, `soil-id.exr`, `slope.exr`, `materials/NN.exr`, `masks/{protection,influence}.exr`, `snow-depth.exr`, `water-table.exr`, water/ash/erosion/tissue/cover/sand/change layers), RGB `normal.exr`, RGBA material splats (`splat-0.exr..splat-2.exr`), linear-RGB indexed glTF 2.0 meshes (`terrain.glb` or tiled `terrain-tile-R-C.glb`, `surface-water.glb`, `cave-water.glb`, `vegetation.glb`, `settlements.glb`, `minerals.glb`, `props.glb`), and `manifest.json` with `sea_level_m` and SHA-256 `checksums`.
- **Godot 4 (`bindings/godot/`)**: `Native`, `SculptGrid`, `SculptPass`, `TerrainMaterial`, `MapWeatherEvent`, and `ProjectSession` wrap native CLI replay, v2 `influences`, `sea_level`, and `project-tile` voxel streaming.
- **Custom providers**: `--model-dir` mounts a directory with a model manifest (`id`, `label`, `provider`, starter `recipe`, optional `controls`); providers accept `{recipe, focus, cycles, backend}` on stdin and emit a survey JSON on stdout.
