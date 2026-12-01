extends RefCounted
## An open seabed for constructing an archipelago from successive operations.
const Ash = preload("res://worldgen/processes/ash_transport.gd")
const SIZE := Vector2i(193,129)
const PITCH := 12.0

static func valid(r: Variant) -> bool:
	return (r is Dictionary and r.get("model") == "workbench" and r.get("revision") == 1
		and MapWeatherEvent.in_range(r.get("variation"),0,2147483647)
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
	var count := SIZE.x*SIZE.y
	var origin := -Vector2(SIZE-Vector2i.ONE)*PITCH/2
	var bed := PackedVector3Array()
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
		bed[i] = Vector3(-12+2*mineral,0.5+0.38*mineral,water)
		rain[i] = water
		ash[i] = fallout.ashfall_at(p)
	var grid := SculptGrid.new()
	grid.configure(origin,SIZE,PITCH,bed,mask,ash,-100)
	grid.replay(passes,seed_value,tick_budget)
	var cover := PackedByteArray()
	cover.resize(4*count)
	for i in count:
		cover[4*i] = 1 if grid.surface[i]>0 else 0
		cover[4*i+1] = TerrainMaterial.Soil.GRAVEL if grid.sediment[i]>1 else TerrainMaterial.Soil.BASALT
		if grid.ash[i]>0.26: cover[4*i+1] = TerrainMaterial.Soil.ASH_LOAM
	return {"model":"workbench","recipe":recipe,"width":SIZE.x,"height":SIZE.y,"pitch":PITCH,
		"origin":[origin.x-PITCH/2,origin.y-PITCH/2],"regions":[],"places":[],"sections":Marshalls.raw_to_base64(grid.lava_sections().to_byte_array()),
		"ash_emitted":fallout.emitted,"ash_exported":fallout.exported,"budgets":grid.budgets,
		"sculpt":Marshalls.raw_to_base64(grid.last_change.to_byte_array()), "elevation":Marshalls.raw_to_base64(grid.surface.to_byte_array()),
		"rain":Marshalls.raw_to_base64(rain.to_byte_array()), "ash":Marshalls.raw_to_base64(ash.to_byte_array()),"cover":Marshalls.raw_to_base64(cover)}
