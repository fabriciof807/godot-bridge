extends RefCounted

const DEFAULT_WAIT_FRAMES := 2
const DEFAULT_DRAG_STEPS := 8

var _last_mouse_pos: Vector2 = Vector2.ZERO


func execute(tree: SceneTree, params: Dictionary) -> Dictionary:
	if tree == null or tree.root == null:
		return {
			"ok": false,
			"error": {
				"code": "INTERNAL_ERROR",
				"message": "SceneTree is not available."
			}
		}

	var raw_steps: Variant = params.get("steps", null)
	if not (raw_steps is Array) or (raw_steps as Array).is_empty():
		return {
			"ok": false,
			"error": {
				"code": "INVALID_PARAMS",
				"message": "'steps' must be a non-empty array."
			}
		}

	var steps := raw_steps as Array
	var resolved_targets: Dictionary = {}
	var executed := 0

	for i in range(steps.size()):
		var step_var: Variant = steps[i]
		if not (step_var is Dictionary):
			return {
				"ok": false,
				"error": {
					"code": "INVALID_PARAMS",
					"message": "Step %d must be an object." % i
				}
			}
		var step := step_var as Dictionary
		var step_type := str(step.get("type", ""))
		var step_res: Dictionary

		match step_type:
			"click":
				step_res = await _do_click(tree, step, resolved_targets)
			"move":
				step_res = await _do_move(tree, step, resolved_targets)
			"drag":
				step_res = await _do_drag(tree, step, resolved_targets)
			"key":
				step_res = await _do_key(tree, step)
			"type_text":
				step_res = await _do_type_text(tree, step)
			"action":
				step_res = await _do_action(tree, step)
			_:
				return {
					"ok": false,
					"error": {
						"code": "INVALID_PARAMS",
						"message": "Unknown input step type: %s" % step_type,
						"details": { "step_index": i, "type": step_type }
					}
				}

		if not bool(step_res.get("ok", false)):
			return step_res

		executed += 1
		if i < steps.size() - 1:
			await tree.process_frame

	var wait_frames := int(params.get("wait_frames", DEFAULT_WAIT_FRAMES))
	if wait_frames < 0:
		wait_frames = 0
	for _f in range(wait_frames):
		await tree.process_frame

	var result: Dictionary = {
		"executed_steps": executed
	}
	if not resolved_targets.is_empty():
		result["resolved_targets"] = resolved_targets

	return {
		"ok": true,
		"result": result
	}


func _resolve_target(tree: SceneTree, step: Dictionary, key_node: String, key_pos: String, resolved_targets: Dictionary) -> Dictionary:
	if step.has(key_node):
		var node_path := str(step[key_node])
		var node := tree.root.get_node_or_null(NodePath(node_path))
		if node == null:
			return {
				"ok": false,
				"error": {
					"code": "NODE_NOT_FOUND",
					"message": "Node not found: %s" % node_path,
					"details": { "path": node_path }
				}
			}
		if not (node is Control):
			return {
				"ok": false,
				"error": {
					"code": "INVALID_PARAMS",
					"message": "Target node is not a Control: %s" % node_path,
					"details": { "path": node_path, "type": node.get_class() }
				}
			}
		var center := (node as Control).get_global_rect().get_center()
		resolved_targets[node_path] = [int(round(center.x)), int(round(center.y))]
		return { "ok": true, "pos": center }

	if step.has(key_pos):
		var raw_pos: Variant = step[key_pos]
		if raw_pos is String:
			var np := str(raw_pos)
			var n := tree.root.get_node_or_null(NodePath(np))
			if n == null:
				return {
					"ok": false,
					"error": {
						"code": "NODE_NOT_FOUND",
						"message": "Node not found: %s" % np,
						"details": { "path": np }
					}
				}
			if not (n is Control):
				return {
					"ok": false,
					"error": {
						"code": "INVALID_PARAMS",
						"message": "Target node is not a Control: %s" % np
					}
				}
			var c := (n as Control).get_global_rect().get_center()
			resolved_targets[np] = [int(round(c.x)), int(round(c.y))]
			return { "ok": true, "pos": c }
		if raw_pos is Array and (raw_pos as Array).size() >= 2:
			var arr := raw_pos as Array
			return { "ok": true, "pos": Vector2(float(arr[0]), float(arr[1])) }

	return {
		"ok": false,
		"error": {
			"code": "INVALID_PARAMS",
			"message": "Missing target (%s or %s)." % [key_node, key_pos]
		}
	}


