extends RefCounted
## A sustained note propagates through a jointed bed. A stiff outcrop reflects
## the pressure; the open edges absorb it. Cyclic strain fatigues weak cells.
const WIDTH := 81
const STEP := 6.0
const COURANT := 0.57
var reflector: Vector2
var normal: Vector2
var strike: Vector2
var origin: Vector2
var fatigue := PackedFloat32Array()

func build(centre: Vector2, well: Vector2, wall: Vector2, wavelength: float, seams: FastNoiseLite) -> void:
	origin = centre-Vector2.ONE*(WIDTH-1)*STEP*0.5
	var count := WIDTH*WIDTH
	var old := PackedFloat32Array()
	var pressure := PackedFloat32Array()
	var next := PackedFloat32Array()
	var stiffness := PackedFloat32Array()
	var damping := PackedFloat32Array()
	old.resize(count)
	pressure.resize(count)
	next.resize(count)
	stiffness.resize(count)
	damping.resize(count)
	fatigue.resize(count)
	reflector=wall
	normal=well.direction_to(wall)
	strike=centre.direction_to(well)
	var source := Vector2i(((well-origin)/STEP).round())
	for i in count:
		var p := origin+Vector2(i%WIDTH,i/WIDTH)*STEP
		var seam := seams.get_noise_2d(p.x,p.y)
		stiffness[i] = 0.70+0.15*seam+0.18*rib_strength(p,seam)
		if wall_margin(p,seam)>0: stiffness[i]=0
		var rim := mini(mini(i%WIDTH,WIDTH-1-i%WIDTH),mini(i/WIDTH,WIDTH-1-i/WIDTH))
		damping[i] = 0.007+0.23*(1.0-smoothstep(1,9,rim))
	var phase_step := TAU*STEP*COURANT/wavelength
	for tick in 176:
		for y in range(1,WIDTH-1):
			for x in range(1,WIDTH-1):
				var i := y*WIDTH+x
				var k := stiffness[i]
				if k==0: continue
				var here := pressure[i]
				# A rigid interface allows no normal displacement.
				var flux := minf(k,stiffness[i-1])*(pressure[i-1]-here)+minf(k,stiffness[i+1])*(pressure[i+1]-here)
				flux += minf(k,stiffness[i-WIDTH])*(pressure[i-WIDTH]-here)+minf(k,stiffness[i+WIDTH])*(pressure[i+WIDTH]-here)
				var velocity := (here-old[i])*(1.0-damping[i])
				next[i] = here+velocity+COURANT*COURANT*flux
				if tick>45: fatigue[i] += velocity*velocity
		next[source.y*WIDTH+source.x] += sin(tick*phase_step)*smoothstep(0,9,tick)
		var swap := old
		old=pressure
		pressure=next
		next=swap
	for i in count:
		fatigue[i] = 1.0-exp(-fatigue[i]*(1.18-stiffness[i])*3.1)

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
