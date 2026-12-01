extends SceneTree
## Portable field sampler. Coordinates are island metres, with north along -Z.
const Study = preload("res://worldgen/processes/sculpt_study.gd")
const Massif = preload("res://worldgen/massif/survey.gd")

func _initialize() -> void:
	var args := OS.get_cmdline_user_args()
	if args.size() not in [3,4]:
		printerr("Expected recipe.json (or default), region index (-1 for full extent), output.json, optional cycle limit")
		quit(1)
		return
	var tick_budget := -1
	if args.size() == 4:
		if not args[3].is_valid_int() or not MapWeatherEvent.in_range(args[3].to_int(),-1,SculptPass.MAX_CYCLES):
			printerr("Invalid cycle limit")
			quit(1)
			return
		tick_budget = args[3].to_int()
	var raw: Variant = {"model":"workbench", "revision":1, "variation":824719}
	if args[0] != "default":
		var input := FileAccess.open(args[0], FileAccess.READ)
		raw = JSON.parse_string(input.get_as_text()) if input else null
		if raw is Dictionary: raw = raw.get("recipe", raw)
	var focus := args[1].to_int()
	if not args[1].is_valid_int() or focus < -1:
		printerr("Invalid focus")
		quit(1)
		return
	var data: Dictionary
	if Study.valid(raw) and focus == -1:
		data = Study.sample(raw,tick_budget)
	elif Massif.valid(raw) and focus == -1:
		data = Massif.sample(raw,tick_budget)
	elif ResourceLoader.exists("res://terrain_model/survey.gd"):
		var provider := load("res://terrain_model/survey.gd") as GDScript
		if provider != null:
			data = provider.call("sample", raw, focus, tick_budget)
	if data.is_empty():
		printerr("Invalid map recipe or focus")
		quit(1)
		return
	var file := FileAccess.open(args[2], FileAccess.WRITE)
	if file == null:
		printerr("Cannot open survey output: ", error_string(FileAccess.get_open_error()))
		quit(1)
		return
	file.store_string(JSON.stringify(data))
	file.flush()
	var error := file.get_error()
	if error != OK: printerr("Cannot write survey: ", error_string(error))
	quit(0 if error == OK else 1)
