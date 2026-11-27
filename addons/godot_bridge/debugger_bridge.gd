@tool
extends EditorDebuggerPlugin

## Bridges runtime.* commands between EditorPlugin and RuntimeProbe over
## Godot's native EngineDebugger ("bridge:*") channel.

signal runtime_ready(info: Dictionary)
signal runtime_stopped()
signal runtime_log(level: String, ts_ms: int, msg: String, src: String)

const DEFAULT_TIMEOUT_MS := 10000

var _active_session_id: int = -1
var _runtime_ready: bool = false
var _runtime_info: Dictionary = {}
var _next_req_seq: int = 1
var _pending_requests: Dictionary = {} # req_id -> {respond, session_id, deadline_ms, timeout_ms, cmd}
var _ready_waiters: Array[Dictionary] = [] # [{callback, deadline_ms, timeout_ms}]


func _has_capture(capture: String) -> bool:
	return capture == "bridge"


func _setup_session(session_id: int) -> void:
	var session := get_session(session_id)
	if session == null:
		return
	if not session.started.is_connected(_on_session_started.bind(session_id)):
		session.started.connect(_on_session_started.bind(session_id))
	if not session.stopped.is_connected(_on_session_stopped.bind(session_id)):
		session.stopped.connect(_on_session_stopped.bind(session_id))


func _capture(message: String, data: Array, session_id: int) -> bool:
	match message:
		"bridge:ready":
			var info: Dictionary = {}
			if data.size() > 0 and typeof(data[0]) == TYPE_DICTIONARY:
				info = data[0]
			_active_session_id = session_id
			_runtime_ready = true
			_runtime_info = info
			_resolve_ready_waiters(true, info)
			runtime_ready.emit(info)
			return true
		"bridge:res":
			_handle_bridge_res(data)
			return true
		"bridge:log":
			if data.size() >= 4:
				runtime_log.emit(str(data[0]), int(data[1]), str(data[2]), str(data[3]))
			return true
		_:
			return false


func is_runtime_running() -> bool:
	if _active_session_id < 0 or not _runtime_ready:
		return false
	var session := get_session(_active_session_id)
	return session != null and session.is_active()


func get_runtime_info() -> Dictionary:
	return _runtime_info.duplicate(true)


func send_request(cmd: String, params: Dictionary, respond: Callable, timeout_ms: int = DEFAULT_TIMEOUT_MS) -> void:
	if _active_session_id < 0 or not _runtime_ready:
		respond.call(false, {
			"code": "RUNTIME_NOT_RUNNING",
			"message": "No active runtime debug session.",
		})
		return

	var session := get_session(_active_session_id)
	if session == null or not session.is_active():
		_on_session_stopped(_active_session_id)
		respond.call(false, {
			"code": "RUNTIME_NOT_RUNNING",
			"message": "Runtime debug session is not active.",
		})
		return

	var req_id := "rt_%d" % _next_req_seq
	_next_req_seq += 1

	var effective_timeout := timeout_ms if timeout_ms > 0 else DEFAULT_TIMEOUT_MS
	_pending_requests[req_id] = {
		"respond": respond,
		"session_id": _active_session_id,
		"deadline_ms": Time.get_ticks_msec() + effective_timeout,
		"timeout_ms": effective_timeout,
		"cmd": cmd,
	}

	session.send_message("bridge:req", [req_id, cmd, JSON.stringify(params)])


func wait_for_ready(timeout_ms: int, callback: Callable) -> void:
	if is_runtime_running():
		callback.call(true, _runtime_info.duplicate(true))
		return
	var effective_timeout := timeout_ms if timeout_ms > 0 else 3000
	_ready_waiters.append({
		"callback": callback,
		"deadline_ms": Time.get_ticks_msec() + effective_timeout,
		"timeout_ms": effective_timeout,
	})


