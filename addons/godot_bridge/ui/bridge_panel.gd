@tool
extends VBoxContainer

## Pure GDScript Editor bottom panel for Godot Bridge:
## server controls, connected MCP agents, one-click client installation,
## activity ring-buffer log, and quick developer reference.

const CLIRunnerScript := preload("res://addons/godot_bridge/ui/cli_runner.gd")
const CARGO_INSTALL_CMD := "cargo install --git https://github.com/fabriciof807/godot-bridge godot-bridge-mcp"
const AUTO_CONNECT_WATCH_MS := 10000

const TRANSLATIONS := {
	"en": {
		"status_online": "● Bridge Online",
		"status_stopped": "○ Bridge Stopped",
		"status_error": "! Port Error (%d)",
		"copy_url": "Copy URL",
		"port_label": "Port:",
		"start": "Start",
		"stop": "Stop",
		"restart": "Restart",
		"tab_status": "Status & Connected (%d)",
		"tab_agents": "Agents & Setup",
		"tab_activity": "Activity & Guide",
		"cli_binary_key": "CLI Binary:",
		"runtime_probe_key": "Runtime Probe:",
		"editor_key": "Editor:",
		"connected_agents": "Connected Agents",
		"no_peers": "No agents connected. Configure an agent in the 'Agents & Setup' tab or start an already configured agent.",
		"binary_label": "Binary:",
		"rescan": "Rescan",
		"locate": "Locate...",
		"copy_cargo": "Copy cargo install",
		"install_cargo": "Install via Cargo",
		"scope_label": "Scope:",
		"scope_project": "Current project",
		"scope_global": "Global (user)",
		"refresh": "Refresh",
		"recent_commands": "Recent commands (max 50)",
		"clear": "Clear",
		"no_activity": "No MCP calls recorded yet.",
		"guide_title": "Developer Quick Guide (11 MCP tools & env vars)",
		"copy_generic_mcp": "Copy Generic MCP JSON",
		"guide_body": "Editor Tools (6): godot_status, editor_scene_tree, editor_mutate_scene, editor_scene_file, editor_run, editor_eval\nRuntime Tools (5): runtime_ui_tree, runtime_screenshot, runtime_input, runtime_eval, runtime_logs\nEnvironment variables: GODOT_BRIDGE_URL, GODOT_BRIDGE_HOST, GODOT_BRIDGE_PORT, GODOT_BRIDGE_TIMEOUT_MS",
		"not_found": "Not found",
		"not_found_hint": "Not found in PATH or ~/.cargo/bin",
		"no_file": "(unsaved scene)",
		"autoload_active": "Autoload active",
		"autoload_missing": "Autoload missing",
		"probe_running": "Running | Scene: %s | Viewport: %s | PID: %d",
		"probe_stopped": "Stopped (%s) — Press F5 or ask your agent to call editor_run",
		"none": "(none)",
		"unnamed": "(unnamed)",
		"unsaved": " (unsaved)",
		"editor_summary": "Godot %s | Project: %s | Scene: %s%s",
		"ago_prefix": "%s ago",
		"peer_details": "cwd: %s  |  Last cmd: %s (%s)  |  Calls: %d",
		"disconnect": "Disconnect",
		"agents_missing_bin": "Binary godot-bridge-mcp not found. Click 'Locate...' or install via Cargo to detect and configure agents.",
		"agents_none": "No agents returned. Click 'Refresh' to query 'agents detect'.",
		"badge_installed": "[Installed]",
		"badge_not_found": "[Not found]",
		"badge_connected": "[Connected]",
		"badge_configured": "[Configured]",
		"badge_not_configured": "[Not configured]",
		"file_prefix": "File: %s",
		"btn_install_connect": "Install & Connect",
		"btn_test": "Test",
		"btn_remove": "Remove",
		"btn_copy_config": "Copy Config",
		"locate_dialog_title": "Locate godot-bridge-mcp binary",
		"fb_timeout_generic": "Configuration saved for %s. Start or restart the MCP client to connect.",
		"fb_timeout_hint": "Configured for %s, but no client connected within 10s. %s",
		"fb_detect_failed": "Failed to detect agents (code %d): %s",
		"fb_cargo_copied": "cargo install command copied to clipboard.",
		"fb_cargo_missing": "Cargo not found in PATH or ~/.cargo/bin. Install Rust/Cargo first.",
		"fb_cargo_installing": "Installing godot-bridge-mcp via Cargo (please wait)...",
		"fb_cargo_ok": "godot-bridge-mcp installed successfully via Cargo!",
		"fb_cargo_err": "cargo install failed (code %d): %s",
		"fb_configuring": "Configuring %s (%s)...",
		"fb_install_err": "Failed to install config for %s (code %d): %s",
		"fb_doctor_running": "Configuration written for %s. Running doctor...",
		"fb_doctor_failed": "Configured for %s, but doctor failed: %s",
		"fb_waiting_connect": "Configured and verified for %s! Waiting for automatic connection (10s)...",
		"fb_testing": "Running doctor for %s on %s...",
		"fb_doctor_result": "Doctor (%s): %s",
		"fb_removing": "Removing configuration for %s (%s)...",
		"fb_removed": "Configuration removed for %s (%s).",
		"fb_remove_err": "Failed to remove %s (code %d): %s",
		"fb_snippet_placeholder": "Config snippet copied for %s (replace the binary path).",
		"fb_snippet_copied": "Config snippet for %s copied to clipboard.",
		"fb_connected_auto": "Connected automatically! (%s)",
		"exit_code": "Exit code %d",
	},
	"pt_BR": {
		"status_online": "● Bridge Online",
		"status_stopped": "○ Bridge Parada",
		"status_error": "! Erro na Porta (%d)",
		"copy_url": "Copiar URL",
		"port_label": "Porta:",
		"start": "Iniciar",
		"stop": "Parar",
		"restart": "Reiniciar",
		"tab_status": "Status & Conectados (%d)",
		"tab_agents": "Agentes & Instalar",
		"tab_activity": "Atividade & Guia",
		"cli_binary_key": "Binário CLI:",
		"runtime_probe_key": "Runtime Probe:",
		"editor_key": "Editor:",
		"connected_agents": "Agentes Conectados",
		"no_peers": "Nenhum agente conectado. Configure um agente na aba 'Agentes & Instalar' ou inicie um agente já configurado.",
		"binary_label": "Binário:",
		"rescan": "Reescanear",
		"locate": "Localizar...",
		"copy_cargo": "Copiar cargo install",
		"install_cargo": "Instalar via Cargo",
		"scope_label": "Escopo:",
		"scope_project": "Projeto atual",
		"scope_global": "Global (usuário)",
		"refresh": "Atualizar",
		"recent_commands": "Últimos comandos (máx. 50)",
		"clear": "Limpar",
		"no_activity": "Nenhuma chamada MCP registrada ainda.",
		"guide_title": "Guia Rápido do Desenvolvedor (11 ferramentas MCP & env vars)",
		"copy_generic_mcp": "Copiar JSON MCP Genérico",
		"guide_body": "Ferramentas Editor (6): godot_status, editor_scene_tree, editor_mutate_scene, editor_scene_file, editor_run, editor_eval\nFerramentas Runtime (5): runtime_ui_tree, runtime_screenshot, runtime_input, runtime_eval, runtime_logs\nVariáveis de ambiente: GODOT_BRIDGE_URL, GODOT_BRIDGE_HOST, GODOT_BRIDGE_PORT, GODOT_BRIDGE_TIMEOUT_MS",
		"not_found": "Não encontrado",
		"not_found_hint": "Não encontrado no PATH ou ~/.cargo/bin",
		"no_file": "(sem arquivo)",
		"autoload_active": "Autoload ativo",
		"autoload_missing": "Autoload ausente",
		"probe_running": "Running | Cena: %s | Viewport: %s | PID: %d",
		"probe_stopped": "Stopped (%s) — Pressione F5 ou peça ao agente para chamar editor_run",
		"none": "(nenhuma)",
		"unnamed": "(sem nome)",
		"unsaved": " (não salva)",
		"editor_summary": "Godot %s | Projeto: %s | Cena: %s%s",
		"ago_prefix": "há %s",
		"peer_details": "cwd: %s  |  Último cmd: %s (%s)  |  Chamadas: %d",
		"disconnect": "Desconectar",
		"agents_missing_bin": "Binário godot-bridge-mcp não encontrado. Clique em 'Localizar...' ou instale via Cargo para detectar e configurar agentes.",
		"agents_none": "Nenhum agente retornado. Clique em 'Atualizar' para consultar 'agents detect'.",
		"badge_installed": "[Instalado]",
		"badge_not_found": "[Não encontrado]",
		"badge_connected": "[Conectado]",
		"badge_configured": "[Configurado]",
		"badge_not_configured": "[Não configurado]",
		"file_prefix": "Arquivo: %s",
		"btn_install_connect": "Instalar e Conectar",
		"btn_test": "Testar",
		"btn_remove": "Remover",
		"btn_copy_config": "Copiar Config",
		"locate_dialog_title": "Localizar binário godot-bridge-mcp",
		"fb_timeout_generic": "Configuração salva para %s. Inicie ou reinicie o cliente MCP para conectar.",
		"fb_timeout_hint": "Configurado para %s, mas nenhum cliente conectou em 10s. %s",
		"fb_detect_failed": "Falha ao detectar agentes (código %d): %s",
		"fb_cargo_copied": "Comando cargo install copiado para a área de transferência.",
		"fb_cargo_missing": "Cargo não encontrado no PATH ou ~/.cargo/bin. Instale Rust/Cargo primeiro.",
		"fb_cargo_installing": "Instalando godot-bridge-mcp via Cargo (aguarde)...",
		"fb_cargo_ok": "godot-bridge-mcp instalado com sucesso via Cargo!",
		"fb_cargo_err": "Falha no cargo install (código %d): %s",
		"fb_configuring": "Configurando %s (%s)...",
		"fb_install_err": "Erro ao instalar configuração para %s (código %d): %s",
		"fb_doctor_running": "Configuração gravada para %s. Executando doctor...",
		"fb_doctor_failed": "Configurado para %s, mas doctor falhou: %s",
		"fb_waiting_connect": "Configurado e verificado para %s! Aguardando conexão automática (10s)...",
		"fb_testing": "Executando doctor para %s em %s...",
		"fb_doctor_result": "Doctor (%s): %s",
		"fb_removing": "Removendo configuração de %s (%s)...",
		"fb_removed": "Configuração removida para %s (%s).",
		"fb_remove_err": "Falha ao remover %s (código %d): %s",
		"fb_snippet_placeholder": "Snippet de configuração copiado para %s (substitua o caminho do binário).",
		"fb_snippet_copied": "Snippet de configuração de %s copiado para a área de transferência.",
		"fb_connected_auto": "Conectado automaticamente! (%s)",
		"exit_code": "Código de saída %d",
	},
	"zh_CN": {
		"status_online": "● Bridge 在线",
		"status_stopped": "○ Bridge 已停止",
		"status_error": "! 端口错误 (%d)",
		"copy_url": "复制 URL",
		"port_label": "端口:",
		"start": "启动",
		"stop": "停止",
		"restart": "重启",
		"tab_status": "状态与已连接 (%d)",
		"tab_agents": "代理与安装",
		"tab_activity": "活动与指南",
		"cli_binary_key": "CLI 二进制:",
		"runtime_probe_key": "运行时探针:",
		"editor_key": "编辑器:",
		"connected_agents": "已连接的代理",
		"no_peers": "暂无已连接的代理。请在“代理与安装”选项卡中配置代理，或启动已配置的代理。",
		"binary_label": "二进制:",
		"rescan": "重新扫描",
		"locate": "定位...",
		"copy_cargo": "复制 cargo install",
		"install_cargo": "通过 Cargo 安装",
		"scope_label": "作用域:",
		"scope_project": "当前项目",
		"scope_global": "全局 (用户)",
		"refresh": "刷新",
		"recent_commands": "最近命令 (最多 50 条)",
		"clear": "清空",
		"no_activity": "暂无 MCP 调用记录。",
		"guide_title": "开发者快速指南 (11 个 MCP 工具与环境变量)",
		"copy_generic_mcp": "复制通用 MCP JSON",
		"guide_body": "编辑器工具 (6): godot_status, editor_scene_tree, editor_mutate_scene, editor_scene_file, editor_run, editor_eval\n运行时工具 (5): runtime_ui_tree, runtime_screenshot, runtime_input, runtime_eval, runtime_logs\n环境变量: GODOT_BRIDGE_URL, GODOT_BRIDGE_HOST, GODOT_BRIDGE_PORT, GODOT_BRIDGE_TIMEOUT_MS",
		"not_found": "未找到",
		"not_found_hint": "在 PATH 或 ~/.cargo/bin 中未找到",
		"no_file": "(未保存场景)",
		"autoload_active": "Autoload 已启用",
		"autoload_missing": "Autoload 缺失",
		"probe_running": "运行中 | 场景: %s | 视口: %s | PID: %d",
		"probe_stopped": "已停止 (%s) — 按 F5 或让代理调用 editor_run",
		"none": "(无)",
		"unnamed": "(未命名)",
		"unsaved": " (未保存)",
		"editor_summary": "Godot %s | 项目: %s | 场景: %s%s",
		"ago_prefix": "%s 前",
		"peer_details": "cwd: %s  |  最近命令: %s (%s)  |  调用次数: %d",
		"disconnect": "断开连接",
		"agents_missing_bin": "未找到 godot-bridge-mcp 二进制文件。点击“定位...”或通过 Cargo 安装以检测并配置代理。",
		"agents_none": "未返回任何代理。点击“刷新”以查询 'agents detect'。",
		"badge_installed": "[已安装]",
		"badge_not_found": "[未找到]",
		"badge_connected": "[已连接]",
		"badge_configured": "[已配置]",
		"badge_not_configured": "[未配置]",
		"file_prefix": "文件: %s",
		"btn_install_connect": "安装并连接",
		"btn_test": "测试",
		"btn_remove": "移除",
		"btn_copy_config": "复制配置",
		"locate_dialog_title": "定位 godot-bridge-mcp 二进制文件",
		"fb_timeout_generic": "已为 %s 保存配置。请启动或重启 MCP 客户端以连接。",
		"fb_timeout_hint": "已为 %s 配置，但 10 秒内未检测到客户端连接。%s",
		"fb_detect_failed": "检测代理失败 (退出码 %d): %s",
		"fb_cargo_copied": "已将 cargo install 命令复制到剪贴板。",
		"fb_cargo_missing": "在 PATH 或 ~/.cargo/bin 中未找到 Cargo。请先安装 Rust/Cargo。",
		"fb_cargo_installing": "正在通过 Cargo 安装 godot-bridge-mcp (请稍候)...",
		"fb_cargo_ok": "已通过 Cargo 成功安装 godot-bridge-mcp！",
		"fb_cargo_err": "cargo install 失败 (退出码 %d): %s",
		"fb_configuring": "正在配置 %s (%s)...",
		"fb_install_err": "为 %s 安装配置失败 (退出码 %d): %s",
		"fb_doctor_running": "已为 %s 写入配置。正在运行 doctor...",
		"fb_doctor_failed": "已为 %s 配置，但 doctor 检查失败: %s",
		"fb_waiting_connect": "已为 %s 完成配置与验证！正在等待自动连接 (10秒)...",
		"fb_testing": "正在为 %s 运行 doctor (%s)...",
		"fb_doctor_result": "Doctor (%s): %s",
		"fb_removing": "正在移除 %s 的配置 (%s)...",
		"fb_removed": "已移除 %s 的配置 (%s)。",
		"fb_remove_err": "移除 %s 失败 (退出码 %d): %s",
		"fb_snippet_placeholder": "已复制 %s 的配置片段 (请替换二进制路径)。",
		"fb_snippet_copied": "已将 %s 的配置片段复制到剪贴板。",
		"fb_connected_auto": "已自动连接！(%s)",
		"exit_code": "退出码 %d",
	},
}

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
var _lang: String = "en"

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
var _port_lbl: Label = null
var _port_spin: SpinBox = null
var _toggle_server_btn: Button = null
var _restart_server_btn: Button = null
var _lang_option: OptionButton = null

