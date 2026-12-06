extends Node

const CommandRegistryScript = preload("res://addons/godot_bridge/shared/command_registry.gd")
const VariantCodecScript = preload("res://addons/godot_bridge/shared/variant_codec.gd")
const UIInspectorScript = preload("res://addons/godot_bridge/runtime/ui_inspector.gd")
const InputInjectorScript = preload("res://addons/godot_bridge/runtime/input_injector.gd")
const LogCollectorScript = preload("res://addons/godot_bridge/runtime/log_collector.gd")
const ProfilerSamplerScript = preload("res://addons/godot_bridge/profiling/sampler.gd")

const DEFAULT_SCREENSHOT_MAX_WIDTH := 1280

var _active: bool = false
var _registry: RefCounted = null
var _ui_inspector: RefCounted = null
var _input_injector: RefCounted = null
var _log_collector: RefCounted = null


func _enter_tree() -> void:
	if not (OS.is_debug_build() and EngineDebugger.is_active()):
		set_process(false)
		set_physics_process(false)
		return

	_active = true
	_registry = CommandRegistryScript.new()
	_ui_inspector = UIInspectorScript.new()
	_input_injector = InputInjectorScript.new()
	_log_collector = LogCollectorScript.new()

	_log_collector.setup()
	_register_commands()
	EngineDebugger.register_message_capture("bridge", _on_debugger_message)


func _ready() -> void:
	if not _active:
		return
	call_deferred("_send_ready")


func _exit_tree() -> void:
	if not _active:
		return
	_active = false
	if EngineDebugger.has_method(&"unregister_message_capture"):
		EngineDebugger.call(&"unregister_message_capture", "bridge")
	if _log_collector != null:
		_log_collector.cleanup()


func _send_ready() -> void:
	if not _active or not EngineDebugger.is_active():
		return
	var tree := get_tree()
	var scene_path := ""
	var vp_w := 0
	var vp_h := 0
	if tree != null:
		if tree.current_scene != null:
			scene_path = tree.current_scene.scene_file_path
		if tree.root != null:
			var vp_size := tree.root.get_visible_rect().size
			vp_w = int(round(vp_size.x))
			vp_h = int(round(vp_size.y))

	EngineDebugger.send_message("bridge:ready", [{
		"scene": scene_path,
		"viewport": [vp_w, vp_h],
		"pid": OS.get_process_id()
	}])


func _register_commands() -> void:
	_registry.register("runtime.ui_tree", _handle_ui_tree)
	_registry.register("runtime.screenshot", _handle_screenshot)
	_registry.register("runtime.input", _handle_input)
	_registry.register("runtime.eval", _handle_eval)
	_registry.register("runtime.logs", _handle_logs)
	_registry.register("runtime.profile", _handle_profile)


func _on_debugger_message(message: String, data: Array) -> bool:
	if message != "req" and message != "bridge:req":
		return false

	if data.size() < 3:
		return true

	var req_id := str(data[0])
	var cmd := str(data[1])
	var params_json := str(data[2])

	var params: Dictionary = {}
	if not params_json.is_empty():
		var parsed: Variant = JSON.parse_string(params_json)
		if not (parsed is Dictionary):
			_send_response(req_id, false, {
				"code": "INVALID_PARAMS",
				"message": "Invalid JSON parameters."
			})
			return true
		params = parsed as Dictionary

	_registry.dispatch(cmd, params, func(ok: bool, payload: Dictionary) -> void:
		_send_response(req_id, ok, payload)
	)
	return true


func _send_response(req_id: String, ok: bool, payload: Dictionary) -> void:
	if not EngineDebugger.is_active():
		return
	EngineDebugger.send_message("bridge:res", [req_id, ok, JSON.stringify(payload)])


func _handle_ui_tree(params: Dictionary, respond: Callable) -> void:
	var res: Dictionary = _ui_inspector.inspect(get_tree(), params)
	if bool(res.get("ok", false)):
		respond.call(true, res["result"])
	else:
		respond.call(false, res["error"])


func _handle_logs(params: Dictionary, respond: Callable) -> void:
	var res: Dictionary = _log_collector.query(params)
	respond.call(true, res)


