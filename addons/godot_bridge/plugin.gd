@tool
extends EditorPlugin

## Layer 2: Godot EditorPlugin hosting a localhost-only TCPServer + WebSocketPeer
## bridge, EditorInterface/EditorUndoRedoManager tools, and EditorDebuggerPlugin
## forwarding for runtime.* commands.

const PORT := 6080
const BIND_HOST := "127.0.0.1"
const MAX_WS_BUFFER := 4 * 1024 * 1024
const AUTOLOAD_NAME := "GodotBridgeProbe"
const AUTOLOAD_PATH := "res://addons/godot_bridge/runtime/runtime_probe.gd"
const SETTING_PORT := "godot_bridge/port"
const SETTING_AUTO_START := "godot_bridge/auto_start"
const SETTING_BINARY_PATH := "godot_bridge/binary_path"
const SETTING_LANGUAGE := "godot_bridge/language"

const CommandRegistryScript := preload("res://addons/godot_bridge/shared/command_registry.gd")
const VariantCodecScript := preload("res://addons/godot_bridge/shared/variant_codec.gd")
const DebuggerBridgeScript := preload("res://addons/godot_bridge/debugger_bridge.gd")
const MutateOpsSchemaScript := preload("res://addons/godot_bridge/shared/mutate_ops_schema.gd")
const PeerTrackerScript := preload("res://addons/godot_bridge/peer_tracker.gd")
const BridgePanelScript := preload("res://addons/godot_bridge/ui/bridge_panel.gd")

signal server_state_changed(status: Dictionary)

var _tcp_server: TCPServer = TCPServer.new()
var _peer_tracker: PeerTrackerScript = PeerTrackerScript.new()
var _registry = null
var _debugger_bridge = null
var _server_state: String = "stopped"
var _last_server_error: int = OK
var _current_port: int = PORT
var _panel = null
var _bottom_button: Button = null


func _enter_tree() -> void:
	_init_editor_settings()
	_current_port = get_configured_port()

	add_autoload_singleton(AUTOLOAD_NAME, AUTOLOAD_PATH)

	_debugger_bridge = DebuggerBridgeScript.new()
	add_debugger_plugin(_debugger_bridge)

	_registry = CommandRegistryScript.new()
	_register_commands()

	if not _peer_tracker.peers_changed.is_connected(_on_peers_changed):
		_peer_tracker.peers_changed.connect(_on_peers_changed)

	if get_auto_start():
		start_server(_current_port)
	else:
		_server_state = "stopped"
		_last_server_error = OK

	_panel = BridgePanelScript.new()
	_panel.setup(self)
	_bottom_button = add_control_to_bottom_panel(_panel, "Godot Bridge")
	add_tool_menu_item("Godot Bridge", _on_open_bridge_panel)
	_update_bottom_button()


func _exit_tree() -> void:
	remove_tool_menu_item("Godot Bridge")

	if _peer_tracker != null and _peer_tracker.peers_changed.is_connected(_on_peers_changed):
		_peer_tracker.peers_changed.disconnect(_on_peers_changed)

	if _panel != null:
		remove_control_from_bottom_panel(_panel)
		_panel.shutdown()
		_panel.queue_free()
		_panel = null
		_bottom_button = null

	stop_server()

	if _debugger_bridge != null:
		_debugger_bridge.clear_all()
		remove_debugger_plugin(_debugger_bridge)
		_debugger_bridge = null

	remove_autoload_singleton(AUTOLOAD_NAME)


func start_server(port: int = -1) -> int:
	if port > 0:
		_current_port = clampi(port, 1024, 65535)
	else:
		_current_port = clampi(_current_port, 1024, 65535)

	if _tcp_server.is_listening():
		_tcp_server.stop()

	var err := _tcp_server.listen(_current_port, BIND_HOST)
	_last_server_error = err
	if err == OK:
		_server_state = "listening"
	else:
		_server_state = "error"
		push_error("[GodotBridge] Failed to listen on %s:%d (error %d)" % [BIND_HOST, _current_port, err])

	_update_bottom_button()
	server_state_changed.emit(get_server_status())
	return err


func stop_server() -> void:
	if _peer_tracker != null:
		_peer_tracker.disconnect_all()

	if _tcp_server.is_listening():
		_tcp_server.stop()

	_server_state = "stopped"
	_last_server_error = OK
	_update_bottom_button()
	server_state_changed.emit(get_server_status())


func restart_server(port: int = -1) -> int:
	var target_port := clampi(port, 1024, 65535) if port > 0 else _current_port
	stop_server()
	return start_server(target_port)


func get_server_status() -> Dictionary:
	return {
		"state": _server_state,
		"port": _current_port,
		"host": BIND_HOST,
		"url": "ws://%s:%d" % [BIND_HOST, _current_port],
		"error_code": _last_server_error,
		"peer_count": _peer_tracker.peer_count() if _peer_tracker != null else 0,
	}


func get_peer_tracker() -> PeerTrackerScript:
	return _peer_tracker


func get_debugger_bridge():
	return _debugger_bridge


func get_configured_port() -> int:
	var settings := _get_editor_settings()
	if settings != null and settings.has_setting(SETTING_PORT):
		return clampi(int(settings.get_setting(SETTING_PORT)), 1024, 65535)
	return PORT


