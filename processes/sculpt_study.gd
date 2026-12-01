extends RefCounted
## An open seabed for constructing an archipelago from successive operations.
const Ash = preload("res://worldgen/processes/ash_transport.gd")
const SIZE := Vector2i(193,129)
const PITCH := 12.0

static func valid(r: Variant) -> bool:
	return (r is Dictionary and r.get("model") == "workbench" and r.get("revision") == 1
		and MapWeatherEvent.in_range(r.get("variation"),0,2147483647)
		and MapWeatherEvent.in_range(r.get("substrate",0),0,2)
		and MapWeatherEvent.valid_list(r.get("events",[])) and SculptPass.valid_list(r.get("passes",[])))

static func starter(variation: int) -> Array[SculptPass]:
	var rng := RandomNumberGenerator.new()
	rng.seed = variation
	var result: Array[SculptPass] = []
	for anchor: Vector2 in [Vector2(-535,-205),Vector2(-80,120),Vector2(490,-130)]:
		var centre := anchor + Vector2(rng.randf_range(-100,100),rng.randf_range(-90,90))
		var cycles := rng.randi_range(16,23)
		var power := rng.randi_range(38,60) / 10.0
		result.append(SculptPass.make("vent", cycles, power, centre, rng.randi_range(270,390), rng.randi_range(0,359)))
	result.append(SculptPass.make("resonance",9,2.4,result[1].centre,190))
	result.append(SculptPass.make("runoff",5,0.9))
	result.append(SculptPass.make("talus",6))
	return result

static func sample(raw: Dictionary, tick_budget: int) -> Dictionary:
	var seed_value := int(raw.variation)
	var passes := SculptPass.read_list(raw.passes) if raw.has("passes") else starter(seed_value)
	var recipe := raw.duplicate(true)
	recipe.passes = SculptPass.write_list(passes)
	var events: Array[MapWeatherEvent] = []
	var fallout := Ash.new()
	for r: Dictionary in raw.get("events",[]):
		var event := MapWeatherEvent.from_data(r)
		events.append(event)
		if event.kind == "ash": event.deposit_ash(fallout)
	var noise := FastNoiseLite.new()
	noise.seed = seed_value
	noise.frequency = 0.003
	var substrate := int(raw.get("substrate", 0))
	var count := SIZE.x*SIZE.y
	var origin := -Vector2(SIZE-Vector2i.ONE)*PITCH/2
	var bed := PackedVector3Array()
	var parent_rock := PackedByteArray()
	parent_rock.resize(count)
	var mask := PackedByteArray()
	var rain := PackedFloat32Array()
	var ash := PackedFloat32Array()
	bed.resize(count)
	mask.resize(count)
	mask.fill(1)
	ash.resize(count)
	rain.resize(count)
	for i in count:
		var p := origin + Vector2(i%SIZE.x,i/SIZE.x)*PITCH
		var mineral := noise.get_noise_2d(p.x,p.y)
		var water := 0.6
		for event in events:
			if event.kind=="rain": water += event.rain_at(p)
		var height := -12.0 + 2.0 * mineral
		var cohesion := 0.5 + 0.38 * mineral
		parent_rock[i] = TerrainMaterial.Soil.BASALT
		match substrate:
			1: # A weathered shelf crosses sea level. Irregular headlands follow resistant beds.
				var shelf := p.y + 0.20 * p.x + 115.0 * sin(p.x / 310.0) + 52.0 * mineral
				var stratum := sin((shelf + 0.36 * p.x) / 78.0 + mineral)
				cohesion = 0.49 + 0.23 * stratum
				parent_rock[i] = TerrainMaterial.Soil.CHALK if stratum > 0 else TerrainMaterial.Soil.MUDSTONE
				height = 48.0 * tanh(shelf / 190.0) + 12.0 * mineral + 5.0 * stratum
			2: # Alluvium occupies a sinuous low channel between older terraces.
				var distance := absf(p.x - 150.0 * sin(p.y / 340.0) - 48.0 * mineral)
				height = -5.0 + 48.0 * smoothstep(44, 315, distance) + 0.012 * p.y + 9.0 * mineral
				var terrace := smoothstep(48, 225, distance)
				water += 0.6 * (1.0 - terrace)
				cohesion = lerpf(0.25, 0.78, terrace) + 0.1 * mineral
				parent_rock[i] = TerrainMaterial.Soil.SANDSTONE if terrace > 0.55 else TerrainMaterial.Soil.CLAY
		bed[i] = Vector3(height,cohesion,water)
		rain[i] = water
		ash[i] = fallout.ashfall_at(p)
	var grid := SculptGrid.new()
	grid.configure(origin,SIZE,PITCH,bed,mask,ash,-100)
	grid.replay(passes,seed_value,tick_budget)
	var cover := PackedByteArray()
	cover.resize(4*count)
	for i in count:
		cover[4*i] = 1 if grid.surface[i]>0 else 0
		cover[4*i+1] = parent_rock[i]
		if grid.lava[i] > 0.4: cover[4*i+1] = TerrainMaterial.Soil.BASALT
		if grid.sediment[i]>1: cover[4*i+1] = TerrainMaterial.Soil.GRAVEL
		if grid.ash[i]>0.26: cover[4*i+1] = TerrainMaterial.Soil.ASH_LOAM
	return {"model":"workbench","recipe":recipe,"width":SIZE.x,"height":SIZE.y,"pitch":PITCH,
		"origin":[origin.x-PITCH/2,origin.y-PITCH/2],"regions":[],"places":[],"sections":grid.encoded_lava_sections(),
		"ash_emitted":fallout.emitted,"ash_exported":fallout.exported,"budgets":grid.budgets,
		"sculpt":Marshalls.raw_to_base64(grid.last_change.to_byte_array()), "elevation":Marshalls.raw_to_base64(grid.surface.to_byte_array()),
		"rain":Marshalls.raw_to_base64(rain.to_byte_array()), "ash":Marshalls.raw_to_base64(ash.to_byte_array()),"cover":Marshalls.raw_to_base64(cover)}
