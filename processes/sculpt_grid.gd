class_name SculptGrid
extends RefCounted
## A closed rectangular grid. Bedrock becomes mobile sediment; ash travels with it.
## Each sweep reads a frozen surface, then commits all transfers simultaneously.
const NEIGHBOURS := [Vector2i(-1,0),Vector2i(1,0),Vector2i(0,-1),Vector2i(0,1),
	Vector2i(-1,-1),Vector2i(1,-1),Vector2i(-1,1),Vector2i(1,1)]
var origin: Vector2
var width: int
var rows: int
var pitch: float
var bed := PackedVector3Array() # displaced bed elevation, cohesion, available weathering
var active := PackedByteArray()
var displacement := PackedFloat32Array() # Allocated for tectonic operations.
var erosion := PackedFloat32Array()
var sediment := PackedFloat32Array()
var lava := PackedFloat32Array()
var has_lava := false
var ash := PackedFloat32Array()
var last_change := PackedFloat32Array()
var budgets: Array[Dictionary] = []
var surface := PackedFloat32Array()
var change := PackedFloat32Array()
var moved_ash := PackedFloat32Array()
var floor_level: float
var offsets := PackedInt32Array()
var axes := PackedVector2Array()
var distances := PackedFloat32Array()
var cycle_transfer := 0.0

func configure(start: Vector2, dimensions: Vector2i, spacing: float, substrate: PackedVector3Array, mask: PackedByteArray, initial_ash: PackedFloat32Array, erosion_floor: float) -> void:
	var count := dimensions.x * dimensions.y
	assert(dimensions.x >= 3 and dimensions.y >= 3 and spacing > 0 and substrate.size() == count and mask.size() == count and initial_ash.size() == count)
	origin = start
	width = dimensions.x
	rows = dimensions.y
	pitch = spacing
	bed = substrate
	displacement.clear()
	# Leave a one-cell guard around the domain for neighbourhood reads.
	active = mask.duplicate()
	for x in width:
		active[x] = 0
		active[(rows - 1) * width + x] = 0
	for z in rows:
		active[z * width] = 0
		active[z * width + width - 1] = 0
	floor_level = erosion_floor
	ash = initial_ash.duplicate()
	sediment = ash.duplicate()
	lava.resize(count)
	lava.fill(0)
	has_lava = false
	erosion.resize(count)
	erosion.fill(0)
	last_change.resize(count)
	last_change.fill(0)
	surface.resize(count)
	change.resize(count)
	moved_ash.resize(count)
	offsets.clear()
	axes.clear()
	distances.clear()
	for d: Vector2i in NEIGHBOURS:
		offsets.append(d.x + d.y * width)
		axes.append(Vector2(d).normalized())
		distances.append(pitch * Vector2(d).length())
	budgets.clear()
	refresh()

func refresh() -> void:
	for i in surface.size():
		surface[i] = bed[i].x - erosion[i] + lava[i] + sediment[i]

func position(i: int) -> Vector2:
	return origin + Vector2(i % width, i / width) * pitch

## A preview stops the clock without shortening a vent's path or a wave's period.
func replay(passes: Array[SculptPass], seed_value: int, tick_budget := -1) -> void:
	var remaining := tick_budget
	for op in passes:
		if remaining == 0: break
		var ticks := op.cycles if remaining < 0 else mini(remaining,op.cycles)
		apply(op,seed_value,ticks)
		if remaining > 0: remaining -= ticks

