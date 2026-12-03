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
