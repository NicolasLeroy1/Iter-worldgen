class_name MountainTerrain
extends RefCounted
## Scenery-scale landscape evolution: structural uplift, stream-power incision and talus.
## Metres set the composition; erosion steps are illustrative, not calibrated years.
const CELL := 32.0
const EXTENT := 3072.0
const SIDE := 193
const STEPS := 14
const NEIGHBORS: Array[Vector2i] = [Vector2i(-1,-1),Vector2i(0,-1),Vector2i(1,-1),Vector2i(-1,0),Vector2i(1,0),Vector2i(-1,1),Vector2i(0,1),Vector2i(1,1)]
var seed_value: int
var elevation := PackedFloat32Array()
var resistance := PackedFloat32Array()
var catchment := PackedFloat32Array()
var downstream := PackedInt32Array()
var eroded_volume := 0.0
var local_rain := PackedFloat32Array()
var generation_ms := 0
var structure := FastNoiseLite.new()
var rock := FastNoiseLite.new()
var detail := FastNoiseLite.new()


func _init(map_seed: int, steps := STEPS, uplift := 1.0, events: Array[MapWeatherEvent] = [], fallout: Callable = Callable()) -> void:
	var started := Time.get_ticks_msec()
	seed_value = map_seed
	for noise: FastNoiseLite in [structure,rock,detail]:
		noise.noise_type = FastNoiseLite.TYPE_SIMPLEX_SMOOTH
		noise.fractal_octaves = 3
	structure.seed = map_seed+411
	structure.frequency = 0.0016
	rock.seed = map_seed+883
	rock.frequency = 0.006
	detail.seed = map_seed+1327
	detail.frequency = 0.016
	elevation.resize(SIDE*SIDE)
	resistance.resize(elevation.size())
	catchment.resize(elevation.size())
	downstream.resize(elevation.size())
	local_rain.resize(elevation.size())
	local_rain.fill(1.0)
	for id in elevation.size():
		var p := point(id)
		elevation[id] = uplifted_height(p) * uplift
		for event in events:
			if event.kind == "rain": local_rain[id] += event.rain_at(p)
		if fallout.is_valid(): elevation[id] += float(fallout.call(p))
		resistance[id] = 0.65+0.65*(rock.get_noise_2d(p.x,p.y)*0.5+0.5)
	for iteration in steps:
		incise()
		transport_slopes()
	generation_ms = Time.get_ticks_msec()-started


func point(id: int) -> Vector2:
	return Vector2(id%SIDE,id/SIDE)*CELL-Vector2.ONE*EXTENT


func uplifted_height(p: Vector2) -> float:
	# Two offset belts and a lower southern range leave an open valley, not a ring wall.
	var along := p.x*0.94+p.y*0.34
	var across := p.y*0.94-p.x*0.34
	var warp := structure.get_noise_2d(p.x,p.y)*160.0
	var crest := -1510.0+sin(along*0.0019)*110.0+warp
	var front := pow(maxf(0,1.0-absf(across-crest)/620.0),1.4)
	var rear := pow(maxf(0,1.0-absf(across-crest+720.0)/600.0),1.4)
	var south := pow(maxf(0,1.0-absf(across-1780.0-warp)/700.0),1.7)
	var axis := along+structure.get_noise_2d(along,810)*180.0
	var massifs := maxf(bell(axis,-1080,380),maxf(bell(axis,240,250)*1.25,bell(axis,1500,450)*0.8))
	var rear_massifs := maxf(bell(axis,-1650,450),maxf(bell(axis,-250,380)*1.2,bell(axis,1050,300)))
	var ridge := 1.0-absf(rock.get_noise_2d(p.x,p.y))
	var relief := maxf(front*(80+310*massifs),rear*(100+430*rear_massifs))
	relief = maxf(relief,south*(60+210*massifs))
	var apron := 18+38*(structure.get_noise_2d(p.x,p.y)*0.5+0.5)
	var exposed := smoothstep(460,800,maxf(absf(p.x),absf(p.y)))
	return apron+exposed*(relief*(0.64+0.36*ridge)+detail.get_noise_2d(p.x,p.y)*22*front)


func bell(at: float, center: float, width: float) -> float:
	return exp(-pow((at-center)/width,2.0)*0.5)


func neighbor(id: int, direction: Vector2i) -> int:
	var at := Vector2i(id%SIDE,id/SIDE)+direction
	return -1 if at.x<0 or at.y<0 or at.x>=SIDE or at.y>=SIDE else at.y*SIDE+at.x


func incise() -> void:
	# Strictly downhill edges form a DAG. A topological queue accumulates area
	# without sorting the entire heightfield on every erosion step.
	var incoming := PackedInt32Array()
	incoming.resize(elevation.size())
	catchment = local_rain.duplicate()
	downstream.fill(-1)
	for id in elevation.size():
		var grade := 0.0
		for direction in NEIGHBORS:
			var next := neighbor(id,direction)
			if next<0: continue
			var slope := (elevation[id]-elevation[next])/(CELL*Vector2(direction).length())
			if slope>grade:
				grade = slope
				downstream[id] = next
	for id in elevation.size():
		if downstream[id] >= 0: incoming[downstream[id]] += 1
	var queue := PackedInt32Array()
	queue.resize(elevation.size())
	var tail := 0
	for id in elevation.size():
		if incoming[id] == 0:
			queue[tail] = id
			tail += 1
	var head := 0
	while head < tail:
		var id := queue[head]
		head += 1
		var next := downstream[id]
		if next < 0: continue
		catchment[next] += catchment[id]
		incoming[next] -= 1
		if incoming[next] == 0:
			queue[tail] = next
			tail += 1
	assert(tail == elevation.size(), "Downhill drainage must be acyclic")
	var next_heights := elevation.duplicate()
	for id in elevation.size():
		var next := downstream[id]
		if next<0: continue
		var drop := elevation[id]-elevation[next]
		var slope := drop/point(id).distance_to(point(next))
		# E = K A^0.5 S. Cell-area scaling and timestep are absorbed into K here.
		var incision := minf(drop*0.35,4.0*sqrt(catchment[id])*slope/resistance[id])
		next_heights[id] -= incision
		eroded_volume += incision*CELL*CELL # Detachment-limited model exports this sediment.
	elevation = next_heights


func transport_slopes() -> void:
	# Conservative pairwise talus transfer above ~35 degrees; snapshots avoid scan bias.
	var change := PackedFloat32Array()
	change.resize(elevation.size())
	for id in elevation.size():
		for direction: Vector2i in [Vector2i.RIGHT,Vector2i.DOWN]:
			var next := neighbor(id,direction)
			if next<0: continue
			var drop := elevation[id]-elevation[next]
			var transfer := signf(drop)*maxf(0,absf(drop)-CELL*0.70)*0.12
			change[id] -= transfer
			change[next] += transfer
	for id in elevation.size(): elevation[id] += change[id]


func height_at(p: Vector2) -> float:
	var grid := (p+Vector2.ONE*EXTENT)/CELL
	var x := clampi(floori(grid.x),0,SIDE-2)
	var z := clampi(floori(grid.y),0,SIDE-2)
	var u := clampf(grid.x-x,0,1)
	var v := clampf(grid.y-z,0,1)
	return lerpf(lerpf(elevation[z*SIDE+x],elevation[z*SIDE+x+1],u),lerpf(elevation[(z+1)*SIDE+x],elevation[(z+1)*SIDE+x+1],u),v)
