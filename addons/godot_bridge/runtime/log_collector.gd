extends RefCounted

const MAX_BUFFER_SIZE := 200
const DEFAULT_LIMIT := 50
const LOG_FILE_PATH := "user://logs/godot.log"

var _entries: Array[Dictionary] = []
var _next_id: int = 1
var _dropped: int = 0
var _file_offset: int = 0
var _partial_line: String = ""
var _native_logger: Object = null
var _native_logger_active: bool = false
var _mutex := Mutex.new()


func setup() -> void:
	_try_register_native_logger()
	if not _native_logger_active:
		poll_log_file()


func cleanup() -> void:
	if _native_logger_active and _native_logger != null and OS.has_method(&"remove_logger"):
		OS.call(&"remove_logger", _native_logger)
	_native_logger = null
	_native_logger_active = false


func push_entry(level: String, msg: String, src: String = "") -> Dictionary:
	var norm_level := level.to_lower()
	if norm_level != "info" and norm_level != "warn" and norm_level != "error":
		norm_level = "info"

	var entry: Dictionary = {
		"ts_ms": Time.get_ticks_msec(),
		"level": norm_level,
		"msg": msg
	}
	if not src.is_empty():
		entry["src"] = src

	_mutex.lock()
	entry["id"] = _next_id
	_next_id += 1
	_entries.append(entry)
	while _entries.size() > MAX_BUFFER_SIZE:
		_entries.pop_front()
		_dropped += 1
	_mutex.unlock()

	return entry


func query(params: Dictionary) -> Dictionary:
	if not _native_logger_active:
		poll_log_file()

	var since_id := int(params.get("since_id", 0))
	var limit := int(params.get("limit", DEFAULT_LIMIT))
	if limit <= 0:
		limit = DEFAULT_LIMIT
	elif limit > MAX_BUFFER_SIZE:
		limit = MAX_BUFFER_SIZE

	var level_filter: Dictionary = {}
	var raw_levels: Variant = params.get("levels", [])
	if raw_levels is Array:
		for lv in raw_levels:
			var s := str(lv).to_lower()
			if not s.is_empty():
				level_filter[s] = true

	var matched: Array[Dictionary] = []
	var last_seen_id := since_id

	_mutex.lock()
	for entry in _entries:
		var eid := int(entry["id"])
		if eid <= since_id:
			continue
		if eid > last_seen_id:
			last_seen_id = eid
		if not level_filter.is_empty() and not level_filter.has(str(entry["level"])):
			continue
		matched.append(entry.duplicate())
		if matched.size() >= limit:
			last_seen_id = eid
			break

	var dropped_snapshot := _dropped
	if bool(params.get("clear", false)):
		_entries.clear()
		_dropped = 0
	_mutex.unlock()

	return {
		"next_id": last_seen_id,
		"dropped": dropped_snapshot,
		"entries": matched
	}


func poll_log_file() -> void:
	if not FileAccess.file_exists(LOG_FILE_PATH):
		return
	var file := FileAccess.open(LOG_FILE_PATH, FileAccess.READ)
	if file == null:
		return

	var file_len := file.get_length()
	if file_len < _file_offset:
		_file_offset = 0
		_partial_line = ""
	if file_len == _file_offset:
		file.close()
		return

	file.seek(_file_offset)
	var bytes := file.get_buffer(file_len - _file_offset)
	_file_offset = file_len
	file.close()

	var chunk := _partial_line + bytes.get_string_from_utf8()
	var lines := chunk.split("\n", true)
	if not chunk.ends_with("\n"):
		_partial_line = lines[lines.size() - 1]
		lines.resize(lines.size() - 1)
	else:
		_partial_line = ""
		if lines.size() > 0 and lines[lines.size() - 1].is_empty():
			lines.resize(lines.size() - 1)

	for raw_line in lines:
		var line := raw_line.strip_edges(false, true)
		if line.ends_with("\r"):
			line = line.substr(0, line.length() - 1)
		if line.is_empty():
			continue
		_ingest_log_line(line)


func _ingest_log_line(line: String) -> void:
	if line.begins_with("   at: ") and not _entries.is_empty():
		var last := _entries[_entries.size() - 1]
		var last_level := str(last.get("level", ""))
		if (last_level == "error" or last_level == "warn") and not last.has("src"):
			last["src"] = line.substr(7).strip_edges()
			return

	var level := "info"
	var msg := line
	if line.begins_with("USER ERROR: "):
		level = "error"
		msg = line.substr(12)
	elif line.begins_with("ERROR: "):
		level = "error"
		msg = line.substr(7)
	elif line.begins_with("USER WARNING: "):
		level = "warn"
		msg = line.substr(14)
	elif line.begins_with("WARNING: "):
		level = "warn"
		msg = line.substr(9)

	push_entry(level, msg)


func _try_register_native_logger() -> void:
	if not (ClassDB.class_exists(&"Logger") and OS.has_method(&"add_logger")):
		return

	var script := GDScript.new()
	script.source_code = """extends Logger

var _collector: RefCounted = null

func _log_message(message: String, error: bool) -> void:
	if _collector == null:
		return
	var trimmed := message.strip_edges(false, true)
	if trimmed.is_empty():
		return
	_collector.push_entry("error" if error else "info", trimmed)

func _log_error(
	function: String,
	file: String,
	line: int,
	code: String,
	rationale: String,
	_editor_notify: bool,
	error_type: int,
	_script_backtraces: Array
) -> void:
	if _collector == null:
		return
	var level := "warn" if error_type == ERROR_TYPE_WARNING else "error"
	var msg := rationale if not rationale.is_empty() else code
	if msg.is_empty():
		msg = function
	var src := "%s:%d" % [file, line] if not file.is_empty() else function
	_collector.push_entry(level, msg, src)
"""
	var err := script.reload()
	if err != OK:
		return
	var logger_instance: Object = script.new()
	if logger_instance == null:
		return
	logger_instance.set("_collector", self)
	OS.call(&"add_logger", logger_instance)
	_native_logger = logger_instance
	_native_logger_active = true
