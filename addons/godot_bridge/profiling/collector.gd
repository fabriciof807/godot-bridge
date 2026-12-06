extends Node
## Isolated profiler & smoke-run collector for godot_profile (mode="isolated").
## Usage: godot --path P res://addons/godot_bridge/profiling/collector.tscn -- --gb-profile-manifest=M

const ErrorCapture = preload("res://addons/godot_bridge/testing/error_capture.gd")
const Sampler = preload("res://addons/godot_bridge/profiling/sampler.gd")


func _ready() -> void:
	await _run()
	get_tree().quit(0)


func _manifest_path() -> String:
	for arg in OS.get_cmdline_user_args():
		if arg.begins_with("--gb-profile-manifest="):
			return arg.substr("--gb-profile-manifest=".length())
	return ""


func _write_result(path: String, payload: Dictionary) -> void:
	var f := FileAccess.open(path, FileAccess.WRITE)
	if f == null:
		printerr("godot_bridge profile: cannot open result_path: %s" % path)
		return
	f.store_string(JSON.stringify(payload))
	f.flush()
	f.close()


func _run() -> void:
	var mpath := _manifest_path()
	if mpath.is_empty():
		printerr("godot_bridge profile: missing --gb-profile-manifest=<path>")
		return
	var text := FileAccess.get_file_as_string(mpath)
	var parsed: Variant = JSON.parse_string(text)
	if typeof(parsed) != TYPE_DICTIONARY:
		printerr("godot_bridge profile: invalid manifest at %s" % mpath)
		return
	var manifest: Dictionary = parsed
	var result_path := str(manifest.get("result_path", ""))
	var scene_path := str(manifest.get("scene", ""))

	var capture := ErrorCapture.new()
	capture.install()
	capture.begin()

	seed(int(manifest.get("seed", 42)))

	var is_headless := DisplayServer.get_name().to_lower() == "headless"
	var unbounded := bool(manifest.get("unbounded", false))
	if unbounded and not is_headless:
		DisplayServer.window_set_vsync_mode(DisplayServer.VSYNC_DISABLED)
		Engine.max_fps = 0

	var packed: Variant = (
		ResourceLoader.load(scene_path)
		if (not scene_path.is_empty() and ResourceLoader.exists(scene_path))
		else null
	)
	if not (packed is PackedScene):
		var captured_err: Dictionary = capture.end()
		capture.uninstall()
		_write_result(result_path, {
			"ok": false,
			"error": "Failed to load scene: %s" % scene_path,
			"scene": scene_path,
			"logs": {
				"errors": captured_err["errors"].map(func(x): return str(x["message"])),
				"warnings": captured_err["warnings"].map(func(x): return str(x["message"])),
			},
		})
		return

	var orphans_before_scene := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	var inst: Node = (packed as PackedScene).instantiate()
	add_child(inst)

	var sampler := Sampler.new()
	var data: Dictionary = await sampler.sample(get_tree(), manifest)

	# Explicit teardown phase: unload scene, wait 3 process frames, measure remaining orphans.
	inst.queue_free()
	for _i in range(3):
		await get_tree().process_frame

	var orphans_after_teardown := int(Performance.get_monitor(Performance.OBJECT_ORPHAN_NODE_COUNT))
	var leaks: Dictionary = data["leaks"]
	leaks["orphan_nodes_before_scene"] = orphans_before_scene
	leaks["orphan_nodes_after_teardown"] = maxi(0, orphans_after_teardown - orphans_before_scene)

	var captured: Dictionary = capture.end()
	capture.uninstall()
	data["ok"] = true
	data["scene"] = scene_path
	data["logs"] = {
		"errors": captured["errors"].map(func(x): return str(x["message"])),
		"warnings": captured["warnings"].map(func(x): return str(x["message"])),
	}
	_write_result(result_path, data)