func set_configured_port(port: int) -> void:
	var clamped := clampi(port, 1024, 65535)
	var settings := _get_editor_settings()
	if settings != null:
		settings.set_setting(SETTING_PORT, clamped)
	if _server_state != "listening":
		_current_port = clamped


func get_auto_start() -> bool:
	var settings := _get_editor_settings()
	if settings != null and settings.has_setting(SETTING_AUTO_START):
		return bool(settings.get_setting(SETTING_AUTO_START))
	return true


func set_auto_start(enabled: bool) -> void:
	var settings := _get_editor_settings()
	if settings != null:
		settings.set_setting(SETTING_AUTO_START, enabled)


func get_binary_path_setting() -> String:
	var settings := _get_editor_settings()
	if settings != null and settings.has_setting(SETTING_BINARY_PATH):
		return str(settings.get_setting(SETTING_BINARY_PATH))
	return ""


func set_binary_path_setting(path: String) -> void:
	var settings := _get_editor_settings()
	if settings != null:
		settings.set_setting(SETTING_BINARY_PATH, path)


func get_language_setting() -> String:
	var settings := _get_editor_settings()
	if settings != null and settings.has_setting(SETTING_LANGUAGE):
		var val := str(settings.get_setting(SETTING_LANGUAGE))
		if val == "pt_BR" or val == "zh_CN":
			return val
	return "en"


func set_language_setting(lang: String) -> void:
	var normalized := lang if (lang == "pt_BR" or lang == "zh_CN") else "en"
	var settings := _get_editor_settings()
	if settings != null:
		settings.set_setting(SETTING_LANGUAGE, normalized)


func _init_editor_settings() -> void:
	var settings := _get_editor_settings()
	if settings == null:
		return
	if not settings.has_setting(SETTING_PORT):
		settings.set_setting(SETTING_PORT, PORT)
	settings.set_initial_value(SETTING_PORT, PORT, false)
	settings.add_property_info({
		"name": SETTING_PORT,
		"type": TYPE_INT,
		"hint": PROPERTY_HINT_RANGE,
		"hint_string": "1024,65535,1",
	})

	if not settings.has_setting(SETTING_AUTO_START):
		settings.set_setting(SETTING_AUTO_START, true)
	settings.set_initial_value(SETTING_AUTO_START, true, false)

	if not settings.has_setting(SETTING_BINARY_PATH):
		settings.set_setting(SETTING_BINARY_PATH, "")
	settings.set_initial_value(SETTING_BINARY_PATH, "", false)
	settings.add_property_info({
		"name": SETTING_BINARY_PATH,
		"type": TYPE_STRING,
		"hint": PROPERTY_HINT_GLOBAL_FILE,
		"hint_string": "",
	})

	if not settings.has_setting(SETTING_LANGUAGE):
		settings.set_setting(SETTING_LANGUAGE, "en")
	settings.set_initial_value(SETTING_LANGUAGE, "en", false)
	settings.add_property_info({
		"name": SETTING_LANGUAGE,
		"type": TYPE_STRING,
		"hint": PROPERTY_HINT_ENUM,
		"hint_string": "en,pt_BR,zh_CN",
	})


func _get_editor_settings() -> EditorSettings:
	if Engine.is_editor_hint():
		return EditorInterface.get_editor_settings()
	return null


func _on_peers_changed() -> void:
	_update_bottom_button()


func _on_open_bridge_panel() -> void:
	if _panel != null:
		make_bottom_panel_item_visible(_panel)


func _update_bottom_button() -> void:
	if _bottom_button == null:
		return
	var count := _peer_tracker.peer_count() if _peer_tracker != null else 0
	match _server_state:
		"listening":
			_bottom_button.text = "Godot Bridge ● %d" % count
		"error":
			_bottom_button.text = "Godot Bridge !"
		_:
			_bottom_button.text = "Godot Bridge ○"


func _process(_delta: float) -> void:
	if _tcp_server.is_listening():
		while _tcp_server.is_connection_available():
			var tcp := _tcp_server.take_connection()
			if tcp != null:
				var ws := WebSocketPeer.new()
				ws.inbound_buffer_size = MAX_WS_BUFFER
				ws.outbound_buffer_size = MAX_WS_BUFFER
				if ws.accept_stream(tcp) == OK:
					_peer_tracker.add_peer(ws)

	var peers := _peer_tracker.list_peers()
	for peer in peers:
		var ws: WebSocketPeer = peer.get("ws", null) as WebSocketPeer
		if ws == null:
			continue
		ws.poll()
		var state := ws.get_ready_state()
		if state == WebSocketPeer.STATE_OPEN:
			while ws.get_available_packet_count() > 0:
				var pkt := ws.get_packet()
				if ws.was_string_packet():
					_handle_ws_message(ws, pkt.get_string_from_utf8())
		elif state == WebSocketPeer.STATE_CLOSED:
			_peer_tracker.remove_peer(ws)

	if _debugger_bridge != null:
		_debugger_bridge.poll(Time.get_ticks_msec())


