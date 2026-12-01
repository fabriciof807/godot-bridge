@tool
extends VBoxContainer

## Pure GDScript Editor bottom panel for Godot Bridge:
## server controls, connected MCP agents, one-click client installation,
## activity ring-buffer log, and quick developer reference.

const CLIRunnerScript := preload("res://addons/godot_bridge/ui/cli_runner.gd")
const CARGO_INSTALL_CMD := "cargo install --git https://github.com/fabriciof807/godot-bridge godot-bridge-mcp"
const AUTO_CONNECT_WATCH_MS := 10000

var _plugin = null
var _peer_tracker = null
var _debugger_bridge = null
var _cli_runner = CLIRunnerScript.new()

var _ui_built: bool = false
var _updating_controls: bool = false
var _refresh_accum: float = 0.0

var _binary_path: String = ""
var _binary_version: String = ""
var _detected_agents: Array[Dictionary] = []
var _busy_install: bool = false
var _busy_cargo: bool = false

# Auto-connect watch after "Instalar e Conectar"
var _pending_connect_agent_id: String = ""
var _pending_connect_agent_name: String = ""
var _pending_connect_hint: String = ""
var _pending_connect_deadline_ms: int = 0
var _pending_connect_baseline_ids: Dictionary = {}

# Header controls
var _status_label: Label = null
var _endpoint_label: Label = null
var _copy_url_btn: Button = null
var _port_spin: SpinBox = null
var _toggle_server_btn: Button = null
var _restart_server_btn: Button = null

# Tabs
var _tabs: TabContainer = null

# Tab 1: Status & Conectados
var _summary_bin_val: Label = null
var _summary_probe_val: Label = null
var _summary_editor_val: Label = null
var _peers_empty_label: Label = null
var _peers_list: VBoxContainer = null

# Tab 2: Agentes & Instalar
var _agents_bin_label: Label = null
var _rescan_bin_btn: Button = null
var _locate_bin_btn: Button = null
var _copy_cargo_btn: Button = null
var _install_cargo_btn: Button = null
var _scope_option: OptionButton = null
var _refresh_agents_btn: Button = null
var _feedback_panel: PanelContainer = null
var _feedback_label: Label = null
var _agents_empty_label: Label = null
var _agents_list: VBoxContainer = null

# Tab 3: Atividade & Guia
var _activity_clear_btn: Button = null
var _activity_empty_label: Label = null
var _activity_list: VBoxContainer = null
var _guide_toggle_btn: Button = null
var _guide_body: VBoxContainer = null
var _copy_generic_mcp_btn: Button = null


func setup(plugin) -> void:
	_plugin = plugin
	_ensure_ui()
	_connect_plugin_signals()
	_refresh_binary_and_agents()
	_refresh_all()


func shutdown() -> void:
	_pending_connect_agent_id = ""
	_disconnect_plugin_signals()
	if _cli_runner != null:
		_cli_runner.shutdown()


func _ready() -> void:
	_ensure_ui()
	_refresh_all()


func _process(delta: float) -> void:
	if not visible:
		return

	_refresh_accum += delta
	if _refresh_accum >= 1.0:
		_refresh_accum = 0.0
		_refresh_summary()
		_refresh_peers()

	if not _pending_connect_agent_id.is_empty():
		var now_ms := Time.get_ticks_msec()
		if now_ms >= _pending_connect_deadline_ms:
			var hint := _pending_connect_hint
			var agent_name := _pending_connect_agent_name
			_clear_pending_connect()
			if hint.is_empty():
				_set_feedback(
					"Configuração salva para %s. Inicie ou reinicie o cliente MCP para conectar." % agent_name,
					"warning"
				)
			else:
				_set_feedback(
					"Configurado para %s, mas nenhum cliente conectou em 10s. %s" % [agent_name, hint],
					"warning"
				)


func _ensure_ui() -> void:
	if _ui_built:
		return
	_ui_built = true
	custom_minimum_size = Vector2(0, 240)
	size_flags_horizontal = Control.SIZE_EXPAND_FILL
	size_flags_vertical = Control.SIZE_EXPAND_FILL
	add_theme_constant_override("separation", 6)

	_build_header()

	_tabs = TabContainer.new()
	_tabs.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_tabs.size_flags_vertical = Control.SIZE_EXPAND_FILL
	add_child(_tabs)

	_build_tab_status()
	_build_tab_agents()
	_build_tab_activity_and_guide()


func _build_header() -> void:
	var header := HBoxContainer.new()
	header.add_theme_constant_override("separation", 8)
	add_child(header)

	_status_label = Label.new()
	_status_label.text = "○ Bridge Parada"
	header.add_child(_status_label)

	var sep1 := VSeparator.new()
	header.add_child(sep1)

	_endpoint_label = Label.new()
	_endpoint_label.text = "ws://127.0.0.1:6080"
	header.add_child(_endpoint_label)

	_copy_url_btn = Button.new()
	_copy_url_btn.text = "Copiar URL"
	_copy_url_btn.pressed.connect(_on_copy_url_pressed)
	header.add_child(_copy_url_btn)

	var spacer := Control.new()
	spacer.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	header.add_child(spacer)

	var port_lbl := Label.new()
	port_lbl.text = "Porta:"
	header.add_child(port_lbl)

	_port_spin = SpinBox.new()
	_port_spin.min_value = 1024
	_port_spin.max_value = 65535
	_port_spin.step = 1
	_port_spin.rounded = true
	_port_spin.value = 6080
	_port_spin.custom_minimum_size = Vector2(92, 0)
	_port_spin.value_changed.connect(_on_port_changed)
	header.add_child(_port_spin)

	_toggle_server_btn = Button.new()
	_toggle_server_btn.text = "Iniciar"
	_toggle_server_btn.pressed.connect(_on_toggle_server_pressed)
	header.add_child(_toggle_server_btn)

	_restart_server_btn = Button.new()
	_restart_server_btn.text = "Reiniciar"
	_restart_server_btn.pressed.connect(_on_restart_server_pressed)
	header.add_child(_restart_server_btn)


