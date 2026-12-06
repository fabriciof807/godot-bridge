//! Static integrity verification (`godot_check` MCP tool + `godot-bridge-mcp check` CLI):
//! - `resources`: pure-Rust `.tscn` / `.tres` / `project.godot` path & UID integrity
//! - `gdscript`: batch parse check in a single isolated Godot headless process
//! - `csharp`: optional `dotnet build` check

pub mod resources;

use crate::testing::config::{self, Config};
use crate::testing::dotnet;
use crate::testing::prereq;
use crate::testing::process::run_with_timeout;
use crate::testing::report::{normalize_engine_error, workspace_relative};
use crate::testing::{BuildMode, EditorInfo, Env};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const CHECKER_SCRIPT: &str = "res://addons/godot_bridge/checking/gdscript_check.gd";
const DEFAULT_TIMEOUT_MS: u64 = 60_000;
const MAX_ISSUES: usize = 100;
const MAX_MESSAGE_CHARS: usize = 500;
const SKIP_DIRS: [&str; 5] = ["bin", "obj", ".godot", "addons", "node_modules"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckKind {
    Resources,
    Gdscript,
    Csharp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Passed,
    Failed,
    NotDetected,
    Skipped,
    Timeout,
    Crashed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueKind {
    BrokenPath,
    BrokenUid,
    UidMismatch,
    CompileError,
    EngineError,
    Timeout,
    Crash,
    Infra,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckIssue {
    pub check: CheckKind,
    pub kind: IssueKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckResult {
    pub name: CheckKind,
    pub status: CheckStatus,
    #[serde(skip_serializing_if = "is_zero")]
    pub files_checked: u32,
    #[serde(skip_serializing_if = "is_zero")]
    pub issues: u32,
    #[serde(skip_serializing_if = "is_zero_u64")]
    pub duration_ms: u64,
}

fn is_zero(v: &u32) -> bool {
    *v == 0
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct CheckSummary {
    pub files_checked: u32,
    pub errors: u32,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CheckReport {
    pub ok: bool,
    pub summary: CheckSummary,
    pub checks: Vec<CheckResult>,
    pub issues: Vec<CheckIssue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub issues_truncated: Option<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckParams {
    pub checks: Vec<CheckKind>,
    pub paths: Vec<String>,
    pub build: Option<BuildMode>,
    pub timeout_ms: Option<u64>,
    pub project: Option<PathBuf>,
}

const KNOWN_KEYS: [&str; 5] = ["checks", "paths", "build", "timeout_ms", "project"];

impl CheckParams {
    pub fn from_json(v: &Value) -> Result<Self, String> {
        let obj = v
            .as_object()
            .ok_or_else(|| "arguments must be an object".to_string())?;
        if let Some(k) = obj.keys().find(|k| !KNOWN_KEYS.contains(&k.as_str())) {
            return Err(format!("unknown parameter `{k}`"));
        }
        let checks = match obj.get("checks") {
            None | Some(Value::Null) => vec![],
            Some(Value::Array(arr)) => {
                let mut out = Vec::new();
                for item in arr {
                    let s = item
                        .as_str()
                        .ok_or_else(|| "`checks` must be an array of strings".to_string())?;
                    let kind = match s {
                        "resources" => CheckKind::Resources,
                        "gdscript" => CheckKind::Gdscript,
                        "csharp" => CheckKind::Csharp,
                        other => {
                            return Err(format!(
                                "invalid check `{other}` (expected resources|gdscript|csharp)"
                            ))
                        }
                    };
                    if !out.contains(&kind) {
                        out.push(kind);
                    }
                }
                out
            }
            Some(_) => return Err("`checks` must be an array of strings".into()),
        };
        let paths = match obj.get("paths") {
            None | Some(Value::Null) => vec![],
            Some(Value::Array(arr)) => arr
                .iter()
                .map(|p| {
                    p.as_str()
                        .map(str::to_string)
                        .ok_or_else(|| "`paths` must be an array of strings".to_string())
                })
                .collect::<Result<_, _>>()?,
            Some(_) => return Err("`paths` must be an array of strings".into()),
        };
        let build = match obj.get("build") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => match s.as_str() {
                "auto" => Some(BuildMode::Auto),
                "always" => Some(BuildMode::Always),
                "never" => Some(BuildMode::Never),
                other => {
                    return Err(format!(
                        "invalid `build` `{other}` (expected auto|always|never)"
                    ))
                }
            },
            Some(_) => return Err("`build` must be a string".into()),
        };
        let timeout_ms = match obj.get("timeout_ms") {
            None | Some(Value::Null) => None,
            Some(t) => match t.as_u64() {
                Some(n) if n >= 1000 => Some(n),
                _ => return Err("`timeout_ms` must be an integer >= 1000".into()),
            },
        };
        let project = match obj.get("project") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => Some(PathBuf::from(s)),
            Some(_) => return Err("`project` must be a string".into()),
        };
        Ok(CheckParams {
            checks,
            paths,
            build,
            timeout_ms,
            project,
        })
    }
}

struct TmpDir(PathBuf);

impl TmpDir {
    fn create(env: &Env) -> std::io::Result<Self> {
        static N: AtomicU64 = AtomicU64::new(0);
        let base = env
            .vars
            .get("TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = base.join(format!(
            "godot-bridge-check-{}-{nanos}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir)?;
        Ok(TmpDir(dir))
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn skipped_dir(name: &str) -> bool {
    name.starts_with('.') || SKIP_DIRS.contains(&name)
}

fn walk_gd_files(dir: &Path, project_dir: &Path, out: &mut BTreeSet<String>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if ft.is_dir() {
            if !skipped_dir(&name) {
                walk_gd_files(&path, project_dir, out);
            }
        } else if ft.is_file() && path.extension().is_some_and(|e| e == "gd") {
            if let Ok(rel) = path.strip_prefix(project_dir) {
                let res = format!("res://{}", rel.to_string_lossy().replace('\\', "/"));
                out.insert(res);
            }
        }
    }
}

pub fn discover_gd_files(project_dir: &Path, ws: &Path, filter_paths: &[String]) -> Vec<String> {
    let mut set = BTreeSet::new();
    if filter_paths.is_empty() {
        walk_gd_files(project_dir, project_dir, &mut set);
    } else {
        for p in filter_paths {
            let candidate = if let Some(rest) = p.strip_prefix("res://") {
                project_dir.join(rest)
            } else {
                let pb = PathBuf::from(p);
                if pb.is_absolute() {
                    pb
                } else {
                    ws.join(pb)
                }
            };
            if candidate.is_dir() {
                walk_gd_files(&candidate, project_dir, &mut set);
            } else if candidate.is_file()
                && candidate.extension().is_some_and(|e| e == "gd")
            {
                if let Ok(rel) = candidate.strip_prefix(project_dir) {
                    set.insert(format!("res://{}", rel.to_string_lossy().replace('\\', "/")));
                }
            }
        }
    }
    set.into_iter().collect()
}

pub fn gdscript_check_argv(exe: &str, project_dir: &Path, manifest: &Path) -> Vec<String> {
    vec![
        exe.to_string(),
        "--headless".into(),
        "--path".into(),
        project_dir.to_string_lossy().into_owned(),
        "-s".into(),
        CHECKER_SCRIPT.into(),
        "--".into(),
        format!("--gb-check-manifest={}", manifest.to_string_lossy()),
    ]
}

#[allow(clippy::too_many_arguments)]
async fn run_gdscript_check(
    project_dir: &Path,
    ws: &Path,
    params: &CheckParams,
    cfg: Option<&Config>,
    env: &Env,
    editor: Option<&EditorInfo>,
    timeout: Duration,
    tmp: &Path,
) -> (CheckResult, Vec<CheckIssue>) {
    let start = Instant::now();
    let files = discover_gd_files(project_dir, ws, &params.paths);
    if files.is_empty() {
        return (
            CheckResult {
                name: CheckKind::Gdscript,
                status: CheckStatus::NotDetected,
                files_checked: 0,
                issues: 0,
                duration_ms: start.elapsed().as_millis() as u64,
            },
            vec![],
        );
    }

    let Some(exe) = config::resolve_godot_executable(cfg, env, editor) else {
        let issue = CheckIssue {
            check: CheckKind::Gdscript,
            kind: IssueKind::Infra,
            file: None,
            line: None,
            message: "Godot executable not found: set godot_executable in godot-bridge.json, GODOT_BIN, or put `godot` in PATH".into(),
        };
        return (
            CheckResult {
                name: CheckKind::Gdscript,
                status: CheckStatus::Failed,
                files_checked: 0,
                issues: 1,
                duration_ms: start.elapsed().as_millis() as u64,
            },
            vec![issue],
        );
    };

    let manifest_path = tmp.join("gdscript_check_manifest.json");
    let events_path = tmp.join("gdscript_check_events.ndjson");
    let manifest = json!({
        "version": 1,
        "events_path": events_path.to_string_lossy(),
        "files": files,
    });
    if let Err(e) = fs::write(&manifest_path, manifest.to_string()) {
        let issue = CheckIssue {
            check: CheckKind::Gdscript,
            kind: IssueKind::Infra,
            file: None,
            line: None,
            message: format!("cannot write gdscript check manifest: {e}"),
        };
        return (
            CheckResult {
                name: CheckKind::Gdscript,
                status: CheckStatus::Failed,
                files_checked: 0,
                issues: 1,
                duration_ms: start.elapsed().as_millis() as u64,
            },
            vec![issue],
        );
    }

    let argv = gdscript_check_argv(&exe.to_string_lossy(), project_dir, &manifest_path);
    let outcome = match run_with_timeout(&argv, ws, &[], &[], timeout).await {
        Ok(o) => o,
        Err(e) => {
            let issue = CheckIssue {
                check: CheckKind::Gdscript,
                kind: IssueKind::Infra,
                file: None,
                line: None,
                message: format!("failed to start `{}`: {e}", exe.display()),
            };
            return (
                CheckResult {
                    name: CheckKind::Gdscript,
                    status: CheckStatus::Failed,
                    files_checked: 0,
                    issues: 1,
                    duration_ms: start.elapsed().as_millis() as u64,
                },
                vec![issue],
            );
        }
    };

    let ndjson = fs::read(&events_path)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();

    interpret_gdscript_check(
        &ndjson,
        &outcome,
        files.len() as u32,
        ws,
        project_dir,
    )
}

pub fn interpret_gdscript_check(
    ndjson: &str,
    outcome: &crate::testing::ProcOutcome,
    total_files: u32,
    ws: &Path,
    project_dir: &Path,
) -> (CheckResult, Vec<CheckIssue>) {
    let mut started = false;
    let mut ended = false;
    let mut checked = 0u32;
    let mut issues = Vec::new();
    let mut reported_files: HashSet<String> = HashSet::new();

    for line in ndjson.lines() {
        let Ok(ev) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        match ev.get("ev").and_then(Value::as_str) {
            Some("check_start") => started = true,
            Some("file_error") => {
                let raw_file = ev.get("file").and_then(Value::as_str).unwrap_or("");
                let rel = workspace_relative(raw_file, ws, project_dir);
                reported_files.insert(rel.clone());
                let line_no = ev.get("line").and_then(Value::as_u64).map(|n| n as u32);
                let message = ev
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("script failed to parse or compile")
                    .to_string();
                issues.push(CheckIssue {
                    check: CheckKind::Gdscript,
                    kind: IssueKind::CompileError,
                    file: if rel.is_empty() { None } else { Some(rel) },
                    line: line_no.filter(|&l| l > 0),
                    message,
                });
            }
            Some("check_end") => {
                ended = true;
                checked = ev
                    .get("checked")
                    .and_then(Value::as_u64)
                    .map(|n| n as u32)
                    .unwrap_or(total_files);
            }
            _ => {}
        }
    }

    let status = if !ended {
        let (kind, st, msg) = if outcome.timed_out {
            (
                IssueKind::Timeout,
                CheckStatus::Timeout,
                "gdscript batch check timed out".to_string(),
            )
        } else if !started {
            (
                IssueKind::Infra,
                CheckStatus::Failed,
                "Godot exited before gdscript checker started".to_string(),
            )
        } else {
            (
                IssueKind::Crash,
                CheckStatus::Crashed,
                format!(
                    "Godot exited before finishing gdscript check (exit code {})",
                    outcome
                        .exit_code
                        .map_or("unknown".to_string(), |c| c.to_string())
                ),
            )
        };
        let mut message = msg;
        if kind != IssueKind::Timeout && !outcome.output_tail.is_empty() {
            let last: Vec<&str> = outcome
                .output_tail
                .iter()
                .rev()
                .take(5)
                .rev()
                .map(String::as_str)
                .collect();
            message = format!("{message}: {}", last.join(" | "));
        }
        issues.push(CheckIssue {
            check: CheckKind::Gdscript,
            kind,
            file: None,
            line: None,
            message,
        });
        st
    } else {
        // Fallback for Godot 4.2-4.4 where OS.add_logger is unavailable:
        // catch SCRIPT ERROR lines from stdout/stderr if not already captured per-file.
        let diag = if !outcome.diagnostic_lines.is_empty() {
            &outcome.diagnostic_lines
        } else {
            &outcome.output_tail
        };
        for raw in diag {
            let t = raw.trim();
            if t.starts_with("SCRIPT ERROR:") {
                let norm = normalize_engine_error(t);
                let already = issues
                    .iter()
                    .any(|i| norm.contains(&i.message) || i.message.contains(&norm));
                if !already {
                    issues.push(CheckIssue {
                        check: CheckKind::Gdscript,
                        kind: IssueKind::CompileError,
                        file: None,
                        line: None,
                        message: norm,
                    });
                }
            }
        }
        if issues.is_empty() {
            CheckStatus::Passed
        } else {
            CheckStatus::Failed
        }
    };

    let result = CheckResult {
        name: CheckKind::Gdscript,
        status,
        files_checked: if ended { checked } else { 0 },
        issues: issues.len() as u32,
        duration_ms: outcome.duration_ms,
    };
    (result, issues)
}

async fn run_csharp_check(
    project_dir: &Path,
    ws: &Path,
    build_mode: BuildMode,
    env: &Env,
    timeout: Duration,
) -> (CheckResult, Vec<CheckIssue>) {
    let start = Instant::now();
    if build_mode == BuildMode::Never {
        return (
            CheckResult {
                name: CheckKind::Csharp,
                status: CheckStatus::Skipped,
                files_checked: 0,
                issues: 0,
                duration_ms: 0,
            },
            vec![],
        );
    }

    let Some(game_csproj) = prereq::find_game_csproj(project_dir) else {
        return (
            CheckResult {
                name: CheckKind::Csharp,
                status: CheckStatus::NotDetected,
                files_checked: 0,
                issues: 0,
                duration_ms: start.elapsed().as_millis() as u64,
            },
            vec![],
        );
    };

    let Some(csproj) = prereq::needs_build(build_mode, project_dir, ws) else {
        // Assembly is already up to date.
        let _ = game_csproj;
        return (
            CheckResult {
                name: CheckKind::Csharp,
                status: CheckStatus::Passed,
                files_checked: 1,
                issues: 0,
                duration_ms: start.elapsed().as_millis() as u64,
            },
            vec![],
        );
    };

    let Some(dotnet_exe) = env
        .vars
        .get("PATH")
        .and_then(|p| crate::cli::find_in_path("dotnet", Some(std::ffi::OsStr::new(p))))
    else {
        let issue = CheckIssue {
            check: CheckKind::Csharp,
            kind: IssueKind::Infra,
            file: None,
            line: None,
            message: "the Godot project has a C# project, but `dotnet` was not found in PATH"
                .into(),
        };
        return (
            CheckResult {
                name: CheckKind::Csharp,
                status: CheckStatus::Failed,
                files_checked: 1,
                issues: 1,
                duration_ms: start.elapsed().as_millis() as u64,
            },
            vec![issue],
        );
    };

    let mut argv = prereq::build_argv(&csproj);
    argv[0] = dotnet_exe.to_string_lossy().into_owned();
    let env_set = [("MSBUILDDISABLENODEREUSE".to_string(), "1".to_string())];
    let outcome = match run_with_timeout(&argv, ws, &env_set, &[], timeout).await {
        Ok(o) => o,
        Err(e) => {
            let issue = CheckIssue {
                check: CheckKind::Csharp,
                kind: IssueKind::Infra,
                file: None,
                line: None,
                message: format!("failed to start dotnet build: {e}"),
            };
            return (
                CheckResult {
                    name: CheckKind::Csharp,
                    status: CheckStatus::Failed,
                    files_checked: 1,
                    issues: 1,
                    duration_ms: start.elapsed().as_millis() as u64,
                },
                vec![issue],
            );
        }
    };

    if outcome.timed_out {
        let issue = CheckIssue {
            check: CheckKind::Csharp,
            kind: IssueKind::Timeout,
            file: None,
            line: None,
            message: "dotnet build timed out".into(),
        };
        return (
            CheckResult {
                name: CheckKind::Csharp,
                status: CheckStatus::Timeout,
                files_checked: 1,
                issues: 1,
                duration_ms: outcome.duration_ms,
            },
            vec![issue],
        );
    }

    if outcome.exit_code == Some(0) {
        return (
            CheckResult {
                name: CheckKind::Csharp,
                status: CheckStatus::Passed,
                files_checked: 1,
                issues: 0,
                duration_ms: outcome.duration_ms,
            },
            vec![],
        );
    }

    let msbuild = dotnet::parse_msbuild_errors(&outcome.output_tail);
    let issues: Vec<CheckIssue> = if msbuild.is_empty() {
        vec![CheckIssue {
            check: CheckKind::Csharp,
            kind: IssueKind::CompileError,
            file: None,
            line: None,
            message: format!("dotnet build failed (exit code {:?})", outcome.exit_code),
        }]
    } else {
        msbuild
            .into_iter()
            .map(|f| CheckIssue {
                check: CheckKind::Csharp,
                kind: IssueKind::CompileError,
                file: f.file.map(|p| workspace_relative(&p, ws, project_dir)),
                line: f.line,
                message: f.message,
            })
            .collect()
    };

    (
        CheckResult {
            name: CheckKind::Csharp,
            status: CheckStatus::Failed,
            files_checked: 1,
            issues: issues.len() as u32,
            duration_ms: outcome.duration_ms,
        },
        issues,
    )
}

fn truncate_chars(s: &mut String, max: usize) {
    if let Some((idx, _)) = s.char_indices().nth(max) {
        s.truncate(idx);
    }
}

fn absolute_workspace(env: &Env, explicit: Option<&Path>) -> PathBuf {
    let ws = config::find_workspace_root(env, explicit);
    if ws.is_absolute() {
        ws
    } else {
        env.cwd.join(ws)
    }
}

/// Runs the requested static checks and returns a compact deterministic `CheckReport`.
pub async fn run_check(
    params: &CheckParams,
    env: &Env,
    editor: Option<&EditorInfo>,
) -> Result<CheckReport, String> {
    let ws = absolute_workspace(env, params.project.as_deref());
    let cfg = config::load(&ws)?;
    let cfg = cfg.as_ref();
    let project_dir = config::resolve_godot_project(&ws, cfg, editor)?.ok_or_else(|| {
        "no Godot project found (project.godot); set godot_project_dir in godot-bridge.json"
            .to_string()
    })?;

    let wanted = if params.checks.is_empty() {
        vec![CheckKind::Resources, CheckKind::Gdscript, CheckKind::Csharp]
    } else {
        params.checks.clone()
    };

    let timeout_ms = params
        .timeout_ms
        .or_else(|| cfg.and_then(|c| c.timeout_ms))
        .unwrap_or(DEFAULT_TIMEOUT_MS);
    let timeout = Duration::from_millis(timeout_ms);
    let build_mode = config::effective_build(params.build, cfg);
    let tmp = TmpDir::create(env).map_err(|e| format!("cannot create temp dir: {e}"))?;

    let mut checks = Vec::new();
    let mut issues = Vec::new();

    for kind in wanted {
        let (res, found) = match kind {
            CheckKind::Resources => {
                resources::run_resource_check(&project_dir, &ws, &params.paths)
            }
            CheckKind::Gdscript => {
                run_gdscript_check(&project_dir, &ws, params, cfg, env, editor, timeout, &tmp.0)
                    .await
            }
            CheckKind::Csharp => {
                run_csharp_check(&project_dir, &ws, build_mode, env, timeout).await
            }
        };
        checks.push(res);
        issues.extend(found);
    }

    let mut summary = CheckSummary::default();
    for c in &checks {
        summary.files_checked += c.files_checked;
        summary.duration_ms += c.duration_ms;
    }
    summary.errors = issues.len() as u32;

    let ok = issues.is_empty()
        && !checks.iter().any(|c| {
            matches!(
                c.status,
                CheckStatus::Failed | CheckStatus::Timeout | CheckStatus::Crashed
            )
        });

    let issues_truncated = if issues.len() > MAX_ISSUES {
        let n = (issues.len() - MAX_ISSUES) as u32;
        issues.truncate(MAX_ISSUES);
        Some(n)
    } else {
        None
    };

    for issue in &mut issues {
        truncate_chars(&mut issue.message, MAX_MESSAGE_CHARS);
    }

    Ok(CheckReport {
        ok,
        summary,
        checks,
        issues,
        issues_truncated,
    })
}