func _handle_profile(params: Dictionary, respond: Callable) -> void:
	var tree := get_tree()
	if tree == null:
		respond.call(false, {
			"code": "INTERNAL_ERROR",
			"message": "SceneTree is not available."
		})
		return

	var log_before: Dictionary = _log_collector.query({"limit": 1})
	var start_log_id := int(log_before.get("next_id", 0))

	var sampler: RefCounted = ProfilerSamplerScript.new()
	var data: Dictionary = await sampler.sample(tree, params)

	var log_after: Dictionary = _log_collector.query({
		"since_id": start_log_id,
		"levels": ["warn", "error"],
		"limit": 200
	})
	var err_msgs: Array[String] = []
	var warn_msgs: Array[String] = []
	for entry in log_after.get("entries", []):
		if str(entry.get("level", "")) == "error":
			err_msgs.append(str(entry.get("msg", "")))
		elif str(entry.get("level", "")) == "warn":
			warn_msgs.append(str(entry.get("msg", "")))

	var scene_path := ""
	if tree.current_scene != null:
		scene_path = tree.current_scene.scene_file_path

	data["ok"] = true
	data["scene"] = scene_path
	data["logs"] = {
		"errors": err_msgs,
		"warnings": warn_msgs,
	}
	respond.call(true, data)


func _handle_input(params: Dictionary, respond: Callable) -> void:
	var res: Dictionary = await _input_injector.execute(get_tree(), params)
	if bool(res.get("ok", false)):
		respond.call(true, res["result"])
	else:
		respond.call(false, res["error"])


func _handle_screenshot(params: Dictionary, respond: Callable) -> void:
	await RenderingServer.frame_post_draw

	var vp := get_viewport()
	if vp == null:
		respond.call(false, {
			"code": "INTERNAL_ERROR",
			"message": "Viewport is not available."
		})
		return

	var tex := vp.get_texture()
	if tex == null:
		respond.call(false, {
			"code": "INTERNAL_ERROR",
			"message": "Viewport texture is not available."
		})
		return

	var img := tex.get_image()
	if img == null or img.is_empty():
		respond.call(false, {
			"code": "INTERNAL_ERROR",
			"message": "Captured viewport image is empty."
		})
		return

	if params.has("region") and params["region"] != null:
		var raw_region: Variant = params["region"]
		if not (raw_region is Array) or (raw_region as Array).size() != 4:
			respond.call(false, {
				"code": "INVALID_PARAMS",
				"message": "'region' must be [x, y, w, h]."
			})
			return
		var r_arr := raw_region as Array
		var req_rect := Rect2i(int(r_arr[0]), int(r_arr[1]), int(r_arr[2]), int(r_arr[3]))
		var img_rect := Rect2i(0, 0, img.get_width(), img.get_height())
		var clipped := img_rect.intersection(req_rect)
		if clipped.size.x <= 0 or clipped.size.y <= 0:
			respond.call(false, {
				"code": "INVALID_PARAMS",
				"message": "Screenshot region is outside viewport bounds or empty.",
				"details": { "region": raw_region }
			})
			return
		img = img.get_region(clipped)

	var max_width := int(params.get("max_width", DEFAULT_SCREENSHOT_MAX_WIDTH))
	if max_width > 0 and img.get_width() > max_width:
		var ratio := float(max_width) / float(img.get_width())
		var new_h := maxi(1, int(round(float(img.get_height()) * ratio)))
		img.resize(max_width, new_h, Image.INTERPOLATE_LANCZOS)

	var dir_path := OS.get_user_data_dir().path_join("bridge_tmp")
	var mk_err := DirAccess.make_dir_recursive_absolute(dir_path)
	if mk_err != OK:
		respond.call(false, {
			"code": "INTERNAL_ERROR",
			"message": "Failed to create screenshot directory: %s" % dir_path
		})
		return

	var file_path := dir_path.path_join("shot_%d_%d.png" % [Time.get_ticks_msec(), randi() % 10000])
	var save_err := img.save_png(file_path)
	if save_err != OK:
		respond.call(false, {
			"code": "INTERNAL_ERROR",
			"message": "Failed to save screenshot PNG (error %d)." % save_err
		})
		return

	respond.call(true, {
		"path": file_path,
		"width": img.get_width(),
		"height": img.get_height()
	})


