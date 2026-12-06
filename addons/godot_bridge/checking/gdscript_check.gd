extends SceneTree
## Batch GDScript parse/compile checker for godot_check.
## Runs all scripts in a single Godot headless process and writes NDJSON events.
## Usage: godot --headless --path P -s res://addons/godot_bridge/checking/gdscript_check.gd -- --gb-check-manifest=M

const ErrorCapture = preload("res://addons/godot_bridge/testing/error_capture.gd")

var _events: FileAccess = null
var _manifest: Dictionary = {}


func _initialize() -> void:
	_run()
	quit(0)


func _emit(ev: Dictionary) -> void:
	if _events == null:
		return
	_events.store_line(JSON.stringify(ev))
	_events.flush()


func _manifest_path() -> String:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--gb-check-manifest="):
			return arg.substr("--gb-check-manifest=".length())
	return ""


func _load_manifest() -> bool:
	var path := _manifest_path()
	if path.is_empty():
		printerr("godot_bridge check: missing --gb-check-manifest=<path>")
		return false
	var text := FileAccess.get_file_as_string(path)
	var parsed: Variant = JSON.parse_string(text)
	if typeof(parsed) != TYPE_DICTIONARY:
		printerr("godot_bridge check: invalid manifest at %s" % path)
		return false
	_manifest = parsed
	_events = FileAccess.open(str(_manifest.get("events_path", "")), FileAccess.WRITE)
	if _events == null:
		printerr("godot_bridge check: cannot open events_path")
		return false
	return true


func _is_abstract_script(script: Script) -> bool:
	if script.has_method(&"is_abstract"):
		return bool(script.call(&"is_abstract"))
	return false


func _run() -> void:
	if not _load_manifest():
		return
	var capture := ErrorCapture.new()
	capture.install()

	var files: Array = _manifest.get("files", [])
	_emit({"ev": "check_start", "total": files.size()})

	var checked := 0
	for raw in files:
		var file := str(raw)
		checked += 1
		capture.begin()
		var res: Variant = (
			ResourceLoader.load(file, "", ResourceLoader.CACHE_MODE_IGNORE)
			if ResourceLoader.exists(file)
			else null
		)
		var captured: Dictionary = capture.end()
		var script: Script = res as Script
		var errors: Array = captured["errors"]
		var failed := (
			script == null
			or not errors.is_empty()
			or (not script.can_instantiate() and not _is_abstract_script(script))
		)
		if failed:
			var ev := {
				"ev": "file_error",
				"file": file,
				"message": "script failed to parse or compile"
			}
			for e in errors:
				ev["message"] = str(e["message"])
				if str(e["file"]) == file and int(e["line"]) > 0:
					ev["line"] = int(e["line"])
				break
			_emit(ev)

	_emit({"ev": "check_end", "checked": checked})
	_events.close()
	capture.uninstall()
