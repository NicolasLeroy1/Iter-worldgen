class_name MapWeatherEvent
extends RefCounted
## A source of moisture or airborne sediment. Bearings turn clockwise from north.
const Ash = preload("res://worldgen/bindings/godot/ash_transport.gd")
const KINDS := ["rain", "ash"]
const LIMIT := 16
const COORD_LIMIT := 10_000_000 + 513 * 64
const MIN_RADIUS := 80
const MAX_RADIUS := 640
var muted := false
var kind: String
var origin: Vector2
var radius: float
var bearing: int
var strength: float
var direction: Vector2

static func in_range(value: Variant, low: int, high: int) -> bool:
	return (value is int or value is float) and is_finite(value) and value == floorf(value) and value >= low and value <= high

static func valid(record: Variant) -> bool:
	return (record is Dictionary and record.get("kind") in KINDS and record.get("muted", false) is bool
		and in_range(record.get("x"), -COORD_LIMIT, COORD_LIMIT) and in_range(record.get("z"), -COORD_LIMIT, COORD_LIMIT)
		and in_range(record.get("radius"), MIN_RADIUS, MAX_RADIUS) and in_range(record.get("bearing"), 0, 359)
		and in_range(record.get("strength"), 1, 5))

static func from_data(record: Dictionary) -> MapWeatherEvent:
	var event := MapWeatherEvent.new()
	event.kind = record.kind
	event.muted = record.get("muted",false)
	event.origin = Vector2(record.x, record.z)
	event.radius = record.radius
	event.bearing = int(record.bearing)
	event.direction = Vector2.UP.rotated(deg_to_rad(event.bearing))
	event.strength = record.strength
	return event

func data() -> Dictionary:
	var record := {"kind": kind, "x": roundi(origin.x), "z": roundi(origin.y), "radius": roundi(radius), "bearing": bearing, "strength": roundi(strength)}
	if muted: record.muted = true
	return record

## A shower advects from its source. Its finite moisture supply decays with travel,
## while crosswind mixing widens the band and dilutes the rain at its centre.
func rain_at(point: Vector2) -> float:
	if muted: return 0.0
	var delta := point - origin
	var along := delta.dot(direction) / radius
	if along < -1.0 or along > 6.0: return 0.0
	var spread := 0.46 + 0.16 * maxf(0, along)
	var across := delta.cross(direction) / (radius * spread)
	var trail := smoothstep(-1, 0, along) * (1.0 - smoothstep(4, 6, along))
	return strength * 0.28 * trail * exp(-maxf(0, along) - 0.5 * across * across) * 0.46 / spread

static func valid_list(records: Variant) -> bool:
	if not records is Array or records.size() > LIMIT: return false
	for record: Variant in records:
		if not valid(record): return false
	return true

func ash_plumes() -> Array[Dictionary]:
	if muted: return []
	var volume := PI * radius * radius * strength * 0.65
	return [Ash.plume(origin, direction, volume * 0.38, radius * 0.55),
		Ash.plume(origin, direction, volume * 0.62, radius * 2.4)]

func deposit_ash(ash: Ash) -> void:
	ash.deposit_many(ash_plumes())
