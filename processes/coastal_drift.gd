extends RefCounted
const Gale = preload("res://worldgen/processes/gale.gd")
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
	var directions := PackedVector2Array()
	var resistance := PackedFloat32Array()
	var area := PackedFloat64Array()
	directions.resize(COUNT)
	resistance.resize(COUNT)
	area.resize(COUNT)
	radii.resize(COUNT)
	for i in COUNT:
		var d := Vector2.from_angle(i*ARC)
		directions[i]=d
		radii[i]=initial_radius.call(d)
		resistance[i]=clampf(cohesion.call(at+d*radii[i]),0.04,0.98)
		area[i]=0.5*ARC*radii[i]*radii[i]
	var load := PackedFloat64Array()
	var moving := PackedFloat64Array()
	load.resize(COUNT)
	moving.resize(COUNT)
	for gale in storms:
		# The headland refracts the offshore swell towards its open fetch.
		var wind := (incoming+0.54*gale.incoming).normalized()
		var force := energy*gale.exposure(at)
		moving.fill(0)
		for i in COUNT:
			var before := posmod(i-1,COUNT)
			var after := (i+1)%COUNT
			var tangent := (directions[after]*radii[after]-directions[before]*radii[before]).normalized()
			var normal := tangent.orthogonal()
			var fetch := maxf(0,normal.dot(wind))
			var attack := force*(0.12+0.88*fetch)*(1.12-resistance[i])
			var removed := minf(area[i]*0.018,attack*radii[i]*ARC)
			area[i]-=removed
			eroded_area+=removed
			var available := load[i]+removed
			var settled := available*(0.05+0.41*(1.0-fetch))
			var lost := (available-settled)*(0.025+0.042*fetch)
			area[i]+=settled
			settled_area+=settled
			offshore_area+=lost
			moving[before if tangent.dot(wind)>0 else after]+=available-settled-lost
		for i in COUNT:
			radii[i]=sqrt(2.0*area[i]/ARC)
		var swap := load
		load=moving
		moving=swap
	for remainder in load: offshore_area+=remainder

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
