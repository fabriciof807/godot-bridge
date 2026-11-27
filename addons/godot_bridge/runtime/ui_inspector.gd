extends RefCounted

const DEFAULT_ROOT_PATH := "/root"
const DEFAULT_MAX_NODES := 150
const MAX_ALLOWED_NODES := 1000
const DEFAULT_MODE := "ui"
const DEFAULT_ALL_MAX_DEPTH := 8
const MAX_ALLOWED_DEPTH := 32


func inspect(tree: SceneTree, params: Dictionary) -> Dictionary:
	if tree == null or tree.root == null:
		return {
			"ok": false,
			"error": {
				"code": "INTERNAL_ERROR",
				"message": "SceneTree is not available."
			}
		}

	var mode := str(params.get("mode", DEFAULT_MODE))
	if mode.is_empty():
		mode = DEFAULT_MODE
	if mode != "ui" and mode != "all":
		return {
			"ok": false,
			"error": {
				"code": "INVALID_PARAMS",
				"message": "Invalid mode '%s'. Expected 'ui' or 'all'." % mode
			}
		}

	var max_depth := -1
	if params.has("max_depth") and params["max_depth"] != null:
		max_depth = clampi(int(params["max_depth"]), 0, MAX_ALLOWED_DEPTH)
	elif mode == "all":
		max_depth = DEFAULT_ALL_MAX_DEPTH

	var root_path := str(params.get("root_path", DEFAULT_ROOT_PATH))
	if root_path.is_empty():
		root_path = DEFAULT_ROOT_PATH

	var root_node: Node = null
	if root_path == "/root":
		root_node = tree.root
	else:
		root_node = tree.root.get_node_or_null(NodePath(root_path))

	if root_node == null:
		return {
			"ok": false,
			"error": {
				"code": "NODE_NOT_FOUND",
				"message": "Node not found: %s" % root_path,
				"details": { "path": root_path }
			}
		}

	var include_hidden := bool(params.get("include_hidden", false))
	var max_nodes := int(params.get("max_nodes", DEFAULT_MAX_NODES))
	if max_nodes <= 0:
		max_nodes = DEFAULT_MAX_NODES
	elif max_nodes > MAX_ALLOWED_NODES:
		max_nodes = MAX_ALLOWED_NODES

	var text_filter := str(params.get("text_filter", ""))

	var nodes: Array = []
	var state := { "truncated": false, "limit_reached": false }
	if mode == "ui":
		_walk_ui_node(root_node, 0, max_depth, include_hidden, max_nodes, text_filter, nodes, state)
	else:
		_walk_all_node(root_node, 0, max_depth, include_hidden, max_nodes, text_filter, nodes, state)

	var vp_size := tree.root.get_visible_rect().size
	return {
		"ok": true,
		"result": {
			"viewport": [int(round(vp_size.x)), int(round(vp_size.y))],
			"truncated": state["truncated"],
			"nodes": nodes
		}
	}


func _walk_ui_node(
	node: Node,
	depth: int,
	max_depth: int,
	include_hidden: bool,
	max_nodes: int,
	text_filter: String,
	out_nodes: Array,
	state: Dictionary
) -> void:
	if bool(state.get("limit_reached", false)):
		return

	if not include_hidden:
		if node is CanvasItem and not (node as CanvasItem).is_visible_in_tree():
			return
		if node is CanvasLayer and not (node as CanvasLayer).visible:
			return

	if node is Control:
		var ctrl := node as Control
		var global_rect := ctrl.get_global_rect()
		var area_zero := global_rect.size.x <= 0.0 or global_rect.size.y <= 0.0
		if not include_hidden and area_zero:
			return

		var entry := _extract_control_entry(ctrl, global_rect)
		if _matches_filter(entry, text_filter):
			if out_nodes.size() >= max_nodes:
				state["truncated"] = true
				state["limit_reached"] = true
				return
			out_nodes.append(entry)

	if node.get_child_count() > 0:
		if max_depth >= 0 and depth >= max_depth:
			state["truncated"] = true
			return
		for child in node.get_children():
			if bool(state.get("limit_reached", false)):
				return
			_walk_ui_node(child, depth + 1, max_depth, include_hidden, max_nodes, text_filter, out_nodes, state)


