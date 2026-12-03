"""MCP tools use the same motif compiler, field cache and print renderer as the lab."""
from .art import capture, compose
from .survey import inspect


def serve(host):
    try:
        from mcp.server.fastmcp import FastMCP, Image
    except ImportError as exc:
        raise RuntimeError("Install the project's requirements.txt for MCP") from exc

    server = FastMCP("Iter Worldgen", instructions="Compose an event to obtain editable passes. Inspect, compare or render a recipe or a complete authoring project at selected cycles.")

    @server.tool()
    def worldgen_catalog() -> dict:
        """List narrative events, their visual traces, constituent processes, models and limits."""
        return host.catalog()

    @server.tool()
    def worldgen_compose(motif: str | dict, variation: int = 824719, x: int | None = None, z: int | None = None,
                         radius: int | None = None, bearing: int | None = None, intensity: float = 1.0,
                         duration: float = 1.0, substrate: int | None = None) -> dict:
        """Place one event and return editable recipe JSON. Coordinates are metres, north is -Z."""
        return compose(motif, variation, x, z, radius, bearing, intensity, duration, substrate)

    @server.tool()
    def worldgen_capture(passes: list[dict], title: str, event: str, trace: str, x: int = 0, z: int = 0,
                         radius: int = 550, bearing: int = 0, palette: str = "lichen", substrate: int = 0) -> dict:
        """Turn an authored sequence into a portable motif relative to an anchor and orientation."""
        return capture(passes, title, event, trace, x, z, radius, bearing, palette, substrate)

    @server.tool()
    def worldgen_compare(recipe: dict, start: int = 0, end: int = -1, focus: int = -1) -> dict:
        """Measure raised and lowered terrain, new shorelines and the positions of strongest change."""
        return host.compare(recipe, start, end, focus)

    @server.tool()
    def worldgen_inspect(recipe: dict, cycles: int = -1, focus: int = -1,
                         probes: list[list[float]] | None = None) -> dict:
        """Replay a recipe or project. Measure emerged area, peak, transport budgets and up to 32 [x,z] points."""
        return inspect(host.fields(recipe, focus, cycles), probes or [])

    @server.tool()
    def worldgen_plate(recipe: dict, cycles: int = -1, focus: int = -1, palette: str = "lichen",
                       azimuth: int = 35, exaggeration: float = 2.4) -> Image:
        """Return the measured landscape as a PNG. Choose lichen, crepuscule or porcelaine."""
        return Image(data=host.plate(recipe, focus, cycles, palette, azimuth, exaggeration), format="png")

    @server.tool()
    def worldgen_influences_catalog() -> dict:
        """Describe concurrent Markovian influence scheduling, derived field masks, coupled physics processes, and rigs."""
        from .art import RIGS, SUBSTRATES
        return {
            "derived_fields": [
                "elevation", "slope", "water_depth", "moisture", "habitat",
                "canopy_shade", "soil_thickness", "lava_thickness", "regolith",
                "insolation", "snow_depth", "wetness",
            ],
            "coupled_kinds": [
                "orographic_rain", "coastal_drift", "rock_collapse", "rain", "ash", "excavate",
                "spring", "drain", "dam", "weather", "snow", "glacier",
                "wildfire", "storm_surge", "seismic_fatigue", "quarry", "wall", "scatter",
            ],
            "schedule_fields": {
                "start_tick": "Inclusive cycle start (0..512)",
                "end_tick": "Exclusive cycle end (start_tick..512)",
                "cadence": "Step interval in cycles (>=1)",
                "phase_order": "Intra-tick execution priority (lower runs first; defaults by physical regime)",
                "priority": "Spatial blending weight 0.0..1.0",
                "field_mask": "{field, min?, max?, feather?, invert?, frozen?}",
                "evaporation": "Water evaporation fraction (0.0..1.0) for spring/drain",
                "snowline_m": "Elevation snowline datum (metres) for snow/glacier",
                "prop_kind": "auto | boulder | deadwood | reed | outcrop for scatter",
            },
            "substrates": {str(i): label for i, label in enumerate(SUBSTRATES)},
            "rigs": RIGS,
            "sea_level": "Set recipe.sea_level to null for inland/dry basins or float metres (default 0.0).",
        }

    @server.tool()
    def worldgen_project_step(project: dict, cycles: int = -1, probes: list[list[float]] | None = None) -> dict:
        """Evaluate a revision 1 or 2 project (including concurrent influences) and inspect influence diagnostics."""
        return inspect(host.fields(project, -1, cycles), probes or [])

    server.run(transport="stdio")