func _handle_ws_message(ws: WebSocketPeer, text: String) -> void:
	var parsed: Variant = JSON.parse_string(text)
	if typeof(parsed) != TYPE_DICTIONARY:
		_send_ws_error(ws, "", "INVALID_PARAMS", "Expected JSON object envelope.")
		return

	var envelope: Dictionary = parsed
	if not envelope.has("id") or not envelope.has("cmd"):
		_send_ws_error(ws, str(envelope.get("id", "")), "INVALID_PARAMS", "Missing required 'id' or 'cmd' field.")
		return

	var req_id := str(envelope["id"])
	var cmd := str(envelope["cmd"])
	var raw_params: Variant = envelope.get("params", {})
	if typeof(raw_params) != TYPE_DICTIONARY:
		_send_ws_error(ws, req_id, "INVALID_PARAMS", "'params' must be a JSON object.")
		return
	var params: Dictionary = raw_params

	if cmd == "bridge.hello":
		var peer_id := _peer_tracker.update_hello(ws, params)
		var ver := Engine.get_version_info()
		var version_str := "%d.%d.%d" % [int(ver["major"]), int(ver["minor"]), int(ver["patch"])]
		var project_name := str(ProjectSettings.get_setting("application/config/name", ""))
		if ws.get_ready_state() == WebSocketPeer.STATE_OPEN:
			ws.send_text(JSON.stringify({
				"id": req_id,
				"ok": true,
				"result": {
					"peer_id": peer_id,
					"godot_version": version_str,
					"project_name": project_name,
				},
			}))
		return

	var started_ms := Time.get_ticks_msec()
	var respond := func(ok: bool, payload: Dictionary) -> void:
		var duration_ms := Time.get_ticks_msec() - started_ms
		var err_code := "" if ok else str(payload.get("code", "ERROR"))
		_peer_tracker.record_activity(ws, cmd, duration_ms, ok, err_code)
		if ws.get_ready_state() != WebSocketPeer.STATE_OPEN:
			return
		var resp := {"id": req_id, "ok": ok}
		if ok:
			resp["result"] = payload
		else:
			resp["error"] = payload
		ws.send_text(JSON.stringify(resp))

	if cmd.begins_with("runtime."):
		var timeout_ms := int(params.get("timeout_ms", 10000))
		_debugger_bridge.send_request(cmd, params, respond, timeout_ms)
	else:
		_registry.dispatch(cmd, params, respond)


func _send_ws_error(ws: WebSocketPeer, req_id: String, code: String, message: String) -> void:
	if ws.get_ready_state() != WebSocketPeer.STATE_OPEN:
		return
	ws.send_text(JSON.stringify({
		"id": req_id,
		"ok": false,
		"error": {
			"code": code,
			"message": message,
		},
	}))


func _register_commands() -> void:
	_registry.register("godot.status", _cmd_godot_status)
	_registry.register("editor.scene_tree", _cmd_editor_scene_tree)
	_registry.register("editor.mutate_scene", _cmd_editor_mutate_scene)
	_registry.register("editor.scene_file", _cmd_editor_scene_file)
	_registry.register("editor.run", _cmd_editor_run)
	_registry.register("editor.eval", _cmd_editor_eval)


# ---------------------------------------------------------------------------
# godot.status
# ---------------------------------------------------------------------------
func _cmd_godot_status(_params: Dictionary, respond: Callable) -> void:
	var ver := Engine.get_version_info()
	var version_str := "%d.%d.%d" % [int(ver["major"]), int(ver["minor"]), int(ver["patch"])]
	var project_name := str(ProjectSettings.get_setting("application/config/name", ""))

	var scene_root := EditorInterface.get_edited_scene_root()
	var active_scene := scene_root.scene_file_path if scene_root != null else ""

	var scene_dirty := false
	if scene_root != null:
		var ur := get_undo_redo()
		var hist_id := ur.get_object_history_id(scene_root)
		if ur.has_method("is_history_id_unsaved"):
			scene_dirty = ur.is_history_id_unsaved(hist_id)

	var running: bool = _debugger_bridge != null and _debugger_bridge.is_runtime_running()
	var result := {
		"godot_version": version_str,
		"project_name": project_name,
		"active_scene": active_scene,
		"scene_dirty": scene_dirty,
		"runtime_state": "running" if running else "stopped",
		"executable_path": OS.get_executable_path(),
		"project_dir": ProjectSettings.globalize_path("res://").trim_suffix("/"),
	}
	if running:
		var info: Dictionary = _debugger_bridge.get_runtime_info()
		if info.has("viewport"):
			result["viewport"] = info["viewport"]

	respond.call(true, result)


# ---------------------------------------------------------------------------
# editor.scene_tree
# ---------------------------------------------------------------------------
func _cmd_editor_scene_tree(params: Dictionary, respond: Callable) -> void:
	var scene_root := EditorInterface.get_edited_scene_root()
	if scene_root == null:
		respond.call(false, {
			"code": "SCENE_NOT_OPEN",
			"message": "No scene is currently open in the editor.",
		})
		return

	var root_path := str(params.get("root_path", "."))
	var start_node := _resolve_editor_node(scene_root, root_path)
	if start_node == null:
		respond.call(false, {
			"code": "NODE_NOT_FOUND",
			"message": "Node not found in edited scene: %s" % root_path,
			"details": {"path": root_path},
		})
		return

	var max_depth := clampi(int(params.get("max_depth", 4)), 0, 16)
	var include_props: Array = []
	if params.has("include_props") and typeof(params["include_props"]) == TYPE_ARRAY:
		include_props = params["include_props"]

	var state := {"truncated": false}
	var root_dict := _serialize_editor_node(scene_root, start_node, 0, max_depth, include_props, state)

	respond.call(true, {
		"scene_path": scene_root.scene_file_path,
		"truncated": state["truncated"],
		"root": root_dict,
	})


