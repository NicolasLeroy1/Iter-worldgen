class_name TerrainColumn
extends RefCounted
## Solid surfaces and mineral layers at one horizontal coordinate.
var height: float
var pigment: Color
var cover: Vector2
var shore: Vector2
var soil: int
var ash_depth := 0.0
var ash_cover := 0.0
var lava_layer := Vector2.ZERO # absolute lower and upper contacts
var parent_stone := -1
var deposit_material := -1
var deposits := PackedVector3Array() # lower contact, upper contact, distance inside the side wall
var bed: float
var openings: Array[Vector2] = []
var sections := PackedVector3Array()

func density(y: float) -> float:
	var solid := height - y
	for cut in sections:
		var dy := y - cut.x
		solid = minf(solid,(dy*dy-cut.y)/(absf(dy)+cut.z))
	for run in deposits: solid = maxf(solid,minf(run.z,minf(y-run.x,run.y-y)))
	return solid

func support(ceiling: float) -> float:
	var floor_y := height
	for run in deposits:
		if run.z>0 and run.y>run.x and run.y<=ceiling: floor_y=maxf(floor_y,run.y)
	return floor_y

func material(y: float) -> int:
	for run in deposits:
		if run.z>=-0.1 and y>=run.x-0.2 and y<=run.y+0.2: return deposit_material
	var depth := height-y
	if depth<0.08: return soil
	if depth>=ash_cover and depth<ash_cover+ash_depth: return TerrainMaterial.Soil.ASH_LOAM
	if lava_layer.y > lava_layer.x and y >= lava_layer.x and y <= lava_layer.y:
		return TerrainMaterial.Soil.BASALT
	if depth<1.2 and soil!=TerrainMaterial.Soil.ASH_LOAM: return soil
	return stone_at(y)

func stone_at(y: float) -> int:
	return parent_stone if parent_stone>=0 else (TerrainMaterial.Soil.SANDSTONE if sandstone_weight(y,bed)>0.5 else TerrainMaterial.Soil.MUDSTONE)

static func sandstone_weight(y: float, bed: float) -> float:
	return smoothstep(-0.40,-0.04,sin(y*0.33 + bed))

static func bedding_phase(p: Vector2, fold: float) -> float:
	return -p.x * 0.078 + p.y * 0.028 + fold
