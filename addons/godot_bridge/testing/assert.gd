extends RefCounted
## Assertions for godot_run_tests. Use via preload (no class_name).
## Failures are recorded without aborting the test; the first one defines message/line.

const SELF_PATH := "res://addons/godot_bridge/testing/assert.gd"

static var failures: Array = []
static var capture: RefCounted = null


static func reset() -> void:
	failures = []


static func first_failure() -> Dictionary:
	return failures[0] if not failures.is_empty() else {}


static func _fail(message: String) -> void:
	var file := ""
	var line := 0
	for frame in get_stack():
		var src := str(frame.get("source", ""))
		if src != SELF_PATH:
			file = src
			line = int(frame.get("line", 0))
			break
	failures.append({"message": message, "file": file, "line": line})


static func _msg(default_msg: String, msg: String) -> String:
	return default_msg if msg.is_empty() else "%s (%s)" % [msg, default_msg]


static func eq(a: Variant, b: Variant, msg: String = "") -> bool:
	var ok: bool = false
	if a == null or b == null:
		ok = a == null and b == null
	elif typeof(a) == typeof(b):
		ok = a == b
	elif (typeof(a) in [TYPE_INT, TYPE_FLOAT]) and (typeof(b) in [TYPE_INT, TYPE_FLOAT]):
		ok = a == b
	if not ok:
		_fail(_msg("expected %s, got %s" % [var_to_str(b), var_to_str(a)], msg))
	return ok


static func approx(a: Variant, b: Variant, eps: float = 1e-5, msg: String = "") -> bool:
	var ok: bool = false
	if typeof(a) in [TYPE_INT, TYPE_FLOAT] and typeof(b) in [TYPE_INT, TYPE_FLOAT]:
		ok = absf(float(a) - float(b)) <= eps
	elif typeof(a) == typeof(b) and a.has_method(&"is_equal_approx"):
		ok = a.is_equal_approx(b)
	if not ok:
		_fail(_msg("expected ~%s (eps %s), got %s" % [var_to_str(b), eps, var_to_str(a)], msg))
	return ok


static func is_true(v: Variant, msg: String = "") -> bool:
	var ok: bool = typeof(v) == TYPE_BOOL and v
	if not ok:
		_fail(_msg("expected true, got %s" % var_to_str(v), msg))
	return ok


static func not_null(v: Variant, msg: String = "") -> bool:
	var ok: bool = v != null
	if not ok:
		_fail(_msg("expected non-null value", msg))
	return ok


static func no_errors(msg: String = "") -> bool:
	if capture == null:
		return true
	var errs: Array = capture.peek_errors()
	if errs.is_empty():
		return true
	_fail(_msg("engine errors so far: %s" % str(errs[0].get("message", "")), msg))
	return false