func _serialize_editor_node(
	scene_root: Node,
	node: Node,
	depth: int,
	max_depth: int,
	include_props: Array,
	state: Dictionary
) -> Dictionary:
	var rel_path := "." if node == scene_root else str(scene_root.get_path_to(node))
	var entry := {
		"path": rel_path,
		"name": str(node.name),
		"type": node.get_class(),
	}

	var script_res: Variant = node.get_script()
	if script_res != null and script_res is Script:
		var spath: String = (script_res as Script).resource_path
		if not spath.is_empty():
			entry["script"] = spath

	if not include_props.is_empty():
		var props_dict := {}
		for prop_item in include_props:
			var prop_name := str(prop_item)
			if VariantCodecScript.get_property_type(node, prop_name) != -1:
				props_dict[prop_name] = VariantCodecScript.encode(node.get(prop_name))
		if not props_dict.is_empty():
			entry["props"] = props_dict

	var child_count := node.get_child_count()
	if child_count > 0:
		if depth >= max_depth:
			state["truncated"] = true
		else:
			var children_arr: Array[Dictionary] = []
			for child in node.get_children():
				children_arr.append(_serialize_editor_node(scene_root, child, depth + 1, max_depth, include_props, state))
			if not children_arr.is_empty():
				entry["children"] = children_arr

	return entry


# ---------------------------------------------------------------------------
# editor.mutate_scene
# ---------------------------------------------------------------------------
func _cmd_editor_mutate_scene(params: Dictionary, respond: Callable) -> void:
	var scene_root := EditorInterface.get_edited_scene_root()
	if scene_root == null:
		respond.call(false, {
			"code": "SCENE_NOT_OPEN",
			"message": "No scene is currently open in the editor.",
		})
		return

	if not params.has("ops") or typeof(params["ops"]) != TYPE_ARRAY:
		respond.call(false, {
			"code": "INVALID_PARAMS",
			"message": "'ops' must be a non-empty array.",
		})
		return

	var ops: Array = params["ops"]
	if ops.is_empty():
		respond.call(false, {
			"code": "INVALID_PARAMS",
			"message": "'ops' must contain at least one operation.",
		})
		return

	var action_name := str(params.get("action_name", "MCP: Mutate Scene"))
	var should_save := bool(params.get("save", false))

	# Pre-validate all operations before touching EditorUndoRedoManager.
	var virtual_nodes: Dictionary = {} # expected_path -> Node (newly created, not yet in tree)
	var virtual_parents: Dictionary = {} # Node -> Node (pending parent for virtual/reparented nodes)
	var removed_nodes: Dictionary = {} # Node -> true
	var validated_ops: Array[Dictionary] = []
	var created_paths: Array[String] = []
	var created_instances: Array[Node] = []

	for idx in range(ops.size()):
		var raw_op: Variant = ops[idx]
		if typeof(raw_op) != TYPE_DICTIONARY:
			_free_uncommitted_nodes(created_instances)
			respond.call(false, {
				"code": "INVALID_PARAMS",
				"message": "Operation at index %d must be an object." % idx,
			})
			return

		var op: Dictionary = raw_op
		var op_type := str(op.get("op", ""))
		var key_err: Dictionary = MutateOpsSchemaScript.check_op_keys(op_type, op, idx)
		if not key_err.is_empty():
			_free_uncommitted_nodes(created_instances)
			respond.call(false, key_err)
			return
		var res := _validate_mutate_op(scene_root, op_type, op, idx, virtual_nodes, virtual_parents, removed_nodes)
		if not bool(res["ok"]):
			_free_uncommitted_nodes(created_instances)
			respond.call(false, res["error"])
			return

		var vop: Dictionary = res["data"]
		validated_ops.append(vop)
		if op_type == "add_node":
			created_instances.append(vop["node"])
			created_paths.append(vop["created_path"])

	# All operations validated cleanly; apply atomically via EditorUndoRedoManager.
	var ur := get_undo_redo()
	if ur == null:
		_free_uncommitted_nodes(created_instances)
		respond.call(false, {
			"code": "UNDO_FAILED",
			"message": "EditorUndoRedoManager is unavailable.",
		})
		return

	ur.create_action(action_name)

	for vop in validated_ops:
		match str(vop["op"]):
			"add_node":
				var parent: Node = vop["parent"]
				var new_node: Node = vop["node"]
				var decoded_props: Dictionary = vop["props"]
				ur.add_do_method(parent, "add_child", new_node, true)
				ur.add_do_property(new_node, "owner", scene_root)
				ur.add_do_reference(new_node)
				for prop_name in decoded_props.keys():
					ur.add_do_property(new_node, prop_name, decoded_props[prop_name])
				ur.add_undo_method(parent, "remove_child", new_node)
			"remove_node":
				var target: Node = vop["target"]
				var parent: Node = vop["parent"]
				var child_idx: int = target.get_index() if target.get_parent() == parent else -1
				ur.add_do_method(parent, "remove_child", target)
				ur.add_undo_method(parent, "add_child", target, true)
				if child_idx >= 0:
					ur.add_undo_method(parent, "move_child", target, child_idx)
				ur.add_undo_property(target, "owner", scene_root)
				ur.add_undo_reference(target)
			"set_property":
				var target: Node = vop["target"]
				var prop_name: String = vop["property"]
				var new_val: Variant = vop["value"]
				var old_val: Variant = target.get(prop_name)
				ur.add_do_property(target, prop_name, new_val)
				ur.add_undo_property(target, prop_name, old_val)
			"reparent_node":
				var target: Node = vop["target"]
				var new_parent: Node = vop["new_parent"]
				var old_parent: Node = vop["old_parent"]
				var old_idx: int = target.get_index() if target.get_parent() == old_parent else -1
				var target_idx: int = int(vop["index"])
				ur.add_do_method(old_parent, "remove_child", target)
				ur.add_do_method(new_parent, "add_child", target, true)
				if target_idx >= 0:
					ur.add_do_method(new_parent, "move_child", target, target_idx)
				ur.add_do_property(target, "owner", scene_root)
				ur.add_undo_method(new_parent, "remove_child", target)
				ur.add_undo_method(old_parent, "add_child", target, true)
				if old_idx >= 0:
					ur.add_undo_method(old_parent, "move_child", target, old_idx)
				ur.add_undo_property(target, "owner", scene_root)
			"rename_node":
				var target: Node = vop["target"]
				var new_name: String = vop["new_name"]
				var old_name: String = str(target.name)
				ur.add_do_property(target, "name", new_name)
				ur.add_undo_property(target, "name", old_name)

	ur.commit_action()

	var saved := false
	if should_save:
		var save_err := EditorInterface.save_scene()
		if save_err != OK:
			respond.call(false, {
				"code": "INTERNAL_ERROR",
				"message": "Action committed, but failed to save scene (error %d)." % save_err,
			})
			return
		saved = true

	var result := {
		"applied": validated_ops.size(),
		"action_name": action_name,
		"saved": saved,
	}
	if not created_paths.is_empty():
		result["created_paths"] = created_paths
	respond.call(true, result)