func _parse_mouse_button(name: String) -> int:
	match name.to_lower():
		"left", "":
			return MOUSE_BUTTON_LEFT
		"right":
			return MOUSE_BUTTON_RIGHT
		"middle":
			return MOUSE_BUTTON_MIDDLE
		_:
			return MOUSE_BUTTON_LEFT


func _button_to_mask(btn: int) -> int:
	match btn:
		MOUSE_BUTTON_LEFT:
			return MOUSE_BUTTON_MASK_LEFT
		MOUSE_BUTTON_RIGHT:
			return MOUSE_BUTTON_MASK_RIGHT
		MOUSE_BUTTON_MIDDLE:
			return MOUSE_BUTTON_MASK_MIDDLE
		_:
			return MOUSE_BUTTON_MASK_LEFT


func _send_mouse_motion(pos: Vector2, mask: int = 0) -> void:
	var ev := InputEventMouseMotion.new()
	ev.position = pos
	ev.global_position = pos
	ev.relative = pos - _last_mouse_pos
	ev.button_mask = mask
	_last_mouse_pos = pos
	Input.parse_input_event(ev)


func _send_mouse_button(pos: Vector2, btn: int, pressed: bool, double_click: bool = false) -> void:
	var ev := InputEventMouseButton.new()
	ev.button_index = btn
	ev.pressed = pressed
	ev.double_click = double_click
	ev.position = pos
	ev.global_position = pos
	ev.button_mask = _button_to_mask(btn) if pressed else 0
	Input.parse_input_event(ev)


func _do_click(tree: SceneTree, step: Dictionary, resolved_targets: Dictionary) -> Dictionary:
	var target := _resolve_target(tree, step, "node_path", "pos", resolved_targets)
	if not bool(target.get("ok", false)):
		return target

	var pos: Vector2 = target["pos"]
	var btn := _parse_mouse_button(str(step.get("button", "left")))
	var is_double := bool(step.get("double", false))

	_send_mouse_motion(pos)
	await tree.process_frame

	_send_mouse_button(pos, btn, true, false)
	await tree.process_frame
	_send_mouse_button(pos, btn, false, false)

	if is_double:
		await tree.process_frame
		_send_mouse_button(pos, btn, true, true)
		await tree.process_frame
		_send_mouse_button(pos, btn, false, false)

	return { "ok": true }


func _do_move(tree: SceneTree, step: Dictionary, resolved_targets: Dictionary) -> Dictionary:
	var target := _resolve_target(tree, step, "node_path", "pos", resolved_targets)
	if not bool(target.get("ok", false)):
		return target

	var pos: Vector2 = target["pos"]
	_send_mouse_motion(pos)
	await tree.process_frame
	return { "ok": true }


func _do_drag(tree: SceneTree, step: Dictionary, resolved_targets: Dictionary) -> Dictionary:
	var from_target := _resolve_target(tree, step, "from_node_path", "from", resolved_targets)
	if not bool(from_target.get("ok", false)):
		return from_target
	var to_target := _resolve_target(tree, step, "to_node_path", "to", resolved_targets)
	if not bool(to_target.get("ok", false)):
		return to_target

	var from_pos: Vector2 = from_target["pos"]
	var to_pos: Vector2 = to_target["pos"]
	var btn := _parse_mouse_button(str(step.get("button", "left")))
	var mask := _button_to_mask(btn)
	var steps_count := int(step.get("steps_count", DEFAULT_DRAG_STEPS))
	if steps_count < 1:
		steps_count = 1

	_send_mouse_motion(from_pos)
	await tree.process_frame

	_send_mouse_button(from_pos, btn, true, false)
	await tree.process_frame

	for s in range(1, steps_count + 1):
		var t := float(s) / float(steps_count)
		var p := from_pos.lerp(to_pos, t)
		_send_mouse_motion(p, mask)
		await tree.process_frame

	_send_mouse_button(to_pos, btn, false, false)
	return { "ok": true }


