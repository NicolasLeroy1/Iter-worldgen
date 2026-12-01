extends RefCounted
## A marine air parcel crosses each transect of the ridge. Its rain then follows
## the steepest descent across transects, collecting into springs and falls.
const STEP := 8
const HALF := 40
const WIDTH := 2 * HALF + 1
const Native = preload("native_engine.gd")
var moisture := PackedFloat32Array()
var precipitation := PackedFloat32Array()
var incision := PackedFloat32Array()
var diverted_rain := 0.0
var streams: Array[PackedVector2Array] = []


func build(altitude: Callable, rain_bias: float, shelter_centre := Vector2.INF, fall_band_y := Vector2(-INF, INF)) -> void:
	var heights := PackedFloat32Array()
	heights.resize(WIDTH*WIDTH)
	for i in heights.size(): heights[i] = altitude.call(local_point(i))
	var result := Native.request("rain", {"width":WIDTH,"height":WIDTH,"pitch":STEP,
		"origin":[-HALF*STEP,-HALF*STEP],"heights":Marshalls.raw_to_base64(heights.to_byte_array()), "bias":rain_bias,
		"shelter":[shelter_centre.x,shelter_centre.y] if shelter_centre.is_finite() else null,
		"fall_band":[fall_band_y.x,fall_band_y.y] if fall_band_y.is_finite() else null})
	if result.is_empty(): return
	moisture = Native.field(result, "moisture")
	precipitation = Native.field(result, "precipitation")
	incision = Native.field(result, "incision")
	diverted_rain = result.diverted
	streams.clear()
	for path: Array in result.streams:
		var positions := PackedVector2Array()
		for coord: Array in path: positions.append(Vector2(coord[0],coord[1]))
		streams.append(positions)

func local_point(index: int) -> Vector2:
	return Vector2(index % WIDTH - HALF, floori(float(index) / WIDTH) - HALF) * STEP


func interpolate(field: PackedFloat32Array, p: Vector2) -> float:
	var grid := (p / STEP + Vector2(HALF, HALF)).clamp(Vector2.ZERO, Vector2(WIDTH - 1, WIDTH - 1))
	var cell := Vector2i(grid).min(Vector2i(WIDTH - 2, WIDTH - 2))
	var i := cell.y * WIDTH + cell.x
	var blend := grid - Vector2(cell)
	return lerpf(lerpf(field[i], field[i + 1], blend.x),
		lerpf(field[i + WIDTH], field[i + WIDTH + 1], blend.x), blend.y)