func _handle_eval(params: Dictionary, respond: Callable) -> void:
	var tree := get_tree()
	if tree == null or tree.root == null:
		respond.call(false, {
			"code": "INTERNAL_ERROR",
			"message": "SceneTree is not available."
		})
		return

	var node_path := str(params.get("node_path", "/root"))
	if node_path.is_empty():
		node_path = "/root"

	var target_node: Node = null
	if node_path == "/root":
		target_node = tree.root
	else:
		target_node = tree.root.get_node_or_null(NodePath(node_path))

	if target_node == null:
		respond.call(false, {
			"code": "NODE_NOT_FOUND",
			"message": "Node not found: %s" % node_path,
			"details": { "path": node_path }
		})
		return

	var result: Dictionary = {
		"node_path": str(target_node.get_path())
	}

	var has_value := false
	var raw_value: Variant = null
	var encoded_value: Variant = null

	var raw_props: Variant = params.get("properties", null)
	if raw_props is Array:
		var prop_names := raw_props as Array
		var props_out: Dictionary = {}
		var last_pval: Variant = null
		for p in prop_names:
			var pname := str(p)
			var pval: Variant = _read_node_property(target_node, pname)
			props_out[pname] = VariantCodecScript.encode(pval)
			last_pval = pval
		result["props"] = props_out
		if prop_names.size() == 1:
			var single_name := str(prop_names[0])
			raw_value = last_pval
			encoded_value = props_out[single_name]
			has_value = true

	var expr_str := str(params.get("expr", ""))
	if not expr_str.is_empty():
		var expression := Expression.new()
		var parse_err := expression.parse(expr_str)
		if parse_err != OK:
			respond.call(false, {
				"code": "EVAL_ERROR",
				"message": "Expression parse error: %s" % expression.get_error_text(),
				"details": { "expr": expr_str }
			})
			return

		var eval_res: Variant = expression.execute([], target_node)
		if expression.has_execute_failed():
			respond.call(false, {
				"code": "EVAL_ERROR",
				"message": "Expression execution failed: %s" % expression.get_error_text(),
				"details": { "expr": expr_str }
			})
			return

		raw_value = eval_res
		encoded_value = VariantCodecScript.encode(eval_res)
		has_value = true

	if has_value:
		result["value"] = encoded_value

	if params.has("assert_eq"):
		if not has_value:
			respond.call(false, {
				"code": "INVALID_PARAMS",
				"message": "'assert_eq' requires 'expr' or a single property in 'properties'."
			})
			return
		var expected: Variant = params["assert_eq"]
		var passed := _values_equal(expected, encoded_value)
		result["assertion"] = {
			"passed": passed,
			"expected": expected,
			"actual": encoded_value
		}
	elif bool(params.get("assert_truthy", false)):
		if not has_value:
			respond.call(false, {
				"code": "INVALID_PARAMS",
				"message": "'assert_truthy' requires 'expr' or a single property in 'properties'."
			})
			return
		result["assertion"] = {
			"passed": bool(raw_value),
			"expected": true,
			"actual": encoded_value
		}

	respond.call(true, result)


func _read_node_property(target: Object, prop_name: String) -> Variant:
	var val: Variant = target.get(prop_name)
	if val is Callable:
		var c := val as Callable
		if c.is_valid() and _callable_has_no_required_args(target, prop_name, c):
			val = c.call()
	return val


func _callable_has_no_required_args(target: Object, prop_name: String, c: Callable) -> bool:
	for m in target.get_method_list():
		if str(m.get("name", "")) == prop_name:
			var args_arr: Array = m.get("args", [])
			var default_arr: Array = m.get("default_args", [])
			return (args_arr.size() - default_arr.size()) <= 0
	if c.get_argument_count() == 0:
		return true
	return false


func _values_equal(expected: Variant, actual: Variant) -> bool:
	if typeof(expected) in [TYPE_INT, TYPE_FLOAT] and typeof(actual) in [TYPE_INT, TYPE_FLOAT]:
		return is_equal_approx(float(expected), float(actual))
	return expected == actual