func _build_tab_status() -> void:
	var tab := VBoxContainer.new()
	tab.name = "StatusTab"
	tab.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	tab.size_flags_vertical = Control.SIZE_EXPAND_FILL
	tab.add_theme_constant_override("separation", 8)
	_tabs.add_child(tab)
	_tabs.set_tab_title(0, "Status & Conectados (0)")

	var card := PanelContainer.new()
	card.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	tab.add_child(card)

	var grid := GridContainer.new()
	grid.columns = 2
	grid.add_theme_constant_override("h_separation", 12)
	grid.add_theme_constant_override("v_separation", 4)
	grid.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	card.add_child(grid)

	var k1 := Label.new()
	k1.text = "Binário CLI:"
	grid.add_child(k1)
	_summary_bin_val = Label.new()
	_summary_bin_val.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_summary_bin_val.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	grid.add_child(_summary_bin_val)

	var k2 := Label.new()
	k2.text = "Runtime Probe:"
	grid.add_child(k2)
	_summary_probe_val = Label.new()
	_summary_probe_val.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_summary_probe_val.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	grid.add_child(_summary_probe_val)

	var k3 := Label.new()
	k3.text = "Editor:"
	grid.add_child(k3)
	_summary_editor_val = Label.new()
	_summary_editor_val.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_summary_editor_val.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	grid.add_child(_summary_editor_val)

	var section_lbl := Label.new()
	section_lbl.text = "Agentes Conectados"
	tab.add_child(section_lbl)

	var scroll := ScrollContainer.new()
	scroll.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	tab.add_child(scroll)

	var scroll_inner := VBoxContainer.new()
	scroll_inner.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	scroll_inner.add_theme_constant_override("separation", 6)
	scroll.add_child(scroll_inner)

	_peers_empty_label = Label.new()
	_peers_empty_label.text = "Nenhum agente conectado. Configure um agente na aba 'Agentes & Instalar' ou inicie um agente já configurado."
	_peers_empty_label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	scroll_inner.add_child(_peers_empty_label)

	_peers_list = VBoxContainer.new()
	_peers_list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_peers_list.add_theme_constant_override("separation", 6)
	scroll_inner.add_child(_peers_list)


func _build_tab_agents() -> void:
	var tab := VBoxContainer.new()
	tab.name = "AgentsTab"
	tab.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	tab.size_flags_vertical = Control.SIZE_EXPAND_FILL
	tab.add_theme_constant_override("separation", 6)
	_tabs.add_child(tab)
	_tabs.set_tab_title(1, "Agentes & Instalar")

	var bin_bar := HBoxContainer.new()
	bin_bar.add_theme_constant_override("separation", 6)
	tab.add_child(bin_bar)

	var bin_prefix := Label.new()
	bin_prefix.text = "Binário:"
	bin_bar.add_child(bin_prefix)

	_agents_bin_label = Label.new()
	_agents_bin_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_agents_bin_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	bin_bar.add_child(_agents_bin_label)

	_rescan_bin_btn = Button.new()
	_rescan_bin_btn.text = "Reescanear"
	_rescan_bin_btn.pressed.connect(_refresh_binary_and_agents)
	bin_bar.add_child(_rescan_bin_btn)

	_locate_bin_btn = Button.new()
	_locate_bin_btn.text = "Localizar..."
	_locate_bin_btn.pressed.connect(_on_locate_binary_pressed)
	bin_bar.add_child(_locate_bin_btn)

	_copy_cargo_btn = Button.new()
	_copy_cargo_btn.text = "Copiar cargo install"
	_copy_cargo_btn.pressed.connect(_on_copy_cargo_pressed)
	bin_bar.add_child(_copy_cargo_btn)

	_install_cargo_btn = Button.new()
	_install_cargo_btn.text = "Instalar via Cargo"
	_install_cargo_btn.pressed.connect(_on_install_cargo_pressed)
	bin_bar.add_child(_install_cargo_btn)

	var scope_bar := HBoxContainer.new()
	scope_bar.add_theme_constant_override("separation", 8)
	tab.add_child(scope_bar)

	var scope_lbl := Label.new()
	scope_lbl.text = "Escopo:"
	scope_bar.add_child(scope_lbl)

	_scope_option = OptionButton.new()
	_scope_option.add_item("Projeto atual", 0)
	_scope_option.add_item("Global (usuário)", 1)
	_scope_option.item_selected.connect(_on_scope_selected)
	scope_bar.add_child(_scope_option)

	_refresh_agents_btn = Button.new()
	_refresh_agents_btn.text = "Atualizar"
	_refresh_agents_btn.pressed.connect(_detect_agents)
	scope_bar.add_child(_refresh_agents_btn)

	_feedback_panel = PanelContainer.new()
	_feedback_panel.visible = false
	_feedback_panel.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	tab.add_child(_feedback_panel)

	_feedback_label = Label.new()
	_feedback_label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_feedback_panel.add_child(_feedback_label)

	var scroll := ScrollContainer.new()
	scroll.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	tab.add_child(scroll)

	var inner := VBoxContainer.new()
	inner.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	inner.add_theme_constant_override("separation", 6)
	scroll.add_child(inner)

	_agents_empty_label = Label.new()
	_agents_empty_label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	inner.add_child(_agents_empty_label)

	_agents_list = VBoxContainer.new()
	_agents_list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_agents_list.add_theme_constant_override("separation", 6)
	inner.add_child(_agents_list)