func apply(op: SculptPass, seed_value: int, ticks: int) -> void:
	last_change.fill(0)
	var cells := PackedInt32Array()
	var weights := PackedFloat32Array()
	weights.resize(bed.size())
	var begin := Vector2i.ONE
	var end := Vector2i(width-1,rows-1)
	if op.radius > 0:
		begin = begin.max(Vector2i(((op.centre - Vector2.ONE * op.radius - origin) / pitch).floor()))
		end = end.min(Vector2i(((op.centre + Vector2.ONE * op.radius - origin) / pitch).ceil()) + Vector2i.ONE)
	for z in range(begin.y,end.y):
		for x in range(begin.x,end.x):
			var i := z * width + x
			if not active[i]: continue
			var w := 1.0
			if op.radius > 0: w = 1.0 - smoothstep(0.72,1.0,position(i).distance_to(op.centre)/op.radius)
			if w > 0:
				cells.append(i)
				weights[i] = w
	# A transport step can reach exactly one neighbour outside the source mask.
	# Keep that halo in the synchronous commit to conserve boundary deposits.
	var affected := PackedInt32Array()
	var lower := (begin - Vector2i.ONE).max(Vector2i.ZERO)
	var upper := (end + Vector2i.ONE).min(Vector2i(width, rows))
	for z in range(lower.y, upper.y):
		for x in range(lower.x, upper.x):
			var i := z * width + x
			if active[i]: affected.append(i)
	for i in affected: last_change[i] = surface[i]
	var added := 0.0
	var transferred := 0.0
	var uplift := 0.0
	var subsidence := 0.0
	for tick in ticks:
		if cells.is_empty(): break
		for i in affected:
			change[i] = 0
			moved_ash[i] = 0
		cycle_transfer = 0.0
		match op.kind:
			"talus": relax(cells, weights, op)
			"runoff": incise(cells,weights,op)
			"vent":
				added += extrude(weights, op, tick, seed_value)
				settle_melt(cells, weights)
			"fault":
				var slip := displace_fault(cells, weights, op, tick)
				uplift += slip.x
				subsidence += slip.y
			"ward": accrete_at_ward(cells, weights, op)
			"wind", "resonance": sweep(cells,weights,op,tick)
		transferred += cycle_transfer
		if op.kind == "vent":
			for i in cells: lava[i] += change[i]
			has_lava = has_lava or added > 0
		else:
			for i in affected:
				sediment[i] += change[i]
				ash[i] += moved_ash[i]
		for i in affected: surface[i] = bed[i].x - erosion[i] + lava[i] + sediment[i]
	var net := 0.0
	for i in affected:
		last_change[i] = surface[i] - last_change[i]
		net += last_change[i]
	var area := pitch * pitch
	var budget := {"kind":op.kind,"cycles":ticks,"cells":cells.size(),"added_m3":added*area,
		"moved_m3":transferred*area,"balance_m3":(net-added-uplift+subsidence)*area}
	if op.kind == "fault":
		budget.uplift_m3 = uplift * area
		budget.subsidence_m3 = subsidence * area
	budgets.append(budget)

## A rupture advances along strike. Opposite blocks move vertically as the front
## passes. Bed, cooled lava and mobile cover move together, preserving their thickness.
func displace_fault(cells: PackedInt32Array, weights: PackedFloat32Array, op: SculptPass, tick: int) -> Vector2:
	var front := -1.0 + 2.0 * (tick + 0.5) / op.cycles
	var normal := Vector2(-op.direction.y, op.direction.x)
	var uplift := 0.0
	var subsidence := 0.0
	if displacement.is_empty():
		displacement.resize(bed.size())
		bed = bed.duplicate()
	for i in cells:
		var offset := (position(i) - op.centre) / op.radius
		var along := offset.dot(op.direction)
		var across := offset.dot(normal) - 0.10 * sin(4.0 * along)
		var pulse := exp(-7.0 * pow(along - front, 2))
		var slip := op.strength * weights[i] * pulse * tanh(across * 18.0) * exp(-4.0 * across * across)
		var block := bed[i]
		displacement[i] += slip
		block.x += slip
		bed[i] = block
		uplift += maxf(slip, 0)
		subsidence += maxf(-slip, 0)
	return Vector2(uplift, subsidence)

## Entrained loose grains carry their ash fraction. Any deficit weathers parent rock.
func carry(i: int, target: int, demand: float, weathered: float) -> void:
	var loose := maxf(0,sediment[i])
	var rock_above_floor := maxf(0, bed[i].x - erosion[i] + lava[i] - floor_level)
	var available := minf(weathered, rock_above_floor)
	var amount := minf(demand,loose+available)
	var from_rock := maxf(0,amount-loose)
	var from_lava := minf(lava[i], from_rock)
	lava[i] -= from_lava
	erosion[i] += from_rock - from_lava
	change[i] -= amount-from_rock
	change[target] += amount
	if loose > 0:
		var tracer := ash[i] * minf(1,amount/loose)
		moved_ash[i] -= tracer
		moved_ash[target] += tracer
	cycle_transfer += amount

func cohesion(i: int) -> float:
	return lerpf(bed[i].y, 0.88, clampf(lava[i], 0, 1)) if has_lava else bed[i].y

func exposed_lava_at(p: Vector2) -> bool:
	return has_lava and sample_field(lava, p) > 0.4 and sample_field(sediment, p) < 0.35

func lava_contacts(p: Vector2, height: float, cover_depth := 0.0) -> Vector2:
	if not has_lava: return Vector2.ZERO
	var thickness := sample_field(lava, p)
	if thickness < 0.01: return Vector2.ZERO
	var roof := height - sample_field(sediment, p) - cover_depth
	return Vector2(roof - thickness, roof)

func lava_sections() -> PackedFloat32Array:
	var sections := PackedFloat32Array()
	if has_lava:
		for i in surface.size():
			if lava[i] < 0.01: continue
			var roof := surface[i] - sediment[i]
			sections.append_array(PackedFloat32Array([i, surface[i], roof - lava[i], roof, TerrainMaterial.Soil.BASALT]))
	return sections

