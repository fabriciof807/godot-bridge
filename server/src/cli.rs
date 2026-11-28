use include_dir::{include_dir, Dir};
use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

static ADDON_DIR: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/../addons/godot_bridge");

const PLUGIN_CFG_RESOURCE: &str = "res://addons/godot_bridge/plugin.cfg";
const SERVER_NAME: &str = "godot-bridge";
const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Serve,
    Help,
    Version,
    InstallAddon {
        project_dir: PathBuf,
        force: bool,
    },
    McpConfig {
        client: McpClient,
        write_dir: Option<PathBuf>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpClient {
    Claude,
    Codex,
    Gemini,
    Opencode,
    Cursor,
    Generic,
}

impl McpClient {
    pub fn parse(s: &str) -> Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "claude" => Ok(Self::Claude),
            "codex" => Ok(Self::Codex),
            "gemini" => Ok(Self::Gemini),
            "opencode" => Ok(Self::Opencode),
            "cursor" => Ok(Self::Cursor),
            "generic" => Ok(Self::Generic),
            other => Err(format!(
                "Unknown MCP client '{other}'. Expected one of: claude, codex, gemini, opencode, cursor, generic."
            )),
        }
    }

    pub fn project_config_rel_path(self) -> &'static str {
        match self {
            Self::Claude | Self::Generic => ".mcp.json",
            Self::Cursor => ".cursor/mcp.json",
            Self::Gemini => ".gemini/settings.json",
            Self::Opencode => "opencode.json",
            Self::Codex => ".codex/config.toml",
        }
    }
}

pub fn help_text() -> String {
    format!(
        "\
godot-bridge-mcp {VERSION}
Thin MCP stdio-to-WebSocket proxy and setup CLI for Godot 4 Live Bridge

USAGE:
    godot-bridge-mcp                                  Start MCP stdio proxy (default)
    godot-bridge-mcp install-addon <PROJECT> [--force]
    godot-bridge-mcp mcp-config <CLIENT> [--write <DIR>]
    godot-bridge-mcp --help | -h
    godot-bridge-mcp --version | -V

SUBCOMMANDS:
    install-addon <PROJECT>
        Embeds and installs addons/godot_bridge into <PROJECT>/addons/godot_bridge/
        and enables it in <PROJECT>/project.godot under [editor_plugins].
        Idempotent when files match; pass --force to overwrite modified files.

    mcp-config <CLIENT> [--write <DIR>]
        Prints the MCP configuration snippet for <CLIENT> pointing to this binary.
        Supported clients: claude, codex, gemini, opencode, cursor, generic.
        With --write <DIR>, merges the config into <DIR>'s project config file:
          claude, generic -> .mcp.json
          cursor          -> .cursor/mcp.json
          gemini          -> .gemini/settings.json
          opencode        -> opencode.json
          codex           -> .codex/config.toml
"
    )
}

pub fn version_text() -> String {
    format!("godot-bridge-mcp {VERSION}")
}

pub fn parse_args<I, S>(args: I) -> Result<Command, String>
where
    I: IntoIterator<Item = S>,
    S: Into<String>,
{
    let mut iter = args.into_iter().map(Into::into);
    let _bin = iter.next();
    let rest: Vec<String> = iter.collect();

    if rest.is_empty() {
        return Ok(Command::Serve);
    }

    match rest[0].as_str() {
        "-h" | "--help" | "help" => Ok(Command::Help),
        "-V" | "--version" | "version" => Ok(Command::Version),
        "install-addon" => parse_install_addon(&rest[1..]),
        "mcp-config" => parse_mcp_config(&rest[1..]),
        unknown => Err(format!(
            "Unknown argument '{unknown}'. Run 'godot-bridge-mcp --help' for usage."
        )),
    }
}

fn parse_install_addon(args: &[String]) -> Result<Command, String> {
    let mut project_dir: Option<PathBuf> = None;
    let mut force = false;

    for arg in args {
        match arg.as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--force" => force = true,
            flag if flag.starts_with('-') => {
                return Err(format!("Unknown flag '{flag}' for install-addon."));
            }
            path => {
                if project_dir.is_some() {
                    return Err(format!(
                        "Unexpected extra argument '{path}' for install-addon."
                    ));
                }
                project_dir = Some(PathBuf::from(path));
            }
        }
    }

    let project_dir = project_dir.ok_or_else(|| {
        "Missing <PROJECT> path. Usage: godot-bridge-mcp install-addon <PROJECT> [--force]"
            .to_string()
    })?;

    Ok(Command::InstallAddon { project_dir, force })
}

