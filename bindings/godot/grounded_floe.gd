extends RefCounted
## Rafted ice grounds on a shelf. Winter accretion thickens the
## plate. Calving along its oldest fractures leaves a steep polygonal face.
var normals := PackedVector2Array()
var faces := PackedFloat32Array()
var thickness: float
var pressure_axis: Vector2
var seam_phase: float

func build(phase: float, cold: float, snow: float, impact: float, incoming: Vector2, radii: Vector2) -> void:
	normals.clear()
	faces.clear()
	seam_phase=phase
	thickness=37.0*sqrt(maxf(0.35,snow*(1.0-cold)))*impact
	pressure_axis=incoming.normalized().rotated(0.16*sin(phase))
	for i in 8:
		var angle := i*TAU/8.0+0.12*sin(phase+i*1.7)
		var normal := incoming.normalized().rotated(angle)
		normals.append(normal)
		var reach := (normal * radii).length()
		faces.append(reach+normal.dot(pressure_axis)*thickness*0.68+12.0*sin(phase+2.3*i))

func radius(direction: Vector2) -> float:
	var limit := INF
	for i in normals.size():
		var alignment := normals[i].dot(direction)
		if alignment>0.01: limit=minf(limit,faces[i]/alignment)
	return limit

func height(q: Vector2, edge: float, grain: float) -> float:
	var load := smoothstep(-90,140,q.dot(pressure_axis))
	var contact := smoothstep(0,lerpf(29,9,load),edge)
	var across := q.cross(pressure_axis)
	# Compressed plates buckle along transverse seams.
	var seam := q.dot(pressure_axis)+0.15*across+13.0*grain
	var buckle := 1.0-smoothstep(0.08,0.65,absf(sin(seam*0.036+seam_phase)))
	var interior := smoothstep(9,65,edge)
	return contact*(thickness*(0.39+0.79*load)+4.0*grain+interior*(5.0+16.0*buckle))
