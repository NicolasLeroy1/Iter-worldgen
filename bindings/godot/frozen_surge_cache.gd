extends RefCounted
## One replaceable, data-only snapshot. Every recipe can regenerate its own
## field when the input fingerprint, format or payload digest differs.
const FILE := "user://iter-frozen-surge.bin"
const FORMAT := 3
const RECORD := 6*8 # six diagnostic numbers, followed by raw float grids

static func digest(data: PackedByteArray) -> PackedByteArray:
	var sha := HashingContext.new()
	sha.start(HashingContext.HASH_SHA256)
	sha.update(data)
	return sha.finish()

static func key(variation: int,relief: float,radius: float,incoming: Vector2,bed: PackedFloat32Array,surge_strength: float) -> PackedByteArray:
	var data := var_to_bytes([FORMAT,variation,relief,radius,incoming,surge_strength])
	data.append_array(bed.to_byte_array())
	return digest(data)

static func read_field(fingerprint: PackedByteArray, size: int) -> PackedByteArray:
	if not FileAccess.file_exists(FILE): return PackedByteArray()
	var file := FileAccess.open(FILE,FileAccess.READ)
	if file==null or file.get_length()!=size+64 or file.get_buffer(32)!=fingerprint: return PackedByteArray()
	var expected := file.get_buffer(32)
	var bytes := file.get_buffer(size)
	if digest(bytes)==expected: return bytes
	push_warning("Regenerating the frozen surge after a fluid cache checksum mismatch.")
	return PackedByteArray()

static func write_field(fingerprint: PackedByteArray, bytes: PackedByteArray) -> void:
	var temporary := FILE+".%d.%d.tmp" % [OS.get_process_id(),Time.get_ticks_usec()]
	var file := FileAccess.open(temporary,FileAccess.WRITE)
	if file==null:
		push_warning("Could not cache the frozen surge: "+error_string(FileAccess.get_open_error()))
		return
	file.store_buffer(fingerprint)
	file.store_buffer(digest(bytes))
	file.store_buffer(bytes)
	file.flush()
	var error := file.get_error()
	file.close()
	if error==OK: error=DirAccess.rename_absolute(temporary,FILE)
	if error!=OK:
		DirAccess.remove_absolute(temporary)
		push_warning("Could not keep the frozen surge cache: "+error_string(error))