# Tabs
var _tabs: TabContainer = null

# Tab 1: Status & Connected
var _summary_bin_key: Label = null
var _summary_bin_val: Label = null
var _summary_probe_key: Label = null
var _summary_probe_val: Label = null
var _summary_editor_key: Label = null
var _summary_editor_val: Label = null
var _peers_section_lbl: Label = null
var _peers_empty_label: Label = null
var _peers_list: VBoxContainer = null

# Tab 2: Agents & Setup
var _agents_bin_key: Label = null
var _agents_bin_label: Label = null
var _rescan_bin_btn: Button = null
var _locate_bin_btn: Button = null
var _copy_cargo_btn: Button = null
var _install_cargo_btn: Button = null
var _scope_lbl: Label = null
var _scope_option: OptionButton = null
var _refresh_agents_btn: Button = null
var _feedback_panel: PanelContainer = null
var _feedback_label: Label = null
var _agents_empty_label: Label = null
var _agents_list: VBoxContainer = null

# Tab 3: Activity & Guide
var _activity_title_lbl: Label = null
var _activity_clear_btn: Button = null
var _activity_empty_label: Label = null
var _activity_list: VBoxContainer = null
var _guide_toggle_btn: Button = null
var _guide_body: VBoxContainer = null
var _tools_lbl: Label = null
var _copy_generic_mcp_btn: Button = null