fn parse_mcp_config(args: &[String]) -> Result<Command, String> {
    let mut client: Option<McpClient> = None;
    let mut write_dir: Option<PathBuf> = None;
    let mut i = 0;

    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--write" => {
                i += 1;
                if i >= args.len() {
                    return Err("Missing <DIR> after --write.".to_string());
                }
                write_dir = Some(PathBuf::from(&args[i]));
            }
            flag if flag.starts_with('-') => {
                return Err(format!("Unknown flag '{flag}' for mcp-config."));
            }
            arg => {
                if client.is_some() {
                    return Err(format!("Unexpected extra argument '{arg}' for mcp-config."));
                }
                client = Some(McpClient::parse(arg)?);
            }
        }
        i += 1;
    }

    let client = client.ok_or_else(|| {
        "Missing <CLIENT>. Usage: godot-bridge-mcp mcp-config <claude|codex|gemini|opencode|cursor|generic> [--write <DIR>]"
            .to_string()
    })?;

    Ok(Command::McpConfig { client, write_dir })
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct InstallReport {
    pub created: usize,
    pub updated: usize,
    pub unchanged: usize,
    pub plugin_enabled_changed: bool,
}

pub fn install_addon(project_dir: &Path, force: bool) -> Result<InstallReport, String> {
    let project_godot = project_dir.join("project.godot");
    if !project_godot.is_file() {
        return Err(format!(
            "Not a Godot project: '{}' not found.",
            project_godot.display()
        ));
    }

    let addon_dest = project_dir.join("addons").join("godot_bridge");
    let mut report = InstallReport::default();
    copy_embedded_dir(&ADDON_DIR, &addon_dest, force, &mut report)?;

    let original = fs::read_to_string(&project_godot)
        .map_err(|e| format!("Failed to read '{}': {e}", project_godot.display()))?;
    let (updated_godot, changed) = enable_plugin_in_project_godot(&original);
    if changed {
        fs::write(&project_godot, updated_godot)
            .map_err(|e| format!("Failed to write '{}': {e}", project_godot.display()))?;
        report.plugin_enabled_changed = true;
    }

    Ok(report)
}

fn copy_embedded_dir(
    dir: &Dir<'_>,
    dest: &Path,
    force: bool,
    report: &mut InstallReport,
) -> Result<(), String> {
    fs::create_dir_all(dest)
        .map_err(|e| format!("Failed to create directory '{}': {e}", dest.display()))?;

    for file in dir.files() {
        let file_name = file
            .path()
            .file_name()
            .ok_or_else(|| format!("Invalid embedded file path: {:?}", file.path()))?;
        let target = dest.join(file_name);

        if target.exists() {
            let existing = fs::read(&target)
                .map_err(|e| format!("Failed to read '{}': {e}", target.display()))?;
            if existing == file.contents() {
                report.unchanged += 1;
                continue;
            }
            if !force {
                return Err(format!(
                    "File '{}' already exists and differs from embedded addon. Re-run with --force to overwrite.",
                    target.display()
                ));
            }
            fs::write(&target, file.contents())
                .map_err(|e| format!("Failed to write '{}': {e}", target.display()))?;
            report.updated += 1;
        } else {
            fs::write(&target, file.contents())
                .map_err(|e| format!("Failed to write '{}': {e}", target.display()))?;
            report.created += 1;
        }
    }

    for subdir in dir.dirs() {
        let sub_name = subdir
            .path()
            .file_name()
            .ok_or_else(|| format!("Invalid embedded dir path: {:?}", subdir.path()))?;
        copy_embedded_dir(subdir, &dest.join(sub_name), force, report)?;
    }

    Ok(())
}

