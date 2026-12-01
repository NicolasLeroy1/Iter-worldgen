extends RefCounted
## Marker-and-cell free-surface tank. Equal-volume markers carry momentum.
## A staggered pressure projection redistributes it around the bed and ward.
## Coordinates are metres tangent to the sphere, up, and inward respectively.
const Cache = preload("res://worldgen/bindings/godot/frozen_surge_cache.gd")
const H := 7.0
const NX := 63
const NY := 24
const NZ := 29
const SLAB := NX*NY
const COUNT := SLAB*NZ
const ORIGIN := Vector3(-217,-35,-147)
const Native = preload("native_engine.gd")

var radius: float
var bed := PackedFloat32Array()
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
	var result := Native.request("surge", {"radius":radius, "incident":[incident.x,incident.y],
		"bed":Marshalls.raw_to_base64(bed.to_byte_array()), "variation":variation,
		"relief":relief,"strength":surge_strength})
	if result.is_empty(): return
	marker_count = int(result.marker_count)
	steps = int(result.steps)
	frozen_at = result.frozen_at
	highest = result.highest
	pressure_before = result.pressure_before
	pressure_after = result.pressure_after
	occupancy = Native.field(result, "occupancy")
	wall_load = Native.field(result, "wall_load")
	wall_tracers = Marshalls.base64_to_raw(result.wall_tracers).to_vector3_array()
	ceiling = Native.field(result, "ceiling")
	var bytes := PackedFloat64Array([marker_count,steps,frozen_at,highest,pressure_before,pressure_after]).to_byte_array()
	bytes.append_array(occupancy.to_byte_array())
	bytes.append_array(wall_load.to_byte_array())
	bytes.append_array(wall_tracers.to_byte_array())
	bytes.append_array(ceiling.to_byte_array())
	Cache.write_field(fingerprint,bytes)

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
