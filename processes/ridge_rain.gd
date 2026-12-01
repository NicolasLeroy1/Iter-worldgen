extends RefCounted
## A marine air parcel crosses each transect of the ridge. Its rain then follows
## the steepest descent across transects, collecting into springs and falls.
const STEP := 8
const HALF := 40
const WIDTH := 2 * HALF + 1
const NEIGHBORS := [Vector2i(-1, -1), Vector2i(0, -1), Vector2i(1, -1), Vector2i(-1, 0),
	Vector2i(1, 0), Vector2i(-1, 1), Vector2i(0, 1), Vector2i(1, 1)]
var moisture := PackedFloat32Array()
var precipitation := PackedFloat32Array()
var incision := PackedFloat32Array()
var diverted_rain := 0.0
var streams: Array[PackedVector2Array] = []


func build(altitude: Callable, rain_bias: float, shelter_centre := Vector2.INF, fall_band_y := Vector2(-INF, INF)) -> void:
	streams.clear()
	moisture.clear()
	incision.clear()
	diverted_rain = 0.0
	var heights := PackedFloat32Array()
	var runoff := PackedFloat32Array()
	var wet := PackedFloat32Array()
	var downhill := PackedInt32Array()
	var land: Array[int] = []
	var size := WIDTH * WIDTH
	heights.resize(size)
	runoff.resize(size)
	wet.resize(size)
	precipitation.resize(size)
	precipitation.fill(0.0)
	downhill.resize(size)
	downhill.fill(-1)
	var sea_supply := 0.79 + rain_bias * 0.7
	for y in WIDTH:
		var vapour := sea_supply
		var shower := 0.0
		# Moist air enters each transect from positive X.
		for x in range(WIDTH - 1, -1, -1):
			var i := y * WIDTH + x
			var h: float = altitude.call(local_point(i))
			heights[i] = h
			if h <= 0.0:
				vapour = move_toward(vapour, sea_supply, 0.026)
				shower *= 0.76
				wet[i] = sea_supply
				continue
			land.append(i)
			var capacity := sea_supply * exp(-h / 95.0)
			var deposit := maxf(0.0, vapour - capacity)
			vapour -= deposit
			shower = shower * 0.66 + deposit
			precipitation[i] = shower
			# Fog sustains the exposed shore. The descending, drier parcel supplies the lee.
			var fog := smoothstep(0.57, 1.0, vapour / capacity)
			wet[i] = clampf(0.14 + 0.29 * vapour + 0.33 * fog + 2.0 * shower + rain_bias * 0.50, 0.04, 0.94)
			runoff[i] = 0.045 * vapour + deposit + shower * 0.28
	# A local shelter redirects rainfall into the upstream catchment.
	if shelter_centre.is_finite():
		for i in land:
			var distance := (local_point(i)-shelter_centre)/Vector2(23,51)
			if distance.length_squared() >= 1.0 or i % WIDTH >= WIDTH-7: continue
			var other := i+7
			if heights[other] <= 0.0: continue
			var shelter := 0.92*(1.0-smoothstep(0.0,1.0,distance.length()))
			var rain := precipitation[i]*shelter
			var water := runoff[i]*shelter
			precipitation[i] -= rain
			precipitation[other] += rain
			runoff[i] -= water
			runoff[other] += water
			diverted_rain += water
			wet[i] = lerpf(wet[i],0.13,shelter)
			wet[other] = minf(1.0,wet[other]+water*1.6)
	var gathered := drain(land, heights, runoff, downhill)
	incision.resize(size)
	for i in land:
		var j := downhill[i]
		if j < 0: continue
		var slope := maxf(0,heights[i]-heights[j])/STEP
		incision[i] = minf(heights[i]*0.22, 8.5*smoothstep(0.15,1.6,gathered[i])*smoothstep(0.015,0.68,slope))
	# Re-route rain over the cut beds. A new gully can capture a neighbouring tributary.
	for i in land: heights[i] -= incision[i]
	runoff = drain(land, heights, runoff, downhill)
	for i in land: wet[i] = minf(1.0, wet[i] + 0.14*smoothstep(0.12,1.15,runoff[i]))
	moisture = wet
	# Trace distinct waterfalls within the requested survey band.
	var falls: Array[int] = []
	for i in land:
		var p := local_point(i)
		if p.y > fall_band_y.y or p.y < fall_band_y.x or heights[i] < 15 or downhill[i] < 0: continue
		if heights[i] - heights[downhill[i]] > 4 and runoff[i] > 0.12: falls.append(i)
	falls.sort_custom(func(a: int, b: int) -> bool: return runoff[a] > runoff[b])
	var claimed := PackedByteArray()
	claimed.resize(size)
	for lip in falls:
		var tip := local_point(lip)
		var separate := true
		for stream in streams:
			if stream[0].distance_squared_to(tip) < 21.0 * 21.0: separate = false
		if not separate or claimed[lip] != 0: continue
		var path := PackedVector2Array()
		var i := lip
		while i >= 0:
			path.append(local_point(i))
			if claimed[i] != 0 or heights[i] <= 0: break
			claimed[i] = 1
			i = downhill[i]
		if path.size() >= 2: streams.append(path)
		if streams.size() == 5: break


func drain(land: Array[int], heights: PackedFloat32Array, rain: PackedFloat32Array, downhill: PackedInt32Array) -> PackedFloat32Array:
	downhill.fill(-1)
	var runoff := rain.duplicate()
	land.sort_custom(func(a: int, b: int) -> bool: return heights[a] > heights[b])
	for i in land:
		var cell := Vector2i(i % WIDTH, floori(float(i) / WIDTH))
		var steepest := 0.0
		for offset: Vector2i in NEIGHBORS:
			var next := cell + offset
			if not Rect2i(0, 0, WIDTH, WIDTH).has_point(next): continue
			var j := next.y * WIDTH + next.x
			var gradient := (heights[i] - heights[j]) / Vector2(offset).length()
			if gradient > steepest:
				steepest = gradient
				downhill[i] = j
		if downhill[i] >= 0: runoff[downhill[i]] += runoff[i]
	return runoff


func local_point(index: int) -> Vector2:
	return Vector2(index % WIDTH - HALF, floori(float(index) / WIDTH) - HALF) * STEP


func interpolate(field: PackedFloat32Array, p: Vector2) -> float:
	var grid := (p / STEP + Vector2(HALF, HALF)).clamp(Vector2.ZERO, Vector2(WIDTH - 1, WIDTH - 1))
	var cell := Vector2i(grid).min(Vector2i(WIDTH - 2, WIDTH - 2))
	var i := cell.y * WIDTH + cell.x
	var blend := grid - Vector2(cell)
	return lerpf(lerpf(field[i], field[i + 1], blend.x),
		lerpf(field[i + WIDTH], field[i + WIDTH + 1], blend.x), blend.y)
