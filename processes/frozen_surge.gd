extends RefCounted
## Marker-and-cell free-surface tank. Equal-volume markers carry momentum.
## A staggered pressure projection redistributes it around the bed and ward.
## Coordinates are metres tangent to the sphere, up, and inward respectively.
const Cache = preload("res://worldgen/processes/frozen_surge_cache.gd")
const H := 7.0
const NX := 63
const NY := 24
const NZ := 29
const SLAB := NX*NY
const COUNT := SLAB*NZ
const ORIGIN := Vector3(-217,-35,-147)
const OFFSETS := [1,NX,SLAB]
const DT := 0.125
const AIR := 0
const WATER := 1
const SOLID := 2

var radius: float
var bed := PackedFloat32Array()
var state := PackedByteArray()
var mass := PackedFloat32Array()
var momentum := PackedVector3Array()
var faces := PackedVector3Array() # positive x, y and z faces of this cell
var cell_velocity := PackedVector3Array()
var correction := PackedVector3Array()
var fluid := PackedInt32Array()
var markers := PackedVector3Array()
var speed := PackedVector3Array()
var origin_x := PackedFloat32Array()
var occupancy := PackedFloat32Array()
var wall_load := PackedFloat32Array() # metres of water in the last two cells against the ward
var wall_tracers := PackedVector3Array() # incident easting and tangential velocity, mass-weighted
var ceiling := PackedFloat32Array()
var marker_count := 0
var steps := 0
var frozen_at := 0.0
var highest := 0.0
var pressure_before := 0.0
var pressure_after := 0.0

func front(x: float, y: float) -> float:
	# Rationalised sphere intersection avoids cancellation near its equator.
	var rr := x*x+y*y
	return rr/(radius+sqrt(maxf(0.0,radius*radius-rr)))