func setup(plugin) -> void:
	_plugin = plugin
	if _plugin != null and _plugin.has_method(&"get_language_setting"):
		_lang = str(_plugin.get_language_setting())
	_ensure_ui()
	_connect_plugin_signals()
	_apply_language()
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
				_set_feedback(_tr("fb_timeout_generic") % agent_name, "warning")
			else:
				_set_feedback(_tr("fb_timeout_hint") % [agent_name, hint], "warning")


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
	_status_label.text = _tr("status_stopped")
	header.add_child(_status_label)

	var sep1 := VSeparator.new()
	header.add_child(sep1)

	_endpoint_label = Label.new()
	_endpoint_label.text = "ws://127.0.0.1:6080"
	header.add_child(_endpoint_label)

	_copy_url_btn = Button.new()
	_copy_url_btn.text = _tr("copy_url")
	_copy_url_btn.pressed.connect(_on_copy_url_pressed)
	header.add_child(_copy_url_btn)

	var spacer := Control.new()
	spacer.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	header.add_child(spacer)

	_port_lbl = Label.new()
	_port_lbl.text = _tr("port_label")
	header.add_child(_port_lbl)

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
	_toggle_server_btn.text = _tr("start")
	_toggle_server_btn.pressed.connect(_on_toggle_server_pressed)
	header.add_child(_toggle_server_btn)

	_restart_server_btn = Button.new()
	_restart_server_btn.text = _tr("restart")
	_restart_server_btn.pressed.connect(_on_restart_server_pressed)
	header.add_child(_restart_server_btn)

	_lang_option = OptionButton.new()
	_lang_option.add_item("EN", 0)
	_lang_option.add_item("PT-BR", 1)
	_lang_option.add_item("中文", 2)
	_lang_option.selected = _lang_to_index(_lang)
	_lang_option.item_selected.connect(_on_lang_selected)
	header.add_child(_lang_option)


