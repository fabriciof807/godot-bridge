use futures_util::{SinkExt, StreamExt};
use godot_bridge_mcp::cli::{
    detect_agents, enable_plugin_in_project_godot, install_addon, parse_args, remove_mcp_config,
    remove_mcp_config_at, render_mcp_config, render_mcp_config_with_port,
    resolve_mcp_config_target, run_doctor, write_mcp_config, write_mcp_config_at, Command,
    ConfigScope, McpClient,
};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_tungstenite::accept_async;
use tokio_tungstenite::tungstenite::Message;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn temp_dir(label: &str) -> PathBuf {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "godot_bridge_cli_test_{}_{}_{}",
        std::process::id(),
        id,
        label
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

#[test]
fn parse_args_defaults_to_serve_and_handles_flags() {
    assert_eq!(parse_args(["godot-bridge-mcp"]).unwrap(), Command::Serve);
    assert_eq!(
        parse_args(["godot-bridge-mcp", "--help"]).unwrap(),
        Command::Help
    );
    assert_eq!(
        parse_args(["godot-bridge-mcp", "-h"]).unwrap(),
        Command::Help
    );
    assert_eq!(
        parse_args(["godot-bridge-mcp", "--version"]).unwrap(),
        Command::Version
    );
    assert_eq!(
        parse_args(["godot-bridge-mcp", "-V"]).unwrap(),
        Command::Version
    );
    assert_eq!(
        parse_args(["godot-bridge-mcp", "install-addon", "/tmp/proj", "--force"]).unwrap(),
        Command::InstallAddon {
            project_dir: PathBuf::from("/tmp/proj"),
            force: true,
        }
    );
    assert_eq!(
        parse_args([
            "godot-bridge-mcp",
            "mcp-config",
            "claude",
            "--write",
            "/tmp/proj"
        ])
        .unwrap(),
        Command::McpConfig {
            client: McpClient::Claude,
            write_dir: Some(PathBuf::from("/tmp/proj")),
            scope: ConfigScope::Project,
            port: None,
            remove: false,
        }
    );
    assert_eq!(
        parse_args([
            "godot-bridge-mcp",
            "mcp-config",
            "pi",
            "--scope",
            "global",
            "--port",
            "6081"
        ])
        .unwrap(),
        Command::McpConfig {
            client: McpClient::Pi,
            write_dir: None,
            scope: ConfigScope::Global,
            port: Some(6081),
            remove: false,
        }
    );
    assert_eq!(
        parse_args([
            "godot-bridge-mcp",
            "mcp-config",
            "agy",
            "--write",
            "/tmp/proj"
        ])
        .unwrap(),
        Command::McpConfig {
            client: McpClient::AntigravityCli,
            write_dir: Some(PathBuf::from("/tmp/proj")),
            scope: ConfigScope::Global,
            port: None,
            remove: false,
        }
    );
    assert_eq!(
        parse_args([
            "godot-bridge-mcp",
            "mcp-config",
            "antigravity-desktop",
            "--scope",
            "project",
            "--remove"
        ])
        .unwrap(),
        Command::McpConfig {
            client: McpClient::AntigravityDesktop,
            write_dir: None,
            scope: ConfigScope::Global,
            port: None,
            remove: true,
        }
    );
    assert_eq!(
        parse_args([
            "godot-bridge-mcp",
            "agents",
            "detect",
            "--project",
            "/tmp/proj",
            "--json"
        ])
        .unwrap(),
        Command::AgentsDetect {
            project_dir: Some(PathBuf::from("/tmp/proj")),
            json: true,
        }
    );
    assert_eq!(
        parse_args([
            "godot-bridge-mcp",
            "doctor",
            "--url",
            "ws://127.0.0.1:6085",
            "--json"
        ])
        .unwrap(),
        Command::Doctor {
            url: Some("ws://127.0.0.1:6085".to_string()),
            json: true,
        }
    );
    assert!(parse_args(["godot-bridge-mcp", "mcp-config", "unknown"]).is_err());
    assert!(parse_args(["godot-bridge-mcp", "mcp-config", "pi", "--port", "0"]).is_err());
    assert!(parse_args(["godot-bridge-mcp", "mcp-config", "pi", "--port", "abc"]).is_err());
    assert!(parse_args(["godot-bridge-mcp", "mcp-config", "pi", "--scope", "bad"]).is_err());
    assert!(parse_args(["godot-bridge-mcp", "agents"]).is_err());
    assert!(parse_args(["godot-bridge-mcp", "agents", "unknown"]).is_err());
    assert!(parse_args(["godot-bridge-mcp", "install-addon"]).is_err());
}

#[test]
fn install_addon_requires_project_godot() {
    let dir = temp_dir("missing_project");
    let err = install_addon(&dir, false).unwrap_err();
    assert!(
        err.contains("project.godot"),
        "unexpected error message: {err}"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn install_addon_creates_files_enables_plugin_and_is_idempotent() {
    let dir = temp_dir("fresh_install");
    let project_godot = dir.join("project.godot");
    fs::write(
        &project_godot,
        "; Engine configuration file.\nconfig_version=5\n\n[application]\n\nconfig/name=\"Demo\"\n",
    )
    .unwrap();

    let first = install_addon(&dir, false).expect("first install");
    assert!(first.created >= 9, "expected addon files created");
    assert_eq!(first.updated, 0);
    assert!(first.plugin_enabled_changed);

    assert!(dir.join("addons/godot_bridge/plugin.cfg").is_file());
    assert!(dir.join("addons/godot_bridge/plugin.gd").is_file());
    assert!(dir
        .join("addons/godot_bridge/runtime/runtime_probe.gd")
        .is_file());
    assert!(dir
        .join("addons/godot_bridge/shared/variant_codec.gd")
        .is_file());

    let content = fs::read_to_string(&project_godot).unwrap();
    assert!(content.contains("[editor_plugins]"));
    assert!(content.contains("enabled=PackedStringArray(\"res://addons/godot_bridge/plugin.cfg\")"));

    // Idempotent second run
    let second = install_addon(&dir, false).expect("second install");
    assert_eq!(second.created, 0);
    assert_eq!(second.updated, 0);
    assert_eq!(second.unchanged, first.created);
    assert!(!second.plugin_enabled_changed);

    // Modified file fails without --force, succeeds with --force
    let cfg_path = dir.join("addons/godot_bridge/plugin.cfg");
    fs::write(&cfg_path, "modified").unwrap();
    let conflict = install_addon(&dir, false).unwrap_err();
    assert!(conflict.contains("--force"), "unexpected error: {conflict}");

    let forced = install_addon(&dir, true).expect("forced install");
    assert_eq!(forced.updated, 1);
    assert_ne!(fs::read_to_string(&cfg_path).unwrap(), "modified");

    // Pre-existing .uid files in the target project must never be overwritten, even with --force
    let probe_uid = dir.join("addons/godot_bridge/runtime/runtime_probe.gd.uid");
    fs::write(&probe_uid, "uid://custom_project_uid\n").unwrap();
    let forced_uid = install_addon(&dir, true).expect("forced install preserves uid");
    assert_eq!(forced_uid.updated, 0);
    assert_eq!(
        fs::read_to_string(&probe_uid).unwrap(),
        "uid://custom_project_uid\n"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn enable_plugin_merges_existing_editor_plugins_without_duplication() {
    let existing = "\
config_version=5

[application]
config/name=\"Test\"

[editor_plugins]

enabled=PackedStringArray(\"res://addons/other/plugin.cfg\")

[rendering]
renderer/rendering_method=\"forward_plus\"
";
    let (updated, changed) = enable_plugin_in_project_godot(existing);
    assert!(changed);
    assert!(updated.contains(
        "enabled=PackedStringArray(\"res://addons/other/plugin.cfg\", \"res://addons/godot_bridge/plugin.cfg\")"
    ));
    assert!(updated.contains("[rendering]"));

    let (again, changed_again) = enable_plugin_in_project_godot(&updated);
    assert!(!changed_again);
    assert_eq!(again, updated);
}

#[test]
fn enable_plugin_adds_enabled_key_to_empty_editor_plugins_section() {
    let existing = "\
config_version=5

[editor_plugins]

[rendering]
";
    let (updated, changed) = enable_plugin_in_project_godot(existing);
    assert!(changed);
    assert!(updated.contains(
        "[editor_plugins]\n\nenabled=PackedStringArray(\"res://addons/godot_bridge/plugin.cfg\")"
    ));
    assert!(updated.contains("[rendering]"));
}

#[test]
fn mcp_config_renders_and_merges_json_preserving_other_servers() {
    let dir = temp_dir("mcp_json_merge");
    let bin = Path::new("/usr/local/bin/godot-bridge-mcp");

    let snippet = render_mcp_config(McpClient::Claude, bin);
    let parsed_snippet: Value = serde_json::from_str(&snippet).unwrap();
    assert_eq!(
        parsed_snippet["mcpServers"]["godot-bridge"]["command"],
        "/usr/local/bin/godot-bridge-mcp"
    );
    assert_eq!(
        parsed_snippet["mcpServers"]["godot-bridge"]["type"],
        "stdio"
    );

    // Pre-existing .mcp.json with another server and extra top-level key
    fs::write(
        dir.join(".mcp.json"),
        r#"{
  "customKey": true,
  "mcpServers": {
    "other-server": {
      "type": "stdio",
      "command": "npx",
      "args": ["-y", "other"]
    }
  }
}
"#,
    )
    .unwrap();

    let written = write_mcp_config(McpClient::Claude, &dir, bin).unwrap();
    assert_eq!(written, dir.join(".mcp.json"));

    let merged: Value = serde_json::from_str(&fs::read_to_string(&written).unwrap()).unwrap();
    assert_eq!(merged["customKey"], true);
    assert_eq!(merged["mcpServers"]["other-server"]["command"], "npx");
    assert_eq!(
        merged["mcpServers"]["godot-bridge"]["command"],
        "/usr/local/bin/godot-bridge-mcp"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mcp_config_merges_opencode_and_codex_preserving_existing_entries() {
    let dir = temp_dir("mcp_opencode_codex");
    let bin = Path::new("/opt/bin/godot-bridge-mcp");

    // OpenCode
    fs::write(
        dir.join("opencode.json"),
        r#"{
  "theme": "dark",
  "mcp": {
    "existing": {
      "type": "local",
      "command": ["echo", "hi"]
    }
  }
}"#,
    )
    .unwrap();
    let oc_path = write_mcp_config(McpClient::Opencode, &dir, bin).unwrap();
    let oc_val: Value = serde_json::from_str(&fs::read_to_string(&oc_path).unwrap()).unwrap();
    assert_eq!(oc_val["theme"], "dark");
    assert_eq!(oc_val["mcp"]["existing"]["type"], "local");
    assert_eq!(oc_val["mcp"]["godot-bridge"]["type"], "local");
    assert_eq!(
        oc_val["mcp"]["godot-bridge"]["command"][0],
        "/opt/bin/godot-bridge-mcp"
    );

    // Codex
    fs::create_dir_all(dir.join(".codex")).unwrap();
    fs::write(
        dir.join(".codex/config.toml"),
        "model = \"o3\"\n\n[mcp_servers.other]\ncommand = \"npx\"\nargs = []\n",
    )
    .unwrap();
    let codex_path = write_mcp_config(McpClient::Codex, &dir, bin).unwrap();
    let codex_text = fs::read_to_string(&codex_path).unwrap();
    assert!(codex_text.contains("model = \"o3\""));
    assert!(codex_text.contains("[mcp_servers.other]"));
    assert!(codex_text.contains("[mcp_servers.godot-bridge]"));
    assert!(codex_text.contains("command = \"/opt/bin/godot-bridge-mcp\""));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mcp_config_supports_pi_and_antigravity_clients_with_scope_resolution() {
    let dir = temp_dir("pi_and_ag");
    let proj = dir.join("proj");
    let home = dir.join("home");
    fs::create_dir_all(&proj).unwrap();
    fs::create_dir_all(&home).unwrap();
    let bin = Path::new("/usr/local/bin/godot-bridge-mcp");

    // Pi project scope -> .pi/mcp.json
    let pi_proj_target = resolve_mcp_config_target(
        McpClient::Pi,
        ConfigScope::Project,
        Some(&proj),
        Some(&home),
    )
    .unwrap();
    assert_eq!(pi_proj_target, proj.join(".pi/mcp.json"));
    write_mcp_config_at(McpClient::Pi, &pi_proj_target, bin, None).unwrap();
    let pi_proj_val: Value =
        serde_json::from_str(&fs::read_to_string(&pi_proj_target).unwrap()).unwrap();
    assert_eq!(
        pi_proj_val["mcpServers"]["godot-bridge"]["command"],
        "/usr/local/bin/godot-bridge-mcp"
    );
    assert_eq!(pi_proj_val["mcpServers"]["godot-bridge"]["args"], json!([]));

    // Pi global scope -> ~/.pi/agent/mcp.json
    let pi_global_target =
        resolve_mcp_config_target(McpClient::Pi, ConfigScope::Global, None, Some(&home)).unwrap();
    assert_eq!(pi_global_target, home.join(".pi/agent/mcp.json"));

    // Antigravity CLI falls back to global even when --write / project scope is passed
    let ag_cli_target = resolve_mcp_config_target(
        McpClient::AntigravityCli,
        ConfigScope::Project,
        Some(&proj),
        Some(&home),
    )
    .unwrap();
    assert_eq!(ag_cli_target, home.join(".gemini/config/mcp_config.json"));
    write_mcp_config_at(McpClient::AntigravityCli, &ag_cli_target, bin, None).unwrap();
    let ag_cli_val: Value =
        serde_json::from_str(&fs::read_to_string(&ag_cli_target).unwrap()).unwrap();
    assert_eq!(
        ag_cli_val["mcpServers"]["godot-bridge"]["command"],
        "/usr/local/bin/godot-bridge-mcp"
    );

    // Antigravity Desktop uses ~/.gemini/config/mcp_config.json unless ~/.gemini/antigravity/mcp_config.json exists
    let ag_desk_default = resolve_mcp_config_target(
        McpClient::AntigravityDesktop,
        ConfigScope::Global,
        None,
        Some(&home),
    )
    .unwrap();
    assert_eq!(ag_desk_default, home.join(".gemini/config/mcp_config.json"));

    let ag_desk_alt = home.join(".gemini/antigravity/mcp_config.json");
    fs::create_dir_all(ag_desk_alt.parent().unwrap()).unwrap();
    fs::write(
        &ag_desk_alt,
        r#"{"mcpServers":{"existing":{"command":"x"}}}"#,
    )
    .unwrap();

    let ag_desk_existing = resolve_mcp_config_target(
        McpClient::AntigravityDesktop,
        ConfigScope::Global,
        None,
        Some(&home),
    )
    .unwrap();
    assert_eq!(ag_desk_existing, ag_desk_alt);
    write_mcp_config_at(McpClient::AntigravityDesktop, &ag_desk_existing, bin, None).unwrap();
    let ag_desk_val: Value =
        serde_json::from_str(&fs::read_to_string(&ag_desk_existing).unwrap()).unwrap();
    assert_eq!(ag_desk_val["mcpServers"]["existing"]["command"], "x");
    assert_eq!(
        ag_desk_val["mcpServers"]["godot-bridge"]["command"],
        "/usr/local/bin/godot-bridge-mcp"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mcp_config_port_injects_and_clears_env_across_formats() {
    let dir = temp_dir("port_env");
    let bin = Path::new("/opt/bin/godot-bridge-mcp");

    // Port 6080 (default) must NOT inject env
    let default_json: Value =
        serde_json::from_str(&render_mcp_config_with_port(McpClient::Pi, bin, Some(6080))).unwrap();
    assert!(default_json["mcpServers"]["godot-bridge"]
        .get("env")
        .is_none());

    // Port 6081 injects env in JSON
    let json_6081: Value =
        serde_json::from_str(&render_mcp_config_with_port(McpClient::Pi, bin, Some(6081))).unwrap();
    assert_eq!(
        json_6081["mcpServers"]["godot-bridge"]["env"]["GODOT_BRIDGE_PORT"],
        "6081"
    );

    // Port 6082 injects environment in OpenCode
    let oc_6082: Value = serde_json::from_str(&render_mcp_config_with_port(
        McpClient::Opencode,
        bin,
        Some(6082),
    ))
    .unwrap();
    assert_eq!(
        oc_6082["mcp"]["godot-bridge"]["environment"]["GODOT_BRIDGE_PORT"],
        "6082"
    );

    // Port 6083 injects [mcp_servers.godot-bridge.env] in Codex TOML and clears when rewritten without port
    let codex_target = dir.join(".codex/config.toml");
    write_mcp_config_at(McpClient::Codex, &codex_target, bin, Some(6083)).unwrap();
    let codex_with_port = fs::read_to_string(&codex_target).unwrap();
    assert!(codex_with_port.contains("[mcp_servers.godot-bridge.env]"));
    assert!(codex_with_port.contains("GODOT_BRIDGE_PORT = \"6083\""));

    write_mcp_config_at(McpClient::Codex, &codex_target, bin, None).unwrap();
    let codex_no_port = fs::read_to_string(&codex_target).unwrap();
    assert!(codex_no_port.contains("[mcp_servers.godot-bridge]"));
    assert!(!codex_no_port.contains("GODOT_BRIDGE_PORT"));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn mcp_config_remove_is_idempotent_and_preserves_siblings() {
    let dir = temp_dir("remove_mcp");
    let bin = Path::new("/opt/bin/godot-bridge-mcp");

    // Removing when file doesn't exist is idempotent
    assert!(!remove_mcp_config(McpClient::Pi, &dir).unwrap());
    assert!(!remove_mcp_config(McpClient::Codex, &dir).unwrap());
    assert!(!dir.join(".pi/mcp.json").exists());

    // JSON (Pi)
    let pi_target = dir.join(".pi/mcp.json");
    fs::create_dir_all(pi_target.parent().unwrap()).unwrap();
    fs::write(
        &pi_target,
        r#"{
  "extra": 42,
  "mcpServers": {
    "other": { "command": "npx", "args": [] }
  }
}"#,
    )
    .unwrap();
    write_mcp_config_at(McpClient::Pi, &pi_target, bin, Some(6085)).unwrap();
    assert!(remove_mcp_config(McpClient::Pi, &dir).unwrap());
    let pi_after: Value = serde_json::from_str(&fs::read_to_string(&pi_target).unwrap()).unwrap();
    assert_eq!(pi_after["extra"], 42);
    assert_eq!(pi_after["mcpServers"]["other"]["command"], "npx");
    assert!(pi_after["mcpServers"].get("godot-bridge").is_none());
    // Second removal is a no-op
    assert!(!remove_mcp_config(McpClient::Pi, &dir).unwrap());

    // OpenCode
    let oc_target = dir.join("opencode.json");
    fs::write(
        &oc_target,
        r#"{"mcp":{"sibling":{"type":"local","command":["echo"]}}}"#,
    )
    .unwrap();
    write_mcp_config_at(McpClient::Opencode, &oc_target, bin, None).unwrap();
    assert!(remove_mcp_config(McpClient::Opencode, &dir).unwrap());
    let oc_after: Value = serde_json::from_str(&fs::read_to_string(&oc_target).unwrap()).unwrap();
    assert_eq!(oc_after["mcp"]["sibling"]["type"], "local");
    assert!(oc_after["mcp"].get("godot-bridge").is_none());

    // Codex TOML (with env subtable and sibling servers)
    let codex_target = dir.join(".codex/config.toml");
    fs::create_dir_all(codex_target.parent().unwrap()).unwrap();
    fs::write(
        &codex_target,
        "model = \"o3\"\n\n[mcp_servers.alpha]\ncommand = \"a\"\n\n[mcp_servers.beta]\ncommand = \"b\"\n",
    )
    .unwrap();
    write_mcp_config_at(McpClient::Codex, &codex_target, bin, Some(6089)).unwrap();
    assert!(remove_mcp_config_at(McpClient::Codex, &codex_target).unwrap());
    let codex_after = fs::read_to_string(&codex_target).unwrap();
    assert!(codex_after.contains("model = \"o3\""));
    assert!(codex_after.contains("[mcp_servers.alpha]"));
    assert!(codex_after.contains("[mcp_servers.beta]"));
    assert!(!codex_after.contains("godot-bridge"));
    assert!(!codex_after.contains("GODOT_BRIDGE_PORT"));
    assert!(!remove_mcp_config_at(McpClient::Codex, &codex_target).unwrap());

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn detect_agents_reports_installed_configured_and_legacy_gemini_correctly() {
    let dir = temp_dir("agents_detect");
    let proj = dir.join("proj");
    let home = dir.join("home");
    let bin_dir = dir.join("bin");
    fs::create_dir_all(&proj).unwrap();
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&bin_dir).unwrap();

    // Create fake executables in bin_dir for pi and agy
    let make_fake_bin = |name: &str| {
        #[cfg(windows)]
        let path = bin_dir.join(format!("{name}.exe"));
        #[cfg(not(windows))]
        let path = bin_dir.join(name);
        fs::write(&path, "#!/bin/sh\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = fs::metadata(&path).unwrap().permissions();
            perms.set_mode(0o755);
            fs::set_permissions(&path, perms).unwrap();
        }
        path
    };
    let pi_bin = make_fake_bin("pi");
    let agy_bin = make_fake_bin("agy");

    // Mark claude and antigravity-desktop installed via directories
    fs::create_dir_all(home.join(".claude")).unwrap();
    fs::create_dir_all(home.join(".gemini/antigravity")).unwrap();

    // Configure pi at project scope and cursor at global scope (without ~/.cursor dir before write -> actually ~/.cursor is created),
    // and configure opencode? Wait: ~/.claude.json is a file outside ~/.claude; let's configure codex globally AND cursor project-only without cursor installed.
    let self_bin = Path::new("/opt/godot-bridge-mcp");
    write_mcp_config_at(McpClient::Pi, &proj.join(".pi/mcp.json"), self_bin, None).unwrap();
    write_mcp_config_at(
        McpClient::Cursor,
        &proj.join(".cursor/mcp.json"),
        self_bin,
        None,
    )
    .unwrap();
    write_mcp_config_at(
        McpClient::Codex,
        &home.join(".codex/config.toml"),
        self_bin,
        None,
    )
    .unwrap();

    let report = detect_agents(
        Some(&proj),
        self_bin,
        Some(&home),
        Some(bin_dir.as_os_str()),
    );
    let json_val = serde_json::to_value(&report).unwrap();
    assert_eq!(json_val["binary_path"], "/opt/godot-bridge-mcp");
    assert_eq!(json_val["version"], env!("CARGO_PKG_VERSION"));

    let agents = json_val["agents"].as_array().unwrap();
    let ids: Vec<&str> = agents.iter().map(|a| a["id"].as_str().unwrap()).collect();
    // Legacy gemini must NOT be present when neither installed nor configured
    assert_eq!(
        ids,
        vec![
            "claude",
            "cursor",
            "codex",
            "opencode",
            "pi",
            "antigravity-cli",
            "antigravity-desktop"
        ]
    );

    let find = |id: &str| -> &Value { agents.iter().find(|a| a["id"] == id).unwrap() };

    let pi = find("pi");
    assert_eq!(pi["display_name"], "Pi");
    assert_eq!(pi["installed"], true);
    assert_eq!(pi["binary_path"], pi_bin.to_string_lossy().as_ref());
    assert_eq!(pi["configured_project"], true);
    assert_eq!(pi["configured_global"], false);
    assert_eq!(
        pi["project_config_path"],
        proj.join(".pi/mcp.json").to_string_lossy().as_ref()
    );
    assert_eq!(
        pi["global_config_path"],
        home.join(".pi/agent/mcp.json").to_string_lossy().as_ref()
    );
    assert_eq!(pi["supports_project_scope"], true);
    assert!(pi["connect_hint"].as_str().unwrap().contains("Pi"));

    let ag_cli = find("antigravity-cli");
    assert_eq!(ag_cli["installed"], true);
    assert_eq!(ag_cli["binary_path"], agy_bin.to_string_lossy().as_ref());
    assert_eq!(ag_cli["supports_project_scope"], false);
    assert!(ag_cli["project_config_path"].is_null());

    let ag_desk = find("antigravity-desktop");
    assert_eq!(ag_desk["installed"], true);
    assert!(ag_desk["binary_path"].is_null());
    assert_eq!(ag_desk["supports_project_scope"], false);
    assert!(ag_desk["project_config_path"].is_null());

    let cursor = find("cursor");
    assert_eq!(cursor["installed"], false);
    assert_eq!(cursor["configured_project"], true);
    assert_eq!(cursor["configured_global"], false);

    let codex = find("codex");
    assert_eq!(codex["installed"], true);
    assert_eq!(codex["configured_global"], true);
    assert_eq!(codex["configured_project"], false);

    // Without project_dir, project_config_path must be null
    let no_proj_report = detect_agents(None, self_bin, Some(&home), Some(bin_dir.as_os_str()));
    assert!(no_proj_report.agents[0].project_config_path.is_none());

    // Now create ~/.gemini/settings.json -> legacy gemini must appear
    fs::create_dir_all(home.join(".gemini")).unwrap();
    fs::write(home.join(".gemini/settings.json"), "{}").unwrap();
    let with_gemini = detect_agents(
        Some(&proj),
        self_bin,
        Some(&home),
        Some(bin_dir.as_os_str()),
    );
    let gemini = with_gemini
        .agents
        .iter()
        .find(|a| a.id == "gemini")
        .expect("gemini should be included when ~/.gemini/settings.json exists");
    assert!(gemini.installed);

    let _ = fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn doctor_reports_ok_with_latency_and_identity_against_mock_ws_and_handles_failure() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let url = format!("ws://{addr}");
    let (tx, mut rx) = mpsc::unbounded_channel::<(String, Value)>();

    tokio::spawn(async move {
        if let Ok((stream, _)) = listener.accept().await {
            let mut ws = accept_async(stream).await.unwrap();
            while let Some(Ok(Message::Text(text))) = ws.next().await {
                let req: Value = serde_json::from_str(&text).unwrap();
                let id = req["id"].as_str().unwrap().to_string();
                let cmd = req["cmd"].as_str().unwrap().to_string();
                let params = req["params"].clone();
                let _ = tx.send((cmd.clone(), params));

                let resp = if cmd == "bridge.hello" {
                    json!({ "id": id, "ok": true, "result": { "accepted": true } })
                } else {
                    json!({
                        "id": id,
                        "ok": true,
                        "result": {
                            "godot_version": "4.4.1",
                            "project_name": "SpaceGame",
                            "active_scene": "res://main.tscn",
                            "runtime_state": "stopped"
                        }
                    })
                };
                if ws
                    .send(Message::Text(serde_json::to_string(&resp).unwrap().into()))
                    .await
                    .is_err()
                {
                    break;
                }
            }
        }
    });

    let report = run_doctor(Some(&url)).await;
    assert!(report.ok);
    assert_eq!(report.url, url);
    assert!(report.latency_ms.is_some());
    assert_eq!(report.godot_version.as_deref(), Some("4.4.1"));
    assert_eq!(report.project_name.as_deref(), Some("SpaceGame"));
    assert_eq!(report.active_scene.as_deref(), Some("res://main.tscn"));
    assert_eq!(report.runtime_state.as_deref(), Some("stopped"));
    assert!(report.error.is_none());

    let (cmd1, params1) = rx.recv().await.unwrap();
    assert_eq!(cmd1, "bridge.hello");
    assert_eq!(params1["client_name"], "godot-bridge-doctor");

    let (cmd2, _) = rx.recv().await.unwrap();
    assert_eq!(cmd2, "godot.status");

    // Verify failure path with --json CLI exit code 1 and valid JSON on stdout
    let dead_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead_url = format!("ws://{}", dead_listener.local_addr().unwrap());
    drop(dead_listener);

    let output = StdCommand::new(env!("CARGO_BIN_EXE_godot-bridge-mcp"))
        .args(["doctor", "--url", &dead_url, "--json"])
        .output()
        .expect("run binary");
    assert_eq!(output.status.code(), Some(1));
    let stdout_json: Value = serde_json::from_slice(&output.stdout).expect("valid JSON on stdout");
    assert_eq!(stdout_json["ok"], false);
    assert_eq!(stdout_json["url"], dead_url);
    assert!(stdout_json["error"].as_str().is_some());
}

#[test]
fn parse_test_subcommand_flags() {
    use godot_bridge_mcp::testing::report::{Suite, SuiteSel};
    use godot_bridge_mcp::testing::{BuildMode, RunParams};
    let cmd = parse_args([
        "godot-bridge-mcp",
        "test",
        "--suite",
        "scene",
        "--filter",
        "foo",
        "--path",
        "a.gd",
        "--path",
        "b.gd",
        "--timeout-ms",
        "5000",
        "--fail-fast",
        "--include-logs",
        "--render",
        "--build",
        "never",
        "--strict-warnings",
        "--project",
        "/tmp/p",
    ])
    .unwrap();
    let Command::Test { params } = cmd else {
        panic!("expected Test")
    };
    let expected = RunParams {
        suite: SuiteSel::One(Suite::Scene),
        filter: Some("foo".into()),
        paths: vec!["a.gd".into(), "b.gd".into()],
        timeout_ms: Some(5000),
        fail_fast: true,
        include_logs: true,
        render: Some(true),
        build: Some(BuildMode::Never),
        strict_warnings: Some(true),
        project: Some(PathBuf::from("/tmp/p")),
    };
    assert_eq!(params, expected);
    assert!(matches!(
        parse_args(["godot-bridge-mcp", "test"]).unwrap(),
        Command::Test { .. }
    ));
}

#[test]
fn parse_test_subcommand_errors() {
    assert!(parse_args(["godot-bridge-mcp", "test", "--suite", "core"]).is_err());
    assert!(parse_args(["godot-bridge-mcp", "test", "--timeout-ms", "10"]).is_err());
    assert!(parse_args(["godot-bridge-mcp", "test", "--timeout-ms", "x"]).is_err());
    assert!(parse_args(["godot-bridge-mcp", "test", "--bogus"]).is_err());
    assert!(parse_args(["godot-bridge-mcp", "test", "--suite"]).is_err());
    assert_eq!(
        parse_args(["godot-bridge-mcp", "test", "--help"]).unwrap(),
        Command::Help
    );
    assert!(godot_bridge_mcp::cli::help_text().contains("godot-bridge-mcp test"));
}

fn run_test_bin(cwd: &Path, args: &[&str]) -> std::process::Output {
    StdCommand::new(env!("CARGO_BIN_EXE_godot-bridge-mcp"))
        .arg("test")
        .args(args)
        .current_dir(cwd)
        .env("GODOT_BRIDGE_URL", "ws://127.0.0.1:1")
        .output()
        .expect("run binary")
}

#[test]
fn test_subcommand_empty_workspace_exits_1_with_no_tests_run() {
    let dir = temp_dir("test_empty");
    let out = run_test_bin(&dir, &[]);
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "stdout={stdout}");
    assert!(stdout.contains("\"kind\":\"no_tests_run\""), "{stdout}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_subcommand_ambiguous_project_exits_2() {
    let dir = temp_dir("test_ambig");
    for sub in ["a", "b"] {
        fs::create_dir_all(dir.join(sub)).unwrap();
        fs::write(dir.join(sub).join("project.godot"), "").unwrap();
    }
    let out = run_test_bin(&dir, &["--project", dir.to_str().unwrap()]);
    assert_eq!(
        out.status.code(),
        Some(2),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!out.stderr.is_empty());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_subcommand_usage_error_exits_2() {
    let dir = temp_dir("test_usage");
    let out = run_test_bin(&dir, &["--suite", "core"]);
    assert_eq!(out.status.code(), Some(2));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn parse_check_subcommand_flags_and_exit_codes() {
    use godot_bridge_mcp::checking::{CheckKind, CheckParams};
    use godot_bridge_mcp::testing::BuildMode;

    let cmd = parse_args([
        "godot-bridge-mcp",
        "check",
        "--only",
        "resources",
        "--only",
        "gdscript",
        "--path",
        "scenes/main.tscn",
        "--build",
        "never",
        "--timeout-ms",
        "5000",
        "--project",
        "/tmp/p",
    ])
    .unwrap();
    let Command::Check { params } = cmd else {
        panic!("expected Check")
    };
    assert_eq!(
        params,
        CheckParams {
            checks: vec![CheckKind::Resources, CheckKind::Gdscript],
            paths: vec!["scenes/main.tscn".into()],
            build: Some(BuildMode::Never),
            timeout_ms: Some(5000),
            project: Some(PathBuf::from("/tmp/p")),
        }
    );
    assert!(parse_args(["godot-bridge-mcp", "check", "--only", "bogus"]).is_err());

    // Exit 0 on clean resources-only project
    let dir = temp_dir("check_ok");
    fs::write(dir.join("project.godot"), "[application]\n").unwrap();
    let ok_out = StdCommand::new(env!("CARGO_BIN_EXE_godot-bridge-mcp"))
        .current_dir(&dir)
        .env("GODOT_BRIDGE_URL", "ws://127.0.0.1:1")
        .args(["check", "--only", "resources"])
        .output()
        .expect("run binary");
    assert_eq!(
        ok_out.status.code(),
        Some(0),
        "stdout={} stderr={}",
        String::from_utf8_lossy(&ok_out.stdout),
        String::from_utf8_lossy(&ok_out.stderr)
    );

    // Exit 1 on broken path in project.godot
    fs::write(
        dir.join("project.godot"),
        "[application]\nrun/main_scene=\"res://missing.tscn\"\n",
    )
    .unwrap();
    let fail_out = StdCommand::new(env!("CARGO_BIN_EXE_godot-bridge-mcp"))
        .current_dir(&dir)
        .env("GODOT_BRIDGE_URL", "ws://127.0.0.1:1")
        .args(["check", "--only", "resources"])
        .output()
        .expect("run binary");
    assert_eq!(fail_out.status.code(), Some(1));
    let stdout = String::from_utf8_lossy(&fail_out.stdout);
    assert!(stdout.contains("\"kind\":\"broken_path\""), "{stdout}");
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn parse_profile_subcommand_flags() {
    use godot_bridge_mcp::profiling::{ProfileMode, ProfileParams};

    let cmd = parse_args([
        "godot-bridge-mcp",
        "profile",
        "--mode",
        "live",
        "--scene",
        "res://scenes/bench.tscn",
        "--smoke-only",
        "--render",
        "--unbounded",
        "--seed",
        "99",
        "--warmup-frames",
        "15",
        "--sample-frames",
        "90",
        "--timeout-ms",
        "15000",
        "--strict-warnings",
        "--project",
        "/tmp/p",
    ])
    .unwrap();
    let Command::Profile { params } = cmd else {
        panic!("expected Profile")
    };
    assert_eq!(
        params,
        ProfileParams {
            mode: Some(ProfileMode::Live),
            scene: Some("res://scenes/bench.tscn".into()),
            smoke_only: true,
            render: Some(true),
            unbounded: Some(true),
            seed: Some(99),
            warmup_frames: Some(15),
            sample_frames: Some(90),
            timeout_ms: Some(15000),
            strict_warnings: Some(true),
            project: Some(PathBuf::from("/tmp/p")),
        }
    );
    assert!(parse_args(["godot-bridge-mcp", "profile", "--mode", "bogus"]).is_err());
    assert!(parse_args(["godot-bridge-mcp", "profile", "--sample-frames", "0"]).is_err());
}