func _build_tab_activity_and_guide() -> void:
	var tab := VBoxContainer.new()
	tab.name = "ActivityTab"
	tab.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	tab.size_flags_vertical = Control.SIZE_EXPAND_FILL
	tab.add_theme_constant_override("separation", 6)
	_tabs.add_child(tab)
	_tabs.set_tab_title(2, "Atividade & Guia")

	var top_bar := HBoxContainer.new()
	top_bar.add_theme_constant_override("separation", 8)
	tab.add_child(top_bar)

	var title_lbl := Label.new()
	title_lbl.text = "Últimos comandos (máx. 50)"
	title_lbl.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	top_bar.add_child(title_lbl)

	_activity_clear_btn = Button.new()
	_activity_clear_btn.text = "Limpar"
	_activity_clear_btn.pressed.connect(_on_clear_activity_pressed)
	top_bar.add_child(_activity_clear_btn)

	var scroll := ScrollContainer.new()
	scroll.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	tab.add_child(scroll)

	var inner := VBoxContainer.new()
	inner.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	inner.add_theme_constant_override("separation", 4)
	scroll.add_child(inner)

	_activity_empty_label = Label.new()
	_activity_empty_label.text = "Nenhuma chamada MCP registrada ainda."
	inner.add_child(_activity_empty_label)

	_activity_list = VBoxContainer.new()
	_activity_list.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_activity_list.add_theme_constant_override("separation", 3)
	inner.add_child(_activity_list)

	var guide_panel := PanelContainer.new()
	guide_panel.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	tab.add_child(guide_panel)

	var guide_box := VBoxContainer.new()
	guide_box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	guide_box.add_theme_constant_override("separation", 4)
	guide_panel.add_child(guide_box)

	var guide_header := HBoxContainer.new()
	guide_box.add_child(guide_header)

	_guide_toggle_btn = Button.new()
	_guide_toggle_btn.text = "▶ Guia Rápido do Desenvolvedor (11 ferramentas MCP & env vars)"
	_guide_toggle_btn.flat = true
	_guide_toggle_btn.alignment = HORIZONTAL_ALIGNMENT_LEFT
	_guide_toggle_btn.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_guide_toggle_btn.pressed.connect(_on_toggle_guide_pressed)
	guide_header.add_child(_guide_toggle_btn)

	_copy_generic_mcp_btn = Button.new()
	_copy_generic_mcp_btn.text = "Copiar JSON MCP Genérico"
	_copy_generic_mcp_btn.pressed.connect(_on_copy_generic_mcp_pressed)
	guide_header.add_child(_copy_generic_mcp_btn)

	_guide_body = VBoxContainer.new()
	_guide_body.visible = false
	_guide_body.add_theme_constant_override("separation", 3)
	guide_box.add_child(_guide_body)

	var tools_lbl := Label.new()
	tools_lbl.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	tools_lbl.text = (
		"Ferramentas Editor (6): godot_status, editor_scene_tree, editor_mutate_scene, "
		+ "editor_scene_file, editor_run, editor_eval\n"
		+ "Ferramentas Runtime (5): runtime_ui_tree, runtime_screenshot, runtime_input, "
		+ "runtime_eval, runtime_logs\n"
		+ "Variáveis de ambiente: GODOT_BRIDGE_URL, GODOT_BRIDGE_HOST, "
		+ "GODOT_BRIDGE_PORT, GODOT_BRIDGE_TIMEOUT_MS"
	)
	_guide_body.add_child(tools_lbl)


func _connect_plugin_signals() -> void:
	if _plugin == null:
		return
	if _plugin.has_signal(&"server_state_changed") and not _plugin.server_state_changed.is_connected(_on_server_state_changed):
		_plugin.server_state_changed.connect(_on_server_state_changed)

	_peer_tracker = _plugin.get_peer_tracker() if _plugin.has_method(&"get_peer_tracker") else null
	if _peer_tracker != null:
		if not _peer_tracker.peers_changed.is_connected(_on_peers_changed):
			_peer_tracker.peers_changed.connect(_on_peers_changed)
		if not _peer_tracker.activity_changed.is_connected(_on_activity_changed):
			_peer_tracker.activity_changed.connect(_on_activity_changed)

	_debugger_bridge = _plugin.get_debugger_bridge() if _plugin.has_method(&"get_debugger_bridge") else null
	if _debugger_bridge != null:
		if _debugger_bridge.has_signal(&"runtime_ready") and not _debugger_bridge.runtime_ready.is_connected(_on_runtime_changed):
			_debugger_bridge.runtime_ready.connect(_on_runtime_changed)
		if _debugger_bridge.has_signal(&"runtime_stopped") and not _debugger_bridge.runtime_stopped.is_connected(_on_runtime_stopped):
			_debugger_bridge.runtime_stopped.connect(_on_runtime_stopped)


func _disconnect_plugin_signals() -> void:
	if _plugin != null and _plugin.has_signal(&"server_state_changed"):
		if _plugin.server_state_changed.is_connected(_on_server_state_changed):
			_plugin.server_state_changed.disconnect(_on_server_state_changed)

	if _peer_tracker != null:
		if _peer_tracker.peers_changed.is_connected(_on_peers_changed):
			_peer_tracker.peers_changed.disconnect(_on_peers_changed)
		if _peer_tracker.activity_changed.is_connected(_on_activity_changed):
			_peer_tracker.activity_changed.disconnect(_on_activity_changed)

	if _debugger_bridge != null:
		if _debugger_bridge.has_signal(&"runtime_ready") and _debugger_bridge.runtime_ready.is_connected(_on_runtime_changed):
			_debugger_bridge.runtime_ready.disconnect(_on_runtime_changed)
		if _debugger_bridge.has_signal(&"runtime_stopped") and _debugger_bridge.runtime_stopped.is_connected(_on_runtime_stopped):
			_debugger_bridge.runtime_stopped.disconnect(_on_runtime_stopped)

	_peer_tracker = null
	_debugger_bridge = null


func _refresh_all() -> void:
	if not _ui_built:
		return
	_refresh_header()
	_refresh_summary()
	_refresh_peers()
	_refresh_agents_ui()
	_refresh_activity()


func _refresh_header() -> void:
	if _plugin == null:
		return
	var status: Dictionary = _plugin.get_server_status()
	var state := str(status.get("state", "stopped"))
	var port := int(status.get("port", 6080))
	var url := str(status.get("url", "ws://127.0.0.1:%d" % port))
	var err_code := int(status.get("error_code", OK))

	_updating_controls = true
	if _port_spin != null:
		_port_spin.value = port
	_updating_controls = false

	if _endpoint_label != null:
		_endpoint_label.text = url

	match state:
		"listening":
			_status_label.text = "● Bridge Online"
			_status_label.add_theme_color_override("font_color", _editor_color(&"success_color", Color(0.45, 0.85, 0.45)))
			_toggle_server_btn.text = "Parar"
		"error":
			_status_label.text = "! Erro na Porta (%d)" % err_code
			_status_label.add_theme_color_override("font_color", _editor_color(&"error_color", Color(0.95, 0.4, 0.4)))
			_toggle_server_btn.text = "Iniciar"
		_:
			_status_label.text = "○ Bridge Parada"
			_status_label.add_theme_color_override("font_color", _editor_color(&"warning_color", Color(0.95, 0.78, 0.35)))
			_toggle_server_btn.text = "Iniciar"


