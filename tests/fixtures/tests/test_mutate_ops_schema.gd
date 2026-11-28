extends SceneTree

const MutateOpsSchema := preload("res://addons/godot_bridge/shared/mutate_ops_schema.gd")


func _init() -> void:
	var failures: Array[String] = []

	# 1. add_node with 'parent' fails and suggests 'parent_path'
	var err_add := MutateOpsSchema.check_op_keys("add_node", {
		"op": "add_node",
		"parent": ".",
		"type": "Node3D",
	}, 0)
	if err_add.is_empty():
		failures.append("Case 1: expected error for add_node with 'parent'")
	else:
		if err_add.get("code", "") != "INVALID_PARAMS":
			failures.append("Case 1: expected INVALID_PARAMS, got %s" % str(err_add.get("code", "")))
		var details: Dictionary = err_add.get("details", {})
		if details.get("key", "") != "parent":
			failures.append("Case 1: expected details.key == 'parent', got %s" % str(details.get("key", "")))
		if details.get("op", "") != "add_node":
			failures.append("Case 1: expected details.op == 'add_node', got %s" % str(details.get("op", "")))
		if details.get("suggestion", "") != "parent_path":
			failures.append("Case 1: expected details.suggestion == 'parent_path', got %s" % str(details.get("suggestion", "")))
		if not (details.get("allowed", null) is Array):
			failures.append("Case 1: expected details.allowed array")

	# 2. remove_node with 'path' fails and suggests 'node_path'
	var err_rem := MutateOpsSchema.check_op_keys("remove_node", {
		"op": "remove_node",
		"path": "Player",
	}, 1)
	if err_rem.is_empty():
		failures.append("Case 2: expected error for remove_node with 'path'")
	else:
		if err_rem.get("code", "") != "INVALID_PARAMS":
			failures.append("Case 2: expected INVALID_PARAMS, got %s" % str(err_rem.get("code", "")))
		var details: Dictionary = err_rem.get("details", {})
		if details.get("suggestion", "") != "node_path":
			failures.append("Case 2: expected details.suggestion == 'node_path', got %s" % str(details.get("suggestion", "")))

	# 3. set_property with unknown key 'foo' fails without 'suggestion'
	var err_foo := MutateOpsSchema.check_op_keys("set_property", {
		"op": "set_property",
		"node_path": "Player",
		"property": "visible",
		"value": false,
		"foo": 123,
	}, 2)
	if err_foo.is_empty():
		failures.append("Case 3: expected error for set_property with 'foo'")
	else:
		if err_foo.get("code", "") != "INVALID_PARAMS":
			failures.append("Case 3: expected INVALID_PARAMS, got %s" % str(err_foo.get("code", "")))
		var details: Dictionary = err_foo.get("details", {})
		if details.has("suggestion"):
			failures.append("Case 3: did not expect details.suggestion for 'foo', got %s" % str(details.get("suggestion")))

	# 4. Each operation with all its valid keys passes ({})
	var valid_full_ops: Array[Array] = [
		["add_node", {
			"op": "add_node",
			"parent_path": ".",
			"type": "Node3D",
			"scene_path": "res://dummy.tscn",
			"name": "Box",
			"props": {"visible": true},
		}],
		["remove_node", {
			"op": "remove_node",
			"node_path": "Box",
		}],
		["set_property", {
			"op": "set_property",
			"node_path": "Box",
			"property": "visible",
			"value": false,
		}],
		["reparent_node", {
			"op": "reparent_node",
			"node_path": "Box",
			"new_parent_path": "Container",
			"index": 0,
		}],
		["rename_node", {
			"op": "rename_node",
			"node_path": "Box",
			"new_name": "Crate",
		}],
	]
	for i in range(valid_full_ops.size()):
		var entry: Array = valid_full_ops[i]
		var res := MutateOpsSchema.check_op_keys(entry[0], entry[1], i)
		if not res.is_empty():
			failures.append("Case 4 (%s): expected {} but got %s" % [entry[0], str(res)])

	# 5. add_node with only 'op' and 'type' passes ({})
	var min_add := MutateOpsSchema.check_op_keys("add_node", {
		"op": "add_node",
		"type": "Node3D",
	}, 0)
	if not min_add.is_empty():
		failures.append("Case 5: expected {} for minimal add_node, got %s" % str(min_add))

	if failures.is_empty():
		print("PASS: test_mutate_ops_schema (all cases passed)")
		quit(0)
	else:
		for f in failures:
			printerr("FAIL: %s" % f)
		quit(1)
