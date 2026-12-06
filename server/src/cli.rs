use crate::checking::CheckParams;
use crate::profiling::ProfileParams;
use crate::testing::RunParams;
use crate::ws_client::{resolve_bridge_url, ClientIdentity, WsClient};
use include_dir::{include_dir, Dir};
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

static ADDON_DIR: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/../addons/godot_bridge");

const PLUGIN_CFG_RESOURCE: &str = "res://addons/godot_bridge/plugin.cfg";
const SERVER_NAME: &str = "godot-bridge";
const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigScope {
    Project,
    Global,
}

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
        scope: ConfigScope,
        port: Option<u16>,
        remove: bool,
    },
    AgentsDetect {
        project_dir: Option<PathBuf>,
        json: bool,
    },
    Doctor {
        url: Option<String>,
        json: bool,
    },
    Test {
        params: RunParams,
    },
    Check {
        params: CheckParams,
    },
    Profile {
        params: ProfileParams,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpClient {
    Claude,
    Codex,
    Gemini,
    Opencode,
    Cursor,
    Pi,
    AntigravityCli,
    AntigravityDesktop,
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
            "pi" => Ok(Self::Pi),
            "antigravity-cli" | "agy" => Ok(Self::AntigravityCli),
            "antigravity-desktop" => Ok(Self::AntigravityDesktop),
            "generic" => Ok(Self::Generic),
            other => Err(format!(
                "Unknown MCP client '{other}'. Expected one of: claude, cursor, codex, opencode, pi, antigravity-cli, antigravity-desktop, gemini, generic."
            )),
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Cursor => "cursor",
            Self::Codex => "codex",
            Self::Opencode => "opencode",
            Self::Pi => "pi",
            Self::AntigravityCli => "antigravity-cli",
            Self::AntigravityDesktop => "antigravity-desktop",
            Self::Gemini => "gemini",
            Self::Generic => "generic",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Claude => "Claude Code",
            Self::Cursor => "Cursor",
            Self::Codex => "Codex",
            Self::Opencode => "OpenCode",
            Self::Pi => "Pi",
            Self::AntigravityCli => "Antigravity CLI",
            Self::AntigravityDesktop => "Antigravity Desktop",
            Self::Gemini => "Gemini CLI",
            Self::Generic => "Generic",
        }
    }

    pub fn supports_project_scope(self) -> bool {
        !matches!(self, Self::AntigravityCli | Self::AntigravityDesktop)
    }

    pub fn project_config_rel_path(self) -> Option<&'static str> {
        match self {
            Self::Claude | Self::Generic => Some(".mcp.json"),
            Self::Cursor => Some(".cursor/mcp.json"),
            Self::Gemini => Some(".gemini/settings.json"),
            Self::Opencode => Some("opencode.json"),
            Self::Codex => Some(".codex/config.toml"),
            Self::Pi => Some(".pi/mcp.json"),
            Self::AntigravityCli | Self::AntigravityDesktop => None,
        }
    }

    pub fn global_config_path(self, home: &Path) -> Option<PathBuf> {
        match self {
            Self::Claude => Some(home.join(".claude.json")),
            Self::Cursor => Some(home.join(".cursor").join("mcp.json")),
            Self::Codex => Some(home.join(".codex").join("config.toml")),
            Self::Opencode => Some(home.join(".config").join("opencode").join("opencode.json")),
            Self::Gemini => Some(home.join(".gemini").join("settings.json")),
            Self::Pi => Some(home.join(".pi").join("agent").join("mcp.json")),
            Self::AntigravityCli => {
                Some(home.join(".gemini").join("config").join("mcp_config.json"))
            }
            Self::AntigravityDesktop => {
                let antigravity_path = home
                    .join(".gemini")
                    .join("antigravity")
                    .join("mcp_config.json");
                if antigravity_path.exists() {
                    Some(antigravity_path)
                } else {
                    Some(home.join(".gemini").join("config").join("mcp_config.json"))
                }
            }
            Self::Generic => None,
        }
    }

    pub fn connect_hint(self) -> &'static str {
        match self {
            Self::Claude => "Restart Claude Code (or run /mcp) — it will connect automatically.",
            Self::Cursor => "Enable godot-bridge in Cursor MCP settings or restart Cursor.",
            Self::Codex => "Restart Codex CLI — it will connect automatically.",
            Self::Opencode => "Restart OpenCode — it will connect automatically.",
            Self::Pi => "Restart Pi or reload MCP servers — it will connect automatically.",
            Self::AntigravityCli => {
                "Restart Antigravity CLI (agy) — it will connect automatically."
            }
            Self::AntigravityDesktop => {
                "Reload MCP servers in Antigravity Desktop — it will connect automatically."
            }
            Self::Gemini => "Restart Gemini CLI — it will connect automatically.",
            Self::Generic => "Restart your MCP client — it will connect automatically.",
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
    godot-bridge-mcp mcp-config <CLIENT> [--write <DIR>] [--scope project|global] [--port <PORT>] [--remove]
    godot-bridge-mcp agents detect [--project <DIR>] [--json]
    godot-bridge-mcp doctor [--url <WS_URL>] [--json]
    godot-bridge-mcp test [--suite all|dotnet|gdscript|scene] [--filter <S>] [--path <P>]...
                          [--timeout-ms <N>] [--fail-fast] [--include-logs] [--render]
                          [--build auto|always|never] [--strict-warnings] [--project <DIR>]
    godot-bridge-mcp check [--only resources|gdscript|csharp]... [--path <P>]...
                           [--build auto|always|never] [--timeout-ms <N>] [--project <DIR>]
    godot-bridge-mcp profile [--mode isolated|live] [--scene <RES>] [--smoke-only]
                             [--render] [--unbounded | --bounded] [--seed <N>]
                             [--warmup-frames <N>] [--sample-frames <N>]
                             [--timeout-ms <N>] [--strict-warnings] [--project <DIR>]
    godot-bridge-mcp --help | -h
    godot-bridge-mcp --version | -V

SUBCOMMANDS:
    profile [flags]
        Runs a controlled smoke run or Performance/RenderingServer benchmark and prints
        the same JSON as the godot_profile tool. Exit code: 0 ok, 1 failed, 2 usage/config.

    check [flags]
        Runs static integrity checks (.tscn/.tres/project.godot paths & UIDs, batch
        GDScript parse in a single Godot process, optional C# build) and prints the
        same JSON as the godot_check tool. Exit code: 0 ok, 1 issues, 2 usage/config.

    test [flags]
        Runs the project's test suites and prints the same JSON as the godot_run_tests
        tool. Exit code: 0 when ok, 1 when not ok, 2 on usage or configuration error.

    install-addon <PROJECT> [--force]
        Embeds and installs addons/godot_bridge into <PROJECT>/addons/godot_bridge/
        and enables it in <PROJECT>/project.godot under [editor_plugins].
        Idempotent when files match; pass --force to overwrite modified files.

    mcp-config <CLIENT> [--write <DIR>] [--scope project|global] [--port <PORT>] [--remove]
        Prints or writes the MCP configuration for <CLIENT> pointing to this binary.
        Supported clients: claude, cursor, codex, opencode, pi, antigravity-cli (agy),
                           antigravity-desktop, gemini, generic.
        With --write <DIR>, merges into <DIR>'s project config (or global config when
        --scope global is set or the client is global-only). Without --write or
        --remove, prints the snippet to stdout.
        With --port <PORT> (when != 6080), injects GODOT_BRIDGE_PORT into the entry env.
        With --remove, removes only godot-bridge from the target config (idempotent).

        Config targets (project / global):
          claude              -> .mcp.json                 / ~/.claude.json
          cursor              -> .cursor/mcp.json          / ~/.cursor/mcp.json
          codex               -> .codex/config.toml        / ~/.codex/config.toml
          opencode            -> opencode.json             / ~/.config/opencode/opencode.json
          pi                  -> .pi/mcp.json              / ~/.pi/agent/mcp.json
          antigravity-cli     -> (global only)             / ~/.gemini/config/mcp_config.json
          antigravity-desktop -> (global only)             / ~/.gemini/antigravity/mcp_config.json or ~/.gemini/config/mcp_config.json
          gemini              -> .gemini/settings.json     / ~/.gemini/settings.json
          generic             -> .mcp.json                 / (none)

    agents detect [--project <DIR>] [--json]
        Detects installed AI coding agents and checks whether godot-bridge is
        configured at project and/or global scope.

    doctor [--url <WS_URL>] [--json]
        Connects to the live Godot Bridge WebSocket, sends bridge.hello + godot.status,
        and reports connectivity, latency, and editor state.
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
        "agents" => parse_agents(&rest[1..]),
        "doctor" => parse_doctor(&rest[1..]),
        "test" => parse_test(&rest[1..]),
        "check" => parse_check(&rest[1..]),
        "profile" => parse_profile(&rest[1..]),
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
    let mut explicit_scope: Option<ConfigScope> = None;
    let mut port: Option<u16> = None;
    let mut remove = false;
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
            "--scope" => {
                i += 1;
                if i >= args.len() {
                    return Err("Missing <project|global> after --scope.".to_string());
                }
                explicit_scope = Some(match args[i].to_ascii_lowercase().as_str() {
                    "project" => ConfigScope::Project,
                    "global" => ConfigScope::Global,
                    other => {
                        return Err(format!(
                            "Unknown scope '{other}'. Expected 'project' or 'global'."
                        ));
                    }
                });
            }
            "--port" => {
                i += 1;
                if i >= args.len() {
                    return Err("Missing <PORT> after --port.".to_string());
                }
                let parsed = args[i]
                    .parse::<u16>()
                    .ok()
                    .filter(|&p| p > 0)
                    .ok_or_else(|| {
                        format!(
                            "Invalid port '{}'. Expected an integer between 1 and 65535.",
                            args[i]
                        )
                    })?;
                port = Some(parsed);
            }
            "--remove" => {
                remove = true;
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
        "Missing <CLIENT>. Usage: godot-bridge-mcp mcp-config <CLIENT> [--write <DIR>] [--scope project|global] [--port <PORT>] [--remove]"
            .to_string()
    })?;

    let scope = if !client.supports_project_scope() {
        ConfigScope::Global
    } else if let Some(s) = explicit_scope {
        s
    } else {
        ConfigScope::Project
    };

    Ok(Command::McpConfig {
        client,
        write_dir,
        scope,
        port,
        remove,
    })
}

