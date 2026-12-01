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
var mycelium := PackedFloat32Array()
var last_change := PackedFloat32Array()
var budgets: Array[Dictionary] = []
var surface := PackedFloat32Array()
var floor_level: float
var initial_ash := PackedFloat32Array()

func configure(start: Vector2, dimensions: Vector2i, spacing: float, substrate: PackedVector3Array, mask: PackedByteArray, initial_ash_field: PackedFloat32Array, erosion_floor: float) -> void:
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

func position(i: int) -> Vector2:
	return origin + Vector2(i % width, i / width) * pitch

## A preview stops the clock without shortening a vent's path or a wave's period.
func replay(passes: Array[SculptPass], seed_value: int, tick_budget := -1) -> void:
	var result := Native.request("bank", {"width":width, "height":rows, "origin":[origin.x,origin.y],
		"pitch":pitch, "floor":floor_level, "bed":Marshalls.raw_to_base64(bed.to_byte_array()),
		"mask":Marshalls.raw_to_base64(active), "ash":Marshalls.raw_to_base64(initial_ash.to_byte_array()),
		"passes":SculptPass.write_list(passes), "variation":seed_value, "cycles":tick_budget})
	if result.is_empty(): return
	surface = Native.field(result, "surface")
	erosion = Native.field(result, "erosion")
	displacement = Native.field(result, "displacement")
	sediment = Native.field(result, "sediment")
	ash = Native.field(result, "ash")
	roots = Native.field(result, "roots") if result.has("roots") else PackedFloat32Array()
	mycelium = Native.field(result, "mycelium") if result.has("mycelium") else PackedFloat32Array()
	lava = Native.field(result, "lava")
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

func sample_field(field: PackedFloat32Array, p: Vector2) -> float:
	if field.is_empty(): return 0
	var grid := (p-origin)/pitch
	var x := floori(grid.x)
	var y := floori(grid.y)
	if x<0 or y<0 or x>=width-1 or y>=rows-1: return 0
	var i := y*width+x
	return lerpf(lerpf(field[i],field[i+1],grid.x-x),lerpf(field[i+width],field[i+width+1],grid.x-x),grid.y-y)