pub fn enable_plugin_in_project_godot(content: &str) -> (String, bool) {
    let line_ending = if content.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = content.lines().map(ToString::to_string).collect();
    let had_trailing_newline = content.ends_with('\n');

    let mut section_start: Option<usize> = None;
    let mut section_end: usize = lines.len();

    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed == "[editor_plugins]" {
            section_start = Some(idx);
            continue;
        }
        if section_start.is_some() && trimmed.starts_with('[') && trimmed.ends_with(']') {
            section_end = idx;
            break;
        }
    }

    let Some(start) = section_start else {
        let mut out = content.to_string();
        if !out.is_empty() && !out.ends_with('\n') {
            out.push_str(line_ending);
        }
        if !out.is_empty() {
            out.push_str(line_ending);
        }
        out.push_str("[editor_plugins]");
        out.push_str(line_ending);
        out.push_str(line_ending);
        out.push_str(&format!(
            "enabled=PackedStringArray(\"{PLUGIN_CFG_RESOURCE}\")"
        ));
        out.push_str(line_ending);
        return (out, true);
    };

    let mut enabled_idx: Option<usize> = None;
    for (idx, line) in lines.iter().enumerate().take(section_end).skip(start + 1) {
        let trimmed = line.trim_start();
        if trimmed.starts_with("enabled=") || trimmed.starts_with("enabled =") {
            enabled_idx = Some(idx);
            break;
        }
    }

    let mut changed = false;
    if let Some(idx) = enabled_idx {
        let mut entries = parse_packed_string_array(&lines[idx]);
        if !entries.iter().any(|e| e == PLUGIN_CFG_RESOURCE) {
            entries.push(PLUGIN_CFG_RESOURCE.to_string());
            let quoted: Vec<String> = entries.iter().map(|e| format!("\"{e}\"")).collect();
            lines[idx] = format!("enabled=PackedStringArray({})", quoted.join(", "));
            changed = true;
        }
    } else {
        let insert_at = if start + 1 < section_end && lines[start + 1].trim().is_empty() {
            start + 2
        } else {
            start + 1
        };
        lines.insert(
            insert_at,
            format!("enabled=PackedStringArray(\"{PLUGIN_CFG_RESOURCE}\")"),
        );
        changed = true;
    }

    if !changed {
        return (content.to_string(), false);
    }

    let mut out = lines.join(line_ending);
    if had_trailing_newline {
        out.push_str(line_ending);
    }
    (out, true)
}

fn parse_packed_string_array(line: &str) -> Vec<String> {
    let Some(open) = line.find("PackedStringArray(") else {
        return Vec::new();
    };
    let rest = &line[open + "PackedStringArray(".len()..];
    let Some(close) = rest.rfind(')') else {
        return Vec::new();
    };
    let inner = &rest[..close];

    let mut items = Vec::new();
    let mut in_quotes = false;
    let mut current = String::new();
    let mut escape = false;

    for ch in inner.chars() {
        if escape {
            current.push(ch);
            escape = false;
            continue;
        }
        match ch {
            '\\' if in_quotes => escape = true,
            '"' => {
                if in_quotes {
                    items.push(std::mem::take(&mut current));
                    in_quotes = false;
                } else {
                    in_quotes = true;
                }
            }
            _ if in_quotes => current.push(ch),
            _ => {}
        }
    }

    items
}

pub fn render_mcp_config(client: McpClient, binary_path: &Path) -> String {
    let bin = binary_path.to_string_lossy();
    match client {
        McpClient::Claude => serde_json::to_string_pretty(&json!({
            "mcpServers": {
                SERVER_NAME: {
                    "type": "stdio",
                    "command": bin,
                    "args": []
                }
            }
        }))
        .expect("valid json"),
        McpClient::Generic | McpClient::Cursor | McpClient::Gemini => {
            serde_json::to_string_pretty(&json!({
                "mcpServers": {
                    SERVER_NAME: {
                        "command": bin,
                        "args": []
                    }
                }
            }))
            .expect("valid json")
        }
        McpClient::Opencode => serde_json::to_string_pretty(&json!({
            "$schema": "https://opencode.ai/config.json",
            "mcp": {
                SERVER_NAME: {
                    "type": "local",
                    "command": [bin],
                    "enabled": true
                }
            }
        }))
        .expect("valid json"),
        McpClient::Codex => {
            let escaped = escape_toml_basic_string(&bin);
            format!("[mcp_servers.{SERVER_NAME}]\ncommand = \"{escaped}\"\nargs = []")
        }
    }
}