func freeze(sphere_radius: float, incident: Vector2, floor_at: Callable, variation: int, relief: float, surge_strength: float) -> void:
	radius=sphere_radius
	bed.resize(NX*NZ)
	for z in NZ:
		for x in NX:
			var p := Vector2(ORIGIN.x+(x+0.5)*H,ORIGIN.z+(z+0.5)*H)
			bed[z*NX+x]=maxf(-27.0,float(floor_at.call(p)))
	var fingerprint := Cache.key(variation,relief,radius,incident,bed,surge_strength)
	var field := Cache.read_field(fingerprint,Cache.RECORD+4*(COUNT+4*NX*NY+NX))
	if not field.is_empty():
		restore(field)
		return
	state.resize(COUNT)
	mass.resize(COUNT)
	momentum.resize(COUNT)
	faces.resize(COUNT)
	cell_velocity.resize(COUNT)
	correction.resize(COUNT)
	for z in NZ:
		for x in NX:
			var east := ORIGIN.x+(x+0.5)*H
			var along := ORIGIN.z+(z+0.5)*H
			for y in NY:
				var altitude := ORIGIN.y+(y+0.5)*H
				if x==0 or x==NX-1 or z==0 or z==NZ-1 or y==0 or y==NY-1 or altitude<bed[z*NX+x] or along>front(east,altitude):
					state[z*SLAB+y*NX+x]=SOLID
	var spacing := H*0.56
	var rng := RandomNumberGenerator.new()
	rng.seed=variation ^ 0x66726f7374
	var phase := rng.randf_range(-10,10)
	for iz in ceili(142.0/spacing):
		for ix in ceili(406.0/spacing):
			var x := -203.0+(ix+0.5)*spacing
			var z := -134.0+(iz+0.5)*spacing
			if z>front(x,0): continue
			var bottom := floor_y_at(x,z)
			# Two neighbouring storm packets arrive from geographic north. Only
			# the incoming sea and its velocity are prescribed, before impact.
			var along := Vector2(x,z).dot(incident)
			var across := Vector2(x,z).dot(incident.orthogonal())
			var beam := exp(-pow((across+32.0+phase)/68.0,2))+0.55*exp(-pow((across-78.0)/29.0,2))
			var pulse := exp(-pow((along+59.0+8.0*sin(across*0.028+phase))/23.0,2))
			var energy := beam*pulse*pow(relief,0.20)*surge_strength
			var top := 39.0*energy
			for iy in ceili((top-bottom)/spacing):
				var y := bottom+(iy+0.5)*spacing
				if y>top: continue
				var p := Vector3(x,y,z)+Vector3(rng.randf_range(-0.15,0.15),rng.randf_range(-0.12,0.12),rng.randf_range(-0.15,0.15))*spacing
				var v := (7.0*beam+46.0*energy)*smoothstep(-117,-69,along)*(1.0-smoothstep(-37,-6,along))
				markers.append(p)
				origin_x.append(p.x)
				speed.append(Vector3(incident.x*v,0,incident.y*v))
	marker_count=markers.size()
	# Freeze at maximum run-up. Squared contact height favours the raised
	# sheet and discounts stray drops. Keep the actual marker positions there.
	var best := -1.0
	var snapshot := PackedVector3Array()
	var snapshot_speed := PackedVector3Array()
	var peak_step := 0
	for tick in 46:
		advance()
		steps+=1
		if tick<12 or tick%2!=0: continue
		var score := 0.0
		for p in markers:
			if p.y>5.0 and front(p.x,p.y)-p.z<1.6*H: score+=p.y*p.y
		if score>best:
			best=score
			peak_step=tick
			snapshot=markers.duplicate()
			snapshot_speed=speed.duplicate()
		elif tick-peak_step>=8: break
	markers=snapshot
	speed=snapshot_speed
	frozen_at=(peak_step+1)*DT
	capture(spacing*spacing*spacing)
	var bytes := PackedFloat64Array([marker_count,steps,frozen_at,highest,pressure_before,pressure_after]).to_byte_array()
	bytes.append_array(occupancy.to_byte_array())
	bytes.append_array(wall_load.to_byte_array())
	bytes.append_array(wall_tracers.to_byte_array())
	bytes.append_array(ceiling.to_byte_array())
	Cache.write_field(fingerprint,bytes)
	# Keep the frozen fields. The transient pressure tank is no longer needed.
	markers.clear()
	speed.clear()
	origin_x.clear()
	momentum.clear()
	mass.clear()
	state.clear()
	faces.clear()
	cell_velocity.clear()
	correction.clear()
	fluid.clear()

func restore(data: PackedByteArray) -> void:
	var record := data.slice(0,Cache.RECORD).to_float64_array()
	marker_count=int(record[0])
	steps=int(record[1])
	frozen_at=record[2]
	highest=record[3]
	pressure_before=record[4]
	pressure_after=record[5]
	var offset := Cache.RECORD
	occupancy=data.slice(offset,offset+4*COUNT).to_float32_array()
	offset+=4*COUNT
	wall_load=data.slice(offset,offset+4*NX*NY).to_float32_array()
	offset+=4*NX*NY
	wall_tracers=data.slice(offset,offset+12*NX*NY).to_vector3_array()
	offset+=12*NX*NY
	ceiling=data.slice(offset).to_float32_array()

func floor_y_at(x: float,z: float) -> float:
	var gx := clampi(floori((x-ORIGIN.x)/H),0,NX-1)
	var gz := clampi(floori((z-ORIGIN.z)/H),0,NZ-1)
	return bed[gz*NX+gx]

