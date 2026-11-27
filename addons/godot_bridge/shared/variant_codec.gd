@tool
class_name VariantCodec
extends RefCounted

## Safe bidirectional conversion between JSON primitives and Godot Variant types
## (Vector2, Vector3, Color, Rect2, NodePath, etc.) for typed properties.


static func encode(value: Variant) -> Variant:
	match typeof(value):
		TYPE_NIL, TYPE_BOOL, TYPE_INT, TYPE_FLOAT, TYPE_STRING:
			return value
		TYPE_STRING_NAME, TYPE_NODE_PATH:
			return str(value)
		TYPE_VECTOR2:
			var v: Vector2 = value
			return [v.x, v.y]
		TYPE_VECTOR2I:
			var vi: Vector2i = value
			return [vi.x, vi.y]
		TYPE_VECTOR3:
			var v3: Vector3 = value
			return [v3.x, v3.y, v3.z]
		TYPE_VECTOR3I:
			var v3i: Vector3i = value
			return [v3i.x, v3i.y, v3i.z]
		TYPE_RECT2:
			var r: Rect2 = value
			return [r.position.x, r.position.y, r.size.x, r.size.y]
		TYPE_RECT2I:
			var ri: Rect2i = value
			return [ri.position.x, ri.position.y, ri.size.x, ri.size.y]
		TYPE_COLOR:
			var c: Color = value
			return [c.r, c.g, c.b, c.a]
		TYPE_ARRAY:
			var arr := []
			for item in value:
				arr.append(encode(item))
			return arr
		TYPE_PACKED_STRING_ARRAY, TYPE_PACKED_INT32_ARRAY, TYPE_PACKED_INT64_ARRAY, TYPE_PACKED_FLOAT32_ARRAY, TYPE_PACKED_FLOAT64_ARRAY:
			var packed_arr := []
			for item in value:
				packed_arr.append(encode(item))
			return packed_arr
		TYPE_DICTIONARY:
			var dict := {}
			for k in value.keys():
				dict[str(k)] = encode(value[k])
			return dict
		TYPE_OBJECT:
			if value == null:
				return null
			if value is Resource:
				var res: Resource = value
				if not res.resource_path.is_empty():
					return res.resource_path
			return str(value)
		_:
			return str(value)


static func get_property_type(obj: Object, prop_name: String) -> int:
	if obj == null:
		return -1
	for prop in obj.get_property_list():
		if prop.get("name", "") == prop_name:
			return int(prop.get("type", TYPE_NIL))
	return -1


static func decode_for_property(obj: Object, prop_name: String, raw_value: Variant) -> Dictionary:
	var prop_type := get_property_type(obj, prop_name)
	if prop_type == -1:
		return {
			"ok": false,
			"error": "Property '%s' does not exist on %s" % [prop_name, obj.get_class()],
		}
	return decode_typed(prop_type, raw_value)


