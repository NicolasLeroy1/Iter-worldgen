# Iter Worldgen

Iter Worldgen is a physically-based, iterative environment studio built around a Markovian simulation engine (`S(t+1) = F(S(t), I(t))`) shared by the local web studio, CLI, Python/DCC pipeline, Godot 4 bindings, and MCP server.

| Le dernier havre | La marche des braises | La cloche ensevelie |
| --- | --- | --- |
| ![A crescent protecting an open harbour](lab/gallery/last-harbour.webp) | ![A chain of raised basalt across a strait](lab/gallery/ember-road.webp) | ![An eroded ring on a raised plateau](lab/gallery/buried-bell.webp) |

## Quickstart

Requires Python 3.10+ and a Rust toolchain (Cargo). The host compiles the pinned release binary into `.build/release` on first run, or uses `ITER_WORLDGEN_BIN` if set.

```sh
python3 -m venv .venv
. .venv/bin/activate
python -m pip install -r requirements.txt
python lab.py
```

Open `http://127.0.0.1:8765`. Add `--host 0.0.0.0` with `ITER_WORLDGEN_PASSWORD` set for HTTP Basic auth (username `studio`), or `--model-dir /path/to/model` to mount a custom terrain provider.

## Studio Workflow

The unified workspace (`revision` 1 and 2) combines timeline authoring, concurrent processes, 3D inspection, and DCC delivery:

- **Terrain & Scenes**: Load a shipped study under **Scènes**, start a blank terrain (`substrate` 0–4 including flat plain & stratified mesa plateau), set `floor` / `total_cycles` / `sea_level`, import linear OpenEXR or 8/16-bit grayscale PNG heightmaps in metres, or sculpt local voxel cuts directly into sparse octrees (`Air`, `Eau`, rock/soil materials).
- **Sequential Passes, Concurrent Influences & Rigs**: Mix ordered passes with concurrent `influences` (`start_tick`, `end_tick`, `cadence`, `phase_order`, `priority`), derived field masks (`elevation`, `slope`, `water_depth`, `moisture`, `habitat`, `canopy_shade`, `soil_thickness`, `lava_thickness`, `regolith`, `insolation`, `snow_depth`, `wetness`), and reusable **Markovian Rigs** (`studio/rigs.json`). Tools span hydrology (`spring`, `drain`, `dam`), climate (`orographic_rain`, `snow`, `glacier`, `storm_surge`, `coastal_drift`), geology (`weather`, `seismic_fatigue`, `rock_collapse`, `quarry`), disturbance (`wildfire`, `ruin`), and dressing (`wall`, `scatter`).
- **Live Simulation Transport & Comparison**: Use ▶ Play / Pause / `+1` / `+5` controls, mute/audition operations, branch non-linear history, scrub the timeline, frame saved camera bookmarks, and compare A/B cycles interactively.
- **Views & Masks**: Inspect 2D layers (including `slope`, `insolation`, `snow`, `water_table`, and live `field_mask` filter preview), stratigraphic 2D cross-sections, WebGL2 **Relief 3D** (shadow-mapped terrain with snow shading, Fresnel water, vegetation, settlements/walls, scattered props, crystals, bearing gizmo, and Z clipping plane), **Cavités et racines**, and **Voxels**.

![A mature giant tree, a fruiting mushroom cluster and young forest alongside the estuary beach](lab/gallery/living-shore.webp)

| World Tree growth comparison | Stacked cisterns voxel sections |
| --- | --- |
| ![World Tree at cycle 8 and cycle 44](lab/gallery/world-tree-review.webp) | ![Material sections at cycles 0, 8 and 32](lab/gallery/stacked-caves.webp) |

## DCC Export & Pipeline

Export `.iwg` archives (up to 32 MiB, storing voxel bricks in `assets/voxels.json`) or DCC packages (`.zip`) containing:

- **Linear OpenEXR layers**: `height.exr`, `soil-id.exr`, `normal.exr`, `slope.exr`, `splat-0.exr..splat-2.exr`, material masks (`materials/NN.exr`), authored masks (`masks/protection.exr`, `masks/influence.exr`), hydrology/climate/deposit/tissue layers (`water-depth.exr`, `water-head.exr`, `water-table.exr`, `rain-supply.exr`, `snow-depth.exr`, `ashfall.exr`, `mobile-ash.exr`, `beach-sand.exr`, `root-thickness.exr`, `mycelium-thickness.exr`, `herb-cover.exr`, `flower-cover.exr`), and signed `change.exr` / `last-operation-delta.exr`.
- **glTF 2.0 geometry**: indexed `terrain.glb` (or chunked `terrain-tile-R-C.glb` with `--tiles N`, smooth normals + dual UV sets), `surface-water.glb`, `cave-water.glb`, instanced/specimen `vegetation.glb`, `settlements.glb`, `minerals.glb`, and `props.glb` (linear vertex colors + semantic PBR materials), indexed in a `manifest.json` with `sea_level_m` and SHA-256 `checksums`.

See [ENGINE.md](ENGINE.md) for the schema, protocols, HTTP routes, and solver model, and [studio/regions/README.md](studio/regions/README.md) for the regional studies.

## CLI, Verification & MCP

Run headless replay, exports, plates, volumes, or checks from `lab.py`:

```sh
python lab.py pipeline studio/examples/world-tree.json --out world-tree.zip --cycles 44 --start 8
python lab.py compose last-harbour --bearing 25 --out harbour.json
python lab.py plate --recipe harbour.json --palette lichen --out harbour.png
python lab.py volume --recipe harbour.json --bottom -96 --top 120 --vertical-pitch 2 --out coast.nrrd
python lab.py check                 # Rust + Python suites + reference scenes
python lab.py check --browser       # Includes headless Chrome E2E verification
python -m studio.verify_scenes      # Reference scene regression suite
python -m studio.verify_regions     # Visual primitive & regional benchmark suite
```

For MCP clients (stdio transport via the official MCP Python SDK):

```json
{
  "mcpServers": {
    "iter-worldgen": {
      "command": "/absolute/path/to/iter-worldgen/.venv/bin/python",
      "args": ["/absolute/path/to/iter-worldgen/lab.py", "mcp"]
    }
  }
}
```

Exposed MCP tools: `worldgen_catalog`, `worldgen_compose`, `worldgen_capture`, `worldgen_compare`, `worldgen_inspect`, `worldgen_plate`, `worldgen_influences_catalog`, and `worldgen_project_step`.