fn parse_agents(args: &[String]) -> Result<Command, String> {
    if args.is_empty() {
        return Err("Missing subcommand for 'agents'. Expected: detect".to_string());
    }
    match args[0].as_str() {
        "-h" | "--help" => Ok(Command::Help),
        "detect" => parse_agents_detect(&args[1..]),
        other => Err(format!(
            "Unknown subcommand 'agents {other}'. Expected: agents detect"
        )),
    }
}

fn parse_agents_detect(args: &[String]) -> Result<Command, String> {
    let mut project_dir: Option<PathBuf> = None;
    let mut json = false;
    let mut i = 0;

    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--json" => json = true,
            "--project" => {
                i += 1;
                if i >= args.len() {
                    return Err("Missing <DIR> after --project.".to_string());
                }
                project_dir = Some(PathBuf::from(&args[i]));
            }
            flag if flag.starts_with('-') => {
                return Err(format!("Unknown flag '{flag}' for agents detect."));
            }
            arg => {
                return Err(format!(
                    "Unexpected positional argument '{arg}' for agents detect. Use --project <DIR>."
                ));
            }
        }
        i += 1;
    }

    Ok(Command::AgentsDetect { project_dir, json })
}

fn parse_doctor(args: &[String]) -> Result<Command, String> {
    let mut url: Option<String> = None;
    let mut json = false;
    let mut i = 0;

    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => return Ok(Command::Help),
            "--json" => json = true,
            "--url" => {
                i += 1;
                if i >= args.len() {
                    return Err("Missing <WS_URL> after --url.".to_string());
                }
                url = Some(args[i].clone());
            }
            flag if flag.starts_with('-') => {
                return Err(format!("Unknown flag '{flag}' for doctor."));
            }
            arg => {
                return Err(format!(
                    "Unexpected positional argument '{arg}' for doctor. Use --url <WS_URL>."
                ));
            }
        }
        i += 1;
    }

    Ok(Command::Doctor { url, json })
}

