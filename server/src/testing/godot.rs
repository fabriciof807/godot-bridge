//! Godot side of `godot_run_tests`: manifest, command line, display pre-check and NDJSON events.

use super::config::CompiledGates;
use super::report::{
    normalize_engine_error, workspace_relative, Failure, FailureKind, Suite, SuiteResult,
    SuiteStatus,
};
use super::{Env, ProcOutcome};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;

const RUNNER_SCENE: &str = "res://addons/godot_bridge/testing/runner.tscn";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Headless,
    Render,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Mode::Headless => "headless",
            Mode::Render => "render",
        }
    }
}

fn suite_str(suite: Suite) -> &'static str {
    match suite {
        Suite::Dotnet => "dotnet",
        Suite::Gdscript => "gdscript",
        Suite::Scene => "scene",
    }
}

/// Manifest consumed by the GDScript runner (`manifest.json`, sibling of `events.ndjson`).
#[allow(clippy::too_many_arguments)]
pub fn build_manifest(
    suite: Suite,
    mode: Mode,
    events_path: &Path,
    files: &[String],
    filter: Option<&str>,
    fail_fast: bool,
    include_logs: bool,
    check_orphans: bool,
) -> Value {
    let mut m = json!({
        "version": 1,
        "suite": suite_str(suite),
        "mode": mode.as_str(),
        "events_path": events_path.to_string_lossy(),
        "files": files,
        "fail_fast": fail_fast,
        "include_logs": include_logs,
        "check_orphans": check_orphans,
    });
    if let Some(f) = filter {
        m["filter"] = json!(f);
    }
    m
}

/// Full command line (prefix included). Never passes `--import` or `--editor`.
pub fn godot_argv(
    exe: &str,
    project_dir: &Path,
    mode: Mode,
    prefix: &[String],
    godot_args: &[String],
    manifest: &Path,
) -> Vec<String> {
    let mut v: Vec<String> = prefix.to_vec();
    v.push(exe.to_string());
    v.push("--path".into());
    v.push(project_dir.to_string_lossy().into_owned());
    match mode {
        Mode::Headless => v.push("--headless".into()),
        Mode::Render => {
            v.push("--windowed".into());
            v.push("--resolution".into());
            v.push("320x180".into());
        }
    }
    v.extend(godot_args.iter().cloned());
    v.push(RUNNER_SCENE.into());
    v.push("--".into());
    v.push(format!("--gb-manifest={}", manifest.to_string_lossy()));
    v
}

fn infra(suite: Suite, message: String, logs: Vec<String>) -> Failure {
    Failure {
        suite,
        kind: FailureKind::Infra,
        test: None,
        message,
        file: None,
        line: None,
        engine_errors: vec![],
        logs,
        stack: vec![],
        sort_key: (String::new(), 0),
    }
}

/// Fails with `Infra` when `render` mode has no prefix and no display on Linux.
#[allow(clippy::result_large_err)]
pub fn display_precheck(mode: Mode, prefix: &[String], env: &Env) -> Result<(), Failure> {
    if mode != Mode::Render || !prefix.is_empty() || env.os != "linux" {
        return Ok(());
    }
    let has = |k: &str| env.vars.get(k).is_some_and(|v| !v.is_empty());
    if has("DISPLAY") || has("WAYLAND_DISPLAY") {
        return Ok(());
    }
    Err(infra(
        Suite::Scene,
        "render mode needs a display, but neither DISPLAY nor WAYLAND_DISPLAY is set; \
         set tests.scene.render_command_prefix (e.g. [\"env\",\"-u\",\"WAYLAND_DISPLAY\",\"xvfb-run\",\"-a\"]) \
         or use render: false"
            .into(),
        vec![],
    ))
}

fn rel_id(id: &str, ws: &Path, proj: &Path) -> String {
    match id.split_once("::") {
        Some((file, name)) => format!("{}::{name}", workspace_relative(file, ws, proj)),
        None => id.to_string(),
    }
}

fn id_file(id: &str) -> &str {
    id.split_once("::").map_or(id, |(f, _)| f)
}

