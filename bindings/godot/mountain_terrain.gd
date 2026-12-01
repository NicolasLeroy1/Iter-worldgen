class_name MountainTerrain
extends RefCounted
## Scenery-scale landscape evolution: structural uplift, stream-power incision and talus.
## Metres set the composition; erosion steps are illustrative, not calibrated years.
const CELL := 32.0
const EXTENT := 3072.0
const SIDE := 193
const STEPS := 14
const Native = preload("native_engine.gd")
var seed_value: int
var elevation := PackedFloat32Array()
var initial := PackedFloat32Array()
var eroded_volume := 0.0
var generation_ms := 0

func _init(map_seed: int, steps := STEPS, uplift := 1.0, events: Array[MapWeatherEvent] = []) -> void:
	var started := Time.get_ticks_msec()
	seed_value = map_seed
	var weather: Array[Dictionary] = []
	for event in events: weather.append(event.data())
	var data := Native.request("sample", {"recipe":{"model":"massif","revision":1,"variation":map_seed,
		"steps":steps,"uplift":roundi(100*uplift),"events":weather}})
	if data.is_empty(): return
	elevation = Native.field(data, "elevation")
	initial = Native.field(data, "uplifted")
	eroded_volume = data.eroded_volume
	generation_ms = Time.get_ticks_msec()-started

func point(id: int) -> Vector2:
	return Vector2(id%SIDE,id/SIDE)*CELL-Vector2.ONE*EXTENT

func uplifted_height(p: Vector2) -> float:
	return interpolate(initial,p)

func height_at(p: Vector2) -> float:
	return interpolate(elevation,p)

func interpolate(field: PackedFloat32Array, p: Vector2) -> float:
	var grid := (p+Vector2.ONE*EXTENT)/CELL
	var x := clampi(floori(grid.x),0,SIDE-2)
	var z := clampi(floori(grid.y),0,SIDE-2)
	var u := clampf(grid.x-x,0,1)
	var v := clampf(grid.y-z,0,1)
	return lerpf(lerpf(field[z*SIDE+x],field[z*SIDE+x+1],u),lerpf(field[(z+1)*SIDE+x],field[(z+1)*SIDE+x+1],u),v)
