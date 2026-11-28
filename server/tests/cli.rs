use godot_bridge_mcp::cli::{
    enable_plugin_in_project_godot, install_addon, parse_args, render_mcp_config, write_mcp_config,
    Command, McpClient,
};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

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
        }
    );
    assert!(parse_args(["godot-bridge-mcp", "mcp-config", "unknown"]).is_err());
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
