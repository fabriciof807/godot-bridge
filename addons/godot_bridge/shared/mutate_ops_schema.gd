extends RefCounted

const ALLOWED_KEYS := {
	"add_node": ["op", "parent_path", "type", "scene_path", "name", "props"],
	"remove_node": ["op", "node_path"],
	"set_property": ["op", "node_path", "property", "value"],
	"reparent_node": ["op", "node_path", "new_parent_path", "index"],
	"rename_node": ["op", "node_path", "new_name"],
}

const KEY_HINTS := {
	"parent": "parent_path",
	"parent_node": "parent_path",
	"parentPath": "parent_path",
	"path": "node_path",
	"node": "node_path",
	"target": "node_path",
	"nodePath": "node_path",
	"class": "type",
	"class_name": "type",
	"node_type": "type",
	"properties": "props",
	"new_parent": "new_parent_path",
	"newParentPath": "new_parent_path",
	"scene": "scene_path",
	"newName": "new_name",
}


static func check_op_keys(op_type: String, op: Dictionary, idx: int) -> Dictionary:
	if not ALLOWED_KEYS.has(op_type):
		return {}

	var allowed: Array = ALLOWED_KEYS[op_type]
	for raw_key in op.keys():
		var key := str(raw_key)
		if key in allowed:
			continue
		var details := {
			"key": key,
			"op": op_type,
			"allowed": allowed.duplicate(),
		}
		var msg := "Unknown key '%s' for op '%s' at op[%d]. Allowed keys: %s." % [
			key,
			op_type,
			idx,
			", ".join(allowed),
		]
		if KEY_HINTS.has(key):
			var suggestion: String = KEY_HINTS[key]
			details["suggestion"] = suggestion
			msg += " Did you mean '%s'?" % suggestion
		return {
			"code": "INVALID_PARAMS",
			"message": msg,
			"details": details,
		}

	return {}