func _validate_mutate_op(
	scene_root: Node,
	op_type: String,
	op: Dictionary,
	idx: int,
	virtual_nodes: Dictionary,
	virtual_parents: Dictionary,
	removed_nodes: Dictionary
) -> Dictionary:
	match op_type:
		"add_node":
			var parent_path := str(op.get("parent_path", "."))
			var parent := _resolve_mutate_node(scene_root, parent_path, virtual_nodes, removed_nodes)
			if parent == null:
				return _op_err("NODE_NOT_FOUND", "Parent node not found at op[%d]: %s" % [idx, parent_path], {"path": parent_path})

			var new_node: Node = null
			if op.has("scene_path") and not str(op["scene_path"]).is_empty():
				var spath := str(op["scene_path"])
				if not ResourceLoader.exists(spath):
					return _op_err("INVALID_PARAMS", "PackedScene not found at op[%d]: %s" % [idx, spath], {"scene_path": spath})
				var packed := load(spath)
				if not (packed is PackedScene):
					return _op_err("INVALID_PARAMS", "Resource is not a PackedScene at op[%d]: %s" % [idx, spath], {"scene_path": spath})
				new_node = (packed as PackedScene).instantiate()
			else:
				var type_name := str(op.get("type", ""))
				if type_name.is_empty() or not ClassDB.class_exists(type_name) or not ClassDB.can_instantiate(type_name):
					return _op_err("INVALID_PARAMS", "Invalid or non-instantiable node type at op[%d]: %s" % [idx, type_name], {"type": type_name})
				var inst: Variant = ClassDB.instantiate(type_name)
				if not (inst is Node):
					if inst is Object and not (inst is RefCounted):
						(inst as Object).free()
					return _op_err("INVALID_PARAMS", "Type '%s' is not a Node at op[%d]." % [type_name, idx], {"type": type_name})
				new_node = inst as Node

			var desired_name := str(op.get("name", ""))
			if not desired_name.is_empty():
				new_node.name = desired_name

			var decoded_props := {}
			if op.has("props"):
				if typeof(op["props"]) != TYPE_DICTIONARY:
					new_node.free()
					return _op_err("INVALID_PARAMS", "'props' must be an object at op[%d]." % idx)
				var raw_props: Dictionary = op["props"]
				if raw_props.has("script"):
					var script_dec := VariantCodecScript.decode_for_property(new_node, "script", raw_props["script"])
					if not bool(script_dec["ok"]):
						new_node.free()
						return _op_err("INVALID_PARAMS", "op[%d] %s" % [idx, script_dec["error"]], {"property": "script"})
					decoded_props["script"] = script_dec["value"]
				for prop_key in raw_props.keys():
					var prop_name := str(prop_key)
					if prop_name == "script":
						continue
					var dec := VariantCodecScript.decode_for_property(new_node, prop_name, raw_props[prop_key])
					if not bool(dec["ok"]):
						new_node.free()
						return _op_err("INVALID_PARAMS", "op[%d] %s" % [idx, dec["error"]], {"property": prop_name})
					decoded_props[prop_name] = dec["value"]

			var node_name := str(new_node.name)
			var created_path := node_name if (parent == scene_root) else "%s/%s" % [parent_path, node_name]
			virtual_nodes[created_path] = new_node
			virtual_parents[new_node] = parent

			return {
				"ok": true,
				"data": {
					"op": "add_node",
					"parent": parent,
					"node": new_node,
					"props": decoded_props,
					"created_path": created_path,
				},
			}

		"remove_node":
			var node_path := str(op.get("node_path", ""))
			var target := _resolve_mutate_node(scene_root, node_path, virtual_nodes, removed_nodes)
			if target == null:
				return _op_err("NODE_NOT_FOUND", "Node not found at op[%d]: %s" % [idx, node_path], {"path": node_path})
			var effective_parent: Node = virtual_parents.get(target, target.get_parent())
			if target == scene_root or effective_parent == null:
				return _op_err("INVALID_PARAMS", "Cannot remove scene root at op[%d]." % idx, {"path": node_path})
			removed_nodes[target] = true
			return {"ok": true, "data": {"op": "remove_node", "target": target, "parent": effective_parent}}

		"set_property":
			var node_path := str(op.get("node_path", ""))
			var target := _resolve_mutate_node(scene_root, node_path, virtual_nodes, removed_nodes)
			if target == null:
				return _op_err("NODE_NOT_FOUND", "Node not found at op[%d]: %s" % [idx, node_path], {"path": node_path})
			if not op.has("property") or not op.has("value"):
				return _op_err("INVALID_PARAMS", "'set_property' requires 'property' and 'value' at op[%d]." % idx)
			var prop_name := str(op["property"])
			var dec := VariantCodecScript.decode_for_property(target, prop_name, op["value"])
			if not bool(dec["ok"]):
				return _op_err("INVALID_PARAMS", "op[%d] %s" % [idx, dec["error"]], {"property": prop_name})
			return {
				"ok": true,
				"data": {
					"op": "set_property",
					"target": target,
					"property": prop_name,
					"value": dec["value"],
				},
			}

		"reparent_node":
			var node_path := str(op.get("node_path", ""))
			var new_parent_path := str(op.get("new_parent_path", ""))
			var target := _resolve_mutate_node(scene_root, node_path, virtual_nodes, removed_nodes)
			if target == null:
				return _op_err("NODE_NOT_FOUND", "Node not found at op[%d]: %s" % [idx, node_path], {"path": node_path})
			var old_parent: Node = virtual_parents.get(target, target.get_parent())
			if target == scene_root or old_parent == null:
				return _op_err("INVALID_PARAMS", "Cannot reparent scene root at op[%d]." % idx)
			var new_parent := _resolve_mutate_node(scene_root, new_parent_path, virtual_nodes, removed_nodes)
			if new_parent == null:
				return _op_err("NODE_NOT_FOUND", "New parent not found at op[%d]: %s" % [idx, new_parent_path], {"path": new_parent_path})
			if target == new_parent or _is_virtual_or_tree_ancestor(target, new_parent, virtual_parents):
				return _op_err("INVALID_PARAMS", "Cannot reparent node into itself or its descendant at op[%d]." % idx)
			virtual_parents[target] = new_parent
			var index := int(op.get("index", -1))
			return {
				"ok": true,
				"data": {
					"op": "reparent_node",
					"target": target,
					"old_parent": old_parent,
					"new_parent": new_parent,
					"index": index,
				},
			}

		"rename_node":
			var node_path := str(op.get("node_path", ""))
			var new_name := str(op.get("new_name", ""))
			if new_name.is_empty():
				return _op_err("INVALID_PARAMS", "'new_name' must be non-empty at op[%d]." % idx)
			var target := _resolve_mutate_node(scene_root, node_path, virtual_nodes, removed_nodes)
			if target == null:
				return _op_err("NODE_NOT_FOUND", "Node not found at op[%d]: %s" % [idx, node_path], {"path": node_path})
			return {
				"ok": true,
				"data": {
					"op": "rename_node",
					"target": target,
					"new_name": new_name,
				},
			}

		_:
			return _op_err("INVALID_PARAMS", "Unknown operation '%s' at op[%d]." % [op_type, idx], {"op": op_type})