func _refresh_summary() -> void:
	if _summary_bin_val != null:
		if _binary_path.is_empty():
			_summary_bin_val.text = "Não encontrado"
			_summary_bin_val.add_theme_color_override("font_color", _editor_color(&"warning_color", Color(0.95, 0.78, 0.35)))
		else:
			var ver_suffix := " (%s)" % _binary_version if not _binary_version.is_empty() else ""
			_summary_bin_val.text = _binary_path + ver_suffix
			_summary_bin_val.remove_theme_color_override("font_color")

	if _summary_probe_val != null:
		var has_autoload := ProjectSettings.has_setting("autoload/GodotBridgeProbe")
		var running: bool = _debugger_bridge != null and bool(_debugger_bridge.is_runtime_running())
		if running:
			var info: Dictionary = _debugger_bridge.get_runtime_info()
			var scene_str := str(info.get("scene", ""))
			var vp: Variant = info.get("viewport", [])
			var pid := int(info.get("pid", 0))
			var vp_str := ""
			if vp is Array and (vp as Array).size() >= 2:
				vp_str = "%dx%d" % [int(vp[0]), int(vp[1])]
			_summary_probe_val.text = "Running | Cena: %s | Viewport: %s | PID: %d" % [
				scene_str if not scene_str.is_empty() else "(sem arquivo)",
				vp_str if not vp_str.is_empty() else "?",
				pid,
			]
			_summary_probe_val.add_theme_color_override("font_color", _editor_color(&"success_color", Color(0.45, 0.85, 0.45)))
		else:
			var probe_tag := "Autoload ativo" if has_autoload else "Autoload ausente"
			_summary_probe_val.text = "Stopped (%s) — Pressione F5 ou peça ao agente para chamar editor_run" % probe_tag
			_summary_probe_val.remove_theme_color_override("font_color")

	if _summary_editor_val != null:
		var ver := Engine.get_version_info()
		var ver_str := "%d.%d.%d" % [int(ver["major"]), int(ver["minor"]), int(ver["patch"])]
		var proj_name := str(ProjectSettings.get_setting("application/config/name", ""))
		var scene_name := "(nenhuma)"
		var dirty_str := ""
		if Engine.is_editor_hint():
			var root := EditorInterface.get_edited_scene_root()
			if root != null:
				scene_name = root.scene_file_path if not root.scene_file_path.is_empty() else str(root.name)
				if _plugin != null and _plugin.has_method(&"get_undo_redo"):
					var ur = _plugin.get_undo_redo()
					if ur != null and ur.has_method(&"is_history_id_unsaved"):
						var hist_id: int = ur.get_object_history_id(root)
						if ur.is_history_id_unsaved(hist_id):
							dirty_str = " (não salva)"
		_summary_editor_val.text = "Godot %s | Projeto: %s | Cena: %s%s" % [
			ver_str,
			proj_name if not proj_name.is_empty() else "(sem nome)",
			scene_name,
			dirty_str,
		]


func _refresh_peers() -> void:
	if _peers_list == null:
		return
	var peers: Array[Dictionary] = []
	if _peer_tracker != null:
		peers = _peer_tracker.list_peers()

	if _tabs != null:
		_tabs.set_tab_title(0, "Status & Conectados (%d)" % peers.size())

	_clear_children(_peers_list)
	_peers_empty_label.visible = peers.is_empty()

	var now_ms := Time.get_ticks_msec()
	for peer in peers:
		var row_panel := PanelContainer.new()
		row_panel.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		_peers_list.add_child(row_panel)

		var row := HBoxContainer.new()
		row.add_theme_constant_override("separation", 10)
		row.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		row_panel.add_child(row)

		var info_col := VBoxContainer.new()
		info_col.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		info_col.add_theme_constant_override("separation", 2)
		row.add_child(info_col)

		var client_name := str(peer.get("client_name", "Unknown MCP Client"))
		var client_ver := str(peer.get("client_version", ""))
		var title_text := client_name
		if not client_ver.is_empty():
			title_text += " v%s" % client_ver

		var pid := int(peer.get("pid", 0))
		var connected_ms := int(peer.get("connected_at_ms", now_ms))
		var uptime_str := _format_elapsed(maxi(0, now_ms - connected_ms))
		var title_lbl := Label.new()
		title_lbl.text = "%s  |  PID: %s  |  há %s" % [
			title_text,
			str(pid) if pid > 0 else "—",
			uptime_str,
		]
		info_col.add_child(title_lbl)

		var cwd := str(peer.get("cwd", ""))
		var last_cmd := str(peer.get("last_command", ""))
		var req_count := int(peer.get("request_count", 0))
		var last_act_ms := int(peer.get("last_activity_ms", connected_ms))
		var ago_str := _format_elapsed(maxi(0, now_ms - last_act_ms))
		var detail_lbl := Label.new()
		detail_lbl.text = "cwd: %s  |  Último cmd: %s (há %s)  |  Chamadas: %d" % [
			cwd if not cwd.is_empty() else "—",
			last_cmd if not last_cmd.is_empty() else "—",
			ago_str,
			req_count,
		]
		detail_lbl.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		info_col.add_child(detail_lbl)

		var peer_id := int(peer.get("peer_id", -1))
		var disc_btn := Button.new()
		disc_btn.text = "Desconectar"
		disc_btn.pressed.connect(_on_disconnect_peer_pressed.bind(peer_id))
		row.add_child(disc_btn)


