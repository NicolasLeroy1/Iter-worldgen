extends SceneTree
## A flat, ash-covered patch makes both sediment and its tracer easy to account for.
func patch() -> SculptGrid:
	var bed := PackedVector3Array()
	var mask := PackedByteArray()
	var ash := PackedFloat32Array()
	bed.resize(21 * 21)
	bed.fill(Vector3(-2, 0.4, 1))
	mask.resize(bed.size())
	mask.fill(1)
	ash.resize(bed.size())
	ash[220] = 3.0
	var grid := SculptGrid.new()
	grid.configure(Vector2(-100, -100), Vector2i(21, 21), 10, bed, mask, ash, -15)
	return grid

func _initialize() -> void:
	var ward := SculptPass.make("ward", 10, 4.0, Vector2.ZERO, 85, 0)
	ward.caption = "The northern surge"
	assert(SculptPass.read_list([ward.data()])[0].caption == ward.caption)
	var coast := patch()
	coast.replay([ward], 41)
	assert(coast.budgets[0].moved_m3 > 0 and absf(coast.budgets[0].balance_m3) < 0.01)
	assert(coast.sample_field(coast.last_change, Vector2(0, -50)) > 0)
	assert(coast.sample_field(coast.last_change, Vector2(0, -40)) == 0)
	assert(coast.sample_field(coast.last_change, Vector2(0, 60)) == 0)

	var fault := SculptPass.make("fault", 12, 3.0, Vector2.ZERO, 85, 0)
	var blocks := patch()
	blocks.replay([fault], 41)
	var slip := blocks.budgets[0]
	assert(slip.uplift_m3 > 0 and slip.subsidence_m3 > 0 and absf(slip.balance_m3) < 0.01)
	assert(blocks.sample_field(blocks.last_change, Vector2(30, 0)) > 0)
	assert(blocks.sample_field(blocks.last_change, Vector2(-30, 0)) < 0)
	assert(blocks.ash[220] == 3.0 and blocks.sediment[220] == 3.0)
	assert(not SculptPass.valid_list([SculptPass.make("fault").data()]))

	var vent := SculptPass.make("vent", 8, 4.0, Vector2.ZERO, 75, 20)
	var passes: Array[SculptPass] = [vent, SculptPass.make("resonance", 3, 2.0, Vector2.ZERO, 70),
		SculptPass.make("runoff", 2), SculptPass.make("wind", 2), SculptPass.make("talus", 2)]
	var grid := patch()
	grid.replay(passes, 41, 5)
	assert(grid.budgets.size() == 1 and grid.budgets[0].cycles == 5)
	assert(grid.surface[0] == -2 and grid.budgets[0].added_m3 > 0)
	var prefix := patch()
	prefix.replay([vent], 41, 5)
	assert(prefix.surface == grid.surface)
	grid = patch()
	grid.replay(passes, 41)
	for budget in grid.budgets:
		assert(absf(budget.balance_m3) < 0.01)
		if budget.kind != "vent": assert(budget.added_m3 == 0 and budget.moved_m3 > 0)
	var layers := grid.lava_sections()
	assert(not layers.is_empty() and layers[4] == TerrainMaterial.Soil.BASALT)
	var thickest := 0
	for i in grid.lava.size():
		if grid.lava[i] > grid.lava[thickest]: thickest = i
	var column := TerrainColumn.new()
	column.height = grid.surface[thickest]
	column.lava_layer = grid.lava_contacts(grid.position(thickest), column.height)
	assert(column.lava_layer.y - column.lava_layer.x > 1)
	assert(column.material((column.lava_layer.x + column.lava_layer.y) * 0.5) == TerrainMaterial.Soil.BASALT)
	var total_ash := 0.0
	for i in grid.ash.size():
		assert(grid.ash[i] >= -0.00001 and grid.ash[i] <= grid.sediment[i] + 0.00001)
		total_ash += grid.ash[i]
	assert(absf(total_ash - 3.0) < 0.00001)
	passes.reverse()
	var reordered := patch()
	reordered.replay(passes, 41)
	assert(reordered.surface != grid.surface)
	assert(not SculptPass.valid_list([SculptPass.make("resonance").data()]))
	print("Sculpt grid passed: replay, operation order, volume and ash balance")
	quit()
