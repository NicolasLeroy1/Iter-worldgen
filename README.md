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

## Edit a terrain project

Open **Projets** in the [local studio](http://127.0.0.1:8765). Load a reference project under **Scènes**, or import a terrain under **Terrain**. A floating-point OpenEXR stores heights in metres. For a grayscale PNG, enter the elevations represented by black and white. In both formats, set the metres per sample.

In **Pas à pas**, move the playhead to the terrain you want to work on, select a process and place it on the map. The studio shows the end of that gesture. Inserting a gesture in the middle of a pass pauses it and shifts its remaining cycles later. Switch to **Pipeline** to edit the same project and select **Exécuter toute la recette** to simulate it at full resolution. Both modes retain the placed gestures, their order and the physical settings.

Use **Événements** to place, order and tune processes. Under **Placer un motif**, choose a catalogue motif or import a motif JSON, set its position, bearing and radius, then append it to the current project as a chapter. Use **Masques** to paint process influence or protect existing material. Free water can still cross protected cells. Use **Aperçu rapide** when exploring a draft, and turn it off to inspect the full grid. **Enregistrer .iwg** saves the substrate, masks, materials, events and active cycle in one file. **Ouvrir un projet** can also start from an existing terrain recipe or a portable motif.

For a plate boundary, place **Convergence de plaques**, **Rift continental** or **Faille transformante** and set the bearing along its strike. To grow terrain around a seed, place **Racines géantes** or **Mycélium géant** and advance the playhead. Use the **Racines** or **Mycélium** map layer to measure the embedded network’s equivalent thickness in metres. The DCC layers `root-thickness.exr` and `mycelium-thickness.exr` carry those measurements into your scene. The growth model produces ground displacement and subsurface thickness fields. Above-ground tree or mushroom geometry can be authored in the DCC using these fields.

| Scene | What to inspect |
| --- | --- |
| **Le bassin côtier** | Use **Eau libre** at cycle 38 to locate the flood. Compare cycles 38 and 54 to see which river banks lost material and where it accumulated. The protected terrace lies at X −140 m, Z −20 m. |
| **Les deux coulées** | Compare cycles 24 and 44 to isolate the second basalt flow. Cycle 56 shows how runoff reworked the surrounding slopes. |
| **Le passage sous la craie** | Open **Coupe** through X 200 m, Z 176 m, then move from cycle 20 through 26 to 32. Watch the excavation advance into a covered gallery. Switch to **Cavités** to follow the underground voids in 3D. |
| **Le bois du rift** | Compare cycles 0 and 20 to see the graben and its raised shoulders. Inspect **Racines** at cycle 44 and **Mycélium** at cycle 66. Comparing 20 to 66 isolates the ground lifted by both colonies. |

### Transfer the selected cycle to a DCC

Choose the comparison start cycle and move the playhead to the terrain you want to deliver. **Exporter DCC** produces a ZIP with linear OpenEXR height, material masks, water depth and relief change layers. The package manifest records sample spacing, origin, axes, frame and engine version. The `terrain.glb` mesh includes the terrain surface and any rock–air boundaries of its galleries. [Export formats](ENGINE.md#project-exchange)

- In Houdini, load `height.exr` with **HeightField File** as the height layer. Set the physical size from the manifest and position the first sample at the documented cell centre. Load each additional EXR at the same size, origin and orientation. Use the named material masks to blend surface treatments. [Houdini HeightField File](https://www.sidefx.com/docs/houdini/nodes/sop/heightfield_file)
- In Blender, import the GLB with **File → Import → glTF 2.0**. Use the imported mesh for the terrain surface where you need open caves. The position and size are expressed in metres. Inspect the access and surviving roof against the studio section. [Blender glTF import](https://docs.blender.org/manual/en/latest/addons/scene_gltf2.html)

The reference scenes use a 513 × 513 grid at 4 m spacing. To reproduce their checks and report simulation times, use the built native engine.

```sh
python -m studio.verify_scenes --size 129
python -m studio.verify_scenes
```

### Catalogue tools

**Sculpture** lets you place, reorder and edit individual operations, move the playhead to the end of one operation, and undo changes. The sculpt layer shows loss and deposition during the active operation. **Climat** edits the substrate and weather events. Click a map to probe it, use the arrows to move the probe and Enter to apply the selected tool. Export the complete recipe from any cycle, or export the selected numerical layer as an ASCII Grid.

The studio ships with a [terrain workbench](http://127.0.0.1:8765/?model=workbench) and an [erosion massif](http://127.0.0.1:8765/?model=massif). The workbench offers a seabed, coastal shelf and river terraces. Set the physical scale and rock properties under **Climat**. A karst pass leaves subsurface galleries visible in the section. A flood pass leaves a measurable water depth. **Volume 3D** exports material voxels for the selected cycle. Open another project's terrain locally with `python lab.py --model-dir /path/to/terrain_model`. Its recipe, controls and region names appear in the same studio and API. [Model interface](ENGINE.md#local-terrain-models)

## CLI and HTTP

Run a complete pipeline with `python lab.py pipeline study.iwg --out final.json`. The command runs every authored cycle at full project resolution, including events after the saved playhead. It also accepts project JSON, a legacy recipe or a portable motif. Choose `--out terrain.zip` to produce the editor’s DCC package with a change map measured from cycle zero.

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

The oblique studio print visualizes the upper surface. Use the atlas section to inspect voids and buried contacts. [Terrain processes available to motifs](ENGINE.md#iterative-operations)
