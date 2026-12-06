use godot_bridge_mcp::testing::report::{
    finalize, normalize_engine_error, workspace_relative, Failure, FailureKind, Suite, SuiteResult,
    SuiteSel, SuiteStatus,
};
use godot_bridge_mcp::testing::{BuildMode, RunParams};
use serde_json::{json, Value};
use std::path::Path;

fn failure(suite: Suite, kind: FailureKind, test: &str, key: (&str, u32)) -> Failure {
    Failure {
        suite,
        kind,
        test: Some(test.to_string()),
        message: "boom".into(),
        file: None,
        line: None,
        engine_errors: vec![],
        logs: vec![],
        stack: vec![],
        sort_key: (key.0.to_string(), key.1),
    }
}

fn result(suite: Suite, status: SuiteStatus, passed: u32, failed: u32) -> SuiteResult {
    SuiteResult {
        suite,
        status,
        passed,
        failed,
        skipped: 0,
        not_run: 0,
        duration_ms: 10,
        failures: vec![],
        discovered: None,
        matched: None,
    }
}

fn to_json(r: &impl serde::Serialize) -> Value {
    serde_json::to_value(r).unwrap()
}

#[test]
fn orders_failures_by_suite_then_sort_key() {
    let mut scene = result(Suite::Scene, SuiteStatus::Failed, 0, 2);
    scene.failures = vec![
        failure(Suite::Scene, FailureKind::Assertion, "b", ("b.gd", 1)),
        failure(Suite::Scene, FailureKind::Assertion, "a", ("a.gd", 2)),
    ];
    let mut dn = result(Suite::Dotnet, SuiteStatus::Failed, 0, 1);
    dn.failures = vec![failure(
        Suite::Dotnet,
        FailureKind::Assertion,
        "d",
        ("z", 0),
    )];
    let rep = finalize(SuiteSel::All, None, false, vec![scene, dn]);
    let tests: Vec<_> = rep
        .failures
        .iter()
        .map(|f| f.test.clone().unwrap())
        .collect();
    assert_eq!(tests, ["d", "a", "b"]);
    assert_eq!(rep.suites[0].suite, Suite::Dotnet);
    assert!(!rep.ok);
    assert_eq!(rep.summary.failed, 3);
}

#[test]
fn truncates_message_failures_and_engine_errors() {
    let mut f = failure(Suite::Gdscript, FailureKind::EngineError, "t", ("a", 0));
    f.message = "x".repeat(600);
    f.engine_errors = (0..30).map(|i| format!("ERROR e{}", i % 15)).collect();
    let mut r = result(Suite::Gdscript, SuiteStatus::Failed, 0, 60);
    r.failures = vec![f];
    for i in 0..59 {
        r.failures.push(failure(
            Suite::Gdscript,
            FailureKind::Assertion,
            "t",
            ("b", i),
        ));
    }
    let rep = finalize(SuiteSel::All, None, false, vec![r]);
    assert_eq!(rep.failures.len(), 50);
    assert_eq!(rep.failures_truncated, Some(10));
    let first = &rep.failures[0];
    assert_eq!(first.message.chars().count(), 500);
    assert_eq!(first.engine_errors.len(), 10);
    let mut dedup = first.engine_errors.clone();
    dedup.dedup();
    assert_eq!(dedup.len(), 10);
}

#[test]
fn ok_rule() {
    let rep = finalize(
        SuiteSel::All,
        None,
        false,
        vec![result(Suite::Dotnet, SuiteStatus::Passed, 3, 0)],
    );
    assert!(rep.ok);
    assert_eq!(to_json(&rep)["ok"], json!(true));

    let rep = finalize(
        SuiteSel::All,
        None,
        false,
        vec![result(Suite::Dotnet, SuiteStatus::Timeout, 3, 0)],
    );
    assert!(!rep.ok);

    let mut r = result(Suite::Dotnet, SuiteStatus::Passed, 3, 0);
    r.failures = vec![failure(
        Suite::Dotnet,
        FailureKind::CompileError,
        "t",
        ("a", 0),
    )];
    assert!(!finalize(SuiteSel::All, None, false, vec![r]).ok);

    let mut r = result(Suite::Dotnet, SuiteStatus::Passed, 3, 0);
    r.failures = vec![failure(Suite::Dotnet, FailureKind::Infra, "t", ("a", 0))];
    assert!(!finalize(SuiteSel::All, None, false, vec![r]).ok);

    for kind in [
        FailureKind::EngineError,
        FailureKind::Leak,
        FailureKind::Warning,
    ] {
        let mut r = result(Suite::Gdscript, SuiteStatus::Passed, 3, 0);
        r.failures = vec![failure(Suite::Gdscript, kind, "t", ("a", 0))];
        assert!(
            !finalize(SuiteSel::All, None, false, vec![r]).ok,
            "expected ok=false for {kind:?}"
        );
    }
}

#[test]
fn synthesizes_no_tests_run_with_filter_and_discovered() {
    let mut r = result(Suite::Gdscript, SuiteStatus::Passed, 0, 0);
    r.discovered = Some(37);
    r.matched = Some(0);
    let rep = finalize(
        SuiteSel::One(Suite::Gdscript),
        Some("sword_wav"),
        false,
        vec![r],
    );
    assert!(!rep.ok);
    assert_eq!(rep.failures.len(), 1);
    let f = &rep.failures[0];
    assert_eq!(f.kind, FailureKind::NoTestsRun);
    assert_eq!(f.suite, Suite::Gdscript);
    assert!(f.test.is_none());
    assert!(f.message.contains("sword_wav"), "{}", f.message);
    assert!(f.message.contains("37"), "{}", f.message);
}

