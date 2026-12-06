extends Node
## Embedded test runner for godot_run_tests (gdscript/scene suites).
## Usage: godot --path P res://addons/godot_bridge/testing/runner.tscn -- --gb-manifest=M
## Reads the manifest, runs the tests and appends NDJSON events to manifest.events_path.

const Assert = preload("res://addons/godot_bridge/testing/assert.gd")
const ErrorCapture = preload("res://addons/godot_bridge/testing/error_capture.gd")

var _events: FileAccess = null
var _manifest: Dictionary = {}
var _render := false
var _capture: RefCounted = null


func _ready() -> void:
	await _run()
	get_tree().quit(0)


func _emit(ev: Dictionary) -> void:
	if _events == null:
		return
	_events.store_line(JSON.stringify(ev))
	_events.flush()


func _manifest_path() -> String:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--gb-manifest="):
			return arg.substr("--gb-manifest=".length())
	return ""


func _load_manifest() -> bool:
	var path := _manifest_path()
	if path.is_empty():
		printerr("godot_bridge runner: missing --gb-manifest=<path>")
		return false
	var text := FileAccess.get_file_as_string(path)
	var parsed: Variant = JSON.parse_string(text)
	if typeof(parsed) != TYPE_DICTIONARY:
		printerr("godot_bridge runner: invalid manifest at %s" % path)
		return false
	_manifest = parsed
	_render = str(_manifest.get("mode", "headless")) == "render"
	_events = FileAccess.open(str(_manifest.get("events_path", "")), FileAccess.WRITE)
	if _events == null:
		printerr("godot_bridge runner: cannot open events_path")
		return false
	return true


func _run() -> void:
	if not _load_manifest():
		return
	_capture = ErrorCapture.new()
	_capture.install()
	Assert.capture = _capture

	var filter := str(_manifest.get("filter", ""))
	var fail_fast := bool(_manifest.get("fail_fast", false))
	var include_logs := bool(_manifest.get("include_logs", false))
	var check_orphans := bool(_manifest.get("check_orphans", true))

	# Phase 1: load scripts and list tests (declaration order, no duplicates).
	var file_errors: Array = []
	var plan: Array = []  # [{file, script, tests: [names]}]
	var discovered := 0
	var matched := 0
	for f in _manifest.get("files", []):
		var file := str(f)
		var loaded := _load_script(file)
		if loaded.has("error"):
			file_errors.append(loaded["error"])
			continue
		var script: Script = loaded["script"]
		var fw := _detect_unsupported_framework(script)
		if not fw.is_empty():
			file_errors.append({
				"ev": "file_error",
				"file": file,
				"kind": "infra",
				"message": "Unsupported test framework (%s) in %s: godot_run_tests only executes native Assert-based tests. Run it with its own runner instead." % [fw, file]
			})
			continue
		var names := _test_names(script)
		discovered += names.size()
		var selected: Array = []
		for n in names:
			if filter.is_empty() or ("%s::%s" % [file, n]).contains(filter):
				selected.append(n)
		matched += selected.size()
		if not selected.is_empty():
			plan.append({"file": file, "script": script, "tests": selected})

	_emit({"ev": "suite_start", "discovered": discovered, "matched": matched})
	for fe in file_errors:
		_emit(fe)

	# Phase 2: execute.
	var index := 0
	var stop := false
	for entry in plan:
		if stop:
			break
		var script: Script = entry["script"]
		var inst: Object = script.new()
		var host: Node = null
		if inst is Node:
			host = inst
			add_child(host)
		for tname in entry["tests"]:
			if not is_instance_valid(inst):
				break
			var id := "%s::%s" % [entry["file"], tname]
			_emit({"ev": "test_start", "id": id, "index": index})
			index += 1
			var res := await _run_test(inst, host, str(tname), id, include_logs, check_orphans)
			_emit(res)
			if fail_fast and res.get("status") == "failed":
				stop = true
				break
		if host != null and is_instance_valid(host):
			host.queue_free()
			await get_tree().process_frame
		elif inst != null and is_instance_valid(inst) and not (inst is RefCounted):
			inst.free()

	_emit({"ev": "suite_end"})
	_events.close()
	Assert.capture = null
	if _capture != null:
		_capture.uninstall()
		_capture = null