func advance() -> void:
	for i in fluid: state[i]=AIR
	fluid.clear()
	mass.fill(0)
	momentum.fill(Vector3.ZERO)
	for k in markers.size():
		var p := (markers[k]-ORIGIN)/H
		var i := floori(p.x)+NX*floori(p.y)+SLAB*floori(p.z)
		if state[i]==SOLID: continue
		if state[i]==AIR:
			state[i]=WATER
			fluid.append(i)
		mass[i]+=1
		momentum[i]+=speed[k]+Vector3.DOWN*(9.81*DT)
	for i in fluid: momentum[i]/=mass[i]
	faces.fill(Vector3.ZERO)
	# Air-facing velocities extrapolate from the liquid. Solid faces have zero flux.
	for i in fluid:
		for axis in 3:
			var d: int=OFFSETS[axis]
			var v := momentum[i][axis]
			if state[i+d]!=SOLID: faces[i][axis]=(v+momentum[i+d][axis])*0.5 if state[i+d]==WATER else v
			if state[i-d]==AIR: faces[i-d][axis]=v
	# Gauss-Seidel projection with free-surface Dirichlet pressure (air=0)
	# and a no-through-flow Neumann boundary at the sphere and seabed.
	pressure_before=0.0
	pressure_after=0.0
	for iteration in 15:
		for j in fluid.size():
			var i := fluid[j] if iteration%2==0 else fluid[fluid.size()-1-j]
			var div := faces[i].x-faces[i-1].x+faces[i].y-faces[i-NX].y+faces[i].z-faces[i-SLAB].z
			if iteration==0: pressure_before+=absf(div)
			if iteration==14: pressure_after+=absf(div)
			var n := int(state[i-1]!=SOLID)+int(state[i+1]!=SOLID)+int(state[i-NX]!=SOLID)+int(state[i+NX]!=SOLID)+int(state[i-SLAB]!=SOLID)+int(state[i+SLAB]!=SOLID)
			if n==0: continue
			var dp := -1.45*div/n
			if state[i-1]!=SOLID: faces[i-1].x-=dp
			if state[i+1]!=SOLID: faces[i].x+=dp
			if state[i-NX]!=SOLID: faces[i-NX].y-=dp
			if state[i+NX]!=SOLID: faces[i].y+=dp
			if state[i-SLAB]!=SOLID: faces[i-SLAB].z-=dp
			if state[i+SLAB]!=SOLID: faces[i].z+=dp
	for i in fluid:
		var v := 0.5*(faces[i]+Vector3(faces[i-1].x,faces[i-NX].y,faces[i-SLAB].z))
		cell_velocity[i]=v
		correction[i]=v-momentum[i]
	for k in markers.size():
		var p := markers[k]
		var uv := (p-ORIGIN)/H-Vector3.ONE*0.5
		var base := uv.floor()
		var frac := uv-base
		var i := int(base.x)+NX*int(base.y)+SLAB*int(base.z)
		var weight := 0.0
		var pic := Vector3.ZERO
		var delta := Vector3.ZERO
		for c in 8:
			var j := i+(c&1)+((c>>1)&1)*NX+(c>>2)*SLAB
			if state[j]!=WATER: continue
			var w := (frac.x if c&1 else 1-frac.x)*(frac.y if c&2 else 1-frac.y)*(frac.z if c&4 else 1-frac.z)
			weight+=w
			pic+=cell_velocity[j]*w
			delta+=correction[j]*w
		var v := speed[k]+Vector3.DOWN*(9.81*DT)
		if weight>0.001: v=(v+delta/weight).lerp(pic/weight,0.12)
		p+=v*DT
		var limit := front(p.x,p.y)-0.25
		if p.z>limit:
			var normal := Vector3(p.x,p.y,p.z-radius).normalized()
			p+=normal*(p.z-limit)/maxf(0.8,-normal.z)
			v-=normal*minf(0,v.dot(normal))
		var floor_y := floor_y_at(p.x,p.z)+0.3
		if p.y<floor_y:
			p.y=floor_y
			v.y=maxf(0,v.y)
		# Closed lateral boundaries are outside the wave's active shoulders.
		var bounded := p.clamp(ORIGIN+Vector3.ONE*(H+0.3),ORIGIN+Vector3(NX-1,NY-1,NZ-1)*H-Vector3.ONE*0.3)
		if p.x!=bounded.x: v.x=0
		if p.y!=bounded.y: v.y=0
		if p.z!=bounded.z: v.z=0
		markers[k]=bounded
		speed[k]=v