#[test]
fn no_tests_run_not_added_when_other_failure_present() {
    let mut r = result(Suite::Dotnet, SuiteStatus::Crashed, 0, 0);
    r.failures = vec![failure(Suite::Dotnet, FailureKind::Crash, "t", ("a", 0))];
    let rep = finalize(SuiteSel::All, None, false, vec![r]);
    assert_eq!(rep.failures.len(), 1);
    assert_eq!(rep.failures[0].kind, FailureKind::Crash);
}

#[test]
fn omits_empty_fields_and_counts_for_not_detected() {
    let mut r = result(Suite::Gdscript, SuiteStatus::Failed, 1, 1);
    r.failures = vec![failure(
        Suite::Gdscript,
        FailureKind::Assertion,
        "t",
        ("a", 0),
    )];
    let nd = SuiteResult {
        passed: 0,
        failed: 0,
        duration_ms: 0,
        ..result(Suite::Scene, SuiteStatus::NotDetected, 0, 0)
    };
    let v = to_json(&finalize(SuiteSel::All, None, false, vec![nd, r]));
    assert_eq!(v["suite"], "all");
    let suites = v["suites"].as_array().unwrap();
    assert_eq!(suites[0]["name"], "gdscript");
    assert_eq!(suites[0]["status"], "failed");
    assert_eq!(suites[0]["passed"], 1);
    assert!(suites[0].get("skipped").is_none());
    assert_eq!(suites[1]["name"], "scene");
    assert_eq!(suites[1]["status"], "not_detected");
    let o = suites[1].as_object().unwrap();
    assert_eq!(o.len(), 2, "{o:?}");
    let f = &v["failures"][0];
    assert_eq!(f["kind"], "assertion");
    for k in ["file", "line", "engine_errors", "logs", "stack"] {
        assert!(f.get(k).is_none(), "{k}");
    }
    assert!(v.get("failures_truncated").is_none());
    assert!(f.get("sort_key").is_none());
    assert_eq!(v["summary"]["total"], 2);
}

#[test]
fn include_logs_controls_logs_and_stack() {
    let mk = |kind| {
        let mut f = failure(Suite::Scene, kind, "t", ("a", 0));
        f.logs = vec!["l".into()];
        f.stack = vec!["s".into()];
        f
    };
    let mut r = result(Suite::Scene, SuiteStatus::Failed, 0, 3);
    r.failures = vec![
        mk(FailureKind::Assertion),
        mk(FailureKind::Crash),
        mk(FailureKind::Infra),
    ];
    let rep = finalize(SuiteSel::All, None, false, vec![r.clone()]);
    let by = |k| rep.failures.iter().find(|f| f.kind == k).unwrap();
    assert!(by(FailureKind::Assertion).logs.is_empty());
    assert!(by(FailureKind::Assertion).stack.is_empty());
    assert!(!by(FailureKind::Crash).logs.is_empty());
    assert!(!by(FailureKind::Infra).logs.is_empty());
    let rep = finalize(SuiteSel::All, None, true, vec![r]);
    assert!(rep
        .failures
        .iter()
        .all(|f| !f.logs.is_empty() && !f.stack.is_empty()));
}

#[test]
fn normalize_engine_error_cases() {
    assert_eq!(normalize_engine_error("E 0:00:01:0240 x"), "ERROR x");
    assert_eq!(normalize_engine_error("W 0:00:01:0240 y z"), "WARNING y z");
    for s in ["E 0:00:01:0240 x", "W 0:00:02:0001 y", "plain text"] {
        let once = normalize_engine_error(s);
        assert_eq!(normalize_engine_error(&once), once);
    }
    assert_eq!(normalize_engine_error("plain text"), "plain text");
}

#[test]
fn workspace_relative_paths() {
    let ws = Path::new("/ws");
    let gp = Path::new("/ws/game");
    assert_eq!(
        workspace_relative("res://tests/a.gd", ws, gp),
        "game/tests/a.gd"
    );
    assert_eq!(workspace_relative("/ws/x/b.cs", ws, gp), "x/b.cs");
    assert_eq!(workspace_relative("rel/c.gd", ws, gp), "rel/c.gd");
    assert_eq!(workspace_relative("/other/d.gd", ws, gp), "/other/d.gd");
}

#[test]
fn run_params_from_json() {
    let p = RunParams::from_json(&json!({})).unwrap();
    assert_eq!(p.suite, SuiteSel::All);
    assert!(!p.fail_fast && !p.include_logs);
    let p = RunParams::from_json(&json!({
        "suite": "scene", "filter": "x", "paths": ["a"], "timeout_ms": 1000,
        "fail_fast": true, "include_logs": true, "render": true, "build": "never",
        "strict_warnings": true, "project": "/p"
    }))
    .unwrap();
    assert_eq!(p.suite, SuiteSel::One(Suite::Scene));
    assert_eq!(p.build, Some(BuildMode::Never));
    assert_eq!(p.timeout_ms, Some(1000));
    assert_eq!(p.render, Some(true));
    assert_eq!(p.strict_warnings, Some(true));
    assert!(RunParams::from_json(&json!({"bogus": 1})).is_err());
    assert!(RunParams::from_json(&json!({"timeout_ms": 999})).is_err());
    assert!(RunParams::from_json(&json!({"suite": "core"})).is_err());
    assert!(RunParams::from_json(&json!({"build": "x"})).is_err());
    assert!(RunParams::from_json(&json!({"paths": "a"})).is_err());
    assert!(RunParams::from_json(&json!(3)).is_err());
}
