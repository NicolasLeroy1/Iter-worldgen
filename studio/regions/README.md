# Medieval region studies

Run `python -m studio.verify_regions` for the one-tool studies. Each applies one gesture and asks one visual question. Open the generated `index.html`, compare the three stages, and record a verdict and a short note if you wish. Where a painting inspired the tool, inspect that detail in the adjacent reference. The regional briefs below combine the same tools into places. Open **Scènes** in the studio to edit a region and scrub its bookmarks.

## Inhabited landscapes

![Four medieval environment concepts, showing two riverbank districts, a flooded abbey valley, a blocked mountain pass and a storm-altered harbour.](../../lab/gallery/regions-settled.webp)

| Panel | Region | What to look for during replay | What would complete the setting |
|---|---|---|---|
| Upper left | **Twinbank and the Broken Crossing** | The wool market and the eastern quarter grow separate lanes. Their connecting route spans the river. Compare its intact deck and buildings with the same structures after the rupture and ruin passes. | Goods and traffic explain demand for a ferry, repair or alternative crossing. |
| Upper right | **Millvale Abbey** | A waterside mill and farmstead take shape. Compare the flooded lower fields with the plots that remain above the waterline. | The mill draws water through its sluice. Farmers respond to how long the strips stay under water. |
| Lower left | **The Watchtower at Scree Gate** | A tower rises on a buildable shoulder. Follow its approach road into the notch before scree descends. | Pack traffic finds a viable traverse after the rockfall. The watchtower stands or fails according to the support beneath it. |
| Lower right | **Salt Haven** | Two fishing landings develop separate piers, quays and stores. The storm reaches the marsh and transports loose sand across the approach. | Tides, boat draft and changing reed beds determine whether a landing remains usable. |

### The Five Wards of Dunmere

![City concept for Dunmere, with dense market wards and workshops sharing a medieval harbour.](../../lab/gallery/regions-port-city.webp)

Open **The Five Wards of Dunmere** or run `python -m studio.verify_regions --region harbour-city`. Follow the harbour stores, quay market, upland fair, workshops and residential infill across five bookmarks. Inspect the shore at the opening stage, then trace its connections to the inland wards at cycle 128. Freight volumes, land prices and lot subdivision remain goals for the city simulation.

## Frontier landscapes

![Four frontier concepts, showing pilgrims detouring through dunes, an abandoned charcoal clearing, refugees in a chalk gallery and vines on an ash-covered slope.](../../lab/gallery/regions-frontier.webp)

| Panel | Region | What to look for during replay | What would complete the setting |
|---|---|---|---|
| Upper left | **The pilgrim road under sand** | The shelter gains a road along the strand. Wind carries the beach’s existing sand inland and deposits it across sections of the road. | Pilgrim traffic wears a connected detour once the old route is buried. |
| Upper right | **The abandoned charcoal coppice** | A hamlet grows in the woodland clearing. After its houses fall into ruin, existing trees seed new growth and shelf fungi fruit near the clearing. | Woodcutters create a coppice economy. When they leave, stools resprout and deadwood feeds fungi. |
| Lower left | **Shelter under the chalk downs** | Two wet periods hollow a gallery and breach its roof. A timber refuge rises on a dry chamber floor accessible from daylight. Use **Cadrer l’abri en coupe** to inspect its framing and bunks beneath the downs. | Displaced people choose a new route or move to another refuge when their entrance floods. |
| Lower right | **Vine terraces below the vent** | Runoff transports ash downslope. Growers cut benches and establish trellised vine parcels around a farmstead. | The vines mature and yield harvests according to their age, soils and access to water. |

## Fantasy landscapes

![Four fantasy concepts, showing a mountain tree growing over a well, a flooded mushroom causeway, a hillside crystal mine and a caldera settlement.](../../lab/gallery/regions-fantasy.webp)

| Panel | Region | What to look for during replay | What would complete the setting |
|---|---|---|---|
| Upper left | **Crownwell** | The pilgrims’ shelter gives the tree a human scale. Watch its crown widen and its roots descend into the ridge above an earlier gallery. | A working well keeps its identity as roots crack the masonry and change the water supply. |
| Upper right | **Lantern Fen** | A road and bridge connect the keeper’s house to the far bank. Floodwater reaches their approaches before the mycelium and tall bell caps develop. | Travellers detect flooded approaches and find another safe crossing. |
| Lower left | **Crystal Delving** | A dry upland fracture bears visible crystal tips and a seam that intersects a roofed gallery. A town grows on the neighbouring shoulder. | Miners follow the seam, excavate an accessible face and move spoil away from the homes. |
| Lower right | **Dragon Caldera** | A hamlet rises after the first eruption. A second flow and a ruin pass damage the old quarter, then houses grow on a different part of the rim. | People sense the lava hazard and decide when and where to evacuate and rebuild. |

## Saint Orra’s New Isle

![Concept for Saint Orra’s New Isle, a low basalt skerry with a pale beach and a sheltered flowering meadow.](../../lab/gallery/regions-isle.webp)

Fishers remember hauling their nets across this spot before the island existed. Three gestures raise rock, supply sand and introduce flowering plants. Look for the change from exposed black rock to a pale strand and sheltered flowering ground. The fishing boat in the painting gives a sense of scale.

![Native terrain surveys at cycles 0, 12, 18 and 50 showing the tidal bed, first rock, new shore and final flowering cover.](saint-orras-stages.webp)

## Visual review and timing

Each inhabited region has a landscape view and a closer view of the same simulated features, and Crystal Delving includes its geological section.

```sh
python -m studio.verify_regions
python -m studio.verify_regions --tool giant_mushroom
python -m studio.verify_regions --tool karst --size 257 --out output/karst-review
python -m studio.verify_regions --tool town --tool farm --size 513 --out output/visual-benchmarks/hillside-513
python -m studio.verify_regions --tool road --size 513
python -m studio.verify_regions --road-grade 8 --size 513
python -m studio.verify_regions --all
```

The default board renders 28 sculpting, growth, and construction primitives across three stages (before, midpoint, after), and `--all` includes the 14 regional compositions alongside their target concept sheets. Pass `--size 257` or `--size 513` for higher-resolution checks, and inspect the generated `index.html` and `timings.json` under the output directory.

For a new primitive, add a fixture, gesture, and visual question in [tools.py](tools.py); for a new region, add its composition and concept reference under `studio/regions/`.
