extends RefCounted
## A finite deposit in the island's density field. Each vertical run stores a lower
## contact, an upper contact and a signed lateral distance. Empty space costs one
## column, irrespective of its depth. Only cells crossing a contact get a vertex.
const Surge = preload("res://worldgen/processes/frozen_surge.gd")
const CORNERS := [Vector3i(0,0,0),Vector3i(1,0,0),Vector3i(0,1,0),Vector3i(1,1,0),Vector3i(0,0,1),Vector3i(1,0,1),Vector3i(0,1,1),Vector3i(1,1,1)]
const EDGES := [0,1, 2,3, 4,5, 6,7, 0,2, 1,3, 4,6, 5,7, 0,4, 1,5, 2,6, 3,7]
const AXES := [Vector3i.RIGHT,Vector3i.UP,Vector3i.BACK]
var bounds: Rect2
var pitch: float
var width: int
var rows: int
var material: int
var columns := PackedVector3Array()
var bottom := PackedInt32Array()
var profiles: Array[PackedFloat32Array] = []
var mesh: ArrayMesh

func build(area: Rect2, spacing: float, stone: int, column_at: Callable, sea_level: float) -> void:
	pitch = spacing
	material = stone
	bounds = area.grow(2*pitch)
	width = ceili(bounds.size.x/pitch)+1
	rows = ceili(bounds.size.y/pitch)+1
	bounds.size = Vector2(width-1,rows-1)*pitch
	columns.resize(width*rows)
	profiles.clear()
	mesh = null
	profiles.resize(width*rows)
	bottom.resize(width*rows)
	for z in rows:
		for x in width:
			var p := bounds.position+Vector2(x,z)*pitch
			var run: Vector3 = column_at.call(p)
			# Close every outer face, even when a recipe reaches the survey edge.
			var edge := mini(mini(x,z),mini(width-1-x,rows-1-z))
			run.z = minf(run.z,(edge-1)*pitch)
			var i := z*width+x
			columns[i] = run
			if run.z < -pitch*2.0 or run.y<=run.x: continue
			bottom[i] = floori(run.x/pitch)-1
			var count := ceili(run.y/pitch)-bottom[i]+2
			var values := PackedFloat32Array()
			values.resize(count)
			# Atmospheric and tidal erosion can only reach the exposed boundary.
			# Weak tilted beds retreat behind harder ones, which can overhang the sea.
			var dip := -0.19*p.x+0.11*p.y
			var fracture := 1.0-smoothstep(0.06,0.65,absf(sin(p.x*0.153+p.y*0.081+0.62*sin(p.y*0.12))))
			var bedding := 0.34 if stone==TerrainMaterial.Soil.CHALK else 0.56
			for k in count:
				var h := (bottom[i]+k)*pitch
				var soft := smoothstep(-0.49,0.68,sin((h+dip)*bedding+0.83*sin(dip*0.41)))
				var salt := exp(-pow((h-sea_level-1.6)/4.3,2))
				var scour := soft*(1.4+3.1*fracture)+fracture*1.6+salt*4.4
				var side := run.z-scour
				var contact := minf(h-run.x,run.y-h)
				values[k] = minf(side,contact)
			profiles[i] = values