fn parse_test(args: &[String]) -> Result<Command, String> {
    let mut obj = Map::new();
    let mut paths: Vec<Value> = Vec::new();
    let mut i = 0;
    let value = |i: &mut usize, flag: &str| -> Result<String, String> {
        *i += 1;
        args.get(*i)
            .cloned()
            .ok_or_else(|| format!("Missing value after {flag}."))
    };

    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "-h" | "--help" => return Ok(Command::Help),
            "--suite" => {
                obj.insert("suite".into(), json!(value(&mut i, flag)?));
            }
            "--filter" => {
                obj.insert("filter".into(), json!(value(&mut i, flag)?));
            }
            "--path" => paths.push(json!(value(&mut i, flag)?)),
            "--timeout-ms" => {
                let raw = value(&mut i, flag)?;
                let n: u64 = raw
                    .parse()
                    .map_err(|_| format!("Invalid --timeout-ms '{raw}': expected an integer."))?;
                obj.insert("timeout_ms".into(), json!(n));
            }
            "--fail-fast" => {
                obj.insert("fail_fast".into(), json!(true));
            }
            "--include-logs" => {
                obj.insert("include_logs".into(), json!(true));
            }
            "--render" => {
                obj.insert("render".into(), json!(true));
            }
            "--build" => {
                obj.insert("build".into(), json!(value(&mut i, flag)?));
            }
            "--strict-warnings" => {
                obj.insert("strict_warnings".into(), json!(true));
            }
            "--project" => {
                obj.insert("project".into(), json!(value(&mut i, flag)?));
            }
            f if f.starts_with('-') => return Err(format!("Unknown flag '{f}' for test.")),
            arg => {
                return Err(format!(
                    "Unexpected positional argument '{arg}' for test. Use --path <P>."
                ));
            }
        }
        i += 1;
    }
    if !paths.is_empty() {
        obj.insert("paths".into(), Value::Array(paths));
    }
    let params = RunParams::from_json(&Value::Object(obj))?;
    Ok(Command::Test { params })
}

