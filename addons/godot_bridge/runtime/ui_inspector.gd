extends RefCounted

const DEFAULT_ROOT_PATH := "/root"
const DEFAULT_MAX_NODES := 150
const MAX_ALLOWED_NODES := 1000


func inspect(tree: SceneTree, params: Dictionary) -> Dictionary:
	if tree == null or tree.root == null:
		return {
			"ok": false,
			"error": {
				"code": "INTERNAL_ERROR",
				"message": "SceneTree is not available."
			}
		}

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
	var state := { "truncated": false }
	_walk_node(root_node, include_hidden, max_nodes, text_filter, nodes, state)

	var vp_size := tree.root.get_visible_rect().size
	return {
		"ok": true,
		"result": {
			"viewport": [int(round(vp_size.x)), int(round(vp_size.y))],
			"truncated": state["truncated"],
			"nodes": nodes
		}
	}


func _walk_node(
	node: Node,
	include_hidden: bool,
	max_nodes: int,
	text_filter: String,
	out_nodes: Array,
	state: Dictionary
) -> void:
	if state["truncated"]:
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
				return
			out_nodes.append(entry)

	for child in node.get_children():
		if state["truncated"]:
			return
		_walk_node(child, include_hidden, max_nodes, text_filter, out_nodes, state)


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


func _matches_filter(entry: Dictionary, text_filter: String) -> bool:
	if text_filter.is_empty():
		return true
	var name_str := str(entry.get("name", ""))
	if name_str.containsn(text_filter):
		return true
	var text_str := str(entry.get("text", ""))
	if not text_str.is_empty() and text_str.containsn(text_filter):
		return true
	return false