static func decode_typed(target_type: int, raw_value: Variant) -> Dictionary:
	match target_type:
		TYPE_NIL:
			return {"ok": true, "value": raw_value}
		TYPE_BOOL:
			if typeof(raw_value) == TYPE_BOOL:
				return {"ok": true, "value": raw_value}
			return {"ok": false, "error": "Expected bool, got %s" % type_string(typeof(raw_value))}
		TYPE_INT:
			if typeof(raw_value) in [TYPE_INT, TYPE_FLOAT]:
				return {"ok": true, "value": int(raw_value)}
			return {"ok": false, "error": "Expected int, got %s" % type_string(typeof(raw_value))}
		TYPE_FLOAT:
			if typeof(raw_value) in [TYPE_INT, TYPE_FLOAT]:
				return {"ok": true, "value": float(raw_value)}
			return {"ok": false, "error": "Expected float, got %s" % type_string(typeof(raw_value))}
		TYPE_STRING:
			if typeof(raw_value) in [TYPE_STRING, TYPE_STRING_NAME, TYPE_NODE_PATH]:
				return {"ok": true, "value": str(raw_value)}
			return {"ok": false, "error": "Expected string, got %s" % type_string(typeof(raw_value))}
		TYPE_STRING_NAME:
			if typeof(raw_value) in [TYPE_STRING, TYPE_STRING_NAME, TYPE_NODE_PATH]:
				return {"ok": true, "value": StringName(str(raw_value))}
			return {"ok": false, "error": "Expected StringName, got %s" % type_string(typeof(raw_value))}
		TYPE_NODE_PATH:
			if typeof(raw_value) in [TYPE_STRING, TYPE_STRING_NAME, TYPE_NODE_PATH]:
				return {"ok": true, "value": NodePath(str(raw_value))}
			return {"ok": false, "error": "Expected NodePath string, got %s" % type_string(typeof(raw_value))}
		TYPE_VECTOR2:
			return _decode_vector2(raw_value, false)
		TYPE_VECTOR2I:
			return _decode_vector2(raw_value, true)
		TYPE_VECTOR3:
			return _decode_vector3(raw_value, false)
		TYPE_VECTOR3I:
			return _decode_vector3(raw_value, true)
		TYPE_RECT2:
			return _decode_rect2(raw_value, false)
		TYPE_RECT2I:
			return _decode_rect2(raw_value, true)
		TYPE_COLOR:
			return _decode_color(raw_value)
		_:
			return {"ok": true, "value": raw_value}


static func _is_num(v: Variant) -> bool:
	return typeof(v) in [TYPE_INT, TYPE_FLOAT]


static func _decode_vector2(raw_value: Variant, as_int: bool) -> Dictionary:
	if typeof(raw_value) == TYPE_VECTOR2:
		return {"ok": true, "value": Vector2i(raw_value) if as_int else raw_value}
	if typeof(raw_value) == TYPE_VECTOR2I:
		return {"ok": true, "value": raw_value if as_int else Vector2(raw_value)}
	if typeof(raw_value) == TYPE_ARRAY:
		var arr: Array = raw_value
		if arr.size() == 2 and _is_num(arr[0]) and _is_num(arr[1]):
			if as_int:
				return {"ok": true, "value": Vector2i(int(arr[0]), int(arr[1]))}
			return {"ok": true, "value": Vector2(float(arr[0]), float(arr[1]))}
		return {"ok": false, "error": "Vector2 array must have 2 numeric elements [x, y]"}
	if typeof(raw_value) == TYPE_DICTIONARY:
		var d: Dictionary = raw_value
		if d.has("x") and d.has("y") and _is_num(d["x"]) and _is_num(d["y"]):
			if as_int:
				return {"ok": true, "value": Vector2i(int(d["x"]), int(d["y"]))}
			return {"ok": true, "value": Vector2(float(d["x"]), float(d["y"]))}
		return {"ok": false, "error": "Vector2 dict must have numeric 'x' and 'y'"}
	return {"ok": false, "error": "Invalid Vector2 value: %s" % str(raw_value)}


static func _decode_vector3(raw_value: Variant, as_int: bool) -> Dictionary:
	if typeof(raw_value) == TYPE_VECTOR3:
		return {"ok": true, "value": Vector3i(raw_value) if as_int else raw_value}
	if typeof(raw_value) == TYPE_VECTOR3I:
		return {"ok": true, "value": raw_value if as_int else Vector3(raw_value)}
	if typeof(raw_value) == TYPE_ARRAY:
		var arr: Array = raw_value
		if arr.size() == 3 and _is_num(arr[0]) and _is_num(arr[1]) and _is_num(arr[2]):
			if as_int:
				return {"ok": true, "value": Vector3i(int(arr[0]), int(arr[1]), int(arr[2]))}
			return {"ok": true, "value": Vector3(float(arr[0]), float(arr[1]), float(arr[2]))}
		return {"ok": false, "error": "Vector3 array must have 3 numeric elements [x, y, z]"}
	if typeof(raw_value) == TYPE_DICTIONARY:
		var d: Dictionary = raw_value
		if d.has("x") and d.has("y") and d.has("z") and _is_num(d["x"]) and _is_num(d["y"]) and _is_num(d["z"]):
			if as_int:
				return {"ok": true, "value": Vector3i(int(d["x"]), int(d["y"]), int(d["z"]))}
			return {"ok": true, "value": Vector3(float(d["x"]), float(d["y"]), float(d["z"]))}
		return {"ok": false, "error": "Vector3 dict must have numeric 'x', 'y', 'z'"}
	return {"ok": false, "error": "Invalid Vector3 value: %s" % str(raw_value)}


