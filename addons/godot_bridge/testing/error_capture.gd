extends RefCounted
## Captures engine error/warning/log output inside the process via a dynamic Logger
## (no static `extends Logger`, so the addon still parses on Godot 4.2-4.4).
## Entries are collected only while a window is open (begin/end).

var available := false

var _mutex := Mutex.new()
var _active := false
var _errors: Array = []
var _warnings: Array = []
var _logs: Array = []
var _logger: Object = null


func install() -> bool:
	if available:
		return true
	if not (ClassDB.class_exists(&"Logger") and OS.has_method(&"add_logger")):
		return false
	var script := GDScript.new()
	script.source_code = """extends Logger

var _collector: RefCounted = null

func _log_message(message: String, error: bool) -> void:
	if _collector == null:
		return
	var trimmed := message.strip_edges(false, true)
	if trimmed.is_empty():
		return
	_collector.push("error" if error else "log", trimmed, "", 0, "")

func _log_error(
	function: String,
	file: String,
	line: int,
	code: String,
	rationale: String,
	_editor_notify: bool,
	error_type: int,
	script_backtraces: Array
) -> void:
	if _collector == null:
		return
	var level := "warn" if error_type == ERROR_TYPE_WARNING else "error"
	var msg := rationale if not rationale.is_empty() else code
	if msg.is_empty():
		msg = function
	var src_file := file
	var src_line := line
	var stack := ""
	if not script_backtraces.is_empty():
		var bt: Object = script_backtraces[0]
		if bt != null and bt.has_method(&"get_frame_count") and bt.get_frame_count() > 0:
			src_file = str(bt.get_frame_file(0))
			src_line = int(bt.get_frame_line(0))
			stack = str(bt)
	_collector.push(level, msg, src_file, src_line, stack)
"""
	if script.reload() != OK:
		return false
	var inst: Object = script.new()
	if inst == null:
		return false
	inst.set("_collector", self)
	OS.call(&"add_logger", inst)
	_logger = inst
	available = true
	return true


func uninstall() -> void:
	if _logger != null:
		if OS.has_method(&"remove_logger"):
			OS.call(&"remove_logger", _logger)
		_logger.set("_collector", null)
		_logger = null
	available = false


func push(level: String, message: String, file: String, line: int, stack: String) -> void:
	_mutex.lock()
	if _active:
		var entry := {"message": message, "file": file, "line": line, "stack": stack}
		match level:
			"error":
				_errors.append(entry)
			"warn":
				_warnings.append(entry)
			_:
				_logs.append(entry)
	_mutex.unlock()


func begin() -> void:
	_mutex.lock()
	_errors = []
	_warnings = []
	_logs = []
	_active = true
	_mutex.unlock()


## Closes the window and returns {errors, warnings, logs} (arrays of entry dictionaries).
func end() -> Dictionary:
	_mutex.lock()
	_active = false
	var out := {"errors": _errors, "warnings": _warnings, "logs": _logs}
	_errors = []
	_warnings = []
	_logs = []
	_mutex.unlock()
	return out


func peek_errors() -> Array:
	_mutex.lock()
	var copy := _errors.duplicate()
	_mutex.unlock()
	return copy