fn parse_check(args: &[String]) -> Result<Command, String> {
    let mut obj = Map::new();
    let mut checks: Vec<Value> = Vec::new();
    let mut paths: Vec<Value> = Vec::new();
    let mut i = 0;
    let value = |i: &mut usize, flag: &str| -> Result<String, String> {
        *i += 1;
        args.get(*i)
            .cloned()
            .ok_or_else(|| format!("Missing value after {flag}."))
    };

    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "-h" | "--help" => return Ok(Command::Help),
            "--only" => checks.push(json!(value(&mut i, flag)?)),
            "--path" => paths.push(json!(value(&mut i, flag)?)),
            "--build" => {
                obj.insert("build".into(), json!(value(&mut i, flag)?));
            }
            "--timeout-ms" => {
                let raw = value(&mut i, flag)?;
                let n: u64 = raw
                    .parse()
                    .map_err(|_| format!("Invalid --timeout-ms '{raw}': expected an integer."))?;
                obj.insert("timeout_ms".into(), json!(n));
            }
            "--project" => {
                obj.insert("project".into(), json!(value(&mut i, flag)?));
            }
            f if f.starts_with('-') => return Err(format!("Unknown flag '{f}' for check.")),
            arg => {
                return Err(format!(
                    "Unexpected positional argument '{arg}' for check. Use --path <P>."
                ));
            }
        }
        i += 1;
    }
    if !checks.is_empty() {
        obj.insert("checks".into(), Value::Array(checks));
    }
    if !paths.is_empty() {
        obj.insert("paths".into(), Value::Array(paths));
    }
    let params = CheckParams::from_json(&Value::Object(obj))?;
    Ok(Command::Check { params })
}