func _walk_all_node(
	node: Node,
	depth: int,
	max_depth: int,
	include_hidden: bool,
	max_nodes: int,
	text_filter: String,
	out_nodes: Array,
	state: Dictionary
) -> void:
	if bool(state.get("limit_reached", false)):
		return

	if not include_hidden:
		if node is Node3D and not (node as Node3D).is_visible_in_tree():
			return
		if node is CanvasItem and not (node as CanvasItem).is_visible_in_tree():
			return
		if node is CanvasLayer and not (node as CanvasLayer).visible:
			return

	if node is Node3D or node is Node2D or node is Control:
		var entry: Dictionary = {
			"name": String(node.name),
			"type": node.get_class(),
			"node_path": str(node.get_path())
		}
		if node is Node3D:
			var n3d := node as Node3D
			var gp3: Vector3 = n3d.global_position
			entry["visible"] = n3d.is_visible_in_tree()
			entry["global_position"] = [snappedf(gp3.x, 0.001), snappedf(gp3.y, 0.001), snappedf(gp3.z, 0.001)]
		elif node is Node2D:
			var n2d := node as Node2D
			var gp2: Vector2 = n2d.global_position
			entry["visible"] = n2d.is_visible_in_tree()
			entry["global_position"] = [snappedf(gp2.x, 0.01), snappedf(gp2.y, 0.01)]
		else:
			var ctrl := node as Control
			var r := ctrl.get_global_rect()
			var gp_ctrl: Vector2 = r.position
			entry["visible"] = ctrl.is_visible_in_tree()
			entry["global_position"] = [snappedf(gp_ctrl.x, 0.01), snappedf(gp_ctrl.y, 0.01)]
			entry["rect"] = [
				int(round(r.position.x)),
				int(round(r.position.y)),
				int(round(r.size.x)),
				int(round(r.size.y))
			]
			var text_val := _extract_text(ctrl)
			if not text_val.is_empty():
				entry["text"] = text_val

		if _matches_filter(entry, text_filter, true):
			if out_nodes.size() >= max_nodes:
				state["truncated"] = true
				state["limit_reached"] = true
				return
			out_nodes.append(entry)

	if node.get_child_count() > 0:
		if max_depth >= 0 and depth >= max_depth:
			state["truncated"] = true
			return
		for child in node.get_children():
			if bool(state.get("limit_reached", false)):
				return
			_walk_all_node(child, depth + 1, max_depth, include_hidden, max_nodes, text_filter, out_nodes, state)


func _extract_control_entry(ctrl: Control, global_rect: Rect2) -> Dictionary:
	var entry: Dictionary = {
		"path": str(ctrl.get_path()),
		"type": ctrl.get_class(),
		"name": String(ctrl.name),
		"rect": [
			int(round(global_rect.position.x)),
			int(round(global_rect.position.y)),
			int(round(global_rect.size.x)),
			int(round(global_rect.size.y))
		],
		"visible": ctrl.is_visible_in_tree()
	}

	var text_val := _extract_text(ctrl)
	if not text_val.is_empty():
		entry["text"] = text_val

	if "disabled" in ctrl and bool(ctrl.get("disabled")):
		entry["disabled"] = true

	if ctrl.has_focus():
		entry["focused"] = true

	if ctrl is BaseButton:
		var btn := ctrl as BaseButton
		if btn.toggle_mode:
			entry["value"] = btn.button_pressed
	elif ctrl is Range:
		entry["value"] = (ctrl as Range).value

	return entry


func _extract_text(ctrl: Control) -> String:
	if "text" in ctrl:
		var t := str(ctrl.get("text"))
		if not t.is_empty():
			return t
	if (ctrl is LineEdit or ctrl is TextEdit) and "placeholder_text" in ctrl:
		var ph := str(ctrl.get("placeholder_text"))
		if not ph.is_empty():
			return ph
	return ""


func _matches_filter(entry: Dictionary, text_filter: String, check_type: bool = false) -> bool:
	if text_filter.is_empty():
		return true
	var name_str := str(entry.get("name", ""))
	if name_str.containsn(text_filter):
		return true
	if check_type:
		var type_str := str(entry.get("type", ""))
		if type_str.containsn(text_filter):
			return true
	var text_str := str(entry.get("text", ""))
	if not text_str.is_empty() and text_str.containsn(text_filter):
		return true
	return false