func _resolve_editor_node(scene_root: Node, path_str: String) -> Node:
	if path_str == "." or path_str.is_empty():
		return scene_root
	return scene_root.get_node_or_null(path_str)


func _resolve_mutate_node(
	scene_root: Node,
	path_str: String,
	virtual_nodes: Dictionary,
	removed_nodes: Dictionary
) -> Node:
	if virtual_nodes.has(path_str):
		var vnode: Node = virtual_nodes[path_str]
		return null if removed_nodes.has(vnode) else vnode
	var node := _resolve_editor_node(scene_root, path_str)
	if node != null and removed_nodes.has(node):
		return null
	return node


func _is_virtual_or_tree_ancestor(
	ancestor: Node,
	node: Node,
	virtual_parents: Dictionary
) -> bool:
	var cur: Node = node
	while cur != null:
		var parent: Node = virtual_parents.get(cur, cur.get_parent())
		if parent == ancestor:
			return true
		cur = parent
	return false


func _free_uncommitted_nodes(nodes: Array[Node]) -> void:
	for n in nodes:
		if is_instance_valid(n) and n.get_parent() == null:
			n.free()


func _op_err(code: String, message: String, details: Dictionary = {}) -> Dictionary:
	var err := {"code": code, "message": message}
	if not details.is_empty():
		err["details"] = details
	return {"ok": false, "error": err}


