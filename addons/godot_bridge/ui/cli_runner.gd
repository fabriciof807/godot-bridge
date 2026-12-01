@tool
extends RefCounted

## Discovers the godot-bridge-mcp binary and runs CLI subcommands
## asynchronously on worker Threads so the Godot Editor UI never stalls.

const BIN_NAME_UNIX := "godot-bridge-mcp"
const BIN_NAME_WIN := "godot-bridge-mcp.exe"
const CARGO_GIT_URL := "https://github.com/fabriciof807/godot-bridge"

var _active_tasks: Array[Dictionary] = []
var _shutting_down: bool = false


func shutdown() -> void:
	_shutting_down = true
	var tasks := _active_tasks.duplicate()
	for task in tasks:
		var thread: Thread = task.get("thread", null)
		if thread != null and thread.is_started():
			thread.wait_to_finish()
	_active_tasks.clear()


func poll_cleanup() -> void:
	# Threads are joined in _on_thread_finished via call_deferred;
	# this helper remains available for explicit synchronous cleanup if needed.
	pass


func discover_binary(custom_path: String = "", project_dir: String = "") -> String:
	var custom := _expand_home(custom_path.strip_edges())
	if not custom.is_empty() and FileAccess.file_exists(custom):
		return custom

	var exe_name := _binary_filename()
	var from_path := _find_in_path(exe_name)
	if not from_path.is_empty():
		return from_path

	var candidates: Array[String] = []
	var home := _get_home_dir()
	if not home.is_empty():
		candidates.append(home.path_join(".cargo/bin").path_join(exe_name))
		if not _is_windows():
			candidates.append(home.path_join(".local/bin").path_join(exe_name))

	if not _is_windows():
		candidates.append("/usr/local/bin".path_join(exe_name))
		candidates.append("/opt/homebrew/bin".path_join(exe_name))

	var start_dir := project_dir.strip_edges()
	if start_dir.is_empty():
		start_dir = ProjectSettings.globalize_path("res://")

	if not start_dir.is_empty():
		var cur := start_dir.simplify_path()
		if cur.length() > 1 and cur.ends_with("/"):
			cur = cur.substr(0, cur.length() - 1)
		for _depth in range(5):
			if cur.is_empty():
				break
			candidates.append(cur.path_join("server/target/release").path_join(exe_name))
			candidates.append(cur.path_join("server/target/debug").path_join(exe_name))
			var parent := cur.get_base_dir()
			if parent == cur or parent.is_empty():
				break
			cur = parent

	for candidate in candidates:
		if FileAccess.file_exists(candidate):
			return candidate

	return ""


func find_cargo() -> String:
	var cargo_name := "cargo.exe" if _is_windows() else "cargo"
	var from_path := _find_in_path(cargo_name)
	if not from_path.is_empty():
		return from_path

	var candidates: Array[String] = []
	var home := _get_home_dir()
	if not home.is_empty():
		candidates.append(home.path_join(".cargo/bin").path_join(cargo_name))
	if not _is_windows():
		candidates.append("/usr/local/bin/cargo")
		candidates.append("/opt/homebrew/bin/cargo")

	for candidate in candidates:
		if FileAccess.file_exists(candidate):
			return candidate

	return ""


func run_version(binary: String, callback: Callable) -> void:
	_run_async(binary, ["--version"], callback)


func run_detect_agents(binary: String, project_dir: String, callback: Callable) -> void:
	var args: Array[String] = ["agents", "detect"]
	if not project_dir.is_empty():
		args.append("--project")
		args.append(project_dir)
	args.append("--json")
	_run_async(binary, args, callback)


func run_install_agent(
	binary: String,
	client_id: String,
	project_dir: String,
	scope: String,
	port: int,
	callback: Callable
) -> void:
	var args: Array[String] = ["mcp-config", client_id]
	var write_target := project_dir if not project_dir.is_empty() else ("." if scope == "global" else "")
	if not write_target.is_empty():
		args.append("--write")
		args.append(write_target)
	if not scope.is_empty():
		args.append("--scope")
		args.append(scope)
	args.append("--port")
	args.append(str(port))
	_run_async(binary, args, callback)


func run_remove_agent(
	binary: String,
	client_id: String,
	project_dir: String,
	scope: String,
	callback: Callable
) -> void:
	var args: Array[String] = ["mcp-config", client_id]
	var write_target := project_dir if not project_dir.is_empty() else ("." if scope == "global" else "")
	if not write_target.is_empty():
		args.append("--write")
		args.append(write_target)
	if not scope.is_empty():
		args.append("--scope")
		args.append(scope)
	args.append("--remove")
	_run_async(binary, args, callback)