## Load travels sideways only through adjoining solid rock. Beyond the safe
## cantilever length, detached blocks fall onto the surveyed floor. The caller can
## reserve areas that must stay clear of debris.
func settle_spans(floor_at: Callable, cleared: Callable, max_span: float) -> void:
	var spans := PackedVector2Array()
	var floors := PackedFloat32Array()
	var distance := PackedInt32Array()
	var front := PackedInt32Array()
	spans.resize(columns.size())
	floors.resize(columns.size())
	distance.resize(columns.size())
	distance.fill(-1)
	for i in columns.size():
		var profile := profiles[i]
		var lo := INF
		var hi := -INF
		for k in profile.size():
			if profile[k]<=0: continue
			var h := (bottom[i]+k)*pitch
			lo=minf(lo,h)
			hi=maxf(hi,h)
		spans[i]=Vector2(lo,hi)
		if not is_finite(lo): continue
		var point := bounds.position+Vector2(i%width,i/width)*pitch
		floors[i]=floor_at.call(point)
		if lo<=floors[i]+pitch:
			distance[i]=0
			front.append(i)
	var j := 0
	while j<front.size():
		var i := front[j]
		j+=1
		if (distance[i]+1)*pitch>max_span: continue
		# The boundary has no occupied samples, so neighbours stay in bounds.
		for offset: int in [-1,1,-width,width]:
			var k := i+offset
			if distance[k]>=0 or maxf(spans[i].x,spans[k].x)>minf(spans[i].y,spans[k].y): continue
			distance[k]=distance[i]+1
			front.append(k)
	for i in columns.size():
		if distance[i]>=0 or not is_finite(spans[i].x): continue
		var point := bounds.position+Vector2(i%width,i/width)*pitch
		if cleared.call(point):
			profiles[i]=PackedFloat32Array()
			columns[i]=Vector3(0,0,-pitch*2)
		else:
			var drop := ceili((spans[i].x-floors[i])/pitch)
			bottom[i]-=drop
			columns[i]-=Vector3(drop*pitch,drop*pitch,0)

## Reconstruct the frozen pressure tank on a finer contour lattice. The
## sphere cuts the liquid continuously between its coarse simulation cells.
func build_fluid(area: Rect2,spacing: float,stone: int,storm: Surge) -> void:
	pitch=spacing
	material=stone
	bounds=area.grow(2*pitch)
	width=ceili(bounds.size.x/pitch)+1
	rows=ceili(bounds.size.y/pitch)+1
	bounds.size=Vector2(width-1,rows-1)*pitch
	columns.resize(width*rows)
	profiles.clear()
	mesh = null
	profiles.resize(width*rows)
	bottom.resize(width*rows)
	var high := ceili((storm.top_of_liquid()+storm.H*1.5)/pitch)
	for z in rows:
		for x in width:
			var p := bounds.position+Vector2(x,z)*pitch
			var i := z*width+x
			columns[i]=Vector3(0,0,-pitch*2)
			if not area.has_point(p): continue
			var first := -3
			var values := PackedFloat32Array()
			values.resize(high-first+1)
			var last := first-1
			for y in range(first,high+1):
				var d := storm.density(Vector3(p.x,y*pitch,p.y))
				values[y-first]=d
				if d>0: last=y
			if last<first: continue
			values.resize(mini(values.size(),last-first+3))
			bottom[i]=first
			columns[i]=Vector3(first*pitch,(last+1)*pitch,pitch*2)
			profiles[i]=values


func column(p: Vector2) -> Vector3:
	if not bounds.has_point(p): return Vector3(0,0,-INF)
	var uv := (p-bounds.position)/pitch
	var x := mini(floori(uv.x),width-2)
	var z := mini(floori(uv.y),rows-2)
	var i := z*width+x
	return columns[i].lerp(columns[i+1],uv.x-x).lerp(columns[i+width].lerp(columns[i+width+1],uv.x-x),uv.y-z)

func lattice(i: int,y: int) -> float:
	var row := profiles[i]
	var k := y-bottom[i]
	if k>=0 and k<row.size(): return row[k]
	var run := columns[i]
	return minf(minf(y*pitch-run.x,run.y-y*pitch),minf(-pitch,run.z))


