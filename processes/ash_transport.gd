extends RefCounted
## Finite-volume airborne transport over a regional grid, in metres and cubic metres.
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
func deposit(vent: Vector2, downwind: Vector2, volume: float, length_scale: float) -> void:
	emitted += volume
	var load := volume
	var settling := 1.0-exp(-PITCH/length_scale)
	for step in 90:
		var distance := (step+0.5)*PITCH
		var grid := (vent+downwind*distance-ORIGIN)/PITCH
		var radius := 1.5+distance*0.26/PITCH
		if grid.x+radius<0 or grid.y+radius<0 or grid.x-radius>GRID-1 or grid.y-radius>GRID-1: break
		var base := Vector2i(grid.floor())
		var span := ceili(radius)
		var total := 0.0
		var indices := PackedInt32Array()
		var weights := PackedFloat32Array()
		for y in range(base.y-span,base.y+span+2):
			for x in range(base.x-span,base.x+span+2):
				var weight := 1.0-grid.distance_squared_to(Vector2(x,y))/(radius*radius)
				if weight<=0: continue
				weight *= weight
				total += weight
				if x>=0 and x<GRID and y>=0 and y<GRID:
					indices.append(y*GRID+x)
					weights.append(weight)
		var parcel := load*settling
		load -= parcel
		var within := 0.0
		for i in indices.size():
			var amount := parcel*weights[i]/total
			within += amount
			depth[indices[i]] += amount/AREA
		exported += parcel-within
	exported += load

func ashfall_at(p: Vector2) -> float:
	var grid := (p-ORIGIN)/PITCH
	var x := floori(grid.x)
	var y := floori(grid.y)
	if x<0 or y<0 or x>=GRID-1 or y>=GRID-1: return 0
	var i := y*GRID+x
	return lerpf(lerpf(depth[i],depth[i+1],grid.x-x),lerpf(depth[i+GRID],depth[i+GRID+1],grid.x-x),grid.y-y)