func _refresh_agents_ui() -> void:
	if _agents_bin_label == null:
		return

	var has_bin := not _binary_path.is_empty()
	if has_bin:
		var ver_txt := " (%s)" % _binary_version if not _binary_version.is_empty() else ""
		_agents_bin_label.text = _binary_path + ver_txt
		_agents_bin_label.remove_theme_color_override("font_color")
	else:
		_agents_bin_label.text = "Não encontrado no PATH ou ~/.cargo/bin"
		_agents_bin_label.add_theme_color_override("font_color", _editor_color(&"warning_color", Color(0.95, 0.78, 0.35)))

	_copy_cargo_btn.visible = not has_bin
	_install_cargo_btn.visible = not has_bin
	_install_cargo_btn.disabled = _busy_cargo
	_refresh_agents_btn.disabled = not has_bin or _busy_install

	_clear_children(_agents_list)
	if not has_bin:
		_agents_empty_label.visible = true
		_agents_empty_label.text = "Binário godot-bridge-mcp não encontrado. Clique em 'Localizar...' ou instale via Cargo para detectar e configurar agentes."
		return

	if _detected_agents.is_empty():
		_agents_empty_label.visible = true
		_agents_empty_label.text = "Nenhum agente retornado. Clique em 'Atualizar' para consultar 'agents detect'."
		return

	_agents_empty_label.visible = false
	var scope := _current_scope()
	var peers: Array[Dictionary] = _peer_tracker.list_peers() if _peer_tracker != null else []

	for agent in _detected_agents:
		var client_id := str(agent.get("id", agent.get("client_id", "")))
		var display_name := str(agent.get("display_name", agent.get("name", client_id)))
		var cli_installed := bool(agent.get("installed", agent.get("cli_found", false)))
		var supports_proj := bool(agent.get("supports_project_scope", true))
		var effective_scope := scope if (scope == "global" or supports_proj) else "global"

		var configured := false
		if effective_scope == "global":
			configured = bool(agent.get("configured_global", agent.get("global_configured", agent.get("configured", false))))
		else:
			configured = bool(agent.get("configured_project", agent.get("project_configured", agent.get("configured", false))))

		var raw_path: Variant = agent.get("global_config_path" if effective_scope == "global" else "project_config_path", "")
		var target_path := str(raw_path) if raw_path != null else ""
		var raw_hint: Variant = agent.get("connect_hint", "")
		var connect_hint := str(raw_hint) if raw_hint != null else ""
		var connected := _is_agent_connected(client_id, display_name, peers)

		var row_panel := PanelContainer.new()
		row_panel.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		_agents_list.add_child(row_panel)

		var row := HBoxContainer.new()
		row.add_theme_constant_override("separation", 8)
		row.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		row_panel.add_child(row)

		var info_col := VBoxContainer.new()
		info_col.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		info_col.add_theme_constant_override("separation", 2)
		row.add_child(info_col)

		var top_line := HBoxContainer.new()
		top_line.add_theme_constant_override("separation", 8)
		info_col.add_child(top_line)

		var name_lbl := Label.new()
		name_lbl.text = display_name if supports_proj else "%s (global)" % display_name
		top_line.add_child(name_lbl)

		var inst_badge := Label.new()
		inst_badge.text = "[Instalado]" if cli_installed else "[Não encontrado]"
		inst_badge.add_theme_color_override(
			"font_color",
			_editor_color(&"success_color", Color(0.45, 0.85, 0.45)) if cli_installed else _editor_color(&"warning_color", Color(0.75, 0.75, 0.75))
		)
		top_line.add_child(inst_badge)

		var cfg_badge := Label.new()
		if connected:
			cfg_badge.text = "[Conectado]"
			cfg_badge.add_theme_color_override("font_color", _editor_color(&"success_color", Color(0.45, 0.85, 0.45)))
		elif configured:
			cfg_badge.text = "[Configurado]"
			cfg_badge.add_theme_color_override("font_color", _editor_color(&"accent_color", Color(0.45, 0.75, 0.98)))
		else:
			cfg_badge.text = "[Não configurado]"
			cfg_badge.add_theme_color_override("font_color", _editor_color(&"warning_color", Color(0.95, 0.78, 0.35)))
		top_line.add_child(cfg_badge)

		var path_lbl := Label.new()
		path_lbl.text = "Arquivo: %s" % (target_path if not target_path.is_empty() else "—")
		path_lbl.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		info_col.add_child(path_lbl)

		var btn_install := Button.new()
		btn_install.text = "Instalar e Conectar"
		btn_install.disabled = _busy_install
		btn_install.pressed.connect(_on_install_agent_pressed.bind(client_id, display_name, connect_hint, effective_scope))
		row.add_child(btn_install)

		var btn_test := Button.new()
		btn_test.text = "Testar"
		btn_test.disabled = _busy_install
		btn_test.pressed.connect(_on_test_agent_pressed.bind(display_name))
		row.add_child(btn_test)

		var btn_remove := Button.new()
		btn_remove.text = "Remover"
		btn_remove.disabled = _busy_install or not configured
		btn_remove.pressed.connect(_on_remove_agent_pressed.bind(client_id, display_name, effective_scope))
		row.add_child(btn_remove)

		var btn_copy := Button.new()
		btn_copy.text = "Copiar Config"
		btn_copy.pressed.connect(_on_copy_agent_config_pressed.bind(client_id, display_name, effective_scope))
		row.add_child(btn_copy)


func _refresh_activity() -> void:
	if _activity_list == null:
		return
	var entries: Array[Dictionary] = []
	if _peer_tracker != null:
		entries = _peer_tracker.get_activity_log()

	_clear_children(_activity_list)
	_activity_empty_label.visible = entries.is_empty()

	for entry in entries:
		var lbl := Label.new()
		var ts_str := str(entry.get("ts_str", ""))
		var agent := str(entry.get("agent_name", "Unknown MCP Client"))
		var cmd := str(entry.get("cmd", ""))
		var dur := int(entry.get("duration_ms", 0))
		var ok := bool(entry.get("ok", false))
		var err_code := str(entry.get("error_code", ""))
		var res_str := "OK" if ok else ("ERR: %s" % (err_code if not err_code.is_empty() else "ERROR"))
		lbl.text = "%s  |  %s  |  %s  |  %dms  |  %s" % [ts_str, agent, cmd, dur, res_str]
		lbl.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		if not ok:
			lbl.add_theme_color_override("font_color", _editor_color(&"error_color", Color(0.95, 0.4, 0.4)))
		_activity_list.add_child(lbl)


