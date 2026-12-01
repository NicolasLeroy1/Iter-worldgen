extends RefCounted
## A sustained note propagates through a jointed bed. A stiff outcrop reflects
## the pressure; the open edges absorb it. Cyclic strain fatigues weak cells.
const WIDTH := 81
const STEP := 6.0
const Native = preload("native_engine.gd")
var reflector: Vector2
var normal: Vector2
var strike: Vector2
var origin: Vector2
var fatigue := PackedFloat32Array()

func build(centre: Vector2, well: Vector2, wall: Vector2, wavelength: float, seams: FastNoiseLite) -> void:
	origin = centre-Vector2.ONE*(WIDTH-1)*STEP*0.5
	var count := WIDTH*WIDTH
	var stiffness := PackedFloat32Array()
	stiffness.resize(count)
	reflector=wall
	normal=well.direction_to(wall)
	strike=centre.direction_to(well)
	var source := Vector2i(((well-origin)/STEP).round())
	for i in count:
		var p := origin+Vector2(i%WIDTH,i/WIDTH)*STEP
		var seam := seams.get_noise_2d(p.x,p.y)
		stiffness[i] = 0.70+0.15*seam+0.18*rib_strength(p,seam)
		if wall_margin(p,seam)>0: stiffness[i]=0
	var result := Native.request("acoustic", {"width":WIDTH,"height":WIDTH,"pitch":STEP,"cycles":176,
		"source":[source.x,source.y],"wavelength":wavelength,"stiffness":Marshalls.raw_to_base64(stiffness.to_byte_array())})
	if not result.is_empty(): fatigue = Native.field(result, "fatigue")

## Narrow hard bands alternate with jointed slate across the tilted bed.
func rib_strength(p: Vector2, seam: float) -> float:
	var band := sin((p-origin).dot(strike)*0.073+0.86*seam)
	return 1.0-smoothstep(0.13,0.65,absf(band))

## The same joint rises above the surface and reflects the buried note.
func wall_margin(p: Vector2, seam: float) -> float:
	var d := p-reflector
	return minf(7.0-absf(d.dot(normal)+6.0*seam),68.0-absf(d.cross(normal)))

func wear(p: Vector2) -> float:
	var grid := (p-origin)/STEP
	var x := floori(grid.x)
	var y := floori(grid.y)
	if x<0 or y<0 or x>=WIDTH-1 or y>=WIDTH-1: return 0
	var i := y*WIDTH+x
	return lerpf(lerpf(fatigue[i],fatigue[i+1],grid.x-x),lerpf(fatigue[i+WIDTH],fatigue[i+WIDTH+1],grid.x-x),grid.y-y)