func encoded_lava_sections() -> String:
	var sections := lava_sections()
	return "" if sections.is_empty() else Marshalls.raw_to_base64(sections.to_byte_array())

func relax(cells: PackedInt32Array, weights: PackedFloat32Array, op: SculptPass) -> void:
	for i in cells:
		var rock := bed[i]
		var hardness := cohesion(i)
		var friction := lerpf(0.14+0.65*hardness,0.22,smoothstep(0.04,0.80,sediment[i]))
		var best := 0.0
		var target := i
		for j in offsets.size():
			var k := i + offsets[j]
			if not active[k]: continue
			var excess := surface[i]-surface[k]-friction*distances[j]
			if excess > best:
				best = excess
				target = k
		if target != i:
			var weathered := (0.12+0.78*rock.z)*(1.12-hardness)
			carry(i,target,minf(0.45,0.21*op.strength)*best*weights[i],weathered*op.strength*weights[i])

## Route water through a strictly descending D8 network. Flow is accumulated
## upstream first; sediment moves one reach per tick and can settle in hollows.
func incise(cells: PackedInt32Array, weights: PackedFloat32Array, op: SculptPass) -> void:
	var downstream := PackedInt32Array()
	var incoming := PackedByteArray()
	var water := PackedFloat32Array()
	var grade := PackedFloat32Array()
	downstream.resize(bed.size())
	downstream.fill(-1)
	incoming.resize(bed.size())
	water.resize(bed.size())
	grade.resize(bed.size())
	for i in cells:
		water[i] = weights[i] * (0.2 + bed[i].z)
		for j in offsets.size():
			var k := i + offsets[j]
			if not active[k]: continue
			var slope := (surface[i]-surface[k]) / distances[j]
			if slope > grade[i]:
				grade[i] = slope
				downstream[i] = k
		if downstream[i]>=0: incoming[downstream[i]] += 1
	var queue := PackedInt32Array()
	for i in cells:
		if incoming[i] == 0: queue.append(i)
	var head := 0
	while head < queue.size():
		var i := queue[head]
		head += 1
		var k := downstream[i]
		if k < 0: continue
		var capacity := 1.4*op.strength*sqrt(water[i])*grade[i]/(0.4+cohesion(i))
		carry(i,k,minf((surface[i]-surface[k])*0.32,capacity) * weights[i],capacity*weights[i])
		water[k] += water[i]
		incoming[k] -= 1
		if incoming[k] == 0 and weights[k] > 0: queue.append(k)

## Feed a finite pulse through a migrating fissure. Parcels follow the previous
## surface downhill, keep some momentum and cool as they travel. The next pulse
## sees the levees and hollows left by this one.
func extrude(weights: PackedFloat32Array, op: SculptPass, tick: int, seed_value: int) -> float:
	var phase := (tick + 0.5) / op.cycles
	var bend := fposmod(seed_value * 0.431, TAU)
	var vent := op.centre + op.direction * ((phase - 0.5) * op.radius * 0.95)
	vent += op.direction.orthogonal() * sin(phase * TAU + bend) * op.radius * 0.12
	var rng := RandomNumberGenerator.new()
	rng.seed = hash(Vector3i(seed_value, tick, op.bearing))
	var feed_radius := op.radius * (0.32 + 0.15 * sin(PI * phase))
	var supply := 0.5 * PI * feed_radius * feed_radius * op.strength / (pitch * pitch)
	var streams := clampi(ceili(op.radius / pitch) * 4, 24, 160)
	var added := 0.0
	for parcel in streams:
		var azimuth := rng.randf_range(-PI, PI)
		var heading := op.direction.rotated(azimuth)
		var inlet := vent + heading * sqrt(rng.randf()) * op.radius * 0.14
		var cell := Vector2i(((inlet - origin) / pitch).round())
		if cell.x < 1 or cell.x >= width-1 or cell.y < 1 or cell.y >= rows-1: continue
		var source := cell.y * width + cell.x
		if weights[source] <= 0: continue
		var amount := supply * weights[source] / streams
		added += amount
		# Two branches of the fissure feed longer flows along strike.
		var runout := op.radius * (0.17 + 0.42 * absf(heading.dot(op.direction)))
		var steps := maxi(2, roundi(runout * rng.randf_range(0.7, 1.25) / pitch))
		deposit_flow(source, heading, amount, steps, weights, rng)
	return added

