class_name SculptPass
extends RefCounted
## One replayable operation. Coordinates and radii are world metres; north is -Z.
const KINDS := ["talus", "runoff", "wind", "vent", "resonance", "ward", "fault", "convergence", "rift", "transform", "roots", "mycelium"]
const MAX_PASSES := 20
const MAX_CYCLES := 128
var kind: String
var caption := ""
var chapter := ""
var cycles: int
var strength: float
var centre: Vector2
var radius: float
var bearing: int
var direction: Vector2

static func make(operation: String, iterations := 12, power := 1.0, at := Vector2.ZERO, reach := 0.0, heading := 0) -> SculptPass:
	var op := SculptPass.new()
	op.kind = operation
	op.cycles = iterations
	op.strength = power
	op.centre = at.round()
	op.radius = reach
	op.bearing = heading
	op.direction = Vector2.UP.rotated(deg_to_rad(heading))
	return op

func data() -> Dictionary:
	var record := {"kind":kind, "cycles":cycles, "strength":strength, "x":roundi(centre.x), "z":roundi(centre.y), "radius":roundi(radius), "bearing":bearing}

	if not caption.is_empty(): record["caption"] = caption
	if not chapter.is_empty(): record["chapter"] = chapter
	return record

static func valid_list(records: Variant) -> bool:
	if not records is Array or records.size() > MAX_PASSES: return false
	var cycles_used := 0
	for r: Variant in records:
		if not r is Dictionary or not r.get("kind") in KINDS: return false
		if not r.get("caption", "") is String or len(r.get("caption", "")) > 80: return false
		if not r.get("chapter", "") is String or len(r.get("chapter", "")) > 80: return false
		var strength_value: Variant = r.get("strength")
		if not (strength_value is float or strength_value is int) or not is_finite(strength_value) or strength_value < 0.1 or strength_value > 8: return false
		if not MapWeatherEvent.in_range(r.get("cycles"),1,48) or not MapWeatherEvent.in_range(r.get("bearing"),0,359): return false
		if not MapWeatherEvent.in_range(r.get("x"),-4096,4096) or not MapWeatherEvent.in_range(r.get("z"),-4096,4096): return false
		if not MapWeatherEvent.in_range(r.get("radius"),0,1600): return false
		if r.radius != 0 and r.radius < 40: return false
		if r.radius == 0 and r.kind not in ["talus", "runoff", "wind"]: return false
		cycles_used += int(r.cycles)
	return cycles_used <= MAX_CYCLES

static func read_list(records: Array) -> Array[SculptPass]:
	var result: Array[SculptPass] = []
	for r: Dictionary in records:
		var op := make(r.kind,int(r.cycles),r.strength,Vector2(r.x,r.z),r.radius,int(r.bearing))
		op.caption = r.get("caption", "")
		op.chapter = r.get("chapter", "")
		result.append(op)
	return result

static func write_list(passes: Array[SculptPass]) -> Array[Dictionary]:
	var result: Array[Dictionary] = []
	for op in passes: result.append(op.data())
	return result
