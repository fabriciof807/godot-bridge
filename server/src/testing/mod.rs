//! Native test runner for `godot_run_tests`: shared types and the output model.

pub mod config;
pub mod discovery;
pub mod dotnet;
pub mod godot;
pub mod prereq;
pub mod process;
pub mod report;
pub mod run;

use report::{Suite, SuiteSel};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Snapshot of the process environment. No code under `testing` reads `std::env` directly.
#[derive(Debug, Clone)]
pub struct Env {
    pub vars: BTreeMap<String, String>,
    pub cwd: PathBuf,
    pub os: &'static str,
}

impl Env {
    pub fn from_process() -> Self {
        Env {
            vars: std::env::vars().collect(),
            cwd: std::env::current_dir().unwrap_or_default(),
            os: std::env::consts::OS,
        }
    }
}

/// Result of running one child process.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProcOutcome {
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub output_tail: Vec<String>,
    /// Diagnostic lines (errors, warnings, exceptions, shutdown leaks) captured across the full stream.
    pub diagnostic_lines: Vec<String>,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildMode {
    Auto,
    Always,
    Never,
}

/// Information reported by the connected editor, when any.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditorInfo {
    pub executable: Option<PathBuf>,
    pub project_dir: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunParams {
    pub suite: SuiteSel,
    pub filter: Option<String>,
    pub paths: Vec<String>,
    pub timeout_ms: Option<u64>,
    pub fail_fast: bool,
    pub include_logs: bool,
    pub render: Option<bool>,
    pub build: Option<BuildMode>,
    pub strict_warnings: Option<bool>,
    pub project: Option<PathBuf>,
}

const KNOWN_KEYS: [&str; 10] = [
    "suite",
    "filter",
    "paths",
    "timeout_ms",
    "fail_fast",
    "include_logs",
    "render",
    "build",
    "strict_warnings",
    "project",
];

fn opt_str(obj: &serde_json::Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("`{key}` must be a string")),
    }
}

fn opt_bool(obj: &serde_json::Map<String, Value>, key: &str) -> Result<Option<bool>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(format!("`{key}` must be a boolean")),
    }
}

impl RunParams {
    pub fn from_json(v: &Value) -> Result<Self, String> {
        let obj = v
            .as_object()
            .ok_or_else(|| "arguments must be an object".to_string())?;
        if let Some(k) = obj.keys().find(|k| !KNOWN_KEYS.contains(&k.as_str())) {
            return Err(format!("unknown parameter `{k}`"));
        }
        let suite = match opt_str(obj, "suite")?.as_deref() {
            None | Some("all") => SuiteSel::All,
            Some("dotnet") => SuiteSel::One(Suite::Dotnet),
            Some("gdscript") => SuiteSel::One(Suite::Gdscript),
            Some("scene") => SuiteSel::One(Suite::Scene),
            Some(other) => {
                return Err(format!(
                    "invalid `suite` `{other}` (expected all|dotnet|gdscript|scene)"
                ))
            }
        };
        let paths = match obj.get("paths") {
            None | Some(Value::Null) => vec![],
            Some(Value::Array(a)) => a
                .iter()
                .map(|p| {
                    p.as_str()
                        .map(str::to_string)
                        .ok_or_else(|| "`paths` must be an array of strings".to_string())
                })
                .collect::<Result<_, _>>()?,
            Some(_) => return Err("`paths` must be an array of strings".into()),
        };
        let timeout_ms = match obj.get("timeout_ms") {
            None | Some(Value::Null) => None,
            Some(t) => match t.as_u64() {
                Some(n) if n >= 1000 => Some(n),
                _ => return Err("`timeout_ms` must be an integer >= 1000".into()),
            },
        };
        let build = match opt_str(obj, "build")?.as_deref() {
            None => None,
            Some("auto") => Some(BuildMode::Auto),
            Some("always") => Some(BuildMode::Always),
            Some("never") => Some(BuildMode::Never),
            Some(other) => {
                return Err(format!(
                    "invalid `build` `{other}` (expected auto|always|never)"
                ))
            }
        };
        Ok(RunParams {
            suite,
            filter: opt_str(obj, "filter")?,
            paths,
            timeout_ms,
            fail_fast: opt_bool(obj, "fail_fast")?.unwrap_or(false),
            include_logs: opt_bool(obj, "include_logs")?.unwrap_or(false),
            render: opt_bool(obj, "render")?,
            build,
            strict_warnings: opt_bool(obj, "strict_warnings")?,
            project: opt_str(obj, "project")?.map(PathBuf::from),
        })
    }
}