func _refresh_binary_and_agents() -> void:
	var custom_path := ""
	if _plugin != null and _plugin.has_method(&"get_binary_path_setting"):
		custom_path = str(_plugin.get_binary_path_setting())
	var project_dir := _get_project_dir()
	_binary_path = _cli_runner.discover_binary(custom_path, project_dir)
	_binary_version = ""
	_detected_agents.clear()
	_refresh_summary()
	_refresh_agents_ui()

	if not _binary_path.is_empty():
		_cli_runner.run_version(_binary_path, _on_version_completed.bind(_binary_path))
		_detect_agents()


func _detect_agents() -> void:
	if _binary_path.is_empty():
		_refresh_agents_ui()
		return
	var project_dir := _get_project_dir()
	_cli_runner.run_detect_agents(_binary_path, project_dir, _on_detect_agents_completed)


func _on_version_completed(exit_code: int, stdout_text: String, _parsed: Variant, expected_bin: String) -> void:
	if expected_bin != _binary_path:
		return
	if exit_code == 0:
		_binary_version = stdout_text.strip_edges().replace("godot-bridge-mcp ", "")
	_refresh_summary()
	_refresh_agents_ui()


func _on_detect_agents_completed(exit_code: int, stdout_text: String, parsed: Variant) -> void:
	if exit_code != 0:
		_set_feedback("Falha ao detectar agentes (código %d): %s" % [exit_code, stdout_text.strip_edges()], "error")
		_refresh_agents_ui()
		return

	var list: Array = []
	if parsed is Dictionary and (parsed as Dictionary).has("agents"):
		var raw_agents: Variant = (parsed as Dictionary)["agents"]
		if raw_agents is Array:
			list = raw_agents
	elif parsed is Array:
		list = parsed

	_detected_agents.clear()
	for item in list:
		if item is Dictionary:
			_detected_agents.append(item as Dictionary)
	_refresh_agents_ui()


func _on_server_state_changed(_status: Dictionary) -> void:
	_refresh_header()
	_refresh_summary()


func _on_peers_changed() -> void:
	_refresh_peers()
	_refresh_agents_ui()
	_check_pending_connect()


func _on_activity_changed() -> void:
	_refresh_activity()


func _on_runtime_changed(_info: Dictionary) -> void:
	_refresh_summary()


func _on_runtime_stopped() -> void:
	_refresh_summary()


func _on_copy_url_pressed() -> void:
	if _endpoint_label != null:
		DisplayServer.clipboard_set(_endpoint_label.text)


func _on_port_changed(new_value: float) -> void:
	if _updating_controls or _plugin == null:
		return
	var new_port := clampi(int(round(new_value)), 1024, 65535)
	if _plugin.has_method(&"set_configured_port"):
		_plugin.set_configured_port(new_port)
	var status: Dictionary = _plugin.get_server_status()
	if str(status.get("state", "")) == "listening" and int(status.get("port", 6080)) != new_port:
		_plugin.restart_server(new_port)
	else:
		_refresh_header()


func _on_toggle_server_pressed() -> void:
	if _plugin == null:
		return
	var status: Dictionary = _plugin.get_server_status()
	if str(status.get("state", "stopped")) == "listening":
		_plugin.stop_server()
	else:
		var target_port := int(round(_port_spin.value)) if _port_spin != null else 6080
		_plugin.start_server(target_port)


func _on_restart_server_pressed() -> void:
	if _plugin == null:
		return
	var target_port := int(round(_port_spin.value)) if _port_spin != null else 6080
	_plugin.restart_server(target_port)


func _on_disconnect_peer_pressed(peer_id: int) -> void:
	if _peer_tracker != null:
		_peer_tracker.disconnect_peer(peer_id)


func _on_locate_binary_pressed() -> void:
	var fd := EditorFileDialog.new()
	fd.file_mode = EditorFileDialog.FILE_MODE_OPEN_FILE
	fd.access = EditorFileDialog.ACCESS_FILESYSTEM
	fd.title = "Localizar binário godot-bridge-mcp"
	fd.file_selected.connect(func(path: String) -> void:
		if _plugin != null and _plugin.has_method(&"set_binary_path_setting"):
			_plugin.set_binary_path_setting(path)
		fd.queue_free()
		_refresh_binary_and_agents()
	)
	fd.canceled.connect(func() -> void:
		fd.queue_free()
	)
	add_child(fd)
	fd.popup_centered_ratio(0.6)


func _on_copy_cargo_pressed() -> void:
	DisplayServer.clipboard_set(CARGO_INSTALL_CMD)
	_set_feedback("Comando cargo install copiado para a área de transferência.", "info")


func _on_install_cargo_pressed() -> void:
	var cargo_bin := _cli_runner.find_cargo()
	if cargo_bin.is_empty():
		_set_feedback("Cargo não encontrado no PATH ou ~/.cargo/bin. Instale Rust/Cargo primeiro.", "error")
		return
	_busy_cargo = true
	_refresh_agents_ui()
	_set_feedback("Instalando godot-bridge-mcp via Cargo (aguarde)...", "info")
	_cli_runner.run_cargo_install(cargo_bin, _on_cargo_install_completed)


func _on_cargo_install_completed(exit_code: int, stdout_text: String, _parsed: Variant) -> void:
	_busy_cargo = false
	if exit_code == 0:
		_set_feedback("godot-bridge-mcp instalado com sucesso via Cargo!", "success")
		_refresh_binary_and_agents()
	else:
		_set_feedback("Falha no cargo install (código %d): %s" % [exit_code, stdout_text.strip_edges()], "error")
		_refresh_agents_ui()


func _on_scope_selected(_index: int) -> void:
	_refresh_agents_ui()


