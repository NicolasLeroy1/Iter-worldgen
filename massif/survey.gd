extends RefCounted
## Independent reference landscape for stream-power incision and talus transport.
const Ash = preload("res://worldgen/processes/ash_transport.gd")

static func valid(r: Variant) -> bool:
	return (r is Dictionary and r.get("model") == "massif" and r.get("revision") == 1
		and MapWeatherEvent.in_range(r.get("variation"), 0, 2147483647)
		and MapWeatherEvent.in_range(r.get("steps"), 0, 32) and MapWeatherEvent.in_range(r.get("uplift"), 50, 180)
		and MapWeatherEvent.valid_list(r.get("events", [])) and SculptPass.valid_list(r.get("passes",[])))

static func sample(recipe: Dictionary, tick_budget: int) -> Dictionary:
	var events: Array[MapWeatherEvent] = []
	var ash := Ash.new()
	for record: Dictionary in recipe.get("events", []):
		var event := MapWeatherEvent.from_data(record)
		events.append(event)
		if event.kind == "ash": event.deposit_ash(ash)
	var mountain := MountainTerrain.new(int(recipe.variation), int(recipe.steps), float(recipe.uplift)/100, events, ash.ashfall_at)
	var count := mountain.elevation.size()
	var ash_depth := PackedFloat32Array()
	var cut := PackedFloat32Array()
	var cover := PackedByteArray()
	ash_depth.resize(count)
	cut.resize(count)
	cover.resize(4*count)
	for i in count:
		var p := mountain.point(i)
		ash_depth[i] = ash.ashfall_at(p)
		cut[i] = mountain.uplifted_height(p)*float(recipe.uplift)/100 + ash_depth[i]
		cover[4*i] = 1
	var grid := SculptGrid.new()
	var passes := SculptPass.read_list(recipe.get("passes",[]))
	var bed := PackedVector3Array()
	var mask := PackedByteArray()
	bed.resize(count)
	mask.resize(count)
	mask.fill(1)
	for i in count:
		bed[i] = Vector3(mountain.elevation[i],clampf(mountain.resistance[i]*0.7,0,1),mountain.local_rain[i])
	var zero := PackedFloat32Array()
	zero.resize(count)
	grid.configure(mountain.point(0),Vector2i(mountain.SIDE,mountain.SIDE),mountain.CELL,bed,mask,zero,-100)
	grid.replay(passes,mountain.seed_value,tick_budget)
	for i in count: cut[i] -= grid.surface[i]
	return {"model":"massif", "recipe":recipe, "width":mountain.SIDE, "height":mountain.SIDE,
		"origin":[-mountain.EXTENT-mountain.CELL/2,-mountain.EXTENT-mountain.CELL/2], "pitch":mountain.CELL,
		"regions":[], "places":[], "sections":Marshalls.raw_to_base64(grid.lava_sections().to_byte_array()), "ash_emitted":ash.emitted, "ash_exported":ash.exported,
		"elevation":Marshalls.raw_to_base64(grid.surface.to_byte_array()), "cover":Marshalls.raw_to_base64(cover),
		"rain":Marshalls.raw_to_base64(mountain.local_rain.to_byte_array()), "ash":Marshalls.raw_to_base64(ash_depth.to_byte_array()),
		"erosion":Marshalls.raw_to_base64(cut.to_byte_array()), "eroded_volume":mountain.eroded_volume,"budgets":grid.budgets,
		"sculpt":Marshalls.raw_to_base64(grid.last_change.to_byte_array())}
