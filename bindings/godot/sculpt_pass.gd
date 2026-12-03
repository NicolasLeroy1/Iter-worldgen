class_name SculptPass
extends RefCounted
## One replayable operation. Coordinates and radii are world metres; north is -Z.
const KINDS := ["talus", "runoff", "wind", "vent", "resonance", "ward", "fault", "convergence",
	"rift", "transform", "roots", "mycelium", "flood", "karst", "giant_tree", "giant_mushroom",
	"forest", "herbs", "beach", "building", "town", "port", "ruin", "farm", "road", "crystal",
	"dune", "succession"]
const MAX_PASSES := 20
const FORMS := {"giant_tree":["windswept","weeping"], "giant_mushroom":["bell","shelves"],
	"forest":["glade","avenue"], "herbs":["ribbon","ring"], "beach":["crescent","bars"],
	"building":["cottage","tower","mill","market","storehouse","workshop","farmstead","fishery","refuge"],
	"farm":["vineyard"]}
var muted := false
var form := "natural"
var twig_focus := {}
var twig_length_m := 0.0
var specimen_seed := -1
var resolution_m := 0.0
var max_road_grade_pct := 0.0
var root_axes := 0
var height_m := 0.0
var spread := 1.0
var flowering := false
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

	if muted: record.muted = true
	if not caption.is_empty(): record["caption"] = caption
	if not chapter.is_empty(): record["chapter"] = chapter
	if form != "natural": record.form = form
	if not twig_focus.is_empty(): record.twig_focus = twig_focus.duplicate(true)
	if twig_length_m > 0: record.twig_length_m = twig_length_m
	if specimen_seed >= 0: record.specimen_seed = specimen_seed
	if root_axes > 0: record.root_axes = root_axes
	if height_m > 0: record.height_m = height_m
	if resolution_m > 0: record.resolution_m = resolution_m
	if max_road_grade_pct > 0: record.max_road_grade_pct = max_road_grade_pct
	if spread != 1.0: record.spread = spread
	if flowering: record.flowering = true
	return record

static func valid_list(records: Variant) -> bool:
	if not records is Array or records.size() > MAX_PASSES: return false
	var cycles_used := 0
	for r: Variant in records:
		if not r is Dictionary or not r.get("kind") in KINDS: return false
		if not r.get("muted", false) is bool: return false
		var shape: Variant = r.get("form", "natural")
		if shape != "natural" and shape not in FORMS.get(r.kind, []): return false
		if r.has("root_axes") and (r.kind != "giant_tree" or not MapWeatherEvent.in_range(r.root_axes,1,12)): return false
		if r.has("specimen_seed") and (r.kind not in ["giant_tree","giant_mushroom"] or not MapWeatherEvent.in_range(r.specimen_seed,0,2147483647)): return false
		if r.has("twig_length_m"):
			var twig: Variant = r.twig_length_m
			if r.kind != "giant_tree" or not (twig is int or twig is float) or not is_finite(twig) or twig < 0.01 or twig > 2400: return false
		if r.has("twig_focus"):
			var focus: Variant = r.twig_focus
			if not r.has("twig_length_m") or not focus is Dictionary or focus.size() != 2 or not focus.get("center_m") is Array or focus.center_m.size() != 3: return false
			var radius: Variant = focus.get("radius_m")
			if not (radius is int or radius is float) or not is_finite(radius) or radius < 0.01 or radius > 32768: return false
			for coordinate: Variant in focus.center_m:
				if not (coordinate is int or coordinate is float) or not is_finite(coordinate) or abs(coordinate)>32768: return false
		if r.has("resolution_m"):
			var step: Variant = r.resolution_m
			if not (step is int or step is float) or not is_finite(step) or step <= 0: return false
		if r.has("max_road_grade_pct"):
			var grade: Variant = r.max_road_grade_pct
			if r.kind not in ["road","town","port","building","farm"] or not (grade is int or grade is float) or not is_finite(grade) or grade < 1 or grade > 40: return false
		if r.has("height_m"):
			var target: Variant = r.height_m
			if r.kind not in ["giant_tree","giant_mushroom"] or not (target is int or target is float) or not is_finite(target) or target < 4 or target > 2400: return false
		var width: Variant = r.get("spread", 1.0)
		if not (width is float or width is int) or not is_finite(width) or width < 0.5 or width > 1.8: return false
		if width != 1 and (r.kind not in FORMS or r.kind in ["building","farm"]): return false
		if not r.get("flowering", false) is bool or (r.get("flowering", false) and r.kind != "herbs"): return false
		if not r.get("caption", "") is String or len(r.get("caption", "")) > 80: return false
		if not r.get("chapter", "") is String or len(r.get("chapter", "")) > 80: return false
		var strength_value: Variant = r.get("strength")
		if not (strength_value is float or strength_value is int) or not is_finite(strength_value) or strength_value < 0.1 or strength_value > 8: return false
		if not MapWeatherEvent.in_range(r.get("cycles"),1,48) or not MapWeatherEvent.in_range(r.get("bearing"),0,359): return false
		if not MapWeatherEvent.in_range(r.get("x"),-MapWeatherEvent.COORD_LIMIT,MapWeatherEvent.COORD_LIMIT) or not MapWeatherEvent.in_range(r.get("z"),-MapWeatherEvent.COORD_LIMIT,MapWeatherEvent.COORD_LIMIT): return false
		if not MapWeatherEvent.in_range(r.get("radius"),0,1600): return false
		if r.radius != 0 and r.radius < 40: return false
		if r.radius == 0 and r.kind not in ["talus", "runoff", "wind"]: return false
		cycles_used += int(r.cycles)
	return cycles_used <= MAX_CYCLES

static func read_list(records: Array) -> Array[SculptPass]:
	var result: Array[SculptPass] = []
	for r: Dictionary in records:
		var op := make(r.kind,int(r.cycles),r.strength,Vector2(r.x,r.z),r.radius,int(r.bearing))
		op.muted = r.get("muted",false)
		op.caption = r.get("caption", "")
		op.chapter = r.get("chapter", "")
		op.form = r.get("form", "natural")
		op.twig_focus = r.get("twig_focus", {}).duplicate(true)
		op.twig_length_m = r.get("twig_length_m", 0.0)
		op.specimen_seed = int(r.get("specimen_seed", -1))
		op.root_axes = int(r.get("root_axes", 0))
		op.height_m = r.get("height_m", 0.0)
		op.resolution_m = r.get("resolution_m", 0.0)
		op.max_road_grade_pct = r.get("max_road_grade_pct", 0.0)
		op.spread = r.get("spread", 1.0)
		op.flowering = r.get("flowering", false)
		result.append(op)
	return result

static func write_list(passes: Array[SculptPass]) -> Array[Dictionary]:
	var result: Array[Dictionary] = []
	for op in passes: result.append(op.data())
	return result
