extends RefCounted
## Finite-volume airborne transport over a regional grid, in metres and cubic metres.
const Native = preload("native_engine.gd")
const GRID := 97
const PITCH := 80.0
const ORIGIN := Vector2(-3840,-3840)
const AREA := PITCH*PITCH

var depth := PackedFloat32Array()
var exported := 0.0
var emitted := 0.0

func _init() -> void:
	depth.resize(GRID * GRID)

## A travelling parcel drops a fraction of its remaining load per unit distance.
## Lateral mixing widens its footprint. Normalize before clipping to the chart
## so that depth at sea and ash carried beyond the boundary are accounted for.
static func plume(vent: Vector2, downwind: Vector2, volume: float, length_scale: float) -> Dictionary:
	return {"source":[vent.x,vent.y],"direction":[downwind.x,downwind.y],"volume":volume,"length":length_scale}

func deposit(vent: Vector2, downwind: Vector2, volume: float, length_scale: float) -> void:
	deposit_many([plume(vent, downwind, volume, length_scale)])

func deposit_many(plumes: Array[Dictionary]) -> void:
	var result := Native.request("ash", {"width":GRID,"height":GRID,"pitch":PITCH,"origin":[ORIGIN.x,ORIGIN.y],"plumes":plumes})
	if result.is_empty(): return
	var deposit_depth := Native.field(result, "depth")
	for i in depth.size(): depth[i] += deposit_depth[i]
	emitted += result.emitted
	exported += result.exported

func ashfall_at(p: Vector2) -> float:
	var grid := (p-ORIGIN)/PITCH
	var x := floori(grid.x)
	var y := floori(grid.y)
	if x<0 or y<0 or x>=GRID-1 or y>=GRID-1: return 0
	var i := y*GRID+x
	return lerpf(lerpf(depth[i],depth[i+1],grid.x-x),lerpf(depth[i+GRID],depth[i+GRID+1],grid.x-x),grid.y-y)
