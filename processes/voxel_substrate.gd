extends RefCounted
## Compact solid half-columns below the first contact of an island. With no
## cavities, the density is linear in Y and its zero can be recovered exactly.
## Overhangs and local excavations add separate, finite runs to these columns.
var origin: Vector2
var centre: Vector2
var pitch: int
var width: int
var rows: int
var cells := PackedVector4Array() # upper contact above chart datum, habitat, moisture/pressure, exposure
var normals := PackedVector3Array()
var mesh: ArrayMesh

func build(at: Vector2, half_extent: Vector2i, spacing: int, read_column: Callable) -> void:
	mesh=null
	pitch=spacing
	centre=at
	origin=centre-Vector2(half_extent)
	width=ceili(2.0*half_extent.x/pitch)+1
	rows=ceili(2.0*half_extent.y/pitch)+1
	cells.resize(width*rows)
	normals.resize(width*rows)
	for z in rows:
		for x in width:
			cells[z*width+x]=read_column.call(origin+Vector2(x,z)*pitch)
	for z in rows:
		for x in width:
			var west := maxi(x-1,0)
			var east := mini(x+1,width-1)
			var north := maxi(z-1,0)
			var south := mini(z+1,rows-1)
			var dx := (cells[z*width+east].x-cells[z*width+west].x)/((east-west)*pitch)
			var dz := (cells[south*width+x].x-cells[north*width+x].x)/((south-north)*pitch)
			normals[z*width+x]=Vector3(-dx,1,-dz).normalized()

func contains(p: Vector2) -> bool:
	var q:=p-origin
	return q.x>=0 and q.y>=0 and q.x<(width-1)*pitch and q.y<(rows-1)*pitch

func contact(p: Vector2) -> float:
	var grid := (p-origin)/pitch
	var x := clampi(floori(grid.x),0,width-2)
	var z := clampi(floori(grid.y),0,rows-2)
	var i := z*width+x
	var u := clampf(grid.x-x,0,1)
	var v := clampf(grid.y-z,0,1)
	var b := cells[i+1].x
	var c := cells[i+width].x
	if u+v<=1.0: return (1.0-u-v)*cells[i].x+u*b+v*c
	return (u+v-1.0)*cells[i+width+1].x+(1.0-u)*c+(1.0-v)*b

## A half-column never needs an interior voxel allocation. Its exterior uses
## exactly the diagonal of contact(). Mineral deposits contour their 3D cells.
func contour(submerged: bool, surface_info: Callable) -> ArrayMesh:
	if mesh!=null: return mesh
	var vertices := PackedVector3Array()
	var colors := PackedColorArray()
	var uv := PackedVector2Array()
	var indices := PackedInt32Array()
	vertices.resize(cells.size())
	colors.resize(cells.size())
	uv.resize(cells.size())
	for z in rows:
		for x in width:
			var i := z*width+x
			var p := origin+Vector2(x,z)*pitch
			var cell := cells[i]
			vertices[i]=Vector3(p.x-centre.x,cell.x,p.y-centre.y)
			var info: Vector4=surface_info.call(p,cell)
			colors[i]=Color(cell.z,cell.w,info.z,info.w)
			uv[i]=Vector2(info.x,info.y)
			if z==rows-1 or x==width-1: continue
			if not submerged and maxf(maxf(cell.x,cells[i+1].x),maxf(cells[i+width].x,cells[i+width+1].x))<0: continue
			indices.append_array(PackedInt32Array([i,i+1,i+width,i+1,i+width+1,i+width]))
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX]=vertices
	arrays[Mesh.ARRAY_NORMAL]=normals
	arrays[Mesh.ARRAY_COLOR]=colors
	arrays[Mesh.ARRAY_TEX_UV]=uv
	arrays[Mesh.ARRAY_INDEX]=indices
	mesh=ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES,arrays)
	return mesh
