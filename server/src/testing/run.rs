//! Orchestrates `godot_run_tests`: config, discovery, prerequisites, child processes and report.

use super::config::{self, CompiledGates, Config};
use super::discovery::{self, ScriptClass};
use super::dotnet::{self, Runner};
use super::godot::{self, Mode};
use super::prereq;
use super::process::run_with_timeout;
use super::report::{
    finalize, workspace_relative, Failure, FailureKind, RunReport, Suite, SuiteResult, SuiteSel,
    SuiteStatus,
};
use super::{EditorInfo, Env, ProcOutcome, RunParams};
use crate::ws_client::WsClient;
use serde_json::json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// A focused editor answers in milliseconds, but an unfocused one throttles its main loop.
const EDITOR_PROBE: Duration = Duration::from_secs(10);
const SUITES: [Suite; 3] = [Suite::Dotnet, Suite::Gdscript, Suite::Scene];

/// Brief connection to the editor to read `godot.status` (see `probe_editor`).
pub async fn fetch_editor_info(ws: &mut WsClient) -> Result<Option<EditorInfo>, String> {
    probe_editor(ws, EDITOR_PROBE).await
}

/// `Ok(None)`: no editor is listening (closed), so discovery by folder is legitimate.
/// `Err`: an editor accepted the connection but did not answer `godot.status` within
/// `budget`. Falling back to folder discovery then could silently pick another project.
pub async fn probe_editor(
    ws: &mut WsClient,
    budget: Duration,
) -> Result<Option<EditorInfo>, String> {
    if !ws.try_connect_brief(budget).await {
        return Ok(None);
    }
    let res = tokio::time::timeout(budget, ws.call("godot.status", &json!({}))).await;
    ws.close().await;
    let val = match res {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => return Err(format!("Godot editor rejected godot.status: {}", e.message)),
        Err(_) => {
            return Err(format!(
                "Godot editor is connected but did not answer godot.status within {}ms; \
                 retry, or pass `project` / set `godot_project_dir` in godot-bridge.json",
                budget.as_millis()
            ))
        }
    };
    let path = |k: &str| {
        val.get(k)
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
    };
    Ok(Some(EditorInfo {
        executable: path("executable_path"),
        project_dir: path("project_dir"),
    }))
}