func _parse_keycode(raw_key: Variant) -> int:
	if raw_key is int or raw_key is float:
		return int(raw_key)
	var s := str(raw_key).strip_edges()
	if s.begins_with("KEY_"):
		s = s.substr(4)
	var kc := OS.find_keycode_from_string(s)
	return kc


func _do_key(tree: SceneTree, step: Dictionary) -> Dictionary:
	if not step.has("keycode"):
		return {
			"ok": false,
			"error": { "code": "INVALID_PARAMS", "message": "Missing 'keycode' for key step." }
		}
	var kc := _parse_keycode(step["keycode"])
	if kc == KEY_NONE:
		return {
			"ok": false,
			"error": {
				"code": "INVALID_PARAMS",
				"message": "Unknown keycode: %s" % str(step["keycode"])
			}
		}

	var shift := bool(step.get("shift", false))
	var ctrl := bool(step.get("ctrl", false))
	var alt := bool(step.get("alt", false))

	if step.has("pressed"):
		_send_key_event(kc, bool(step["pressed"]), 0, shift, ctrl, alt)
	else:
		_send_key_event(kc, true, 0, shift, ctrl, alt)
		await tree.process_frame
		_send_key_event(kc, false, 0, shift, ctrl, alt)

	return { "ok": true }


func _send_key_event(kc: int, pressed: bool, unicode_char: int, shift: bool, ctrl: bool, alt: bool) -> void:
	var ev := InputEventKey.new()
	ev.keycode = kc
	ev.physical_keycode = kc
	ev.pressed = pressed
	ev.unicode = unicode_char
	ev.shift_pressed = shift
	ev.ctrl_pressed = ctrl
	ev.alt_pressed = alt
	Input.parse_input_event(ev)


func _do_type_text(tree: SceneTree, step: Dictionary) -> Dictionary:
	if not step.has("text"):
		return {
			"ok": false,
			"error": { "code": "INVALID_PARAMS", "message": "Missing 'text' for type_text step." }
		}
	var text := str(step["text"])
	for i in range(text.length()):
		var ch := text.substr(i, 1)
		var code := text.unicode_at(i)
		var kc := OS.find_keycode_from_string(ch.to_upper())
		_send_key_event(kc, true, code, false, false, false)
		_send_key_event(kc, false, code, false, false, false)
		await tree.process_frame
	return { "ok": true }


func _do_action(tree: SceneTree, step: Dictionary) -> Dictionary:
	var action_name := str(step.get("name", ""))
	if action_name.is_empty():
		return {
			"ok": false,
			"error": { "code": "INVALID_PARAMS", "message": "Missing 'name' for action step." }
		}

	if step.has("pressed"):
		var ev := InputEventAction.new()
		ev.action = StringName(action_name)
		ev.pressed = bool(step["pressed"])
		ev.strength = 1.0 if ev.pressed else 0.0
		Input.parse_input_event(ev)
	else:
		var ev_down := InputEventAction.new()
		ev_down.action = StringName(action_name)
		ev_down.pressed = true
		ev_down.strength = 1.0
		Input.parse_input_event(ev_down)
		await tree.process_frame

		var ev_up := InputEventAction.new()
		ev_up.action = StringName(action_name)
		ev_up.pressed = false
		ev_up.strength = 0.0
		Input.parse_input_event(ev_up)

	return { "ok": true }