func _detect_unsupported_framework(script: Script) -> String:
	var cur: Script = script
	while cur != null:
		var rpath := cur.resource_path.to_lower()
		if rpath.contains("/addons/gut/"):
			return "GUT"
		if rpath.contains("/addons/gdunit4/"):
			return "GdUnit4"
		if cur.has_method(&"get_global_name"):
			var gname := str(cur.call(&"get_global_name"))
			if gname == "GutTest":
				return "GUT"
			if gname == "GdUnitTestSuite":
				return "GdUnit4"
		cur = cur.get_base_script()
	return ""


func _load_script(file: String) -> Dictionary:
	_capture.begin()
	var res: Variant = ResourceLoader.load(file, "", ResourceLoader.CACHE_MODE_IGNORE) if ResourceLoader.exists(file) else null
	var captured: Dictionary = _capture.end()
	var script: Script = res as Script
	if script == null or not script.can_instantiate():
		var ev := {"ev": "file_error", "file": file, "kind": "compile_error", "message": "script failed to load or compile"}
		for e in captured["errors"]:
			ev["message"] = e["message"]
			if str(e["file"]) == file and int(e["line"]) > 0:
				ev["line"] = int(e["line"])
			break
		return {"error": ev}
	return {"script": script}


func _test_names(script: Script) -> Array:
	var names: Array = []
	var seen := {}
	for m in script.get_script_method_list():
		var n := str(m["name"])
		if n.begins_with("test_") and not seen.has(n):
			seen[n] = true
			names.append(n)
	return names


func _wait_after_test() -> void:
	var tree := get_tree()
	if _render:
		await tree.process_frame
		await RenderingServer.frame_post_draw
		await tree.process_frame
	else:
		await tree.process_frame
		await tree.process_frame


func _call_hook(inst: Object, hook: String) -> void:
	if inst.has_method(hook):
		await inst.callv(hook, [])


func _run_test(
	inst: Object,
	host: Node,
	tname: String,
	id: String,
	include_logs: bool,
	check_orphans: bool
) -> Dictionary:
	Assert.reset()
	var orphans_before := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	_capture.begin()
	await _call_hook(inst, "before_each")
	await inst.callv(tname, [])
	await _call_hook(inst, "after_each")
	if host != null:
		_queue_free_children(host)
	await _wait_after_test()
	var captured: Dictionary = _capture.end()
	var orphans_after := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	var orphan_delta := orphans_after - orphans_before

	var ev := {"ev": "test_end", "id": id, "status": "passed"}
	var errors: Array = captured["errors"]
	var warnings: Array = captured["warnings"]
	if not Assert.failures.is_empty():
		var f: Dictionary = Assert.first_failure()
		ev["status"] = "failed"
		ev["kind"] = "assertion"
		ev["message"] = f["message"]
		if str(f["file"]) != "":
			ev["file"] = f["file"]
		if int(f["line"]) > 0:
			ev["line"] = f["line"]
	elif not errors.is_empty():
		var e: Dictionary = errors[0]
		ev["status"] = "failed"
		ev["kind"] = "engine_error"
		ev["message"] = e["message"]
		if str(e["file"]).begins_with("res://"):
			ev["file"] = e["file"]
			if int(e["line"]) > 0:
				ev["line"] = e["line"]
		if str(e["stack"]) != "":
			ev["stack"] = e["stack"]
	elif check_orphans and orphan_delta > 0:
		ev["status"] = "failed"
		ev["kind"] = "leak"
		ev["message"] = "test leaked %d orphan node(s) (before=%d, after=%d)" % [
			orphan_delta, orphans_before, orphans_after
		]
	if orphan_delta > 0:
		ev["orphan_nodes"] = orphan_delta
	if not errors.is_empty():
		ev["engine_errors"] = errors.map(func(x): return str(x["message"]))
	if not warnings.is_empty():
		ev["warnings"] = warnings.map(func(x): return str(x["message"]))
	if include_logs and not captured["logs"].is_empty():
		ev["logs"] = captured["logs"].map(func(x): return str(x["message"]))
	return ev


func _queue_free_children(host: Node) -> void:
	if not is_instance_valid(host):
		return
	for c in host.get_children():
		if is_instance_valid(c) and not c.is_queued_for_deletion():
			c.queue_free()