func capture(parcel: float) -> void:
	occupancy.resize(COUNT)
	wall_load.resize(NX*NY)
	wall_tracers.resize(NX*NY)
	for k in markers.size():
		var p := markers[k]
		var q := (p-ORIGIN)/H
		var a := q.floor()
		var f := q-a
		var i := int(a.x)+int(a.y)*NX+int(a.z)*SLAB
		for c in 8:
			var dx := c&1
			var dy := (c>>1)&1
			var dz := c>>2
			var wx := f.x if dx else 1.0-f.x
			var wy := f.y if dy else 1.0-f.y
			var wz := f.z if dz else 1.0-f.z
			occupancy[i+dx+NX*dy+SLAB*dz]+=wx*wy*wz*parcel/(H*H*H)
			if dz==0 and front(p.x,p.y)-p.z<2*H:
				var j := int(a.x)+dx+NX*(int(a.y)+dy)
				var m := wx*wy*parcel/(H*H)
				wall_load[j]+=m
				wall_tracers[j]+=Vector3(origin_x[k],speed[k].x,speed[k].y)*m
	ceiling.resize(NX)
	# Recover the connected crest along the face from deposited water mass.
	for x in NX:
		for y in range(5,NY-1):
			if wall_load[x+NX*y]>=1.4:
				ceiling[x]=ORIGIN.y+y*H
				highest=maxf(highest,ceiling[x])

func top_of_liquid() -> float:
	var top := highest
	for i in occupancy.size():
		if occupancy[i]>0.30: top=maxf(top,ORIGIN.y+((i/NX)%NY)*H)
	return top

func density(p: Vector3) -> float:
	var q := (p-ORIGIN)/H
	var a := q.floor()
	var x := int(a.x)
	var y := int(a.y)
	var z := int(a.z)
	if x<0 or y<0 or z<0 or x>=NX-1 or y>=NY-1 or z>=NZ-1: return -H
	var i := x+NX*y+SLAB*z
	var f := q-a
	var near_a := lerpf(occupancy[i],occupancy[i+1],f.x)
	var near_b := lerpf(occupancy[i+NX],occupancy[i+NX+1],f.x)
	var far_a := lerpf(occupancy[i+SLAB],occupancy[i+SLAB+1],f.x)
	var far_b := lerpf(occupancy[i+SLAB+NX],occupancy[i+SLAB+NX+1],f.x)
	var bulk := (lerpf(lerpf(near_a,near_b,f.y),lerpf(far_a,far_b,f.y),f.z)-0.39)*H
	var wall := front(p.x,p.y)-p.z
	var j := x+NX*y
	var film := lerpf(lerpf(wall_load[j],wall_load[j+1],f.x),lerpf(wall_load[j+NX],wall_load[j+NX+1],f.x),f.y)
	return minf(minf(wall,maxf(bulk,film-1.0-maxf(0,wall))),p.y+3.0)

func crest_at(x: float) -> float:
	var q := clampf((x-ORIGIN.x)/H,0,NX-1.01)
	return lerpf(ceiling[floori(q)],ceiling[floori(q)+1],q-floorf(q))


func surface_trace(x: float,y: float) -> Vector3:
	var gx := clampf((x-ORIGIN.x)/H,0,NX-1.001)
	var gy := clampf((y-ORIGIN.y)/H,0,NY-1.001)
	var i := floori(gx)+NX*floori(gy)
	var u := gx-floorf(gx)
	var v := gy-floorf(gy)
	var weight := lerpf(lerpf(wall_load[i],wall_load[i+1],u),lerpf(wall_load[i+NX],wall_load[i+NX+1],u),v)
	if weight<0.25: return Vector3(x,0,1)
	return wall_tracers[i].lerp(wall_tracers[i+1],u).lerp(wall_tracers[i+NX].lerp(wall_tracers[i+NX+1],u),v)/weight