fn parse_profile(args: &[String]) -> Result<Command, String> {
    let mut obj = Map::new();
    let mut i = 0;
    let value = |i: &mut usize, flag: &str| -> Result<String, String> {
        *i += 1;
        args.get(*i)
            .cloned()
            .ok_or_else(|| format!("Missing value after {flag}."))
    };

    while i < args.len() {
        let flag = args[i].as_str();
        match flag {
            "-h" | "--help" => return Ok(Command::Help),
            "--mode" => {
                obj.insert("mode".into(), json!(value(&mut i, flag)?));
            }
            "--scene" => {
                obj.insert("scene".into(), json!(value(&mut i, flag)?));
            }
            "--smoke-only" => {
                obj.insert("smoke_only".into(), json!(true));
            }
            "--render" => {
                obj.insert("render".into(), json!(true));
            }
            "--unbounded" => {
                obj.insert("unbounded".into(), json!(true));
            }
            "--bounded" => {
                obj.insert("unbounded".into(), json!(false));
            }
            "--seed" => {
                let raw = value(&mut i, flag)?;
                let n: u64 = raw
                    .parse()
                    .map_err(|_| format!("Invalid --seed '{raw}': expected an integer."))?;
                obj.insert("seed".into(), json!(n));
            }
            "--warmup-frames" => {
                let raw = value(&mut i, flag)?;
                let n: u32 = raw
                    .parse()
                    .map_err(|_| format!("Invalid --warmup-frames '{raw}': expected an integer."))?;
                obj.insert("warmup_frames".into(), json!(n));
            }
            "--sample-frames" => {
                let raw = value(&mut i, flag)?;
                let n: u32 = raw
                    .parse()
                    .map_err(|_| format!("Invalid --sample-frames '{raw}': expected an integer."))?;
                obj.insert("sample_frames".into(), json!(n));
            }
            "--timeout-ms" => {
                let raw = value(&mut i, flag)?;
                let n: u64 = raw
                    .parse()
                    .map_err(|_| format!("Invalid --timeout-ms '{raw}': expected an integer."))?;
                obj.insert("timeout_ms".into(), json!(n));
            }
            "--strict-warnings" => {
                obj.insert("strict_warnings".into(), json!(true));
            }
            "--project" => {
                obj.insert("project".into(), json!(value(&mut i, flag)?));
            }
            f if f.starts_with('-') => return Err(format!("Unknown flag '{f}' for profile.")),
            arg => {
                return Err(format!(
                    "Unexpected positional argument '{arg}' for profile. Use --scene <RES>."
                ));
            }
        }
        i += 1;
    }
    let params = ProfileParams::from_json(&Value::Object(obj))?;
    Ok(Command::Profile { params })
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
        if target.extension().is_some_and(|e| e == "uid") {
            continue;
        }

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
    let line_ending = if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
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

fn build_json_entry(client: McpClient, binary_path: &Path, port: Option<u16>) -> Value {
    let bin = binary_path.to_string_lossy().into_owned();
    let env_port = port.filter(|&p| p != 6080);
    match client {
        McpClient::Claude => {
            let mut entry = json!({
                "type": "stdio",
                "command": bin,
                "args": []
            });
            if let Some(p) = env_port {
                entry["env"] = json!({ "GODOT_BRIDGE_PORT": p.to_string() });
            }
            entry
        }
        McpClient::Opencode => {
            let mut entry = json!({
                "type": "local",
                "command": [bin],
                "enabled": true
            });
            if let Some(p) = env_port {
                entry["environment"] = json!({ "GODOT_BRIDGE_PORT": p.to_string() });
            }
            entry
        }
        McpClient::Generic
        | McpClient::Cursor
        | McpClient::Gemini
        | McpClient::Pi
        | McpClient::AntigravityCli
        | McpClient::AntigravityDesktop => {
            let mut entry = json!({
                "command": bin,
                "args": []
            });
            if let Some(p) = env_port {
                entry["env"] = json!({ "GODOT_BRIDGE_PORT": p.to_string() });
            }
            entry
        }
        McpClient::Codex => unreachable!("Codex uses TOML, not JSON"),
    }
}

pub fn render_mcp_config(client: McpClient, binary_path: &Path) -> String {
    render_mcp_config_with_port(client, binary_path, None)
}

pub fn render_mcp_config_with_port(
    client: McpClient,
    binary_path: &Path,
    port: Option<u16>,
) -> String {
    let bin = binary_path.to_string_lossy();
    let env_port = port.filter(|&p| p != 6080);
    match client {
        McpClient::Codex => {
            let escaped = escape_toml_basic_string(&bin);
            let mut out =
                format!("[mcp_servers.{SERVER_NAME}]\ncommand = \"{escaped}\"\nargs = []");
            if let Some(p) = env_port {
                out.push_str(&format!(
                    "\n\n[mcp_servers.{SERVER_NAME}.env]\nGODOT_BRIDGE_PORT = \"{p}\""
                ));
            }
            out
        }
        McpClient::Opencode => {
            let entry = build_json_entry(client, binary_path, port);
            serde_json::to_string_pretty(&json!({
                "$schema": "https://opencode.ai/config.json",
                "mcp": {
                    SERVER_NAME: entry
                }
            }))
            .expect("valid json")
        }
        _ => {
            let entry = build_json_entry(client, binary_path, port);
            serde_json::to_string_pretty(&json!({
                "mcpServers": {
                    SERVER_NAME: entry
                }
            }))
            .expect("valid json")
        }
    }
}

fn escape_toml_basic_string(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

pub fn resolve_mcp_config_target(
    client: McpClient,
    scope: ConfigScope,
    write_dir: Option<&Path>,
    home_dir: Option<&Path>,
) -> Result<PathBuf, String> {
    let effective_scope = if !client.supports_project_scope() {
        ConfigScope::Global
    } else {
        scope
    };

    match effective_scope {
        ConfigScope::Project => {
            let dir = write_dir.ok_or_else(|| {
                "Project scope requires --write <DIR> (or use --scope global).".to_string()
            })?;
            let rel = client.project_config_rel_path().ok_or_else(|| {
                format!(
                    "Client '{}' does not support project-scoped config.",
                    client.id()
                )
            })?;
            Ok(dir.join(rel))
        }
        ConfigScope::Global => {
            let home = home_dir.ok_or_else(|| {
                "Cannot determine user home directory for global MCP config.".to_string()
            })?;
            client.global_config_path(home).ok_or_else(|| {
                format!(
                    "Client '{}' does not have a standard global config path.",
                    client.id()
                )
            })
        }
    }
}

pub fn write_mcp_config(
    client: McpClient,
    dir: &Path,
    binary_path: &Path,
) -> Result<PathBuf, String> {
    let rel = client.project_config_rel_path().ok_or_else(|| {
        format!(
            "Client '{}' does not support project-scoped config.",
            client.id()
        )
    })?;
    write_mcp_config_at(client, &dir.join(rel), binary_path, None)
}

pub fn write_mcp_config_at(
    client: McpClient,
    target: &Path,
    binary_path: &Path,
    port: Option<u16>,
) -> Result<PathBuf, String> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Failed to create directory '{}': {e}", parent.display()))?;
    }

    let existing = if target.exists() {
        Some(
            fs::read_to_string(target)
                .map_err(|e| format!("Failed to read '{}': {e}", target.display()))?,
        )
    } else {
        None
    };

    let output = match client {
        McpClient::Codex => {
            let snippet = render_mcp_config_with_port(client, binary_path, port);
            merge_codex_toml(existing.as_deref(), &snippet)
        }
        McpClient::Opencode => {
            let entry = build_json_entry(client, binary_path, port);
            merge_json_config(existing.as_deref(), "mcp", entry, true)?
        }
        _ => {
            let entry = build_json_entry(client, binary_path, port);
            merge_json_config(existing.as_deref(), "mcpServers", entry, false)?
        }
    };

    fs::write(target, output)
        .map_err(|e| format!("Failed to write '{}': {e}", target.display()))?;
    Ok(target.to_path_buf())
}

pub fn remove_mcp_config(client: McpClient, dir: &Path) -> Result<bool, String> {
    let rel = client.project_config_rel_path().ok_or_else(|| {
        format!(
            "Client '{}' does not support project-scoped config.",
            client.id()
        )
    })?;
    remove_mcp_config_at(client, &dir.join(rel))
}

