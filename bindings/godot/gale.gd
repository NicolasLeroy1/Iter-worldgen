extends RefCounted
var track: Vector2
var incoming: Vector2
var breadth: float
var strength: float

func exposure(p: Vector2) -> float:
	var offset := (p-track).cross(incoming)/breadth
	return strength*(0.32+0.68*exp(-0.5*offset*offset))