fn escape_toml_basic_string(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

pub fn write_mcp_config(
    client: McpClient,
    dir: &Path,
    binary_path: &Path,
) -> Result<PathBuf, String> {
    let target = dir.join(client.project_config_rel_path());
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create directory '{}': {e}", parent.display()))?;
    }

    let existing = if target.exists() {
        Some(
            fs::read_to_string(&target)
                .map_err(|e| format!("Failed to read '{}': {e}", target.display()))?,
        )
    } else {
        None
    };

    let output = match client {
        McpClient::Codex => {
            let snippet = render_mcp_config(client, binary_path);
            merge_codex_toml(existing.as_deref(), &snippet)
        }
        McpClient::Opencode => {
            let bin = binary_path.to_string_lossy().into_owned();
            let entry = json!({
                "type": "local",
                "command": [bin],
                "enabled": true
            });
            merge_json_config(existing.as_deref(), "mcp", entry, true)?
        }
        McpClient::Claude => {
            let bin = binary_path.to_string_lossy().into_owned();
            let entry = json!({
                "type": "stdio",
                "command": bin,
                "args": []
            });
            merge_json_config(existing.as_deref(), "mcpServers", entry, false)?
        }
        McpClient::Generic | McpClient::Cursor | McpClient::Gemini => {
            let bin = binary_path.to_string_lossy().into_owned();
            let entry = json!({
                "command": bin,
                "args": []
            });
            merge_json_config(existing.as_deref(), "mcpServers", entry, false)?
        }
    };

    fs::write(&target, output)
        .map_err(|e| format!("Failed to write '{}': {e}", target.display()))?;
    Ok(target)
}

fn merge_json_config(
    existing: Option<&str>,
    root_key: &str,
    entry: Value,
    include_opencode_schema: bool,
) -> Result<String, String> {
    let mut root = match existing {
        Some(raw) if !raw.trim().is_empty() => {
            let parsed: Value = serde_json::from_str(raw)
                .map_err(|e| format!("Existing config is not valid JSON: {e}"))?;
            match parsed {
                Value::Object(map) => map,
                _ => return Err("Existing JSON config root must be an object.".to_string()),
            }
        }
        _ => {
            let mut map = Map::new();
            if include_opencode_schema {
                map.insert(
                    "$schema".to_string(),
                    Value::String("https://opencode.ai/config.json".to_string()),
                );
            }
            map
        }
    };

    let servers_val = root
        .entry(root_key.to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    let servers_obj = servers_val
        .as_object_mut()
        .ok_or_else(|| format!("Existing '{root_key}' field must be a JSON object."))?;
    servers_obj.insert(SERVER_NAME.to_string(), entry);

    let mut formatted = serde_json::to_string_pretty(&Value::Object(root))
        .map_err(|e| format!("Failed to serialize JSON config: {e}"))?;
    formatted.push('\n');
    Ok(formatted)
}

fn merge_codex_toml(existing: Option<&str>, snippet: &str) -> String {
    let Some(raw) = existing.filter(|s| !s.trim().is_empty()) else {
        return format!("{snippet}\n");
    };

    let header = format!("[mcp_servers.{SERVER_NAME}]");
    let lines: Vec<&str> = raw.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let mut replaced = false;

    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed == header {
            replaced = true;
            for sline in snippet.lines() {
                out.push(sline.to_string());
            }
            i += 1;
            while i < lines.len() {
                let next_trimmed = lines[i].trim();
                if next_trimmed.starts_with('[') && !next_trimmed.starts_with(&format!("[mcp_servers.{SERVER_NAME}.")) {
                    break;
                }
                i += 1;
            }
            continue;
        }
        out.push(lines[i].to_string());
        i += 1;
    }

    if !replaced {
        if !out.is_empty() && !out.last().unwrap().trim().is_empty() {
            out.push(String::new());
        }
        for sline in snippet.lines() {
            out.push(sline.to_string());
        }
    }

    let mut joined = out.join("\n");
    joined.push('\n');
    joined
}

pub fn run_cli(cmd: Command) -> Result<(), String> {
    match cmd {
        Command::Help => {
            print!("{}", help_text());
            Ok(())
        }
        Command::Version => {
            println!("{}", version_text());
            Ok(())
        }
        Command::InstallAddon { project_dir, force } => {
            let report = install_addon(&project_dir, force)?;
            println!(
                "Installed godot_bridge addon into '{}' (created: {}, updated: {}, unchanged: {}, project.godot updated: {}).",
                project_dir.display(),
                report.created,
                report.updated,
                report.unchanged,
                report.plugin_enabled_changed
            );
            Ok(())
        }
        Command::McpConfig { client, write_dir } => {
            let exe = std::env::current_exe()
                .unwrap_or_else(|_| PathBuf::from("godot-bridge-mcp"));
            if let Some(dir) = write_dir {
                let written = write_mcp_config(client, &dir, &exe)?;
                println!("Wrote MCP config to '{}'.", written.display());
            } else {
                println!("{}", render_mcp_config(client, &exe));
            }
            Ok(())
        }
        Command::Serve => unreachable!("Serve is handled in main"),
    }
}
