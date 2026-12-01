extends SceneTree

const PeerTrackerScript := preload("res://addons/godot_bridge/peer_tracker.gd")


class MockWs extends RefCounted:
	var closed: bool = false
	var close_code: int = -1
	var close_reason: String = ""

	func close(code: int = 1000, reason: String = "") -> void:
		closed = true
		close_code = code
		close_reason = reason


func _init() -> void:
	var failures: Array[String] = []
	var tracker = PeerTrackerScript.new()

	var signal_counts := {
		"peers_changed": 0,
		"activity_changed": 0,
	}
	tracker.peers_changed.connect(func() -> void:
		signal_counts["peers_changed"] += 1
	)
	tracker.activity_changed.connect(func() -> void:
		signal_counts["activity_changed"] += 1
	)

	# 1. add_peer, peer_count, get_peer_by_ws, fallback before hello
	var ws1 := MockWs.new()
	var id1: int = tracker.add_peer(ws1, 1000)
	if id1 <= 0:
		failures.append("Case 1: expected positive peer_id, got %d" % id1)
	if tracker.peer_count() != 1:
		failures.append("Case 1: expected peer_count == 1, got %d" % tracker.peer_count())
	if signal_counts["peers_changed"] != 1:
		failures.append("Case 1: expected peers_changed == 1, got %d" % signal_counts["peers_changed"])

	var p1: Dictionary = tracker.get_peer_by_ws(ws1)
	if p1.is_empty():
		failures.append("Case 1: get_peer_by_ws returned empty dict")
	else:
		if p1.get("client_name", "") != "Unknown MCP Client":
			failures.append("Case 1: expected fallback client_name 'Unknown MCP Client', got '%s'" % str(p1.get("client_name", "")))
		if bool(p1.get("hello_received", true)) != false:
			failures.append("Case 1: expected hello_received == false before hello")
		if int(p1.get("connected_at_ms", -1)) != 1000:
			failures.append("Case 1: expected connected_at_ms == 1000, got %s" % str(p1.get("connected_at_ms", -1)))

	# Re-adding same ws returns existing peer_id without duplicating
	var id1_dup: int = tracker.add_peer(ws1, 1050)
	if id1_dup != id1 or tracker.peer_count() != 1:
		failures.append("Case 1b: duplicate add_peer should return same id and keep count 1")

	# 2. update_hello sets metadata
	var hello_id: int = tracker.update_hello(ws1, {
		"client_name": "Claude Code",
		"client_version": "1.2.3",
		"proxy_version": "0.1.0",
		"pid": 4242,
		"cwd": "/tmp/my-game",
	}, 1100)
	if hello_id != id1:
		failures.append("Case 2: update_hello returned wrong peer_id %d (expected %d)" % [hello_id, id1])
	p1 = tracker.get_peer_by_ws(ws1)
	if p1.get("client_name", "") != "Claude Code":
		failures.append("Case 2: expected client_name 'Claude Code', got '%s'" % str(p1.get("client_name", "")))
	if p1.get("client_version", "") != "1.2.3":
		failures.append("Case 2: expected client_version '1.2.3', got '%s'" % str(p1.get("client_version", "")))
	if p1.get("proxy_version", "") != "0.1.0":
		failures.append("Case 2: expected proxy_version '0.1.0', got '%s'" % str(p1.get("proxy_version", "")))
	if int(p1.get("pid", 0)) != 4242:
		failures.append("Case 2: expected pid 4242, got %s" % str(p1.get("pid", 0)))
	if p1.get("cwd", "") != "/tmp/my-game":
		failures.append("Case 2: expected cwd '/tmp/my-game', got '%s'" % str(p1.get("cwd", "")))
	if not bool(p1.get("hello_received", false)):
		failures.append("Case 2: expected hello_received == true")

	# Mutating returned peer copy must not alter internal state
	p1["client_name"] = "Tampered"
	if tracker.get_peer_by_ws(ws1).get("client_name", "") != "Claude Code":
		failures.append("Case 2b: get_peer_by_ws leaked mutable internal dict")

	# 3. record_activity increments request_count, updates last_command, caps at 50 entries
	for i in range(60):
		var cmd_name := "editor.cmd_%02d" % i
		var is_ok := (i % 2 == 0)
		var err_code := "" if is_ok else "SOME_ERROR"
		tracker.record_activity(ws1, cmd_name, 5 + i, is_ok, err_code, 2000 + i)

	p1 = tracker.get_peer_by_ws(ws1)
	if int(p1.get("request_count", 0)) != 60:
		failures.append("Case 3: expected request_count == 60, got %s" % str(p1.get("request_count", 0)))
	if p1.get("last_command", "") != "editor.cmd_59":
		failures.append("Case 3: expected last_command == 'editor.cmd_59', got '%s'" % str(p1.get("last_command", "")))
	if int(p1.get("last_activity_ms", 0)) != 2059:
		failures.append("Case 3: expected last_activity_ms == 2059, got %s" % str(p1.get("last_activity_ms", 0)))

	var log_entries: Array[Dictionary] = tracker.get_activity_log()
	if log_entries.size() != 50:
		failures.append("Case 3: expected activity log capped at 50, got %d" % log_entries.size())
	else:
		var newest: Dictionary = log_entries[0]
		var oldest: Dictionary = log_entries[49]
		if newest.get("cmd", "") != "editor.cmd_59":
			failures.append("Case 3: expected newest entry 'editor.cmd_59', got '%s'" % str(newest.get("cmd", "")))
		if newest.get("agent_name", "") != "Claude Code":
			failures.append("Case 3: expected agent_name 'Claude Code', got '%s'" % str(newest.get("agent_name", "")))
		if bool(newest.get("ok", true)) != false or newest.get("error_code", "") != "SOME_ERROR":
			failures.append("Case 3: expected newest entry ok=false, error_code='SOME_ERROR'")
		if oldest.get("cmd", "") != "editor.cmd_10":
			failures.append("Case 3: expected oldest retained entry 'editor.cmd_10', got '%s'" % str(oldest.get("cmd", "")))

	if signal_counts["activity_changed"] != 60:
		failures.append("Case 3: expected activity_changed == 60, got %d" % signal_counts["activity_changed"])

	# 4. clear_activity_log
	tracker.clear_activity_log()
	if not tracker.get_activity_log().is_empty():
		failures.append("Case 4: expected activity log empty after clear")
	if signal_counts["activity_changed"] != 61:
		failures.append("Case 4: expected activity_changed == 61 after clear, got %d" % signal_counts["activity_changed"])

	# 5. disconnect_peer and remove_peer + signals
	var ws2 := MockWs.new()
	var id2: int = tracker.add_peer(ws2, 3000)
	if tracker.peer_count() != 2:
		failures.append("Case 5: expected peer_count == 2, got %d" % tracker.peer_count())

	var before_peers_sig: int = signal_counts["peers_changed"]
	if not tracker.disconnect_peer(id1):
		failures.append("Case 5: disconnect_peer(id1) returned false")
	if not ws1.closed or ws1.close_code != 1000:
		failures.append("Case 5: expected ws1.close(1000, ...) to be called")
	if tracker.peer_count() != 1:
		failures.append("Case 5: expected peer_count == 1 after disconnect_peer, got %d" % tracker.peer_count())
	if signal_counts["peers_changed"] != before_peers_sig + 1:
		failures.append("Case 5: expected peers_changed to emit on disconnect_peer")
	if tracker.disconnect_peer(99999):
		failures.append("Case 5: disconnect_peer for missing id should return false")

	before_peers_sig = signal_counts["peers_changed"]
	if not tracker.remove_peer(ws2):
		failures.append("Case 5: remove_peer(ws2) returned false")
	if tracker.peer_count() != 0:
		failures.append("Case 5: expected peer_count == 0 after remove_peer, got %d" % tracker.peer_count())
	if signal_counts["peers_changed"] != before_peers_sig + 1:
		failures.append("Case 5: expected peers_changed to emit on remove_peer")
	if tracker.remove_peer(ws2):
		failures.append("Case 5: removing already-removed peer should return false")

	# 6. disconnect_all
	var ws3 := MockWs.new()
	var ws4 := RefCounted.new() # plain RefCounted without close()
	tracker.add_peer(ws3, 4000)
	tracker.add_peer(ws4, 4001)
	if tracker.list_peers().size() != 2:
		failures.append("Case 6: expected list_peers().size() == 2")
	tracker.disconnect_all()
	if tracker.peer_count() != 0 or not ws3.closed:
		failures.append("Case 6: disconnect_all failed to clear peers and close sockets")

	if failures.is_empty():
		print("PASS: test_peer_tracker (all cases passed)")
		quit(0)
	else:
		for f in failures:
			printerr("FAIL: %s" % f)
		quit(1)
