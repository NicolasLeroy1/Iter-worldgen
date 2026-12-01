extends SculptGrid
## Island substrate adapter. Each geological bank supplies a closed land mask.
const STEP := 10.0
var flushed_ash_m3 := 0.0

func build(centre: Vector2, radius: float, substrate: Callable, fallout: Callable, passes: Array[SculptPass], seed_value: int, tick_budget: int) -> void:
	flushed_ash_m3 = 0.0
	var side := ceili(2.0*radius/STEP)+1
	var start := centre - Vector2.ONE*(side-1)*STEP*0.5
	var rock := PackedVector3Array()
	var mask := PackedByteArray()
	var loose := PackedFloat32Array()
	rock.resize(side*side)
	mask.resize(rock.size())
	loose.resize(rock.size())
	for i in rock.size():
		var p := start+Vector2(i%side,i/side)*STEP
		rock[i] = substrate.call(p)
		if rock[i].x>0:
			mask[i] = 1
			loose[i] = fallout.call(p)*smoothstep(0,4,rock[i].x)
	configure(start,Vector2i(side,side),STEP,rock,mask,loose,0.05)
	replay(passes,seed_value,tick_budget)

## A still-active outlet re-entrains ash delivered to it by later landslides.
func flush_ash(scour: Callable) -> void:
	for i in ash.size():
		if ash[i]<=0: continue
		var p := origin+Vector2(i%width,i/width)*STEP
		var removed := ash[i]*float(scour.call(p))
		ash[i]-=removed
		sediment[i]-=removed
		surface[i]-=removed
		flushed_ash_m3+=removed*STEP*STEP

## X is net bed lowering (erosion minus tectonic displacement), Y is the deposit still resting here, in metres.
func sample(p: Vector2) -> Vector2:
	var grid := (p-origin)/STEP
	var x := floori(grid.x)
	var y := floori(grid.y)
	if x<0 or y<0 or x>=width-1 or y>=width-1: return Vector2.ZERO
	var i := y*width+x
	var u := grid.x-x
	var v := grid.y-y
	var a := Vector2(erosion[i],sediment[i]+lava[i]).lerp(Vector2(erosion[i+1],sediment[i+1]+lava[i+1]),u)
	var b := Vector2(erosion[i+width],sediment[i+width]+lava[i+width]).lerp(Vector2(erosion[i+width+1],sediment[i+width+1]+lava[i+width+1]),u)
	var mass := a.lerp(b,v)
	if not displacement.is_empty(): mass.x -= sample_field(displacement, p)
	return mass

func ash_at(p: Vector2) -> float:
	return sample_field(ash,p)