func poll(now_ms: int) -> void:
	# Check pending runtime.* requests for timeout
	if not _pending_requests.is_empty():
		var expired_ids: Array[String] = []
		for req_id in _pending_requests.keys():
			var entry: Dictionary = _pending_requests[req_id]
			if now_ms >= int(entry["deadline_ms"]):
				expired_ids.append(req_id)
		for req_id in expired_ids:
			var entry: Dictionary = _pending_requests[req_id]
			_pending_requests.erase(req_id)
			var respond: Callable = entry["respond"]
			respond.call(false, {
				"code": "TIMEOUT",
				"message": "Runtime command '%s' timed out after %d ms" % [entry["cmd"], int(entry["timeout_ms"])],
				"details": {"cmd": entry["cmd"], "timeout_ms": int(entry["timeout_ms"])},
			})

	# Check editor.run bridge:ready waiters for timeout
	if not _ready_waiters.is_empty():
		var remaining: Array[Dictionary] = []
		var expired: Array[Dictionary] = []
		for waiter in _ready_waiters:
			if now_ms >= int(waiter["deadline_ms"]):
				expired.append(waiter)
			else:
				remaining.append(waiter)
		_ready_waiters = remaining
		for waiter in expired:
			var cb: Callable = waiter["callback"]
			cb.call(false, {
				"code": "TIMEOUT",
				"message": "Timed out waiting for bridge:ready after %d ms" % int(waiter["timeout_ms"]),
			})


func clear_all() -> void:
	_reject_all_pending("RUNTIME_NOT_RUNNING", "Editor bridge shutting down.")
	_resolve_ready_waiters(false, {
		"code": "RUNTIME_NOT_RUNNING",
		"message": "Editor bridge shutting down.",
	})
	_active_session_id = -1
	_runtime_ready = false
	_runtime_info = {}


func _on_session_started(session_id: int) -> void:
	_active_session_id = session_id
	_runtime_ready = false
	_runtime_info = {}


func _on_session_stopped(session_id: int) -> void:
	if session_id == _active_session_id:
		_active_session_id = -1
		_runtime_ready = false
		_runtime_info = {}
	_reject_session_pending(session_id, "RUNTIME_NOT_RUNNING", "Runtime debug session stopped.")
	_resolve_ready_waiters(false, {
		"code": "RUNTIME_NOT_RUNNING",
		"message": "Runtime debug session stopped before bridge:ready.",
	})
	runtime_stopped.emit()


func _handle_bridge_res(data: Array) -> void:
	if data.size() < 3:
		return
	var req_id := str(data[0])
	if not _pending_requests.has(req_id):
		return
	var entry: Dictionary = _pending_requests[req_id]
	_pending_requests.erase(req_id)

	var ok := bool(data[1])
	var payload_json := str(data[2])
	var respond: Callable = entry["respond"]

	var parsed: Variant = JSON.parse_string(payload_json)
	if typeof(parsed) != TYPE_DICTIONARY:
		respond.call(false, {
			"code": "INTERNAL_ERROR",
			"message": "Invalid JSON payload in bridge:res",
			"details": {"raw": payload_json},
		})
		return

	respond.call(ok, parsed)


func _reject_session_pending(session_id: int, code: String, message: String) -> void:
	var to_remove: Array[String] = []
	for req_id in _pending_requests.keys():
		var entry: Dictionary = _pending_requests[req_id]
		if int(entry["session_id"]) == session_id:
			to_remove.append(req_id)
	for req_id in to_remove:
		var entry: Dictionary = _pending_requests[req_id]
		_pending_requests.erase(req_id)
		var respond: Callable = entry["respond"]
		respond.call(false, {
			"code": code,
			"message": message,
		})


func _reject_all_pending(code: String, message: String) -> void:
	var entries := _pending_requests.values()
	_pending_requests.clear()
	for entry in entries:
		var respond: Callable = entry["respond"]
		respond.call(false, {
			"code": code,
			"message": message,
		})


func _resolve_ready_waiters(ok: bool, payload: Dictionary) -> void:
	if _ready_waiters.is_empty():
		return
	var waiters := _ready_waiters.duplicate()
	_ready_waiters.clear()
	for waiter in waiters:
		var cb: Callable = waiter["callback"]
		cb.call(ok, payload)
