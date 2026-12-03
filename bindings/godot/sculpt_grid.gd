class_name SculptGrid
extends RefCounted
## A closed rectangular grid. Bedrock becomes mobile sediment; ash travels with it.
## Each sweep reads a frozen surface, then commits all transfers simultaneously.
const Native = preload("native_engine.gd")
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
var roots := PackedFloat32Array() # Embedded thickness in metres; empty until growth.
var plants: Array = [] # Root cell, species, height, crown radius and orientation per stem.
var flowers := PackedFloat32Array() # Flowering fraction of the ground.
var herbs := PackedFloat32Array() # Fractional ground cover.
var beach_sand := PackedFloat32Array() # Thickness in metres, included in sediment.
var mycelium := PackedFloat32Array()
var water := PackedFloat32Array()
var voxel_bricks: Array = []
var terrain_detail := PackedFloat32Array()
var water_detail := PackedFloat32Array()
var cave_water_m3 := 0.0
var sections := PackedFloat32Array() # Five values per lava or cavity interval, in native survey order.
var last_change := PackedFloat32Array()
var budgets: Array[Dictionary] = []
var surface := PackedFloat32Array()
var floor_level: float
var sea_level = 0.0
var initial_ash := PackedFloat32Array()
var influences: Array[Dictionary] = []
var influence_reports: Array = []

func configure(start: Vector2, dimensions: Vector2i, spacing: float, substrate: PackedVector3Array, mask: PackedByteArray, initial_ash_field: PackedFloat32Array, erosion_floor: float, blocks: Array = []) -> void:
	var count := dimensions.x * dimensions.y
	assert(dimensions.x >= 3 and dimensions.y >= 3 and spacing > 0 and substrate.size() == count and mask.size() == count and initial_ash_field.size() == count)
	origin = start
	width = dimensions.x
	rows = dimensions.y
	pitch = spacing
	bed = substrate
	active = mask
	floor_level = erosion_floor
	initial_ash = initial_ash_field
	voxel_bricks = blocks.duplicate(true)

func position(i: int) -> Vector2:
	return origin + Vector2(i % width, i / width) * pitch

## A preview stops the clock without shortening a vent's path or a wave's period.
func replay(passes: Array[SculptPass], seed_value: int, tick_budget := -1) -> void:
	var request := {"width":width, "height":rows, "origin":[origin.x,origin.y],
		"pitch":pitch, "floor":floor_level, "bed":Marshalls.raw_to_base64(bed.to_byte_array()),
		"mask":Marshalls.raw_to_base64(active), "ash":Marshalls.raw_to_base64(initial_ash.to_byte_array()),
		"voxel_bricks":voxel_bricks, "passes":SculptPass.write_list(passes), "variation":seed_value, "cycles":tick_budget}
	var result := Native.request("bank", request)
	if result.is_empty(): return
	surface = Native.field(result, "surface")
	erosion = Native.field(result, "erosion")
	displacement = Native.field(result, "displacement")
	sediment = Native.field(result, "sediment")
	ash = Native.field(result, "ash")
	roots = Native.field(result, "roots") if result.has("roots") else PackedFloat32Array()
	plants = result.get("plants", [])
	flowers = Native.field(result, "flowers") if result.has("flowers") else PackedFloat32Array()
	herbs = Native.field(result, "herbs") if result.has("herbs") else PackedFloat32Array()
	beach_sand = Native.field(result, "beach_sand") if result.has("beach_sand") else PackedFloat32Array()
	mycelium = Native.field(result, "mycelium") if result.has("mycelium") else PackedFloat32Array()
	lava = Native.field(result, "lava")
	water = Native.field(result, "water")
	sections = Native.field(result, "sections")
	terrain_detail = Native.field(result, "terrain_detail") if result.has("terrain_detail") else PackedFloat32Array()
	water_detail = Native.field(result, "water_detail") if result.has("water_detail") else PackedFloat32Array()
	cave_water_m3 = result.get("cave_water_m3", 0.0)
	last_change = Native.field(result, "last_change")
	budgets.assign(result.budgets)
	has_lava = false
	for depth in lava:
		if depth > 0:
			has_lava = true
			break

func exposed_lava_at(p: Vector2) -> bool:
	return has_lava and sample_field(lava, p) > 0.4 and sample_field(sediment, p) < 0.35

func lava_contacts(p: Vector2, height: float, cover_depth := 0.0) -> Vector2:
	if not has_lava: return Vector2.ZERO
	var thickness := sample_field(lava, p)
	if thickness < 0.01: return Vector2.ZERO
	var roof := height - sample_field(sediment, p) - cover_depth
	return Vector2(roof - thickness, roof)

func lava_sections() -> PackedFloat32Array:
	var records := PackedFloat32Array()
	if has_lava:
		for i in surface.size():
			if lava[i] < 0.01: continue
			var roof := surface[i] - sediment[i]
			records.append_array(PackedFloat32Array([i, surface[i], roof - lava[i], roof, TerrainMaterial.Soil.BASALT]))
	return records

func encoded_lava_sections() -> String:
	var records := lava_sections()
	return "" if records.is_empty() else Marshalls.raw_to_base64(records.to_byte_array())

func sample_field(field: PackedFloat32Array, p: Vector2) -> float:
	if field.is_empty(): return 0
	var grid := (p-origin)/pitch
	var x := floori(grid.x)
	var y := floori(grid.y)
	if x<0 or y<0 or x>=width-1 or y>=rows-1: return 0
	var i := y*width+x
	return lerpf(lerpf(field[i],field[i+1],grid.x-x),lerpf(field[i+width],field[i+width+1],grid.x-x),grid.y-y)