fn str_vec(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// Converts the (possibly truncated) NDJSON stream into a `SuiteResult` using default gates.
pub fn interpret_events(
    ndjson: &str,
    outcome: &ProcOutcome,
    suite: Suite,
    ws: &Path,
    project_dir: &Path,
) -> SuiteResult {
    interpret_events_with_gates(
        ndjson,
        outcome,
        suite,
        ws,
        project_dir,
        &CompiledGates::default(),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DiagKind {
    ShutdownLeak,
    NonIgnorableError,
    GenericError,
    Warning,
}

fn classify_diag_line(line: &str) -> Option<(DiagKind, String)> {
    let t = line.trim();
    if t.is_empty() || t.starts_with("at: ") {
        return None;
    }
    if t.contains("ObjectDB instances leaked")
        || t.contains("RID allocations")
        || t.contains("Orphan StringName")
        || t.contains("leaked at exit")
        || t.contains("Leaked instance:")
    {
        return Some((DiagKind::ShutdownLeak, normalize_engine_error(t)));
    }
    if let Some(rest) = t.strip_prefix("SCRIPT ERROR:") {
        return Some((DiagKind::NonIgnorableError, rest.trim().to_string()));
    }
    if let Some(rest) = t.strip_prefix("USER ERROR:") {
        return Some((DiagKind::NonIgnorableError, rest.trim().to_string()));
    }
    if t.starts_with("Unhandled exception")
        || t.starts_with("Unhandled Exception")
        || (t.contains("Exception:") && (t.contains("System.") || t.contains("Godot.")))
    {
        return Some((DiagKind::NonIgnorableError, t.to_string()));
    }
    if let Some(rest) = t
        .strip_prefix("ERROR:")
        .or_else(|| t.strip_prefix("SHADER ERROR:"))
    {
        return Some((DiagKind::GenericError, rest.trim().to_string()));
    }
    if let Some(rest) = t
        .strip_prefix("USER WARNING:")
        .or_else(|| t.strip_prefix("WARNING:"))
    {
        return Some((DiagKind::Warning, rest.trim().to_string()));
    }
    let norm = normalize_engine_error(t);
    if let Some(rest) = norm.strip_prefix("ERROR ") {
        return Some((DiagKind::GenericError, rest.trim().to_string()));
    }
    if let Some(rest) = norm.strip_prefix("WARNING ") {
        return Some((DiagKind::Warning, rest.trim().to_string()));
    }
    None
}

fn warning_triggers_gate(msg: &str, gates: &CompiledGates) -> bool {
    gates.strict_warnings
        || gates
            .critical_warning_patterns
            .iter()
            .any(|re| re.is_match(msg))
}

/// Converts the (possibly truncated) NDJSON stream into a `SuiteResult`, applying the
/// stdout/stderr log, warning, and shutdown-leak gates.
pub fn interpret_events_with_gates(
    ndjson: &str,
    outcome: &ProcOutcome,
    suite: Suite,
    ws: &Path,
    project_dir: &Path,
    gates: &CompiledGates,
) -> SuiteResult {
    let mut discovered = None;
    let mut matched = None;
    let mut started = false;
    let mut ended = false;
    let mut indexes: HashMap<String, u32> = HashMap::new();
    let mut in_flight: Option<String> = None;
    let (mut passed, mut failed, mut skipped, mut finished) = (0u32, 0u32, 0u32, 0u32);
    let mut failures: Vec<Failure> = vec![];
    let mut reported_errors: HashSet<String> = HashSet::new();
    let mut reported_warnings: HashSet<String> = HashSet::new();

    for line in ndjson.lines() {
        let Ok(ev) = serde_json::from_str::<Value>(line) else {
            continue; // truncated or garbage line
        };
        let id = ev.get("id").and_then(Value::as_str).unwrap_or("");
        match ev.get("ev").and_then(Value::as_str) {
            Some("suite_start") => {
                started = true;
                discovered = ev
                    .get("discovered")
                    .and_then(Value::as_u64)
                    .map(|n| n as u32);
                matched = ev.get("matched").and_then(Value::as_u64).map(|n| n as u32);
            }
            Some("file_error") => {
                let file = ev.get("file").and_then(Value::as_str).unwrap_or("");
                let rel = workspace_relative(file, ws, project_dir);
                let kind = match ev.get("kind").and_then(Value::as_str) {
                    Some("infra") => FailureKind::Infra,
                    _ => FailureKind::CompileError,
                };
                let msg = ev
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                if !msg.is_empty() {
                    reported_errors.insert(msg.clone());
                }
                failures.push(Failure {
                    suite,
                    kind,
                    test: None,
                    message: msg,
                    file: Some(rel.clone()),
                    line: ev.get("line").and_then(Value::as_u64).map(|n| n as u32),
                    engine_errors: vec![],
                    logs: vec![],
                    stack: vec![],
                    sort_key: (rel, 0),
                });
            }
            Some("test_start") => {
                indexes.insert(
                    id.to_string(),
                    ev.get("index").and_then(Value::as_u64).unwrap_or(0) as u32,
                );
                in_flight = Some(id.to_string());
            }
            Some("test_end") => {
                finished += 1;
                if in_flight.as_deref() == Some(id) {
                    in_flight = None;
                }
                let raw_warnings = str_vec(&ev, "warnings");
                match ev.get("status").and_then(Value::as_str) {
                    Some("passed") => {
                        let gated_warnings: Vec<String> = raw_warnings
                            .into_iter()
                            .filter(|w| warning_triggers_gate(w, gates))
                            .collect();
                        if gated_warnings.is_empty() {
                            passed += 1;
                        } else {
                            failed += 1;
                            for w in &gated_warnings {
                                reported_warnings.insert(w.trim().to_string());
                            }
                            let file = ev
                                .get("file")
                                .and_then(Value::as_str)
                                .unwrap_or_else(|| id_file(id));
                            let rel = workspace_relative(file, ws, project_dir);
                            failures.push(Failure {
                                suite,
                                kind: FailureKind::Warning,
                                test: Some(rel_id(id, ws, project_dir)),
                                message: gated_warnings[0].clone(),
                                file: Some(rel.clone()),
                                line: None,
                                engine_errors: gated_warnings
                                    .iter()
                                    .map(|w| normalize_engine_error(w))
                                    .collect(),
                                logs: str_vec(&ev, "logs"),
                                stack: vec![],
                                sort_key: (rel, indexes.get(id).copied().unwrap_or(0)),
                            });
                        }
                    }
                    Some("skipped") => skipped += 1,
                    _ => {
                        failed += 1;
                        let kind = match ev.get("kind").and_then(Value::as_str) {
                            Some("engine_error") => FailureKind::EngineError,
                            Some("leak") => FailureKind::Leak,
                            Some("warning") => FailureKind::Warning,
                            _ => FailureKind::Assertion,
                        };
                        let file = ev
                            .get("file")
                            .and_then(Value::as_str)
                            .unwrap_or_else(|| id_file(id));
                        let rel = workspace_relative(file, ws, project_dir);
                        let raw_engine_errors = str_vec(&ev, "engine_errors");
                        for e in &raw_engine_errors {
                            reported_errors.insert(e.trim().to_string());
                        }
                        let msg = ev
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        if !msg.is_empty() && kind == FailureKind::EngineError {
                            reported_errors.insert(msg.trim().to_string());
                        }
                        failures.push(Failure {
                            suite,
                            kind,
                            test: Some(rel_id(id, ws, project_dir)),
                            message: msg,
                            file: Some(rel.clone()),
                            line: ev.get("line").and_then(Value::as_u64).map(|n| n as u32),
                            engine_errors: raw_engine_errors
                                .iter()
                                .map(|e| normalize_engine_error(e))
                                .collect(),
                            logs: str_vec(&ev, "logs"),
                            stack: str_vec(&ev, "stack"),
                            sort_key: (rel, indexes.get(id).copied().unwrap_or(0)),
                        });
                    }
                }
            }
            Some("suite_end") => ended = true,
            _ => {}
        }
    }

    let tail = &outcome.output_tail;
    let mut status = if failed > 0 || !failures.is_empty() {
        SuiteStatus::Failed
    } else {
        SuiteStatus::Passed
    };

    if !ended {
        let (kind, st, msg) = if outcome.timed_out {
            (
                FailureKind::Timeout,
                SuiteStatus::Timeout,
                "test run timed out".to_string(),
            )
        } else if !started {
            (
                FailureKind::Infra,
                SuiteStatus::Failed,
                "Godot exited before the test runner started".to_string(),
            )
        } else {
            (
                FailureKind::Crash,
                SuiteStatus::Crashed,
                format!(
                    "Godot exited before finishing the suite (exit code {})",
                    outcome
                        .exit_code
                        .map_or("unknown".to_string(), |c| c.to_string())
                ),
            )
        };
        status = st;
        let mut message = msg;
        let wants_tail = kind != FailureKind::Timeout;
        if wants_tail && !tail.is_empty() {
            let last: Vec<&str> = tail
                .iter()
                .rev()
                .take(5)
                .rev()
                .map(String::as_str)
                .collect();
            message = format!("{message}: {}", last.join(" | "));
        }
        let (test, file, key) = match &in_flight {
            Some(id) => {
                failed += 1;
                let f = workspace_relative(id_file(id), ws, project_dir);
                let idx = indexes.get(id).copied().unwrap_or(0);
                (Some(rel_id(id, ws, project_dir)), Some(f.clone()), (f, idx))
            }
            None => (None, None, (String::new(), u32::MAX)),
        };
        failures.push(Failure {
            suite,
            kind,
            test,
            message,
            file,
            line: None,
            engine_errors: vec![],
            logs: if wants_tail { tail.clone() } else { vec![] },
            stack: vec![],
            sort_key: key,
        });
    } else {
        apply_output_gates(
            outcome,
            suite,
            gates,
            &reported_errors,
            &reported_warnings,
            &mut failures,
        );
        if !failures.is_empty() {
            status = SuiteStatus::Failed;
        }
    }

    let counted = passed + failed + skipped;
    let not_run = matched.unwrap_or(0).saturating_sub(counted.max(finished));
    SuiteResult {
        suite,
        status,
        passed,
        failed,
        skipped,
        not_run,
        duration_ms: outcome.duration_ms,
        failures,
        discovered,
        matched,
    }
}

fn already_reported(msg: &str, seen: &HashSet<String>) -> bool {
    if seen.contains(msg) {
        return true;
    }
    seen.iter()
        .any(|s| !s.is_empty() && (msg.contains(s.as_str()) || s.contains(msg)))
}

fn apply_output_gates(
    outcome: &ProcOutcome,
    suite: Suite,
    gates: &CompiledGates,
    reported_errors: &HashSet<String>,
    reported_warnings: &HashSet<String>,
    failures: &mut Vec<Failure>,
) {
    let lines = if !outcome.diagnostic_lines.is_empty() {
        &outcome.diagnostic_lines
    } else {
        &outcome.output_tail
    };

    let mut leak_lines: Vec<String> = Vec::new();
    let mut error_lines: Vec<String> = Vec::new();
    let mut warning_lines: Vec<String> = Vec::new();

    for raw in lines {
        let Some((kind, msg)) = classify_diag_line(raw) else {
            continue;
        };
        match kind {
            DiagKind::ShutdownLeak => {
                if gates.check_shutdown_leaks {
                    leak_lines.push(msg);
                }
            }
            DiagKind::NonIgnorableError => {
                if !already_reported(&msg, reported_errors) {
                    error_lines.push(normalize_engine_error(raw));
                }
            }
            DiagKind::GenericError => {
                let ignored = gates
                    .ignore_error_patterns
                    .iter()
                    .any(|re| re.is_match(raw) || re.is_match(&msg));
                if !ignored && !already_reported(&msg, reported_errors) {
                    error_lines.push(normalize_engine_error(raw));
                }
            }
            DiagKind::Warning => {
                if warning_triggers_gate(raw, gates)
                    && !already_reported(&msg, reported_warnings)
                {
                    warning_lines.push(normalize_engine_error(raw));
                }
            }
        }
    }

    if !error_lines.is_empty() {
        let msg = error_lines[0].clone();
        failures.push(Failure {
            suite,
            kind: FailureKind::EngineError,
            test: None,
            message: format!("engine error in process output: {msg}"),
            file: None,
            line: None,
            engine_errors: error_lines,
            logs: vec![],
            stack: vec![],
            sort_key: (String::new(), u32::MAX - 2),
        });
    }
    if !warning_lines.is_empty() {
        let msg = warning_lines[0].clone();
        failures.push(Failure {
            suite,
            kind: FailureKind::Warning,
            test: None,
            message: format!("warning gate triggered: {msg}"),
            file: None,
            line: None,
            engine_errors: warning_lines,
            logs: vec![],
            stack: vec![],
            sort_key: (String::new(), u32::MAX - 1),
        });
    }
    if !leak_lines.is_empty() {
        let msg = leak_lines[0].clone();
        failures.push(Failure {
            suite,
            kind: FailureKind::Leak,
            test: None,
            message: format!("shutdown leak detected: {msg}"),
            file: None,
            line: None,
            engine_errors: leak_lines,
            logs: vec![],
            stack: vec![],
            sort_key: (String::new(), u32::MAX),
        });
    }
}