# ---------------------------------------------------------------------------
# editor.scene_file
# ---------------------------------------------------------------------------
func _cmd_editor_scene_file(params: Dictionary, respond: Callable) -> void:
	var action := str(params.get("action", params.get("op", "")))
	var path := str(params.get("path", ""))

	match action:
		"new":
			if path.is_empty() or not path.begins_with("res://") or not (path.ends_with(".tscn") or path.ends_with(".scn")):
				respond.call(false, {
					"code": "INVALID_PARAMS",
					"message": "'path' must be a non-empty 'res://' path ending in '.tscn' or '.scn' for action 'new'.",
				})
				return
			var root_type := str(params.get("root_type", "Node3D"))
			if root_type.is_empty():
				root_type = "Node3D"
			var root_name := str(params.get("root_name", "Main"))
			if root_name.is_empty():
				root_name = "Main"
			if not ClassDB.class_exists(root_type) or not ClassDB.can_instantiate(root_type) or not ClassDB.is_parent_class(root_type, "Node"):
				respond.call(false, {
					"code": "INVALID_PARAMS",
					"message": "Invalid or non-instantiable Node type '%s' for 'root_type'." % root_type,
					"details": {"root_type": root_type},
				})
				return
			var dir_err := DirAccess.make_dir_recursive_absolute(ProjectSettings.globalize_path(path.get_base_dir()))
			if dir_err != OK:
				respond.call(false, {
					"code": "INTERNAL_ERROR",
					"message": "Failed to create directory for '%s' (error %d)." % [path, dir_err],
				})
				return
			var root_node := ClassDB.instantiate(root_type) as Node
			if root_node == null:
				respond.call(false, {
					"code": "INTERNAL_ERROR",
					"message": "Failed to instantiate root node of type '%s'." % root_type,
				})
				return
			root_node.name = root_name
			var packed := PackedScene.new()
			var pack_err := packed.pack(root_node)
			root_node.free()
			if pack_err != OK:
				respond.call(false, {
					"code": "INTERNAL_ERROR",
					"message": "Failed to pack new scene (error %d)." % pack_err,
				})
				return
			var save_err := ResourceSaver.save(packed, path)
			if save_err != OK:
				respond.call(false, {
					"code": "INTERNAL_ERROR",
					"message": "Failed to save new scene to '%s' (error %d)." % [path, save_err],
				})
				return
			var fs := EditorInterface.get_resource_filesystem()
			if fs != null:
				if fs.has_method("update_file"):
					fs.update_file(path)
				fs.scan()
			EditorInterface.open_scene_from_path(path)
			respond.call(true, _build_scene_file_result(true))
		"list_open":
			respond.call(true, _build_scene_file_result(false))
		"open":
			if path.is_empty():
				respond.call(false, {"code": "INVALID_PARAMS", "message": "'path' is required for action 'open'."})
				return
			if not ResourceLoader.exists(path):
				respond.call(false, {"code": "INVALID_PARAMS", "message": "Scene file not found: %s" % path, "details": {"path": path}})
				return
			EditorInterface.open_scene_from_path(path)
			respond.call(true, _build_scene_file_result(false))
		"save":
			if EditorInterface.get_edited_scene_root() == null:
				respond.call(false, {"code": "SCENE_NOT_OPEN", "message": "No scene is currently open to save."})
				return
			var err := EditorInterface.save_scene()
			if err != OK:
				respond.call(false, {"code": "INTERNAL_ERROR", "message": "Failed to save scene (error %d)." % err})
				return
			respond.call(true, _build_scene_file_result(true))
		"save_as":
			if EditorInterface.get_edited_scene_root() == null:
				respond.call(false, {"code": "SCENE_NOT_OPEN", "message": "No scene is currently open to save."})
				return
			if path.is_empty():
				respond.call(false, {"code": "INVALID_PARAMS", "message": "'path' is required for action 'save_as'."})
				return
			EditorInterface.save_scene_as(path)
			respond.call(true, _build_scene_file_result(true))
		_:
			respond.call(false, {
				"code": "INVALID_PARAMS",
				"message": "Invalid action '%s'. Expected 'new', 'open', 'save', 'save_as', or 'list_open'." % action,
			})


func _build_scene_file_result(saved: bool) -> Dictionary:
	var root := EditorInterface.get_edited_scene_root()
	var active_scene := root.scene_file_path if root != null else ""
	var open_scenes: Array[String] = []
	for s in EditorInterface.get_open_scenes():
		open_scenes.append(str(s))
	return {
		"active_scene": active_scene,
		"open_scenes": open_scenes,
		"saved": saved,
	}


