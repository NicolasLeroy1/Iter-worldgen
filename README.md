# Iter Worldgen

Iter Worldgen is a landscape studio for sculpting terrain through successive events. Give a tide a direction, an erodible shore and a spell that stops the water. Over repeated cycles, rock gathers along the exposed rim and leaves a sheltered basin behind it. Rotate the event or replay it on a different substrate to see where the shore changes.

| Le dernier havre | La marche des braises | La cloche ensevelie |
| --- | --- | --- |
| ![A crescent protecting an open harbour](lab/gallery/last-harbour.webp) | ![A chain of raised basalt across a strait](lab/gallery/ember-road.webp) | ![An eroded ring on a raised plateau](lab/gallery/buried-bell.webp) |
| The sea meets a keeper’s mantle. Look for the inner edge of the crescent. | Three migrating vents trace the crossing of the fire bearers. Runoff opens passages between their old stops. | The last toll travels out through the plateau. Displaced stone marks the edge of its reach. |

These prints come from the simulated surfaces. Each study opens as an editable JSON recipe with a variation number and named operations. The studio, HTTP service and agent tools share the same Rust engine.

## Follow a landscape through time

Open the [broken ford](http://127.0.0.1:8765/?motif=broken-ford). A rupture cuts across an older river. On the high bank, exposed sandstone holds an edge. Across the channel, part of the clay bed sinks below water level. The plate below comes from the same recipe you can edit in the studio.

![A fault crossing the river terraces, rendered from the survey](lab/gallery/broken-ford.webp)

1. Choose **Placement**, click the intended crossing, then set the strike and radius. The rings show the footprints of the individual operations. **Durée** shortens a chapter to fit the remaining cycle budget.
2. **Créer une étude** starts on the selected substrate. **Ajouter au terrain actuel** appends the chapter to the open model. The Sculpture tab keeps each chapter’s operations editable.
3. Choose **Traces entre cycles**. Set the first cycle beside the view selector and the last on the timeline. Ochre marks lower ground and green marks higher ground. The report measures shorelines crossing sea level and the area changed by at least 10 cm.
4. Under **Mes motifs**, capture a chapter or the whole sequence. Give it an event and a visible trace, then export its JSON. Import it in another session to move, rotate or resize it. The capture uses the centre, bearing and radius shown in the placement form.

## Run the studio

Use Python 3.10+ and a Rust toolchain with Cargo. The studio builds the pinned native executable in `.build/release` on first launch. Set `ITER_WORLDGEN_BIN` to use an existing build. A standalone Rust application can use the library directly.

```sh
python3 -m venv .venv
. .venv/bin/activate
python -m pip install -r requirements.txt
python lab.py
```

Open the [local studio](http://127.0.0.1:8765). In **Histoires**, choose a motif, set its scale and bearing, then create a study or append its operations to the active recipe. Scrub **Chronologie** to see how its silhouette emerged. Choose the light or dark rock face by rotating the viewpoint. Export a PNG from the current view.

**Sculpture** lets you place, reorder and edit individual operations, move the playhead to the end of one operation, and undo changes. The sculpt layer shows loss and deposition during the active operation. **Climat** edits the substrate and weather events. Click a map to probe it, use the arrows to move the probe and Enter to apply the selected tool. Export the complete recipe from any cycle, or export the selected numerical layer as an ASCII Grid.

The studio ships with a [terrain workbench](http://127.0.0.1:8765/?model=workbench) and an [erosion massif](http://127.0.0.1:8765/?model=massif). The workbench offers a seabed, coastal shelf and river terraces. Set the physical scale and rock properties under **Climat**. A karst pass leaves subsurface galleries visible in the section. A flood pass leaves a measurable water depth. **Volume 3D** exports material voxels for the selected cycle. Open another project's terrain locally with `python lab.py --model-dir /path/to/terrain_model`. Its recipe, controls and region names appear in the same studio and API. [Model interface](ENGINE.md#local-terrain-models)

## CLI and HTTP

```sh
python lab.py compose last-harbour --bearing 25 --out harbour.json
python lab.py plate --recipe harbour.json --palette lichen --out harbour.png
python lab.py sample --recipe harbour.json --cycles 16 --out headland.json
python lab.py chart --recipe harbour.json --out chart.svg
python lab.py volume --recipe harbour.json --bottom -96 --top 120 --vertical-pitch 2 --out coast.nrrd
python lab.py compose broken-ford --out ford.json
python lab.py compare --recipe ford.json --start 0 --end 32
python lab.py capture --recipe ford.json --title "Lost crossing" --event "The banks separated" --trace "A step across the river" --out crossing.json
python lab.py compose crossing.json --bearing 80 --radius 420 --out eastern-ford.json
python lab.py check
```

The lab serves a local JSON API at `http://127.0.0.1:8765/api/v1`. POST requests take a JSON object up to 32 KiB.

| Route | Request and result |
| --- | --- |
| `GET /catalog` | Lists motifs, visible traces, constituent processes, suggested palettes, models and limits. |
| `POST /compose` | Supply a catalogue ID or a portable motif in `motif`. Optional `x` and `z` locate the centre in metres, `radius` sets scale (120–1,100 m), `bearing` rotates it clockwise from north (0–359°), `intensity` scales process strengths (0.25–1.25) and `variation` seeds the terrain. `duration` scales cycle counts (0.25–1). `substrate` selects the starting bed (0–2). Returns an editable workbench recipe. |
| `POST /capture` | Supply `passes`, `title`, `event` and `trace`. Optional placement and palette define the motif’s reference frame and print. Returns portable JSON. |
| `POST /compare` | Supply `recipe`, optionally `start`, `end` and `focus`. Returns change volumes, areas and extrema. `include_field: true` adds a georeferenced float32 difference grid. |
| `POST /inspect` | Supply a `recipe` and optionally up to 32 `probes` as `[x,z]` pairs. Returns the emerged area, elevation range, peak position, material budgets and sampled cells. |
| `POST /plate` | Supply a `recipe` and optional `palette`, `azimuth` (0–359°) and relief `exaggeration` (0.5–5). Returns an oblique 1120 × 620 PNG. |
| `POST /volume` | Supply a native recipe, optional cycle limit, bottom and top elevations and `vertical_pitch`. Returns a material volume in NRRD format. |
| `POST /sample` | Supply a `recipe` to receive the complete survey as gzip-compressed JSON, including material columns, elevation and change fields. |

The three survey routes accept `cycles` (0 for substrate, −1 for the complete recipe) and `focus` (−1 for the whole terrain, or an index from the survey’s regions). North is decreasing Z. The standalone [engine reference](ENGINE.md) covers coordinates, material budgets, section data and the native library and subprocess interfaces.

## MCP for agents

Register the stdio server with your MCP client. Use absolute paths to the installed interpreter and launcher. A client starts its own host and can work with the browser closed.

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

Use `worldgen_capture` to preserve an authored motif and `worldgen_compare` to locate the strongest trace between two cycles. Call `worldgen_catalog` to find an event, then `worldgen_compose` for its recipe. Give that recipe to `worldgen_inspect` at two different cycles to measure what changed. `worldgen_plate` returns the landscape as an MCP image. Each request carries its own recipe and the server keeps a bounded survey cache. The implementation uses the [official MCP Python SDK](https://github.com/modelcontextprotocol/python-sdk).

## Author another event

Add a motif to [studio/motifs.json](studio/motifs.json). Write its remembered event, the visible feature an artist can look for and a sequence of named operations. `along` and `across` locate each source in fractions of the motif radius, `reach` scales its radius and `turn` rotates its bearing. Compose and inspect at intermediate cycles to check that the event actually produces that feature. Store a thumbnail of the resulting plate as `lab/gallery/<motif-id>.webp`.

The nine editable processes are migrating lava, talus, runoff, wind, resonance, a coastal ward, tectonic rupture, flooding and karst dissolution. The local solvers commit material transfers over the working footprint and its receiving neighbours. The oblique studio print visualizes the upper surface. Use the atlas section to inspect voids and buried contacts.