func _on_install_agent_pressed(client_id: String, display_name: String, connect_hint: String, scope: String = "") -> void:
	if _binary_path.is_empty() or _plugin == null:
		return

	var status: Dictionary = _plugin.get_server_status()
	if str(status.get("state", "")) != "listening":
		var port_val := int(round(_port_spin.value)) if _port_spin != null else int(status.get("port", 6080))
		_plugin.start_server(port_val)
		status = _plugin.get_server_status()

	var port := int(status.get("port", 6080))
	var ws_url := str(status.get("url", "ws://127.0.0.1:%d" % port))
	var effective_scope := scope if not scope.is_empty() else _current_scope()
	var project_dir := _get_project_dir()

	_busy_install = true
	_refresh_agents_ui()
	_set_feedback("Configurando %s (%s)..." % [display_name, effective_scope], "info")

	var baseline := {}
	if _peer_tracker != null:
		for p in _peer_tracker.list_peers():
			baseline[int(p.get("peer_id", -1))] = true

	_cli_runner.run_install_agent(
		_binary_path,
		client_id,
		project_dir,
		effective_scope,
		port,
		_on_install_agent_completed.bind(client_id, display_name, connect_hint, ws_url, baseline)
	)


func _on_install_agent_completed(
	exit_code: int,
	stdout_text: String,
	_parsed: Variant,
	client_id: String,
	display_name: String,
	connect_hint: String,
	ws_url: String,
	baseline: Dictionary
) -> void:
	if exit_code != 0:
		_busy_install = false
		_set_feedback("Erro ao instalar configuração para %s (código %d): %s" % [display_name, exit_code, stdout_text.strip_edges()], "error")
		_refresh_agents_ui()
		return

	_set_feedback("Configuração gravada para %s. Executando doctor..." % display_name, "info")
	_cli_runner.run_doctor(
		_binary_path,
		ws_url,
		_on_post_install_doctor_completed.bind(client_id, display_name, connect_hint, baseline)
	)


func _on_post_install_doctor_completed(
	exit_code: int,
	stdout_text: String,
	parsed: Variant,
	client_id: String,
	display_name: String,
	connect_hint: String,
	baseline: Dictionary
) -> void:
	_busy_install = false
	_detect_agents()

	if exit_code != 0:
		_set_feedback("Configurado para %s, mas doctor falhou: %s" % [display_name, _format_doctor_result(exit_code, stdout_text, parsed)], "warning")
		return

	# Check if a peer already connected during install/doctor or start 10s watch
	_pending_connect_agent_id = client_id
	_pending_connect_agent_name = display_name
	_pending_connect_hint = connect_hint
	_pending_connect_baseline_ids = baseline
	_pending_connect_deadline_ms = Time.get_ticks_msec() + AUTO_CONNECT_WATCH_MS

	if not _check_pending_connect():
		_set_feedback(
			"Configurado e verificado para %s! Aguardando conexão automática (10s)..." % display_name,
			"info"
		)


func _on_test_agent_pressed(display_name: String) -> void:
	if _binary_path.is_empty() or _plugin == null:
		return
	var status: Dictionary = _plugin.get_server_status()
	var ws_url := str(status.get("url", "ws://127.0.0.1:6080"))
	_set_feedback("Executando doctor para %s em %s..." % [display_name, ws_url], "info")
	_cli_runner.run_doctor(_binary_path, ws_url, func(exit_code: int, stdout_text: String, parsed: Variant) -> void:
		var msg := _format_doctor_result(exit_code, stdout_text, parsed)
		_set_feedback("Doctor (%s): %s" % [display_name, msg], "success" if exit_code == 0 else "error")
	)


func _on_remove_agent_pressed(client_id: String, display_name: String, scope: String = "") -> void:
	if _binary_path.is_empty():
		return
	var effective_scope := scope if not scope.is_empty() else _current_scope()
	var project_dir := _get_project_dir()
	_busy_install = true
	_refresh_agents_ui()
	_set_feedback("Removendo configuração de %s (%s)..." % [display_name, effective_scope], "info")
	_cli_runner.run_remove_agent(_binary_path, client_id, project_dir, effective_scope, func(exit_code: int, stdout_text: String, _parsed: Variant) -> void:
		_busy_install = false
		if exit_code == 0:
			_set_feedback("Configuração removida para %s (%s)." % [display_name, effective_scope], "success")
			_detect_agents()
		else:
			_set_feedback("Falha ao remover %s (código %d): %s" % [display_name, exit_code, stdout_text.strip_edges()], "error")
			_refresh_agents_ui()
	)


func _on_copy_agent_config_pressed(client_id: String, display_name: String, scope: String = "") -> void:
	var port := int(round(_port_spin.value)) if _port_spin != null else 6080
	var effective_scope := scope if not scope.is_empty() else _current_scope()
	if _binary_path.is_empty():
		DisplayServer.clipboard_set(_build_fallback_snippet(client_id, "godot-bridge-mcp", port))
		_set_feedback("Snippet de configuração copiado para %s (substitua o caminho do binário)." % display_name, "info")
		return

	_cli_runner.run_mcp_config_snippet(_binary_path, client_id, effective_scope, port, func(exit_code: int, stdout_text: String, _parsed: Variant) -> void:
		var snippet := stdout_text.strip_edges() if exit_code == 0 and not stdout_text.strip_edges().is_empty() else _build_fallback_snippet(client_id, _binary_path, port)
		DisplayServer.clipboard_set(snippet)
		_set_feedback("Snippet de configuração de %s copiado para a área de transferência." % display_name, "success")
	)


func _on_clear_activity_pressed() -> void:
	if _peer_tracker != null:
		_peer_tracker.clear_activity_log()


func _on_toggle_guide_pressed() -> void:
	if _guide_body == null or _guide_toggle_btn == null:
		return
	_guide_body.visible = not _guide_body.visible
	_guide_toggle_btn.text = (
		("▼ " if _guide_body.visible else "▶ ")
		+ "Guia Rápido do Desenvolvedor (11 ferramentas MCP & env vars)"
	)


