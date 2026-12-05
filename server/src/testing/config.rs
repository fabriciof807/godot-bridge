//! `godot-bridge.json` loading and root/executable/option resolution (spec §6).

use super::report::Suite;
use super::{BuildMode, EditorInfo, Env};
use serde::Deserialize;
use std::path::{Path, PathBuf};

pub const CONFIG_FILE: &str = "godot-bridge.json";
const DEFAULT_TIMEOUT_MS: u64 = 60_000;
const MAX_SEARCH_DEPTH: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BuildCfg {
    Auto,
    Always,
    Never,
}

impl From<BuildCfg> for BuildMode {
    fn from(b: BuildCfg) -> Self {
        match b {
            BuildCfg::Auto => BuildMode::Auto,
            BuildCfg::Always => BuildMode::Always,
            BuildCfg::Never => BuildMode::Never,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DotnetRunner {
    Auto,
    Vstest,
    Mtp,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DotnetCfg {
    pub projects: Option<Vec<String>>,
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GdscriptCfg {
    pub dirs: Option<Vec<String>>,
    pub timeout_ms: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneCfg {
    pub dirs: Option<Vec<String>>,
    pub timeout_ms: Option<u64>,
    pub render: Option<bool>,
    pub render_command_prefix: Option<Vec<String>>,
    pub godot_args: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TestsCfg {
    pub dotnet: Option<DotnetCfg>,
    pub gdscript: Option<GdscriptCfg>,
    pub scene: Option<SceneCfg>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub godot_project_dir: Option<String>,
    pub godot_executable: Option<String>,
    pub timeout_ms: Option<u64>,
    pub build: Option<BuildCfg>,
    pub dotnet_runner: Option<DotnetRunner>,
    pub tests: Option<TestsCfg>,
}

/// Workspace root: `explicit`, else the nearest ancestor of `env.cwd` holding
/// `godot-bridge.json` (stopping at the directory that contains `.git`), else `env.cwd`.
pub fn find_workspace_root(env: &Env, explicit: Option<&Path>) -> PathBuf {
    if let Some(p) = explicit {
        return p.to_path_buf();
    }
    for dir in env.cwd.ancestors() {
        if dir.join(CONFIG_FILE).is_file() {
            return dir.to_path_buf();
        }
        if dir.join(".git").exists() {
            break;
        }
    }
    env.cwd.clone()
}

/// Loads `<ws>/godot-bridge.json`. A missing file is `Ok(None)`.
pub fn load(ws: &Path) -> Result<Option<Config>, String> {
    let path = ws.join(CONFIG_FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
    };
    serde_json::from_str::<Config>(&text)
        .map(Some)
        .map_err(|e| format!("invalid {CONFIG_FILE}: {e}"))
}

fn skip_dir(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "node_modules" | "bin" | "obj")
}

fn find_projects(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if dir.join("project.godot").is_file() {
        out.push(dir.to_path_buf());
    }
    if depth >= MAX_SEARCH_DEPTH {
        return;
    }
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut subs: Vec<PathBuf> = rd
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| !skip_dir(&e.file_name().to_string_lossy()))
        .map(|e| e.path())
        .collect();
    subs.sort();
    for s in subs {
        find_projects(&s, depth + 1, out);
    }
}

/// Godot project dir: config -> editor -> `project.godot` search under `ws` (depth <= 3).
pub fn resolve_godot_project(
    ws: &Path,
    cfg: Option<&Config>,
    editor: Option<&EditorInfo>,
) -> Result<Option<PathBuf>, String> {
    if let Some(d) = cfg.and_then(|c| c.godot_project_dir.as_deref()) {
        return Ok(Some(ws.join(d)));
    }
    if let Some(d) = editor.and_then(|e| e.project_dir.clone()) {
        return Ok(Some(d));
    }
    let mut found = Vec::new();
    find_projects(ws, 0, &mut found);
    match found.len() {
        0 => Ok(None),
        1 => Ok(found.pop()),
        _ => {
            let list: Vec<String> = found.iter().map(|p| p.display().to_string()).collect();
            Err(format!(
                "multiple Godot projects found: {}; set `godot_project_dir` in {CONFIG_FILE}",
                list.join(", ")
            ))
        }
    }
}

/// Godot executable: config -> `GODOT_BIN` -> editor -> `PATH`.
pub fn resolve_godot_executable(
    cfg: Option<&Config>,
    env: &Env,
    editor: Option<&EditorInfo>,
) -> Option<PathBuf> {
    if let Some(p) = cfg.and_then(|c| c.godot_executable.as_deref()) {
        return Some(PathBuf::from(p));
    }
    if let Some(p) = env.vars.get("GODOT_BIN").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(p));
    }
    if let Some(p) = editor.and_then(|e| e.executable.clone()) {
        return Some(p);
    }
    let path = env.vars.get("PATH")?;
    ["godot", "godot4", "godot-mono"]
        .iter()
        .find_map(|n| crate::cli::find_in_path(n, Some(std::ffi::OsStr::new(path))))
}

/// Timeout: call -> `tests.<suite>.timeout_ms` -> `timeout_ms` -> 60000.
pub fn effective_timeout(call: Option<u64>, cfg: Option<&Config>, suite: Suite) -> u64 {
    if let Some(t) = call {
        return t;
    }
    let suite_t = cfg
        .and_then(|c| c.tests.as_ref())
        .and_then(|t| match suite {
            Suite::Dotnet => t.dotnet.as_ref().and_then(|s| s.timeout_ms),
            Suite::Gdscript => t.gdscript.as_ref().and_then(|s| s.timeout_ms),
            Suite::Scene => t.scene.as_ref().and_then(|s| s.timeout_ms),
        });
    suite_t
        .or_else(|| cfg.and_then(|c| c.timeout_ms))
        .unwrap_or(DEFAULT_TIMEOUT_MS)
}

/// `render` (scene only): call -> `tests.scene.render` -> false.
pub fn effective_render(call: Option<bool>, cfg: Option<&Config>) -> bool {
    call.or_else(|| {
        cfg.and_then(|c| c.tests.as_ref())
            .and_then(|t| t.scene.as_ref())
            .and_then(|s| s.render)
    })
    .unwrap_or(false)
}

/// `build`: call -> config -> `Auto`.
pub fn effective_build(call: Option<BuildMode>, cfg: Option<&Config>) -> BuildMode {
    call.or_else(|| cfg.and_then(|c| c.build).map(BuildMode::from))
        .unwrap_or(BuildMode::Auto)
}
