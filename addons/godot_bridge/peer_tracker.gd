@tool
class_name GodotBridgePeerTracker
extends RefCounted

## Tracks connected MCP WebSocket peers, their hello metadata, and a bounded
## ring buffer of recent bridge commands for the Editor UI.

signal peers_changed()
signal activity_changed()

const MAX_ACTIVITY_ENTRIES := 50
const DEFAULT_CLIENT_NAME := "Unknown MCP Client"

var _next_peer_id: int = 1
var _peers: Dictionary = {} # peer_id: int -> Dictionary
var _ws_to_peer_id: Dictionary = {} # ws_key -> peer_id: int
var _activity_log: Array[Dictionary] = [] # newest first, max MAX_ACTIVITY_ENTRIES


func add_peer(ws: Variant, now_ms: int = -1) -> int:
	var key: Variant = _ws_key(ws)
	if key == null:
		return -1
	if _ws_to_peer_id.has(key):
		return int(_ws_to_peer_id[key])

	var peer_id := _next_peer_id
	_next_peer_id += 1
	var ts := _resolve_now_ms(now_ms)

	_peers[peer_id] = {
		"peer_id": peer_id,
		"ws": ws,
		"client_name": DEFAULT_CLIENT_NAME,
		"client_version": "",
		"proxy_version": "",
		"pid": 0,
		"cwd": "",
		"hello_received": false,
		"connected_at_ms": ts,
		"last_activity_ms": ts,
		"last_command": "",
		"request_count": 0,
	}
	_ws_to_peer_id[key] = peer_id
	peers_changed.emit()
	return peer_id


func remove_peer(ws: Variant) -> bool:
	var key: Variant = _ws_key(ws)
	if key == null or not _ws_to_peer_id.has(key):
		return false

	var peer_id := int(_ws_to_peer_id[key])
	_ws_to_peer_id.erase(key)
	_peers.erase(peer_id)
	peers_changed.emit()
	return true


func get_peer_by_ws(ws: Variant) -> Dictionary:
	var key: Variant = _ws_key(ws)
	if key == null or not _ws_to_peer_id.has(key):
		return {}
	var peer_id := int(_ws_to_peer_id[key])
	if not _peers.has(peer_id):
		return {}
	return (_peers[peer_id] as Dictionary).duplicate(false)


func update_hello(ws: Variant, params: Dictionary, now_ms: int = -1) -> int:
	var key: Variant = _ws_key(ws)
	if key == null:
		return -1

	var ts := _resolve_now_ms(now_ms)
	var peer_id := -1
	if _ws_to_peer_id.has(key):
		peer_id = int(_ws_to_peer_id[key])
	else:
		peer_id = add_peer(ws, ts)
		if peer_id < 0:
			return -1

	var peer: Dictionary = _peers[peer_id]
	var raw_name := str(params.get("client_name", "")).strip_edges()
	peer["client_name"] = raw_name if not raw_name.is_empty() else DEFAULT_CLIENT_NAME
	peer["client_version"] = str(params.get("client_version", ""))
	peer["proxy_version"] = str(params.get("proxy_version", ""))
	peer["pid"] = int(params.get("pid", 0))
	peer["cwd"] = str(params.get("cwd", ""))
	peer["hello_received"] = true
	peer["last_activity_ms"] = ts
	peers_changed.emit()
	return peer_id


func record_activity(
	ws: Variant,
	cmd: String,
	duration_ms: int,
	ok: bool,
	error_code: String = "",
	now_ms: int = -1
) -> void:
	var ts := _resolve_now_ms(now_ms)
	var agent_name := DEFAULT_CLIENT_NAME
	var updated_peer := false

	var key: Variant = _ws_key(ws)
	if key != null and _ws_to_peer_id.has(key):
		var peer_id := int(_ws_to_peer_id[key])
		if _peers.has(peer_id):
			var peer: Dictionary = _peers[peer_id]
			peer["last_activity_ms"] = ts
			peer["last_command"] = cmd
			peer["request_count"] = int(peer["request_count"]) + 1
			agent_name = str(peer.get("client_name", DEFAULT_CLIENT_NAME))
			updated_peer = true

	var entry := {
		"ts_ms": ts,
		"ts_str": Time.get_time_string_from_system(false),
		"agent_name": agent_name,
		"cmd": cmd,
		"duration_ms": maxi(0, duration_ms),
		"ok": ok,
		"error_code": error_code,
	}
	_activity_log.insert(0, entry)
	while _activity_log.size() > MAX_ACTIVITY_ENTRIES:
		_activity_log.pop_back()

	activity_changed.emit()
	if updated_peer:
		peers_changed.emit()


func disconnect_peer(peer_id: int) -> bool:
	if not _peers.has(peer_id):
		return false

	var peer: Dictionary = _peers[peer_id]
	var ws: Variant = peer.get("ws", null)
	var key: Variant = _ws_key(ws)
	if key != null:
		_ws_to_peer_id.erase(key)
	_peers.erase(peer_id)

	_safe_close_ws(ws)
	peers_changed.emit()
	return true


func disconnect_all() -> void:
	if _peers.is_empty():
		return

	var sockets: Array = []
	for peer_id in _peers.keys():
		var peer: Dictionary = _peers[peer_id]
		sockets.append(peer.get("ws", null))

	_peers.clear()
	_ws_to_peer_id.clear()

	for ws in sockets:
		_safe_close_ws(ws)

	peers_changed.emit()


func list_peers() -> Array[Dictionary]:
	var ids: Array = _peers.keys()
	ids.sort()
	var result: Array[Dictionary] = []
	for peer_id in ids:
		result.append((_peers[peer_id] as Dictionary).duplicate(false))
	return result


func get_activity_log() -> Array[Dictionary]:
	var result: Array[Dictionary] = []
	for entry in _activity_log:
		result.append(entry.duplicate(false))
	return result


func clear_activity_log() -> void:
	_activity_log.clear()
	activity_changed.emit()


func peer_count() -> int:
	return _peers.size()


func _resolve_now_ms(now_ms: int) -> int:
	return now_ms if now_ms >= 0 else Time.get_ticks_msec()


func _ws_key(ws: Variant) -> Variant:
	var t := typeof(ws)
	if t == TYPE_NIL:
		return null
	if t == TYPE_OBJECT:
		if not is_instance_valid(ws):
			return null
		return ["obj", (ws as Object).get_instance_id()]
	return ["val", ws]


func _safe_close_ws(ws: Variant) -> void:
	if typeof(ws) != TYPE_OBJECT or not is_instance_valid(ws):
		return
	if ws is WebSocketPeer:
		(ws as WebSocketPeer).close(1000, "Disconnected from Godot Editor")
		return
	var obj := ws as Object
	if not obj.has_method(&"close"):
		return
	for method_info in obj.get_method_list():
		if str(method_info.get("name", "")) == "close":
			var args_arr: Array = method_info.get("args", [])
			if args_arr.size() >= 2:
				obj.call(&"close", 1000, "Disconnected from Godot Editor")
			else:
				obj.call(&"close")
			return
	obj.call(&"close")
