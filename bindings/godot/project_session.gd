class_name ProjectSession
extends RefCounted
## Persistent v2 project replay helper for Godot 4 supporting concurrent Markovian influences and explicit sea level.
const Native = preload("native_engine.gd")

var document: Dictionary = {}
var last_survey: Dictionary = {}

func open(project_doc: Dictionary) -> void:
	document = project_doc.duplicate(true)
	last_survey = {}

func set_sea_level(level) -> void:
	var recipe: Dictionary = document.get_or_add("recipe", {})
	recipe["sea_level"] = level

func set_floor(floor_m: float) -> void:
	document["floor"] = floor_m

func set_total_cycles(cycles: int) -> void:
	document["total_cycles"] = clampi(cycles, 0, 512)

func apply_rig(rig: Dictionary) -> void:
	document["revision"] = 2
	var recipe: Dictionary = document.get_or_add("recipe", {})
	if rig.has("model"): recipe["model"] = rig["model"]
	if rig.has("substrate"): recipe["substrate"] = rig["substrate"]
	if rig.has("sea_level"): recipe["sea_level"] = rig["sea_level"]
	if rig.has("total_cycles"): document["total_cycles"] = rig["total_cycles"]
	document["influences"] = rig.get("influences", []).duplicate(true)

func upsert_influence(influence: Dictionary) -> void:
	var items: Array = document.get_or_add("influences", [])
	var target_id: String = str(influence.get("id", ""))
	for i in items.size():
		if str(items[i].get("id", "")) == target_id:
			items[i] = influence.duplicate(true)
			return
	items.append(influence.duplicate(true))

func step(cycles: int = -1) -> Dictionary:
	var reply := Native.request("project-sample", {"project": document, "cycles": cycles})
	if not reply.is_empty():
		last_survey = reply
	return last_survey

func influence_reports() -> Array:
	return last_survey.get("influence_reports", [])
