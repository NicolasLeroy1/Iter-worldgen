extends RefCounted
const Native = preload("native_engine.gd")
const Gale = preload("res://worldgen/bindings/godot/gale.gd")
## Angular sections of a geological bank. Storms detach material by fetch and
## cohesion. Longshore current carries it to the lee or exports it to the shelf.
const COUNT := 192
const ARC := TAU/COUNT
var centre: Vector2
var radii := PackedFloat32Array()
var offshore_area := 0.0
var eroded_area := 0.0
var settled_area := 0.0
var texture: ImageTexture

func build(at: Vector2, incoming: Vector2, energy: float, initial_radius: Callable, cohesion: Callable, storms: Array[Gale]) -> void:
	centre=at
	eroded_area=0.0
	settled_area=0.0
	offshore_area=0.0
	texture=null
	var resistance := PackedFloat32Array()
	resistance.resize(COUNT)
	radii.resize(COUNT)
	for i in COUNT:
		var direction := Vector2.from_angle(i*ARC)
		radii[i] = initial_radius.call(direction)
		resistance[i] = clampf(cohesion.call(at+direction*radii[i]),0.04,0.98)
	var forcing: Array[Dictionary] = []
	for gale in storms:
		var wind := (incoming+0.54*gale.incoming).normalized()
		forcing.append({"heading":[wind.x,wind.y],"force":energy*gale.exposure(at)})
	var result := Native.request("coast", {"radii":Array(radii), "resistance":Array(resistance), "storms":forcing})
	if result.is_empty(): return
	radii = Native.field(result, "radii")
	eroded_area = result.eroded
	settled_area = result.settled
	offshore_area = result.offshore

func radius(direction: Vector2) -> float:
	var angle := fposmod(direction.angle(),TAU)/ARC
	var i := floori(angle)%COUNT
	return lerpf(radii[i],radii[(i+1)%COUNT],angle-floorf(angle))

func shore(p: Vector2) -> float:
	var d := p-centre
	return radius(d)-d.length()

func shoreline_texture() -> ImageTexture:
	if texture==null:
		var image := Image.create_from_data(COUNT,1,false,Image.FORMAT_RF,radii.to_byte_array())
		texture=ImageTexture.create_from_image(image)
	return texture