func _on_copy_generic_mcp_pressed() -> void:
	var port := int(round(_port_spin.value)) if _port_spin != null else 6080
	var bin := _binary_path if not _binary_path.is_empty() else "godot-bridge-mcp"
	DisplayServer.clipboard_set(_build_fallback_snippet("generic", bin, port))


func _check_pending_connect() -> bool:
	if _pending_connect_agent_id.is_empty() or _peer_tracker == null:
		return false

	var target_id := _pending_connect_agent_id.to_lower()
	var target_name := _pending_connect_agent_name.to_lower()
	var peers: Array[Dictionary] = _peer_tracker.list_peers()

	for peer in peers:
		var pid_key := int(peer.get("peer_id", -1))
		var cname := str(peer.get("client_name", "")).to_lower()
		if cname == "godot-bridge-doctor":
			continue
		var is_new := not _pending_connect_baseline_ids.has(pid_key)
		var matches_agent := cname.contains(target_id) or (not target_name.is_empty() and cname.contains(target_name))
		if is_new or (bool(peer.get("hello_received", false)) and matches_agent):
			var label_name := _pending_connect_agent_name
			_clear_pending_connect()
			_set_feedback("Conectado automaticamente! (%s)" % label_name, "success")
			return true

	return false


func _clear_pending_connect() -> void:
	_pending_connect_agent_id = ""
	_pending_connect_agent_name = ""
	_pending_connect_hint = ""
	_pending_connect_deadline_ms = 0
	_pending_connect_baseline_ids.clear()


func _set_feedback(text: String, level: String) -> void:
	if _feedback_panel == null or _feedback_label == null:
		return
	_feedback_panel.visible = not text.is_empty()
	_feedback_label.text = text
	match level:
		"success":
			_feedback_label.add_theme_color_override("font_color", _editor_color(&"success_color", Color(0.45, 0.85, 0.45)))
		"warning":
			_feedback_label.add_theme_color_override("font_color", _editor_color(&"warning_color", Color(0.95, 0.78, 0.35)))
		"error":
			_feedback_label.add_theme_color_override("font_color", _editor_color(&"error_color", Color(0.95, 0.4, 0.4)))
		_:
			_feedback_label.remove_theme_color_override("font_color")


func _format_doctor_result(exit_code: int, stdout_text: String, parsed: Variant) -> String:
	if parsed is Dictionary:
		var d := parsed as Dictionary
		if d.get("error", null) != null and not str(d["error"]).is_empty():
			return str(d["error"])
		if d.has("summary") and d["summary"] != null and not str(d["summary"]).is_empty():
			return str(d["summary"])
		if d.has("message") and d["message"] != null and not str(d["message"]).is_empty():
			return str(d["message"])
		if bool(d.get("ok", false)):
			var gv := str(d.get("godot_version", "")) if d.get("godot_version", null) != null else ""
			var lat := d.get("latency_ms", null)
			if not gv.is_empty() and lat != null:
				return "OK (Godot %s, %dms)" % [gv, int(lat)]
			if not gv.is_empty():
				return "OK (Godot %s)" % gv
			return "OK"
	var trimmed := stdout_text.strip_edges()
	if not trimmed.is_empty():
		return trimmed
	return "OK" if exit_code == 0 else "Código de saída %d" % exit_code


func _build_fallback_snippet(client_id: String, bin: String, port: int) -> String:
	var include_port := port != 6080
	match client_id:
		"codex":
			var esc := bin.replace("\\", "\\\\").replace("\"", "\\\"")
			var toml := "[mcp_servers.godot-bridge]\ncommand = \"%s\"\nargs = []" % esc
			if include_port:
				toml += "\n\n[mcp_servers.godot-bridge.env]\nGODOT_BRIDGE_PORT = \"%d\"" % port
			return toml
		"opencode":
			var entry := {
				"type": "local",
				"command": [bin],
				"enabled": true,
			}
			if include_port:
				entry["environment"] = {"GODOT_BRIDGE_PORT": str(port)}
			return JSON.stringify({
				"$schema": "https://opencode.ai/config.json",
				"mcp": {"godot-bridge": entry},
			}, "  ")
		"claude":
			var entry := {
				"type": "stdio",
				"command": bin,
				"args": [],
			}
			if include_port:
				entry["env"] = {"GODOT_BRIDGE_PORT": str(port)}
			return JSON.stringify({"mcpServers": {"godot-bridge": entry}}, "  ")
		_:
			var entry := {
				"command": bin,
				"args": [],
			}
			if include_port:
				entry["env"] = {"GODOT_BRIDGE_PORT": str(port)}
			return JSON.stringify({"mcpServers": {"godot-bridge": entry}}, "  ")


func _is_agent_connected(client_id: String, display_name: String, peers: Array[Dictionary]) -> bool:
	var cid := client_id.to_lower()
	var dname := display_name.to_lower()
	for peer in peers:
		var cname := str(peer.get("client_name", "")).to_lower()
		if not cid.is_empty() and cname.contains(cid):
			return true
		if not dname.is_empty() and cname.contains(dname):
			return true
	return false


func _current_scope() -> String:
	if _scope_option != null and _scope_option.selected == 1:
		return "global"
	return "project"


func _get_project_dir() -> String:
	var raw := ProjectSettings.globalize_path("res://").simplify_path()
	if raw.length() > 1 and raw.ends_with("/"):
		raw = raw.substr(0, raw.length() - 1)
	return raw


func _format_elapsed(ms: int) -> String:
	var total_sec := maxi(0, int(ms / 1000))
	var hours := int(total_sec / 3600)
	var mins := int((total_sec % 3600) / 60)
	var secs := total_sec % 60
	if hours > 0:
		return "%dh %dm" % [hours, mins]
	if mins > 0:
		return "%dm %ds" % [mins, secs]
	return "%ds" % secs


func _editor_color(color_name: StringName, fallback: Color) -> Color:
	if has_theme_color(color_name, &"Editor"):
		return get_theme_color(color_name, &"Editor")
	return fallback


func _clear_children(container: Node) -> void:
	for child in container.get_children():
		container.remove_child(child)
		child.queue_free()