func run_mcp_config_snippet(
	binary: String,
	client_id: String,
	scope: String,
	port: int,
	callback: Callable
) -> void:
	var args: Array[String] = ["mcp-config", client_id]
	if not scope.is_empty():
		args.append("--scope")
		args.append(scope)
	args.append("--port")
	args.append(str(port))
	_run_async(binary, args, callback)


func run_doctor(binary: String, ws_url: String, callback: Callable) -> void:
	var args: Array[String] = ["doctor", "--url", ws_url, "--json"]
	_run_async(binary, args, callback)


func run_cargo_install(cargo_bin: String, callback: Callable) -> void:
	var args: Array[String] = ["install", "--git", CARGO_GIT_URL, "godot-bridge-mcp"]
	_run_async(cargo_bin, args, callback)


func _run_async(bin: String, args: Array[String], callback: Callable) -> void:
	if _shutting_down:
		return
	if bin.strip_edges().is_empty():
		if callback.is_valid():
			callback.call(-1, "Binary path is empty.", null)
		return

	var thread := Thread.new()
	var task := {"thread": thread}
	_active_tasks.append(task)
	var packed := PackedStringArray(args)
	var start_err := thread.start(_thread_worker.bind(bin, packed, callback, task))
	if start_err != OK:
		_active_tasks.erase(task)
		if callback.is_valid():
			callback.call(-1, "Failed to start worker thread (error %d)." % start_err, null)


func _thread_worker(bin: String, args: PackedStringArray, callback: Callable, task: Dictionary) -> void:
	var output: Array = []
	var exit_code := OS.execute(bin, args, output, true, false)
	var parts := PackedStringArray()
	for chunk in output:
		parts.append(str(chunk))
	var stdout_text := "\n".join(parts)
	var parsed: Variant = _try_parse_json(stdout_text)
	call_deferred("_on_thread_finished", task, callback, exit_code, stdout_text, parsed)


func _on_thread_finished(
	task: Dictionary,
	callback: Callable,
	exit_code: int,
	stdout_text: String,
	parsed_json: Variant
) -> void:
	var thread: Thread = task.get("thread", null)
	if thread != null and thread.is_started():
		thread.wait_to_finish()
	_active_tasks.erase(task)

	if _shutting_down:
		return
	if callback.is_valid():
		callback.call(exit_code, stdout_text, parsed_json)


func _try_parse_json(text: String) -> Variant:
	var trimmed := text.strip_edges()
	if trimmed.is_empty():
		return null
	if trimmed.begins_with("{") or trimmed.begins_with("["):
		var parser := JSON.new()
		if parser.parse(trimmed) == OK:
			return parser.data
	# Fallback: try parsing the last JSON-looking line if stderr prefixes were merged.
	var lines := trimmed.split("\n")
	for i in range(lines.size() - 1, -1, -1):
		var line := lines[i].strip_edges()
		if line.begins_with("{") or line.begins_with("["):
			var parser := JSON.new()
			if parser.parse(line) == OK:
				return parser.data
	return null


func _find_in_path(exe_name: String) -> String:
	var lookup_cmd := "where" if _is_windows() else "which"
	var output: Array = []
	var code := OS.execute(lookup_cmd, [exe_name], output, false, false)
	if code != 0 or output.is_empty():
		return ""
	var raw := str(output[0]).strip_edges()
	for line in raw.split("\n"):
		var candidate := line.strip_edges()
		if not candidate.is_empty() and FileAccess.file_exists(candidate):
			return candidate
	return ""


func _binary_filename() -> String:
	return BIN_NAME_WIN if _is_windows() else BIN_NAME_UNIX


func _is_windows() -> bool:
	return OS.get_name() == "Windows"


func _get_home_dir() -> String:
	if _is_windows():
		var profile := OS.get_environment("USERPROFILE")
		if not profile.is_empty():
			return profile
	return OS.get_environment("HOME")


func _expand_home(path: String) -> String:
	if path == "~":
		return _get_home_dir()
	if path.begins_with("~/") or path.begins_with("~\\"):
		var home := _get_home_dir()
		if not home.is_empty():
			return home.path_join(path.substr(2))
	return path