func _build_tab_status() -> void:
	var tab := VBoxContainer.new()
	tab.name = "StatusTab"
	tab.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	tab.size_flags_vertical = Control.SIZE_EXPAND_FILL
	tab.add_theme_constant_override("separation", 8)
	_tabs.add_child(tab)
	_tabs.set_tab_title(0, _tr("tab_status") % 0)

	var card := PanelContainer.new()
	card.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	tab.add_child(card)

	var grid := GridContainer.new()
	grid.columns = 2
	grid.add_theme_constant_override("h_separation", 12)
	grid.add_theme_constant_override("v_separation", 4)
	grid.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	card.add_child(grid)

	_summary_bin_key = Label.new()
	_summary_bin_key.text = _tr("cli_binary_key")
	grid.add_child(_summary_bin_key)
	_summary_bin_val = Label.new()
	_summary_bin_val.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_summary_bin_val.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	grid.add_child(_summary_bin_val)

	_summary_probe_key = Label.new()
	_summary_probe_key.text = _tr("runtime_probe_key")
	grid.add_child(_summary_probe_key)
	_summary_probe_val = Label.new()
	_summary_probe_val.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_summary_probe_val.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	grid.add_child(_summary_probe_val)

	_summary_editor_key = Label.new()
	_summary_editor_key.text = _tr("editor_key")
	grid.add_child(_summary_editor_key)
	_summary_editor_val = Label.new()
	_summary_editor_val.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_summary_editor_val.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	grid.add_child(_summary_editor_val)

	_peers_section_lbl = Label.new()
	_peers_section_lbl.text = _tr("connected_agents")
	tab.add_child(_peers_section_lbl)

	var scroll := ScrollContainer.new()
	scroll.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	tab.add_child(scroll)

	var scroll_inner := VBoxContainer.new()
	scroll_inner.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	scroll_inner.add_theme_constant_override("separation", 6)
	scroll.add_child(scroll_inner)

	_peers_empty_label = Label.new()
	_peers_empty_label.text = _tr("no_peers")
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
	_tabs.set_tab_title(1, _tr("tab_agents"))

	var bin_bar := HBoxContainer.new()
	bin_bar.add_theme_constant_override("separation", 6)
	tab.add_child(bin_bar)

	_agents_bin_key = Label.new()
	_agents_bin_key.text = _tr("binary_label")
	bin_bar.add_child(_agents_bin_key)

	_agents_bin_label = Label.new()
	_agents_bin_label.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_agents_bin_label.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
	bin_bar.add_child(_agents_bin_label)

	_rescan_bin_btn = Button.new()
	_rescan_bin_btn.text = _tr("rescan")
	_rescan_bin_btn.pressed.connect(_refresh_binary_and_agents)
	bin_bar.add_child(_rescan_bin_btn)

	_locate_bin_btn = Button.new()
	_locate_bin_btn.text = _tr("locate")
	_locate_bin_btn.pressed.connect(_on_locate_binary_pressed)
	bin_bar.add_child(_locate_bin_btn)

	_copy_cargo_btn = Button.new()
	_copy_cargo_btn.text = _tr("copy_cargo")
	_copy_cargo_btn.pressed.connect(_on_copy_cargo_pressed)
	bin_bar.add_child(_copy_cargo_btn)

	_install_cargo_btn = Button.new()
	_install_cargo_btn.text = _tr("install_cargo")
	_install_cargo_btn.pressed.connect(_on_install_cargo_pressed)
	bin_bar.add_child(_install_cargo_btn)

	var scope_bar := HBoxContainer.new()
	scope_bar.add_theme_constant_override("separation", 8)
	tab.add_child(scope_bar)

	_scope_lbl = Label.new()
	_scope_lbl.text = _tr("scope_label")
	scope_bar.add_child(_scope_lbl)

	_scope_option = OptionButton.new()
	_scope_option.add_item(_tr("scope_project"), 0)
	_scope_option.add_item(_tr("scope_global"), 1)
	_scope_option.item_selected.connect(_on_scope_selected)
	scope_bar.add_child(_scope_option)

	_refresh_agents_btn = Button.new()
	_refresh_agents_btn.text = _tr("refresh")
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
	_tabs.set_tab_title(2, _tr("tab_activity"))

	var top_bar := HBoxContainer.new()
	top_bar.add_theme_constant_override("separation", 8)
	tab.add_child(top_bar)

	_activity_title_lbl = Label.new()
	_activity_title_lbl.text = _tr("recent_commands")
	_activity_title_lbl.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	top_bar.add_child(_activity_title_lbl)

	_activity_clear_btn = Button.new()
	_activity_clear_btn.text = _tr("clear")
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
	_activity_empty_label.text = _tr("no_activity")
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
	_guide_toggle_btn.text = "▶ " + _tr("guide_title")
	_guide_toggle_btn.flat = true
	_guide_toggle_btn.alignment = HORIZONTAL_ALIGNMENT_LEFT
	_guide_toggle_btn.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_guide_toggle_btn.pressed.connect(_on_toggle_guide_pressed)
	guide_header.add_child(_guide_toggle_btn)

	_copy_generic_mcp_btn = Button.new()
	_copy_generic_mcp_btn.text = _tr("copy_generic_mcp")
	_copy_generic_mcp_btn.pressed.connect(_on_copy_generic_mcp_pressed)
	guide_header.add_child(_copy_generic_mcp_btn)

	_guide_body = VBoxContainer.new()
	_guide_body.visible = false
	_guide_body.add_theme_constant_override("separation", 3)
	guide_box.add_child(_guide_body)

	_tools_lbl = Label.new()
	_tools_lbl.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	_tools_lbl.text = _tr("guide_body")
	_guide_body.add_child(_tools_lbl)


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
			_status_label.text = _tr("status_online")
			_status_label.add_theme_color_override("font_color", _editor_color(&"success_color", Color(0.45, 0.85, 0.45)))
			_toggle_server_btn.text = _tr("stop")
		"error":
			_status_label.text = _tr("status_error") % err_code
			_status_label.add_theme_color_override("font_color", _editor_color(&"error_color", Color(0.95, 0.4, 0.4)))
			_toggle_server_btn.text = _tr("start")
		_:
			_status_label.text = _tr("status_stopped")
			_status_label.add_theme_color_override("font_color", _editor_color(&"warning_color", Color(0.95, 0.78, 0.35)))
			_toggle_server_btn.text = _tr("start")