# ---------------------------------------------------------------------------
# editor.run
# ---------------------------------------------------------------------------
func _cmd_editor_run(params: Dictionary, respond: Callable) -> void:
	var action := str(params.get("action", ""))
	var wait_ready_ms := int(params.get("wait_ready_ms", 3000))

	match action:
		"stop":
			if EditorInterface.is_playing_scene():
				EditorInterface.stop_playing_scene()
			respond.call(true, {"state": "stopped"})
		"play_main":
			if EditorInterface.is_playing_scene():
				EditorInterface.stop_playing_scene()
			EditorInterface.play_main_scene()
			_await_bridge_ready(wait_ready_ms, respond)
		"play_scene":
			var scene_path := str(params.get("scene_path", ""))
			if scene_path.is_empty():
				respond.call(false, {"code": "INVALID_PARAMS", "message": "'scene_path' is required for action 'play_scene'."})
				return
			if not ResourceLoader.exists(scene_path):
				respond.call(false, {"code": "INVALID_PARAMS", "message": "Scene not found: %s" % scene_path, "details": {"scene_path": scene_path}})
				return
			if EditorInterface.is_playing_scene():
				EditorInterface.stop_playing_scene()
			EditorInterface.play_custom_scene(scene_path)
			_await_bridge_ready(wait_ready_ms, respond)
		_:
			respond.call(false, {
				"code": "INVALID_PARAMS",
				"message": "Invalid action '%s'. Expected 'play_main', 'play_scene', or 'stop'." % action,
			})


func _await_bridge_ready(wait_ready_ms: int, respond: Callable) -> void:
	_debugger_bridge.wait_for_ready(wait_ready_ms, func(ok: bool, payload: Dictionary) -> void:
		if not ok:
			respond.call(false, payload)
			return
		var result := {
			"state": "running",
			"scene": str(payload.get("scene", "")),
		}
		if payload.has("viewport"):
			result["viewport"] = payload["viewport"]
		respond.call(true, result)
	)


# ---------------------------------------------------------------------------
# editor.eval
# ---------------------------------------------------------------------------
func _cmd_editor_eval(params: Dictionary, respond: Callable) -> void:
	var raw_code: Variant = params.get("code", params.get("expr", null))
	if typeof(raw_code) != TYPE_STRING or String(raw_code).strip_edges().is_empty():
		respond.call(false, {
			"code": "INVALID_PARAMS",
			"message": "'code' (or 'expr') must be a non-empty GDScript string.",
		})
		return

	var code_str := String(raw_code).replace("\r\n", "\n").replace("\r", "\n")
	var read_only := bool(params.get("read_only", false))
	var trimmed := code_str.strip_edges()

	var body := ""
	if _is_single_expression(trimmed):
		body = "\treturn " + trimmed + "\n"
	else:
		for line in code_str.split("\n"):
			body += "\t" + line + "\n"

	var src := "@tool\nextends RefCounted\n\nfunc _eval(editor, root):\n" + body
	var script := GDScript.new()
	script.source_code = src
	var err := script.reload()
	if err != OK:
		respond.call(false, {
			"code": "EVAL_ERROR",
			"message": "Failed to compile editor GDScript (error %d)." % err,
			"details": {"code": code_str},
		})
		return

	var runner: RefCounted = script.new()
	var out: Variant = await runner._eval(EditorInterface, EditorInterface.get_edited_scene_root())

	var marked_unsaved := false
	var current_root := EditorInterface.get_edited_scene_root()
	if not read_only and current_root != null:
		EditorInterface.mark_scene_as_unsaved()
		marked_unsaved = true

	respond.call(true, {
		"value": VariantCodecScript.encode(out),
		"marked_unsaved": marked_unsaved,
	})


func _is_single_expression(trimmed: String) -> bool:
	if trimmed.contains("\n"):
		return false

	var first_word := ""
	for i in range(trimmed.length()):
		var ch := trimmed[i]
		if (ch >= "a" and ch <= "z") or (ch >= "A" and ch <= "Z") or (ch >= "0" and ch <= "9") or ch == "_":
			first_word += ch
		else:
			break

	if first_word in ["return", "var", "const", "if", "for", "while", "match", "pass", "break", "continue"]:
		return false

	var depth := 0
	var in_quote := ""
	var i := 0
	var n := trimmed.length()
	while i < n:
		var ch := trimmed[i]
		if not in_quote.is_empty():
			if ch == "\\":
				i += 2
				continue
			if ch == in_quote:
				in_quote = ""
			i += 1
			continue

		if ch == "#":
			break
		if ch == "\"" or ch == "'":
			in_quote = ch
		elif ch == "(" or ch == "[" or ch == "{":
			depth += 1
		elif ch == ")" or ch == "]" or ch == "}":
			depth = maxi(0, depth - 1)
		elif depth == 0:
			if ch == ";":
				return false
			if ch == "=":
				var prev_ch := trimmed[i - 1] if i > 0 else ""
				var next_ch := trimmed[i + 1] if i + 1 < n else ""
				if next_ch == "=":
					i += 2
					continue
				if prev_ch in ["!", "<", ">", "="]:
					i += 1
					continue
				return false
		i += 1

	return true