func deposit_flow(source: int, heading: Vector2, supply: float, steps: int, weights: PackedFloat32Array, rng: RandomNumberGenerator) -> void:
	var cell := source
	var remaining := supply
	var previous := -1
	for step in steps:
		var next := -1
		var best := -INF
		for j in offsets.size():
			var neighbour := cell + offsets[j]
			if weights[neighbour] <= 0 or neighbour == previous: continue
			var axis := axes[j]
			var alignment := axis.dot(heading)
			if alignment < -0.5: continue
			var drop := (surface[cell] - surface[neighbour]) / distances[j]
			var score := 1.8 * drop + 0.50 * alignment + rng.randf_range(-0.15, 0.15)
			if score > best:
				best = score
				next = j
		if next < 0 or best < -0.15: break
		# A cooler front leaves more of its load on each successive cell.
		var deposit := remaining * lerpf(0.06, 0.48, (step + 1.0) / steps)
		change[cell] += deposit
		remaining -= deposit
		previous = cell
		cell += offsets[next]
		heading = heading.lerp(axes[next], 0.5).normalized()
	change[cell] += remaining

## A fresh lobe spreads across several faces before cooling. This also keeps
## streams sharing one terminal cell from freezing into a one-cell needle.
func settle_melt(cells: PackedInt32Array, weights: PackedFloat32Array) -> void:
	var transfer := PackedFloat32Array()
	transfer.resize(surface.size())
	var downhill := PackedFloat32Array()
	downhill.resize(offsets.size())
	for sweep_index in 3:
		transfer.fill(0)
		for i in cells:
			if change[i] <= 0.0001: continue
			var top := surface[i] + change[i]
			var total_drop := 0.0
			for j in offsets.size():
				var k := i + offsets[j]
				downhill[j] = maxf(0, top - surface[k] - change[k] - 0.22 * distances[j]) if weights[k] > 0 else 0.0
				total_drop += downhill[j]
			if total_drop <= 0: continue
			var amount := minf(0.7 * change[i], total_drop / offsets.size())
			transfer[i] -= amount
			for j in offsets.size():
				transfer[i + offsets[j]] += amount * downhill[j] / total_drop
		for i in cells: change[i] += transfer[i]

## Wind carries exposed material downwind. A resonance front mobilises a ring
## moving away from its source; the displaced material accretes at the rim.
func sweep(cells: PackedInt32Array, weights: PackedFloat32Array, op: SculptPass, tick: int) -> void:
	var front := op.radius * (tick+0.5)/op.cycles
	var band := maxf(2*pitch,op.radius*0.14)
	for i in cells:
		var heading := op.direction
		var force := op.strength*weights[i]
		if op.kind == "resonance":
			var d := position(i)-op.centre
			force *= 1.0-smoothstep(0,band,absf(d.length()-front))
			if force <= 0: continue
			if d.length_squared()>0: heading = d.normalized()
		var target := i
		var best := -INF
		for j in offsets.size():
			var align := heading.dot(axes[j])
			if align < 0.35: continue
			var k := i+offsets[j]
			if not active[k]: continue
			var climb := (surface[k]-surface[i])/pitch
			var score := align-0.55*climb
			if score > best:
				best = score
				target = k
		if target != i:
			var exposure := clampf(1+(surface[i]-surface[target])/pitch,0.1,2.0)
			carry(i,target,force*exposure,force*(1.0-0.8*cohesion(i)))

## A surge drives material toward a circular shield. Donors on its exposed
## side lose sediment and weathered rock. The last row outside the shield catches
## the advancing front until its uphill face exceeds the pressure head.
func accrete_at_ward(cells: PackedInt32Array, weights: PackedFloat32Array, op: SculptPass) -> void:
	var rim := op.radius * 0.54
	for i in cells:
		var radial := position(i) - op.centre
		var distance := radial.length()
		if distance <= rim: continue
		var incidence := radial.dot(op.direction) / distance
		var drive := op.strength * weights[i] * smoothstep(0.10, 0.82, incidence)
		drive *= smoothstep(0, maxf(3.0 * pitch, 0.16 * op.radius), distance - rim)
		if drive <= 0: continue
		var best := 0.0
		var target := i
		for j in offsets.size():
			var k := i + offsets[j]
			if weights[k] <= 0: continue
			var radius := (radial + Vector2(NEIGHBOURS[j]) * pitch).length()
			if radius < rim or radius >= distance: continue
			var relief := (surface[k] - surface[i]) / distances[j]
			var score := (distance - radius) / distances[j] - maxf(0, relief) / (1 + drive)
			if score > best:
				best = score
				target = k
		if target != i:
			carry(i, target, drive * minf(1, best), drive * (1 - 0.8 * cohesion(i)))

func sample_field(field: PackedFloat32Array, p: Vector2) -> float:
	var grid := (p-origin)/pitch
	var x := floori(grid.x)
	var y := floori(grid.y)
	if x<0 or y<0 or x>=width-1 or y>=rows-1: return 0
	var i := y*width+x
	return lerpf(lerpf(field[i],field[i+1],grid.x-x),lerpf(field[i+width],field[i+width+1],grid.x-x),grid.y-y)