enum Plan {
    Dotnet(Vec<PathBuf>),
    Gd {
        files: Vec<String>,
        unsupported: Vec<(String, &'static str)>,
    },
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
            "godot-bridge-tests-{}-{nanos}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir)?;
        Ok(TmpDir(dir))
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn failure(suite: Suite, kind: FailureKind, message: String) -> Failure {
    Failure {
        suite,
        kind,
        test: None,
        message,
        file: None,
        line: None,
        engine_errors: vec![],
        logs: vec![],
        stack: vec![],
        sort_key: (String::new(), 0),
    }
}

fn empty(suite: Suite, status: SuiteStatus, failures: Vec<Failure>) -> SuiteResult {
    SuiteResult {
        suite,
        status,
        passed: 0,
        failed: 0,
        skipped: 0,
        not_run: 0,
        duration_ms: 0,
        failures,
        discovered: None,
        matched: None,
    }
}

fn infra(suite: Suite, message: String, logs: Vec<String>) -> SuiteResult {
    let mut f = failure(suite, FailureKind::Infra, message);
    f.logs = logs;
    empty(suite, SuiteStatus::Failed, vec![f])
}

fn timeout_result(suite: Suite, what: &str, ms: u64) -> SuiteResult {
    let f = failure(
        suite,
        FailureKind::Timeout,
        format!("{what} exceeded the suite timeout"),
    );
    let mut r = empty(suite, SuiteStatus::Timeout, vec![f]);
    r.duration_ms = ms;
    r
}

/// One time budget per suite, shared by its build and test processes.
struct Budget {
    start: Instant,
    total: Duration,
}

impl Budget {
    fn new(ms: u64) -> Self {
        Budget {
            start: Instant::now(),
            total: Duration::from_millis(ms),
        }
    }
    fn remaining(&self) -> Option<Duration> {
        self.total
            .checked_sub(self.start.elapsed())
            .filter(|d| !d.is_zero())
    }
    fn elapsed_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }
}

fn find_exe(env: &Env, name: &str) -> Option<PathBuf> {
    let path = env.vars.get("PATH")?;
    crate::cli::find_in_path(name, Some(std::ffi::OsStr::new(path)))
}

fn is_failed(r: &SuiteResult) -> bool {
    r.status != SuiteStatus::Passed || r.failed > 0 || !r.failures.is_empty()
}

fn merge(into: &mut SuiteResult, r: SuiteResult) {
    let rank = |s: SuiteStatus| match s {
        SuiteStatus::Timeout => 3,
        SuiteStatus::Crashed => 2,
        SuiteStatus::Failed => 1,
        _ => 0,
    };
    if rank(r.status) > rank(into.status) {
        into.status = r.status;
    }
    into.passed += r.passed;
    into.failed += r.failed;
    into.skipped += r.skipped;
    into.not_run += r.not_run;
    into.duration_ms += r.duration_ms;
    into.failures.extend(r.failures);
    into.discovered = match (into.discovered, r.discovered) {
        (None, None) => None,
        (a, b) => Some(a.unwrap_or(0) + b.unwrap_or(0)),
    };
    into.matched = match (into.matched, r.matched) {
        (None, None) => None,
        (a, b) => Some(a.unwrap_or(0) + b.unwrap_or(0)),
    };
}

async fn run_dotnet(
    projects: &[PathBuf],
    p: &RunParams,
    cfg: Option<&Config>,
    env: &Env,
    ws: &Path,
    tmp: &Path,
) -> SuiteResult {
    let suite = Suite::Dotnet;
    let Some(dotnet_exe) = find_exe(env, "dotnet") else {
        return infra(
            suite,
            "`dotnet` was not found in PATH; install the .NET SDK to run dotnet tests".into(),
            vec![],
        );
    };
    let budget = Budget::new(config::effective_timeout(p.timeout_ms, cfg, suite));
    let runner_override = match cfg.and_then(|c| c.dotnet_runner) {
        Some(config::DotnetRunner::Vstest) => Some(Runner::Vstest),
        Some(config::DotnetRunner::Mtp) => Some(Runner::Mtp),
        _ => None,
    };
    let mut total = empty(suite, SuiteStatus::Passed, vec![]);
    for (i, proj) in projects.iter().enumerate() {
        let Some(remaining) = budget.remaining() else {
            merge(&mut total, timeout_result(suite, "dotnet test", 0));
            break;
        };
        let proj_rel = workspace_relative(&proj.to_string_lossy(), ws, ws);
        let runner = dotnet::detect_runner(proj, ws, runner_override);
        let text = std::fs::read_to_string(proj).unwrap_or_default();
        let fw = dotnet::detect_framework(&text);
        let results_dir = tmp.join(format!("dotnet-{i}"));
        let trx_name = format!("t{i}");
        let mut argv = match dotnet::test_command(
            proj,
            runner,
            fw,
            p.filter.as_deref(),
            &results_dir,
            &trx_name,
        ) {
            Ok(a) => a,
            Err(f) => {
                merge(&mut total, empty(suite, SuiteStatus::Failed, vec![f]));
                continue;
            }
        };
        argv[0] = dotnet_exe.to_string_lossy().into_owned();
        let env_set = [("MSBUILDDISABLENODEREUSE".to_string(), "1".to_string())];
        let outcome = match run_with_timeout(&argv, ws, &env_set, &[], remaining).await {
            Ok(o) => o,
            Err(e) => {
                merge(
                    &mut total,
                    infra(suite, format!("failed to start dotnet: {e}"), vec![]),
                );
                continue;
            }
        };
        let trx = std::fs::read(results_dir.join(format!("{trx_name}.trx")))
            .ok()
            .map(|b| String::from_utf8_lossy(&b).into_owned());
        let r = dotnet::interpret(runner, &outcome, trx, &proj_rel);
        let timed_out = r.status == SuiteStatus::Timeout;
        merge(&mut total, r);
        if timed_out {
            break;
        }
    }
    total
}

#[allow(clippy::too_many_arguments)]
async fn run_gd(
    suite: Suite,
    files: &[String],
    p: &RunParams,
    cfg: Option<&Config>,
    gates: &CompiledGates,
    env: &Env,
    ws: &Path,
    project_dir: &Path,
    editor: Option<&EditorInfo>,
    tmp: &Path,
) -> SuiteResult {
    let scene_cfg = cfg
        .and_then(|c| c.tests.as_ref())
        .and_then(|t| t.scene.as_ref());
    let render = suite == Suite::Scene && config::effective_render(p.render, cfg);
    let mode = if render { Mode::Render } else { Mode::Headless };
    let prefix: Vec<String> = if render {
        scene_cfg
            .and_then(|s| s.render_command_prefix.clone())
            .unwrap_or_default()
    } else {
        vec![]
    };
    let godot_args: Vec<String> = if suite == Suite::Scene {
        scene_cfg
            .and_then(|s| s.godot_args.clone())
            .unwrap_or_default()
    } else {
        vec![]
    };

    let Some(exe) = config::resolve_godot_executable(cfg, env, editor) else {
        return infra(
            suite,
            "Godot executable not found: set godot_executable in godot-bridge.json, GODOT_BIN, or put `godot` in PATH".into(),
            vec![],
        );
    };
    if let Err(f) = godot::display_precheck(mode, &prefix, env) {
        return empty(suite, SuiteStatus::Failed, vec![f]);
    }
    if let Err(mut f) = prereq::import_check(project_dir, editor.is_some()) {
        f.suite = suite;
        return empty(suite, SuiteStatus::Failed, vec![f]);
    }

    let budget = Budget::new(config::effective_timeout(p.timeout_ms, cfg, suite));
    let env_set = [("MSBUILDDISABLENODEREUSE".to_string(), "1".to_string())];

    let build_mode = config::effective_build(p.build, cfg);
    if let Some(csproj) = prereq::needs_build(build_mode, project_dir, ws) {
        let Some(dotnet_exe) = find_exe(env, "dotnet") else {
            return infra(
                suite,
                "the Godot project has a C# project that must be built, but `dotnet` was not found in PATH".into(),
                vec![],
            );
        };
        let Some(remaining) = budget.remaining() else {
            return timeout_result(suite, "build", budget.elapsed_ms());
        };
        let mut argv = prereq::build_argv(&csproj);
        argv[0] = dotnet_exe.to_string_lossy().into_owned();
        let outcome = match run_with_timeout(&argv, ws, &env_set, &[], remaining).await {
            Ok(o) => o,
            Err(e) => return infra(suite, format!("failed to start dotnet build: {e}"), vec![]),
        };
        if outcome.timed_out {
            return timeout_result(suite, "dotnet build", outcome.duration_ms);
        }
        if outcome.exit_code != Some(0) {
            let mut errs = dotnet::parse_msbuild_errors(&outcome.output_tail);
            if errs.is_empty() {
                let tail = outcome.output_tail.clone();
                let mut r = infra(
                    suite,
                    format!("dotnet build failed (exit code {:?})", outcome.exit_code),
                    tail,
                );
                r.duration_ms = outcome.duration_ms;
                return r;
            }
            for f in &mut errs {
                f.suite = suite;
                f.kind = FailureKind::CompileError;
            }
            let mut r = empty(suite, SuiteStatus::Failed, errs);
            r.failed = r.failures.len() as u32;
            r.duration_ms = outcome.duration_ms;
            return r;
        }
    }

    let dir = tmp.join(match suite {
        Suite::Gdscript => "gdscript",
        _ => "scene",
    });
    let manifest_path = dir.join("manifest.json");
    let events_path = dir.join("events.ndjson");
    let manifest = godot::build_manifest(
        suite,
        mode,
        &events_path,
        files,
        p.filter.as_deref(),
        p.fail_fast,
        p.include_logs,
        gates.check_orphans,
    );
    let written = std::fs::create_dir_all(&dir)
        .and_then(|_| std::fs::write(&manifest_path, manifest.to_string()));
    if let Err(e) = written {
        return infra(
            suite,
            format!("cannot write the runner manifest: {e}"),
            vec![],
        );
    }
    let argv = godot::godot_argv(
        &exe.to_string_lossy(),
        project_dir,
        mode,
        &prefix,
        &godot_args,
        &manifest_path,
    );
    let Some(remaining) = budget.remaining() else {
        return timeout_result(suite, "build", budget.elapsed_ms());
    };
    let outcome: ProcOutcome = match run_with_timeout(&argv, ws, &[], &[], remaining).await {
        Ok(o) => o,
        Err(e) => {
            return infra(
                suite,
                format!("failed to start `{}`: {e}", exe.display()),
                vec![],
            )
        }
    };
    let events = std::fs::read(&events_path)
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    godot::interpret_events_with_gates(&events, &outcome, suite, ws, project_dir, gates)
}

fn plan_suites(
    p: &RunParams,
    cfg: Option<&Config>,
    ws: &Path,
    project_dir: Option<&Path>,
) -> Result<BTreeMap<Suite, Plan>, String> {
    let wants = |s: Suite| match p.suite {
        SuiteSel::All => true,
        SuiteSel::One(x) => x == s,
    };
    let tests = cfg.and_then(|c| c.tests.as_ref());
    let mut plans = BTreeMap::new();

    if !p.paths.is_empty() {
        let (dotnet_paths, gd) =
            discovery::classify_explicit_paths(&p.paths, ws, project_dir.unwrap_or(ws))?;
        if wants(Suite::Dotnet) && !dotnet_paths.is_empty() {
            plans.insert(Suite::Dotnet, Plan::Dotnet(dotnet_paths));
        }
        type GdBuckets = BTreeMap<Suite, (Vec<String>, Vec<(String, &'static str)>)>;
        let mut by: GdBuckets = BTreeMap::new();
        for f in gd {
            let abs = f
                .strip_prefix("res://")
                .map(|r| project_dir.unwrap_or(ws).join(r));
            let src = abs
                .and_then(|a| std::fs::read(a).ok())
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or_default();
            let fw = discovery::detect_unsupported_framework(&src);
            let target = match p.suite {
                SuiteSel::One(Suite::Dotnet) => continue,
                SuiteSel::One(s) => s,
                SuiteSel::All => match discovery::classify_script(&src) {
                    ScriptClass::Gdscript => Suite::Gdscript,
                    ScriptClass::Scene | ScriptClass::UnsupportedFramework(_) => Suite::Scene,
                    ScriptClass::Ignored => continue,
                },
            };
            let entry = by.entry(target).or_default();
            if let Some(fw) = fw {
                entry.1.push((f, fw));
            } else {
                entry.0.push(f);
            }
        }
        for (s, (files, unsupported)) in by {
            plans.insert(s, Plan::Gd { files, unsupported });
        }
        return Ok(plans);
    }

    if wants(Suite::Dotnet) {
        let projects: Vec<PathBuf> = match tests.and_then(|t| t.dotnet.as_ref()?.projects.clone()) {
            Some(list) => list.iter().map(|x| ws.join(x)).collect(),
            None => discovery::find_dotnet_test_projects(ws),
        };
        if !projects.is_empty() {
            plans.insert(Suite::Dotnet, Plan::Dotnet(projects));
        }
    }
    if let Some(pd) = project_dir {
        for suite in [Suite::Gdscript, Suite::Scene] {
            if !wants(suite) {
                continue;
            }
            let dirs: Option<Vec<PathBuf>> = tests
                .and_then(|t| match suite {
                    Suite::Gdscript => t.gdscript.as_ref()?.dirs.clone(),
                    _ => t.scene.as_ref()?.dirs.clone(),
                })
                .map(|v| v.into_iter().map(PathBuf::from).collect());
            let all_files = discovery::discover_gd_tests(pd, dirs.as_deref(), suite)?;
            let mut files = Vec::new();
            let mut unsupported = Vec::new();
            for f in all_files {
                let src = f
                    .strip_prefix("res://")
                    .and_then(|r| std::fs::read(pd.join(r)).ok())
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
                    .unwrap_or_default();
                if let Some(fw) = discovery::detect_unsupported_framework(&src) {
                    unsupported.push((f, fw));
                } else {
                    files.push(f);
                }
            }
            if !files.is_empty() || !unsupported.is_empty() {
                plans.insert(suite, Plan::Gd { files, unsupported });
            }
        }
    }
    Ok(plans)
}

/// Workspace root as an absolute path. Godot is spawned with `current_dir(ws)`, so a
/// relative root (e.g. `--project tests/fixtures`) would be resolved twice.
fn absolute_workspace(env: &Env, explicit: Option<&std::path::Path>) -> std::path::PathBuf {
    let ws = config::find_workspace_root(env, explicit);
    if ws.is_absolute() {
        ws
    } else {
        env.cwd.join(ws)
    }
}

/// Runs the requested suites end to end. `Err` is only for configuration problems.
pub async fn run_tests(
    p: &RunParams,
    env: &Env,
    editor: Option<&EditorInfo>,
) -> Result<RunReport, String> {
    let ws = absolute_workspace(env, p.project.as_deref());
    let cfg = config::load(&ws)?;
    let cfg = cfg.as_ref();
    let gates = config::compile_gates(p.strict_warnings, cfg)?;
    let project_dir = if p.suite == SuiteSel::One(Suite::Dotnet) {
        None
    } else {
        config::resolve_godot_project(&ws, cfg, editor)?
    };
    let plans = plan_suites(p, cfg, &ws, project_dir.as_deref())?;
    let tmp = TmpDir::create(env).map_err(|e| format!("cannot create temp dir: {e}"))?;

    let mut results = Vec::new();
    let mut stop = false;
    for suite in SUITES {
        let wanted = match p.suite {
            SuiteSel::All => true,
            SuiteSel::One(s) => s == suite,
        };
        if !wanted {
            continue;
        }
        let Some(plan) = plans.get(&suite) else {
            let failures = if p.suite == SuiteSel::One(suite) {
                let msg = if suite != Suite::Dotnet && project_dir.is_none() {
                    "no Godot project found (project.godot); set godot_project_dir in godot-bridge.json".to_string()
                } else {
                    format!("no {suite:?} tests detected").to_lowercase()
                };
                vec![failure(suite, FailureKind::NotDetected, msg)]
            } else {
                vec![]
            };
            results.push(empty(suite, SuiteStatus::NotDetected, failures));
            continue;
        };
        if stop {
            results.push(empty(suite, SuiteStatus::NotRun, vec![]));
            continue;
        }
        let r = match (plan, project_dir.as_deref()) {
            (Plan::Dotnet(projects), _) => run_dotnet(projects, p, cfg, env, &ws, &tmp.0).await,
            (Plan::Gd { files, unsupported }, Some(pd)) => {
                let infra_failures: Vec<Failure> = unsupported
                    .iter()
                    .map(|(file, fw)| {
                        let rel = workspace_relative(file, &ws, pd);
                        Failure {
                            suite,
                            kind: FailureKind::Infra,
                            test: None,
                            message: format!(
                                "Unsupported test framework ({fw}) in {rel}: godot_run_tests only executes native Assert-based tests. Run {fw} with its own runner (e.g. gut_cmdln.gd) or exclude its directories in godot-bridge.json."
                            ),
                            file: Some(rel.clone()),
                            line: None,
                            engine_errors: vec![],
                            logs: vec![],
                            stack: vec![],
                            sort_key: (rel, 0),
                        }
                    })
                    .collect();
                if files.is_empty() {
                    empty(suite, SuiteStatus::Failed, infra_failures)
                } else {
                    let mut r = run_gd(suite, files, p, cfg, &gates, env, &ws, pd, editor, &tmp.0).await;
                    if !infra_failures.is_empty() {
                        r.status = SuiteStatus::Failed;
                        r.failures.extend(infra_failures);
                    }
                    r
                }
            }
            (Plan::Gd { .. }, None) => unreachable!("gd plans require a project dir"),
        };
        if p.fail_fast && is_failed(&r) {
            stop = true;
        }
        results.push(r);
    }
    Ok(finalize(
        p.suite,
        p.filter.as_deref(),
        p.include_logs,
        results,
    ))
}

#[cfg(test)]
mod ws_tests {
    use super::*;

    #[test]
    fn relative_explicit_workspace_becomes_absolute() {
        let env = Env {
            vars: Default::default(),
            cwd: std::path::PathBuf::from("/some/cwd"),
            os: "linux",
        };
        let ws = absolute_workspace(&env, Some(std::path::Path::new("tests/fixtures")));
        assert_eq!(ws, std::path::PathBuf::from("/some/cwd/tests/fixtures"));
    }
}