## Intersect the sampled density, including recessed strata. A single column can
## contain several roofs with open air between them.
func runs_at(p: Vector2) -> PackedVector3Array:
	var result := PackedVector3Array()
	if not bounds.has_point(p): return result
	var grid := (p-bounds.position)/pitch
	var x := mini(floori(grid.x),width-2)
	var z := mini(floori(grid.y),rows-2)
	var i := z*width+x
	var first := 2147483647
	var last := -2147483647
	for k: int in [i,i+1,i+width,i+width+1]:
		if profiles[k].is_empty(): continue
		first=mini(first,bottom[k])
		last=maxi(last,bottom[k]+profiles[k].size()-1)
	if last<first: return result
	var prior := 0.0
	var floor_y := 0.0
	for y in range(first,last+1):
		var a := lerpf(lattice(i,y),lattice(i+1,y),grid.x-x)
		var b := lerpf(lattice(i+width,y),lattice(i+width+1,y),grid.x-x)
		var value := lerpf(a,b,grid.y-z)
		if (prior>0)!=(value>0):
			var crossing := (y-1+prior/(prior-value))*pitch
			if value>0: floor_y=crossing
			else: result.append(Vector3(floor_y,crossing,pitch))
		prior=value
	return result


## Surface nets place one contour point at the mean of the edge crossings per
## mixed voxel. Adjacent cells share vertices at roofs, undercuts and fault faces.
func contour() -> ArrayMesh:
	if mesh != null: return mesh
	var ids: Dictionary[Vector3i,int] = {}
	var points := PackedVector3Array()
	var samples := PackedFloat32Array()
	samples.resize(8)
	var crossings := PackedInt32Array()
	for z in rows-1:
		for x in width-1:
			var i := z*width+x
			var a := columns[i]
			var b := columns[i+1]
			var c := columns[i+width]
			var d := columns[i+width+1]
			if maxf(maxf(a.z,b.z),maxf(c.z,d.z))<=0: continue
			var low := floori(minf(minf(a.x,b.x),minf(c.x,d.x))/pitch)-1
			var high := ceili(maxf(maxf(a.y,b.y),maxf(c.y,d.y))/pitch)
			for y in range(low,high+1):
				samples[0]=lattice(i,y)
				samples[1]=lattice(i+1,y)
				samples[2]=lattice(i,y+1)
				samples[3]=lattice(i+1,y+1)
				samples[4]=lattice(i+width,y)
				samples[5]=lattice(i+width+1,y)
				samples[6]=lattice(i+width,y+1)
				samples[7]=lattice(i+width+1,y+1)
				var mask := 0
				for k in 8:
					if samples[k]>0: mask |= 1<<k
				if mask==0 or mask==255: continue
				var centre := Vector3.ZERO
				var edges := 0
				for e in range(0,EDGES.size(),2):
					var v: int = EDGES[e]
					var w: int = EDGES[e+1]
					if ((mask>>v) & 1)==((mask>>w) & 1): continue
					centre += Vector3(CORNERS[v]).lerp(Vector3(CORNERS[w]),samples[v]/(samples[v]-samples[w]))
					edges+=1
				var key := Vector3i(x,y,z)
				ids[key]=points.size()
				points.append(Vector3(bounds.position.x,0,bounds.position.y)+(Vector3(key)+centre/edges)*pitch)
				crossings.append(mask)
	var indices := PackedInt32Array()
	var normals := PackedVector3Array()
	normals.resize(points.size())
	for key: Vector3i in ids:
		var id := ids[key]
		var mask := crossings[id]
		for axis in 3:
			var corner := 1<<axis
			if (mask & 1)==((mask>>corner) & 1): continue
			var u: Vector3i = AXES[(axis+1)%3]
			var v: Vector3i = AXES[(axis+2)%3]
			var b := ids[key-u]
			var c := ids[key-u-v]
			var d := ids[key-v]
			if mask & 1:
				var tmp := b
				b=d
				d=tmp
			for k: int in [id,b,c,id,c,d]: indices.append(k)
			var n := (points[c]-points[id]).cross(points[b]-points[id])
			var m := (points[d]-points[id]).cross(points[c]-points[id])
			normals[id]+=n+m; normals[b]+=n; normals[c]+=n+m; normals[d]+=m
	for i in normals.size(): normals[i]=normals[i].normalized()
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = points
	arrays[Mesh.ARRAY_NORMAL] = normals
	arrays[Mesh.ARRAY_INDEX] = indices
	mesh = ArrayMesh.new()
	if not indices.is_empty(): mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES,arrays)
	return mesh