pub fn remove_mcp_config_at(client: McpClient, target: &Path) -> Result<bool, String> {
    if !target.exists() {
        return Ok(false);
    }

    let raw = fs::read_to_string(target)
        .map_err(|e| format!("Failed to read '{}': {e}", target.display()))?;
    if raw.trim().is_empty() {
        return Ok(false);
    }

    let (updated, removed) = match client {
        McpClient::Codex => remove_codex_toml(&raw),
        McpClient::Opencode => remove_json_config(&raw, "mcp")?,
        _ => remove_json_config(&raw, "mcpServers")?,
    };

    if removed {
        fs::write(target, updated)
            .map_err(|e| format!("Failed to write '{}': {e}", target.display()))?;
    }
    Ok(removed)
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

fn remove_json_config(raw: &str, root_key: &str) -> Result<(String, bool), String> {
    let parsed: Value =
        serde_json::from_str(raw).map_err(|e| format!("Existing config is not valid JSON: {e}"))?;
    let mut root = match parsed {
        Value::Object(map) => map,
        _ => return Err("Existing JSON config root must be an object.".to_string()),
    };

    let Some(servers_val) = root.get_mut(root_key) else {
        return Ok((raw.to_string(), false));
    };
    let servers_obj = servers_val
        .as_object_mut()
        .ok_or_else(|| format!("Existing '{root_key}' field must be a JSON object."))?;

    if servers_obj.remove(SERVER_NAME).is_none() {
        return Ok((raw.to_string(), false));
    }

    let mut formatted = serde_json::to_string_pretty(&Value::Object(root))
        .map_err(|e| format!("Failed to serialize JSON config: {e}"))?;
    formatted.push('\n');
    Ok((formatted, true))
}

fn is_codex_server_header(trimmed: &str) -> bool {
    trimmed == format!("[mcp_servers.{SERVER_NAME}]")
        || trimmed == format!("[mcp_servers.\"{SERVER_NAME}\"]")
}

fn is_codex_server_subtable(trimmed: &str) -> bool {
    trimmed.starts_with(&format!("[mcp_servers.{SERVER_NAME}."))
        || trimmed.starts_with(&format!("[mcp_servers.\"{SERVER_NAME}\"."))
}

fn merge_codex_toml(existing: Option<&str>, snippet: &str) -> String {
    let Some(raw) = existing.filter(|s| !s.trim().is_empty()) else {
        return format!("{snippet}\n");
    };

    let lines: Vec<&str> = raw.lines().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let mut replaced = false;

    while i < lines.len() {
        let trimmed = lines[i].trim();
        if is_codex_server_header(trimmed) {
            replaced = true;
            for sline in snippet.lines() {
                out.push(sline.to_string());
            }
            i += 1;
            while i < lines.len() {
                let next_trimmed = lines[i].trim();
                if next_trimmed.starts_with('[') && !is_codex_server_subtable(next_trimmed) {
                    if !out.last().is_some_and(|l: &String| l.trim().is_empty()) {
                        out.push(String::new());
                    }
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

fn remove_codex_toml(raw: &str) -> (String, bool) {
    let lines: Vec<&str> = raw.lines().collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    let mut removed = false;

    while i < lines.len() {
        let trimmed = lines[i].trim();
        if is_codex_server_header(trimmed) {
            removed = true;
            i += 1;
            while i < lines.len() {
                let next_trimmed = lines[i].trim();
                if next_trimmed.starts_with('[') && !is_codex_server_subtable(next_trimmed) {
                    break;
                }
                i += 1;
            }
            // Collapse redundant blank line left before the next section.
            while out.last().is_some_and(|l| l.trim().is_empty())
                && i < lines.len()
                && lines[i].trim().is_empty()
            {
                i += 1;
            }
            continue;
        }
        out.push(lines[i].to_string());
        i += 1;
    }

    if !removed {
        return (raw.to_string(), false);
    }

    while out.last().is_some_and(|l| l.trim().is_empty()) {
        out.pop();
    }

    if out.is_empty() {
        return (String::new(), true);
    }

    let mut joined = out.join("\n");
    joined.push('\n');
    (joined, true)
}

pub fn user_home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from)
            })
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    }
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path)
        .map(|m| m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

pub fn find_in_path(bin_name: &str, path_env: Option<&OsStr>) -> Option<PathBuf> {
    let path_var = path_env?;
    for dir in std::env::split_paths(path_var) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        #[cfg(windows)]
        {
            let candidates = [
                dir.join(bin_name),
                dir.join(format!("{bin_name}.exe")),
                dir.join(format!("{bin_name}.cmd")),
                dir.join(format!("{bin_name}.bat")),
            ];
            for candidate in candidates {
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        #[cfg(not(windows))]
        {
            let candidate = dir.join(bin_name);
            if candidate.is_file() && is_executable(&candidate) {
                return Some(candidate);
            }
        }
    }
    None
}

fn antigravity_desktop_app_dir(home: &Path) -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        Some(
            home.join("Library")
                .join("Application Support")
                .join("Antigravity"),
        )
    }
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .or_else(|| Some(home.join("AppData").join("Roaming")))
            .map(|d| d.join("Antigravity"))
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        Some(home.join(".config").join("Antigravity"))
    }
}

