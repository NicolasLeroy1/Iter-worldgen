extends RefCounted
## Blocking host adapter for world creation. Each invocation owns both temporary files.
static func binary() -> String:
	var configured := OS.get_environment("ITER_WORLDGEN_BIN")
	if not configured.is_empty(): return configured
	var name := "iter-worldgen.exe" if OS.get_name()=="Windows" else "iter-worldgen"
	if OS.has_feature("editor"):
		return ProjectSettings.globalize_path("res://worldgen/.build/release/" + name)
	return OS.get_executable_path().get_base_dir().path_join(name)

static func fail(message: String) -> Dictionary:
	push_error("Iter Worldgen: " + message)
	var tree := Engine.get_main_loop() as SceneTree
	if tree: tree.call_deferred("quit", 1)
	return {}

static func request(command: String, payload: Dictionary) -> Dictionary:
	var path := ProjectSettings.globalize_path("user://iter-%d-%d-%d.json" % [OS.get_process_id(), OS.get_thread_caller_id(), Time.get_ticks_usec()])
	var input := FileAccess.open(path, FileAccess.WRITE)
	if input == null: return fail("Cannot open request file: " + error_string(FileAccess.get_open_error()))
	input.store_string(JSON.stringify(payload, "", false, true))
	input.flush()
	var error := input.get_error()
	input.close()
	if error != OK:
		DirAccess.remove_absolute(path)
		return fail(error_string(error))
	var out := path + ".out"
	var messages: Array = []
	var status := OS.execute(binary(), [command, path, out], messages, true)
	DirAccess.remove_absolute(path)
	var result: Variant = JSON.parse_string(FileAccess.get_file_as_string(out)) if status == 0 and FileAccess.file_exists(out) else null
	if FileAccess.file_exists(out): DirAccess.remove_absolute(out)
	if not result is Dictionary: return fail("%s failed (%d) %s %s" % [command, status, binary(), str(messages).left(600)])
	return result

static func field(result: Dictionary, key: String) -> PackedFloat32Array:
	return Marshalls.base64_to_raw(result[key]).to_float32_array()
