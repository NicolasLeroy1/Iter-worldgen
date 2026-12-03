extends SceneTree

const Native = preload("res://worldgen/bindings/godot/native_engine.gd")

func _initialize() -> void:
	run.call_deferred()

func run() -> void:
	if not Native.request("bank", {}).is_empty():
		quit(1)
		return
	# A failed subprocess must allow the embedding game to continue across frames.
	await process_frame
	await process_frame
	var grid := SculptGrid.new()
	var bed := PackedVector3Array()
	var mask := PackedByteArray()
	var ash := PackedFloat32Array()
	bed.resize(17 * 17)
	bed.fill(Vector3(10, 0.3, 1))
	mask.resize(bed.size())
	mask.fill(1)
	ash.resize(bed.size())
	grid.configure(Vector2(100000, 100000), Vector2i(17, 17), 4, bed, mask, ash, -100)
	var centre := Vector2(100032, 100032)
	var road := SculptPass.make("road", 12, 3, centre, 60)
	road.max_road_grade_pct = 8.5
	var road_record := road.data()
	if not SculptPass.valid_list([road_record]) or SculptPass.read_list([road_record])[0].max_road_grade_pct != 8.5:
		quit(1)
		return
	var passes: Array[SculptPass] = [
		SculptPass.make("flood", 2, 1, centre, 40),
		SculptPass.make("karst", 1, 1, centre, 40),
	]
	if not SculptPass.valid_list(SculptPass.write_list(passes)):
		quit(1)
		return
	grid.replay(passes, 17)
	if grid.water.size() != bed.size() or grid.water[144] <= 0 or grid.sections.is_empty() or -1.0 not in grid.sections:
		quit(1)
		return
	passes = [SculptPass.make("giant_tree", 20, 3, centre, 40), SculptPass.make("herbs", 4, 1, centre, 40)]
	passes[0].root_axes = 5
	passes[0].resolution_m = 4.0
	passes[0].height_m = 120.0
	passes[0].twig_length_m = 0.6
	passes[0].specimen_seed = 0
	passes[0].twig_focus = {"center_m":[12,50,-2], "radius_m":30}
	passes[0].form = "weeping"
	passes[0].spread = 1.4
	passes[1].flowering = true
	var records := SculptPass.write_list(passes)
	if not SculptPass.valid_list(records) or SculptPass.write_list(SculptPass.read_list(records)) != records:
		quit(1)
		return
	grid.replay(passes, 17)
	if grid.plants.size() != 1 or not grid.plants[0].has("joints") or grid.plants[0].descending_axes != 5 or grid.plants[0].form != "weeping" or grid.plants[0].cell != 144 or grid.plants[0].height <= 1 or grid.herbs.size() != bed.size() or grid.herbs[144] <= 0 or grid.flowers[144] <= 0:
		quit(1)
		return
	passes[0].muted = true
	records = SculptPass.write_list(passes)
	if not SculptPass.valid_list(records) or not SculptPass.read_list(records)[0].muted:
		quit(1)
		return
	grid.replay(passes, 17)
	if not grid.plants.is_empty() or grid.herbs[144] <= 0:
		quit(1)
		return
	var weather := {"kind":"rain","x":0,"z":0,"radius":80,"strength":2,"bearing":15,"muted":true}
	var source := MapWeatherEvent.from_data(weather)
	if not MapWeatherEvent.valid(weather) or source.data() != weather or source.rain_at(Vector2.ZERO) != 0.0 or not source.ash_plumes().is_empty():
		quit(1)
		return
	var reservoir := {"origin":[100030, 2, 100030], "extent_m":2, "octree":[12,7,0,7,255,255,255,255]}
	grid.configure(Vector2(100000,100000), Vector2i(17,17), 4, bed, mask, ash, -100, [reservoir])
	var empty: Array[SculptPass] = []
	grid.replay(empty,17)
	if grid.water_detail.size() != 8 or grid.terrain_detail.is_empty() or not is_equal_approx(grid.cave_water_m3,1.0):
		quit(1)
		return
	var project := {"recipe":{"model":"workbench", "revision":1, "variation":10, "width":17, "height":17, "pitch":4, "passes":[]},
		"voxel_bricks":[{"origin":[0,200,0],"pitch":0.375,"size":[2,1,1],"runs":[[1,6],[1,7]]}]}
	if Native.voxel_tile(project,[0.1875,200.1875,0.1875],Vector3i(2,1,1),0.375) != PackedByteArray([6,7]):
		quit(1)
		return
	print("Godot recovered from a native failure and read water, cavities, a planted tree and herb cover.")
	quit()
