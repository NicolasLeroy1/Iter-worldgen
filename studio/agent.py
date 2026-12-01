"""MCP tools use the same motif compiler, field cache and print renderer as the lab."""
from .art import compose
from .survey import inspect


def serve(host):
    try:
        from mcp.server.fastmcp import FastMCP, Image
    except ImportError as exc:
        raise RuntimeError("Install the project's requirements.txt for MCP") from exc

    server = FastMCP("Iter Worldgen", instructions="Compose an event to obtain editable passes. Inspect or render the recipe at selected cycles.")

    @server.tool()
    def worldgen_catalog() -> dict:
        """List narrative events, their visual traces, constituent processes, models and limits."""
        return host.catalog()

    @server.tool()
    def worldgen_compose(motif: str, variation: int = 824719, x: int = 0, z: int = 0,
                         radius: int = 550, bearing: int = 0, intensity: float = 1.0) -> dict:
        """Place one event and return editable recipe JSON. Coordinates are metres, north is -Z."""
        return compose(motif, variation, x, z, radius, bearing, intensity)

    @server.tool()
    def worldgen_inspect(recipe: dict, cycles: int = -1, focus: int = -1,
                         probes: list[list[float]] | None = None) -> dict:
        """Replay a recipe. Measure emerged area, peak, transport budgets and up to 32 [x,z] points."""
        return inspect(host.fields(recipe, focus, cycles), probes or [])

    @server.tool()
    def worldgen_plate(recipe: dict, cycles: int = -1, focus: int = -1, palette: str = "lichen",
                       azimuth: int = 35, exaggeration: float = 2.4) -> Image:
        """Return the measured landscape as a PNG. Choose lichen, crepuscule or porcelaine."""
        return Image(data=host.plate(recipe, focus, cycles, palette, azimuth, exaggeration), format="png")

    server.run(transport="stdio")