func _refresh_summary() -> void:
	if _summary_bin_val != null:
		if _binary_path.is_empty():
			_summary_bin_val.text = _tr("not_found")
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
			_summary_probe_val.text = _tr("probe_running") % [
				scene_str if not scene_str.is_empty() else _tr("no_file"),
				vp_str if not vp_str.is_empty() else "?",
				pid,
			]
			_summary_probe_val.add_theme_color_override("font_color", _editor_color(&"success_color", Color(0.45, 0.85, 0.45)))
		else:
			var probe_tag := _tr("autoload_active") if has_autoload else _tr("autoload_missing")
			_summary_probe_val.text = _tr("probe_stopped") % probe_tag
			_summary_probe_val.remove_theme_color_override("font_color")

	if _summary_editor_val != null:
		var ver := Engine.get_version_info()
		var ver_str := "%d.%d.%d" % [int(ver["major"]), int(ver["minor"]), int(ver["patch"])]
		var proj_name := str(ProjectSettings.get_setting("application/config/name", ""))
		var scene_name := _tr("none")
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
							dirty_str = _tr("unsaved")
		_summary_editor_val.text = _tr("editor_summary") % [
			ver_str,
			proj_name if not proj_name.is_empty() else _tr("unnamed"),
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
		_tabs.set_tab_title(0, _tr("tab_status") % peers.size())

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
		title_lbl.text = "%s  |  PID: %s  |  %s" % [
			title_text,
			str(pid) if pid > 0 else "—",
			_tr("ago_prefix") % uptime_str,
		]
		info_col.add_child(title_lbl)

		var cwd := str(peer.get("cwd", ""))
		var last_cmd := str(peer.get("last_command", ""))
		var req_count := int(peer.get("request_count", 0))
		var last_act_ms := int(peer.get("last_activity_ms", connected_ms))
		var ago_str := _format_elapsed(maxi(0, now_ms - last_act_ms))
		var detail_lbl := Label.new()
		detail_lbl.text = _tr("peer_details") % [
			cwd if not cwd.is_empty() else "—",
			last_cmd if not last_cmd.is_empty() else "—",
			_tr("ago_prefix") % ago_str,
			req_count,
		]
		detail_lbl.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		info_col.add_child(detail_lbl)

		var peer_id := int(peer.get("peer_id", -1))
		var disc_btn := Button.new()
		disc_btn.text = _tr("disconnect")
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
		_agents_bin_label.text = _tr("not_found_hint")
		_agents_bin_label.add_theme_color_override("font_color", _editor_color(&"warning_color", Color(0.95, 0.78, 0.35)))

	_copy_cargo_btn.visible = not has_bin
	_install_cargo_btn.visible = not has_bin
	_install_cargo_btn.disabled = _busy_cargo
	_refresh_agents_btn.disabled = not has_bin or _busy_install

	_clear_children(_agents_list)
	if not has_bin:
		_agents_empty_label.visible = true
		_agents_empty_label.text = _tr("agents_missing_bin")
		return

	if _detected_agents.is_empty():
		_agents_empty_label.visible = true
		_agents_empty_label.text = _tr("agents_none")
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
		inst_badge.text = _tr("badge_installed") if cli_installed else _tr("badge_not_found")
		inst_badge.add_theme_color_override(
			"font_color",
			_editor_color(&"success_color", Color(0.45, 0.85, 0.45)) if cli_installed else _editor_color(&"warning_color", Color(0.75, 0.75, 0.75))
		)
		top_line.add_child(inst_badge)

		var cfg_badge := Label.new()
		if connected:
			cfg_badge.text = _tr("badge_connected")
			cfg_badge.add_theme_color_override("font_color", _editor_color(&"success_color", Color(0.45, 0.85, 0.45)))
		elif configured:
			cfg_badge.text = _tr("badge_configured")
			cfg_badge.add_theme_color_override("font_color", _editor_color(&"accent_color", Color(0.45, 0.75, 0.98)))
		else:
			cfg_badge.text = _tr("badge_not_configured")
			cfg_badge.add_theme_color_override("font_color", _editor_color(&"warning_color", Color(0.95, 0.78, 0.35)))
		top_line.add_child(cfg_badge)

		var path_lbl := Label.new()
		path_lbl.text = _tr("file_prefix") % (target_path if not target_path.is_empty() else "—")
		path_lbl.text_overrun_behavior = TextServer.OVERRUN_TRIM_ELLIPSIS
		info_col.add_child(path_lbl)

		var btn_install := Button.new()
		btn_install.text = _tr("btn_install_connect")
		btn_install.disabled = _busy_install
		btn_install.pressed.connect(_on_install_agent_pressed.bind(client_id, display_name, connect_hint, effective_scope))
		row.add_child(btn_install)

		var btn_test := Button.new()
		btn_test.text = _tr("btn_test")
		btn_test.disabled = _busy_install
		btn_test.pressed.connect(_on_test_agent_pressed.bind(display_name))
		row.add_child(btn_test)

		var btn_remove := Button.new()
		btn_remove.text = _tr("btn_remove")
		btn_remove.disabled = _busy_install or not configured
		btn_remove.pressed.connect(_on_remove_agent_pressed.bind(client_id, display_name, effective_scope))
		row.add_child(btn_remove)

		var btn_copy := Button.new()
		btn_copy.text = _tr("btn_copy_config")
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
		_set_feedback(_tr("fb_detect_failed") % [exit_code, stdout_text.strip_edges()], "error")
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
	fd.title = _tr("locate_dialog_title")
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
	_set_feedback(_tr("fb_cargo_copied"), "info")


func _on_install_cargo_pressed() -> void:
	var cargo_bin := _cli_runner.find_cargo()
	if cargo_bin.is_empty():
		_set_feedback(_tr("fb_cargo_missing"), "error")
		return
	_busy_cargo = true
	_refresh_agents_ui()
	_set_feedback(_tr("fb_cargo_installing"), "info")
	_cli_runner.run_cargo_install(cargo_bin, _on_cargo_install_completed)


func _on_cargo_install_completed(exit_code: int, stdout_text: String, _parsed: Variant) -> void:
	_busy_cargo = false
	if exit_code == 0:
		_set_feedback(_tr("fb_cargo_ok"), "success")
		_refresh_binary_and_agents()
	else:
		_set_feedback(_tr("fb_cargo_err") % [exit_code, stdout_text.strip_edges()], "error")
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
	_set_feedback(_tr("fb_configuring") % [display_name, effective_scope], "info")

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
		_set_feedback(_tr("fb_install_err") % [display_name, exit_code, stdout_text.strip_edges()], "error")
		_refresh_agents_ui()
		return

	_set_feedback(_tr("fb_doctor_running") % display_name, "info")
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
		_set_feedback(_tr("fb_doctor_failed") % [display_name, _format_doctor_result(exit_code, stdout_text, parsed)], "warning")
		return

	# Check if a peer already connected during install/doctor or start 10s watch
	_pending_connect_agent_id = client_id
	_pending_connect_agent_name = display_name
	_pending_connect_hint = connect_hint
	_pending_connect_baseline_ids = baseline
	_pending_connect_deadline_ms = Time.get_ticks_msec() + AUTO_CONNECT_WATCH_MS

	if not _check_pending_connect():
		_set_feedback(_tr("fb_waiting_connect") % display_name, "info")


func _on_test_agent_pressed(display_name: String) -> void:
	if _binary_path.is_empty() or _plugin == null:
		return
	var status: Dictionary = _plugin.get_server_status()
	var ws_url := str(status.get("url", "ws://127.0.0.1:6080"))
	_set_feedback(_tr("fb_testing") % [display_name, ws_url], "info")
	_cli_runner.run_doctor(_binary_path, ws_url, func(exit_code: int, stdout_text: String, parsed: Variant) -> void:
		var msg := _format_doctor_result(exit_code, stdout_text, parsed)
		_set_feedback(_tr("fb_doctor_result") % [display_name, msg], "success" if exit_code == 0 else "error")
	)


func _on_remove_agent_pressed(client_id: String, display_name: String, scope: String = "") -> void:
	if _binary_path.is_empty():
		return
	var effective_scope := scope if not scope.is_empty() else _current_scope()
	var project_dir := _get_project_dir()
	_busy_install = true
	_refresh_agents_ui()
	_set_feedback(_tr("fb_removing") % [display_name, effective_scope], "info")
	_cli_runner.run_remove_agent(_binary_path, client_id, project_dir, effective_scope, func(exit_code: int, stdout_text: String, _parsed: Variant) -> void:
		_busy_install = false
		if exit_code == 0:
			_set_feedback(_tr("fb_removed") % [display_name, effective_scope], "success")
			_detect_agents()
		else:
			_set_feedback(_tr("fb_remove_err") % [display_name, exit_code, stdout_text.strip_edges()], "error")
			_refresh_agents_ui()
	)


func _on_copy_agent_config_pressed(client_id: String, display_name: String, scope: String = "") -> void:
	var port := int(round(_port_spin.value)) if _port_spin != null else 6080
	var effective_scope := scope if not scope.is_empty() else _current_scope()
	if _binary_path.is_empty():
		DisplayServer.clipboard_set(_build_fallback_snippet(client_id, "godot-bridge-mcp", port))
		_set_feedback(_tr("fb_snippet_placeholder") % display_name, "info")
		return

	_cli_runner.run_mcp_config_snippet(_binary_path, client_id, effective_scope, port, func(exit_code: int, stdout_text: String, _parsed: Variant) -> void:
		var snippet := stdout_text.strip_edges() if exit_code == 0 and not stdout_text.strip_edges().is_empty() else _build_fallback_snippet(client_id, _binary_path, port)
		DisplayServer.clipboard_set(snippet)
		_set_feedback(_tr("fb_snippet_copied") % display_name, "success")
	)


func _on_clear_activity_pressed() -> void:
	if _peer_tracker != null:
		_peer_tracker.clear_activity_log()


func _on_toggle_guide_pressed() -> void:
	if _guide_body == null or _guide_toggle_btn == null:
		return
	_guide_body.visible = not _guide_body.visible
	_guide_toggle_btn.text = ("▼ " if _guide_body.visible else "▶ ") + _tr("guide_title")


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
			_set_feedback(_tr("fb_connected_auto") % label_name, "success")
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
	return "OK" if exit_code == 0 else (_tr("exit_code") % exit_code)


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


func _tr(key: String) -> String:
	var table: Dictionary = TRANSLATIONS.get(_lang, TRANSLATIONS["en"])
	if table.has(key):
		return str(table[key])
	var fallback: Dictionary = TRANSLATIONS["en"]
	return str(fallback.get(key, key))


func _lang_to_index(lang: String) -> int:
	match lang:
		"pt_BR":
			return 1
		"zh_CN":
			return 2
		_:
			return 0


func _on_lang_selected(index: int) -> void:
	match index:
		1:
			_lang = "pt_BR"
		2:
			_lang = "zh_CN"
		_:
			_lang = "en"
	if _plugin != null and _plugin.has_method(&"set_language_setting"):
		_plugin.set_language_setting(_lang)
	_apply_language()
	_refresh_all()


func _apply_language() -> void:
	if not _ui_built:
		return
	if _lang_option != null:
		_lang_option.selected = _lang_to_index(_lang)
	if _copy_url_btn != null:
		_copy_url_btn.text = _tr("copy_url")
	if _port_lbl != null:
		_port_lbl.text = _tr("port_label")
	if _restart_server_btn != null:
		_restart_server_btn.text = _tr("restart")
	if _tabs != null:
		_tabs.set_tab_title(1, _tr("tab_agents"))
		_tabs.set_tab_title(2, _tr("tab_activity"))
	if _summary_bin_key != null:
		_summary_bin_key.text = _tr("cli_binary_key")
	if _summary_probe_key != null:
		_summary_probe_key.text = _tr("runtime_probe_key")
	if _summary_editor_key != null:
		_summary_editor_key.text = _tr("editor_key")
	if _peers_section_lbl != null:
		_peers_section_lbl.text = _tr("connected_agents")
	if _peers_empty_label != null:
		_peers_empty_label.text = _tr("no_peers")
	if _agents_bin_key != null:
		_agents_bin_key.text = _tr("binary_label")
	if _rescan_bin_btn != null:
		_rescan_bin_btn.text = _tr("rescan")
	if _locate_bin_btn != null:
		_locate_bin_btn.text = _tr("locate")
	if _copy_cargo_btn != null:
		_copy_cargo_btn.text = _tr("copy_cargo")
	if _install_cargo_btn != null:
		_install_cargo_btn.text = _tr("install_cargo")
	if _scope_lbl != null:
		_scope_lbl.text = _tr("scope_label")
	if _scope_option != null:
		_scope_option.set_item_text(0, _tr("scope_project"))
		_scope_option.set_item_text(1, _tr("scope_global"))
	if _refresh_agents_btn != null:
		_refresh_agents_btn.text = _tr("refresh")
	if _activity_title_lbl != null:
		_activity_title_lbl.text = _tr("recent_commands")
	if _activity_clear_btn != null:
		_activity_clear_btn.text = _tr("clear")
	if _activity_empty_label != null:
		_activity_empty_label.text = _tr("no_activity")
	if _guide_toggle_btn != null and _guide_body != null:
		_guide_toggle_btn.text = ("▼ " if _guide_body.visible else "▶ ") + _tr("guide_title")
	if _copy_generic_mcp_btn != null:
		_copy_generic_mcp_btn.text = _tr("copy_generic_mcp")
	if _tools_lbl != null:
		_tools_lbl.text = _tr("guide_body")


func _clear_children(container: Node) -> void:
	for child in container.get_children():
		container.remove_child(child)
		child.queue_free()