static func _decode_rect2(raw_value: Variant, as_int: bool) -> Dictionary:
	if typeof(raw_value) == TYPE_RECT2:
		return {"ok": true, "value": Rect2i(raw_value) if as_int else raw_value}
	if typeof(raw_value) == TYPE_RECT2I:
		return {"ok": true, "value": raw_value if as_int else Rect2(raw_value)}
	if typeof(raw_value) == TYPE_ARRAY:
		var arr: Array = raw_value
		if arr.size() == 4 and _is_num(arr[0]) and _is_num(arr[1]) and _is_num(arr[2]) and _is_num(arr[3]):
			if as_int:
				return {"ok": true, "value": Rect2i(int(arr[0]), int(arr[1]), int(arr[2]), int(arr[3]))}
			return {"ok": true, "value": Rect2(float(arr[0]), float(arr[1]), float(arr[2]), float(arr[3]))}
		return {"ok": false, "error": "Rect2 array must have 4 numeric elements [x, y, w, h]"}
	if typeof(raw_value) == TYPE_DICTIONARY:
		var d: Dictionary = raw_value
		if d.has("x") and d.has("y") and d.has("w") and d.has("h"):
			if _is_num(d["x"]) and _is_num(d["y"]) and _is_num(d["w"]) and _is_num(d["h"]):
				if as_int:
					return {"ok": true, "value": Rect2i(int(d["x"]), int(d["y"]), int(d["w"]), int(d["h"]))}
				return {"ok": true, "value": Rect2(float(d["x"]), float(d["y"]), float(d["w"]), float(d["h"]))}
		return {"ok": false, "error": "Rect2 dict must have numeric 'x', 'y', 'w', 'h'"}
	return {"ok": false, "error": "Invalid Rect2 value: %s" % str(raw_value)}


static func _decode_color(raw_value: Variant) -> Dictionary:
	if typeof(raw_value) == TYPE_COLOR:
		return {"ok": true, "value": raw_value}
	if typeof(raw_value) == TYPE_STRING:
		var s: String = raw_value
		if Color.html_is_valid(s):
			return {"ok": true, "value": Color.html(s)}
		var sentinel := Color(-1.0, -1.0, -1.0, -1.0)
		var parsed := Color.from_string(s, sentinel)
		if parsed != sentinel:
			return {"ok": true, "value": parsed}
		return {"ok": false, "error": "Invalid Color string: '%s'" % s}
	if typeof(raw_value) == TYPE_ARRAY:
		var arr: Array = raw_value
		if arr.size() == 3 and _is_num(arr[0]) and _is_num(arr[1]) and _is_num(arr[2]):
			return {"ok": true, "value": Color(float(arr[0]), float(arr[1]), float(arr[2]), 1.0)}
		if arr.size() == 4 and _is_num(arr[0]) and _is_num(arr[1]) and _is_num(arr[2]) and _is_num(arr[3]):
			return {"ok": true, "value": Color(float(arr[0]), float(arr[1]), float(arr[2]), float(arr[3]))}
		return {"ok": false, "error": "Color array must have 3 or 4 numeric elements [r, g, b(, a)]"}
	if typeof(raw_value) == TYPE_DICTIONARY:
		var d: Dictionary = raw_value
		if d.has("r") and d.has("g") and d.has("b") and _is_num(d["r"]) and _is_num(d["g"]) and _is_num(d["b"]):
			var a := float(d.get("a", 1.0))
			return {"ok": true, "value": Color(float(d["r"]), float(d["g"]), float(d["b"]), a)}
		return {"ok": false, "error": "Color dict must have numeric 'r', 'g', 'b'"}
	return {"ok": false, "error": "Invalid Color value: %s" % str(raw_value)}