fn is_client_configured_at(client: McpClient, path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let Ok(raw) = fs::read_to_string(path) else {
        return false;
    };
    if raw.trim().is_empty() {
        return false;
    }

    match client {
        McpClient::Codex => raw.lines().any(|line| is_codex_server_header(line.trim())),
        McpClient::Opencode => serde_json::from_str::<Value>(&raw)
            .ok()
            .and_then(|v| {
                v.get("mcp")?
                    .as_object()
                    .map(|m| m.contains_key(SERVER_NAME))
            })
            .unwrap_or(false),
        _ => serde_json::from_str::<Value>(&raw)
            .ok()
            .and_then(|v| {
                v.get("mcpServers")?
                    .as_object()
                    .map(|m| m.contains_key(SERVER_NAME))
            })
            .unwrap_or(false),
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DetectedAgent {
    pub id: &'static str,
    pub display_name: &'static str,
    pub installed: bool,
    pub binary_path: Option<String>,
    pub configured_project: bool,
    pub configured_global: bool,
    pub project_config_path: Option<String>,
    pub global_config_path: Option<String>,
    pub supports_project_scope: bool,
    pub connect_hint: &'static str,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct AgentsDetectReport {
    pub binary_path: String,
    pub version: &'static str,
    pub agents: Vec<DetectedAgent>,
}

fn detect_single_agent(
    client: McpClient,
    project_dir: Option<&Path>,
    home_dir: Option<&Path>,
    path_env: Option<&OsStr>,
) -> DetectedAgent {
    let bin_name = match client {
        McpClient::Claude => Some("claude"),
        McpClient::Cursor => Some("cursor"),
        McpClient::Codex => Some("codex"),
        McpClient::Opencode => Some("opencode"),
        McpClient::Pi => Some("pi"),
        McpClient::AntigravityCli => Some("agy"),
        McpClient::AntigravityDesktop => None,
        McpClient::Gemini => Some("gemini"),
        McpClient::Generic => None,
    };

    let found_bin = bin_name.and_then(|name| find_in_path(name, path_env));
    let has_config_dir_or_file = home_dir.is_some_and(|home| match client {
        McpClient::Claude => home.join(".claude").is_dir(),
        McpClient::Cursor => home.join(".cursor").is_dir(),
        McpClient::Codex => home.join(".codex").is_dir(),
        McpClient::Opencode => home.join(".config").join("opencode").is_dir(),
        McpClient::Pi => home.join(".pi").is_dir(),
        McpClient::AntigravityCli => home.join(".gemini").join("antigravity-cli").is_dir(),
        McpClient::AntigravityDesktop => {
            home.join(".gemini").join("antigravity").is_dir()
                || antigravity_desktop_app_dir(home).is_some_and(|d| d.is_dir())
        }
        McpClient::Gemini => home.join(".gemini").join("settings.json").is_file(),
        McpClient::Generic => false,
    });

    let installed = found_bin.is_some() || has_config_dir_or_file;

    let project_cfg = if client.supports_project_scope() {
        project_dir.and_then(|dir| client.project_config_rel_path().map(|rel| dir.join(rel)))
    } else {
        None
    };

    let global_cfg = home_dir.and_then(|home| client.global_config_path(home));

    let configured_project = project_cfg
        .as_deref()
        .is_some_and(|p| is_client_configured_at(client, p));
    let configured_global = global_cfg
        .as_deref()
        .is_some_and(|p| is_client_configured_at(client, p));

    DetectedAgent {
        id: client.id(),
        display_name: client.display_name(),
        installed,
        binary_path: found_bin.map(|p| p.to_string_lossy().into_owned()),
        configured_project,
        configured_global,
        project_config_path: project_cfg.map(|p| p.to_string_lossy().into_owned()),
        global_config_path: global_cfg.map(|p| p.to_string_lossy().into_owned()),
        supports_project_scope: client.supports_project_scope(),
        connect_hint: client.connect_hint(),
    }
}

pub fn detect_agents(
    project_dir: Option<&Path>,
    binary_path: &Path,
    home_dir: Option<&Path>,
    path_env: Option<&OsStr>,
) -> AgentsDetectReport {
    let primary_clients = [
        McpClient::Claude,
        McpClient::Cursor,
        McpClient::Codex,
        McpClient::Opencode,
        McpClient::Pi,
        McpClient::AntigravityCli,
        McpClient::AntigravityDesktop,
    ];

    let mut agents: Vec<DetectedAgent> = primary_clients
        .iter()
        .map(|&c| detect_single_agent(c, project_dir, home_dir, path_env))
        .collect();

    let gemini = detect_single_agent(McpClient::Gemini, project_dir, home_dir, path_env);
    if gemini.installed || gemini.configured_project || gemini.configured_global {
        agents.push(gemini);
    }

    AgentsDetectReport {
        binary_path: binary_path.to_string_lossy().into_owned(),
        version: VERSION,
        agents,
    }
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DoctorReport {
    pub ok: bool,
    pub url: String,
    pub latency_ms: Option<u64>,
    pub godot_version: Option<String>,
    pub project_name: Option<String>,
    pub active_scene: Option<String>,
    pub runtime_state: Option<String>,
    pub error: Option<String>,
}

pub async fn run_doctor(url: Option<&str>) -> DoctorReport {
    let resolved_url = url
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .unwrap_or_else(resolve_bridge_url);

    let mut client = WsClient::with_timeout(resolved_url.clone(), Duration::from_secs(3));
    client.set_client_identity(ClientIdentity {
        client_name: "godot-bridge-doctor".to_string(),
        client_version: Some(VERSION.to_string()),
        proxy_version: VERSION.to_string(),
        pid: std::process::id(),
        cwd: std::env::current_dir()
            .ok()
            .map(|p| p.to_string_lossy().into_owned()),
    });

    let started = Instant::now();
    let res = client.call("godot.status", &json!({})).await;
    let latency_ms = started.elapsed().as_millis() as u64;
    client.close().await;

    match res {
        Ok(val) => DoctorReport {
            ok: true,
            url: resolved_url,
            latency_ms: Some(latency_ms),
            godot_version: val
                .get("godot_version")
                .and_then(|v| v.as_str())
                .map(ToString::to_string),
            project_name: val
                .get("project_name")
                .and_then(|v| v.as_str())
                .map(ToString::to_string),
            active_scene: val
                .get("active_scene")
                .and_then(|v| v.as_str())
                .map(ToString::to_string),
            runtime_state: val
                .get("runtime_state")
                .and_then(|v| v.as_str())
                .map(ToString::to_string),
            error: None,
        },
        Err(err) => DoctorReport {
            ok: false,
            url: resolved_url,
            latency_ms: None,
            godot_version: None,
            project_name: None,
            active_scene: None,
            runtime_state: None,
            error: Some(err.to_string()),
        },
    }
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
        Command::McpConfig {
            client,
            write_dir,
            scope,
            port,
            remove,
        } => {
            let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("godot-bridge-mcp"));
            if remove {
                let home = user_home_dir();
                let target = resolve_mcp_config_target(
                    client,
                    scope,
                    write_dir.as_deref(),
                    home.as_deref(),
                )?;
                let removed = remove_mcp_config_at(client, &target)?;
                if removed {
                    println!("Removed '{SERVER_NAME}' from '{}'.", target.display());
                } else {
                    println!(
                        "No '{SERVER_NAME}' entry found in '{}' (nothing to remove).",
                        target.display()
                    );
                }
            } else if write_dir.is_some() {
                let home = user_home_dir();
                let target = resolve_mcp_config_target(
                    client,
                    scope,
                    write_dir.as_deref(),
                    home.as_deref(),
                )?;
                let written = write_mcp_config_at(client, &target, &exe, port)?;
                println!("Wrote MCP config to '{}'.", written.display());
            } else {
                println!("{}", render_mcp_config_with_port(client, &exe, port));
            }
            Ok(())
        }
        Command::AgentsDetect { project_dir, json } => {
            let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("godot-bridge-mcp"));
            let home = user_home_dir();
            let path_env = std::env::var_os("PATH");
            let report = detect_agents(
                project_dir.as_deref(),
                &exe,
                home.as_deref(),
                path_env.as_deref(),
            );
            if json {
                let formatted = serde_json::to_string_pretty(&report)
                    .map_err(|e| format!("Failed to serialize agents report: {e}"))?;
                println!("{formatted}");
            } else {
                println!(
                    "godot-bridge-mcp {} ({})",
                    report.version, report.binary_path
                );
                for agent in &report.agents {
                    let status = if agent.installed {
                        "installed"
                    } else {
                        "not installed"
                    };
                    let scope_status = format!(
                        "project={}, global={}",
                        agent.configured_project, agent.configured_global
                    );
                    println!(
                        "- {} ({}): {}, {}",
                        agent.display_name, agent.id, status, scope_status
                    );
                }
            }
            Ok(())
        }
        Command::Doctor { .. } => unreachable!("Doctor is handled asynchronously in main"),
        Command::Test { .. } => unreachable!("Test is handled asynchronously in main"),
        Command::Check { .. } => unreachable!("Check is handled asynchronously in main"),
        Command::Profile { .. } => unreachable!("Profile is handled asynchronously in main"),
        Command::Serve => unreachable!("Serve is handled in main"),
    }
}
