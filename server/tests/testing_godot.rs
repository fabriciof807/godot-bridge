use godot_bridge_mcp::testing::config::{compile_gates, Config};
use godot_bridge_mcp::testing::godot::{
    build_manifest, display_precheck, godot_argv, interpret_events, interpret_events_with_gates,
    Mode,
};
use godot_bridge_mcp::testing::report::{FailureKind, Suite, SuiteStatus};
use godot_bridge_mcp::testing::{Env, ProcOutcome};
use serde_json::json;
use std::collections::BTreeMap;
use std::path::Path;

const WS: &str = "/ws";
const PROJ: &str = "/ws/game";

fn env(os: &'static str, vars: &[(&str, &str)]) -> Env {
    Env {
        vars: vars
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<BTreeMap<_, _>>(),
        cwd: "/ws".into(),
        os,
    }
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

fn interpret(nd: &str, o: &ProcOutcome) -> godot_bridge_mcp::testing::report::SuiteResult {
    interpret_events(nd, o, Suite::Gdscript, Path::new(WS), Path::new(PROJ))
}

#[test]
fn full_stream_counts_and_failures() {
    let nd = r#"{"ev":"suite_start","discovered":5,"matched":4}
{"ev":"test_start","id":"res://t/test_a.gd::test_ok","index":0}
{"ev":"test_end","id":"res://t/test_a.gd::test_ok","status":"passed"}
{"ev":"test_start","id":"res://t/test_a.gd::test_bad","index":1}
{"ev":"test_end","id":"res://t/test_a.gd::test_bad","status":"failed","kind":"assertion","message":"expected 1 got 2","file":"res://t/test_a.gd","line":9}
{"ev":"test_start","id":"res://t/test_b.gd::test_err","index":0}
{"ev":"test_end","id":"res://t/test_b.gd::test_err","status":"failed","kind":"engine_error","message":"engine error","engine_errors":["E 0:00:01:0240 boom"],"logs":["l1"]}
{"ev":"test_start","id":"res://t/test_b.gd::test_skip","index":1}
{"ev":"test_end","id":"res://t/test_b.gd::test_skip","status":"skipped"}
{"ev":"suite_end"}
"#;
    let o = ProcOutcome {
        exit_code: Some(0),
        duration_ms: 42,
        ..Default::default()
    };
    let r = interpret(nd, &o);
    assert_eq!((r.passed, r.failed, r.skipped, r.not_run), (1, 2, 1, 0));
    assert_eq!(r.status, SuiteStatus::Failed);
    assert_eq!((r.discovered, r.matched), (Some(5), Some(4)));
    assert_eq!(r.duration_ms, 42);
    assert_eq!(r.failures.len(), 2);
    let a = &r.failures[0];
    assert_eq!(a.kind, FailureKind::Assertion);
    assert_eq!(a.test.as_deref(), Some("game/t/test_a.gd::test_bad"));
    assert_eq!(a.file.as_deref(), Some("game/t/test_a.gd"));
    assert_eq!(a.line, Some(9));
    assert_eq!(a.sort_key, ("game/t/test_a.gd".to_string(), 1));
    let b = &r.failures[1];
    assert_eq!(b.kind, FailureKind::EngineError);
    assert_eq!(b.engine_errors, vec!["ERROR boom".to_string()]);
    assert_eq!(b.logs, vec!["l1".to_string()]);
}

#[test]
fn all_passed_status() {
    let nd = "{\"ev\":\"suite_start\",\"discovered\":1,\"matched\":1}\n{\"ev\":\"test_start\",\"id\":\"res://a.gd::test_x\",\"index\":0}\n{\"ev\":\"test_end\",\"id\":\"res://a.gd::test_x\",\"status\":\"passed\"}\n{\"ev\":\"suite_end\"}\n";
    let r = interpret(nd, &ProcOutcome::default());
    assert_eq!(r.status, SuiteStatus::Passed);
    assert!(r.failures.is_empty());
}

#[test]
fn file_error_becomes_compile_error() {
    let nd = "{\"ev\":\"suite_start\",\"discovered\":1,\"matched\":0}\n{\"ev\":\"file_error\",\"file\":\"res://bad.gd\",\"kind\":\"compile_error\",\"message\":\"parse\",\"line\":3}\n{\"ev\":\"suite_end\"}\n";
    let r = interpret(nd, &ProcOutcome::default());
    assert_eq!(r.failures.len(), 1);
    assert_eq!(r.failures[0].kind, FailureKind::CompileError);
    assert_eq!(r.failures[0].file.as_deref(), Some("game/bad.gd"));
    assert_eq!(r.failures[0].line, Some(3));
    assert_eq!(r.status, SuiteStatus::Failed);

    let nd_infra = "{\"ev\":\"suite_start\",\"discovered\":0,\"matched\":0}\n{\"ev\":\"file_error\",\"file\":\"res://gut_test.gd\",\"kind\":\"infra\",\"message\":\"Unsupported test framework (GUT)\"}\n{\"ev\":\"suite_end\"}\n";
    let r2 = interpret(nd_infra, &ProcOutcome::default());
    assert_eq!(r2.failures.len(), 1);
    assert_eq!(r2.failures[0].kind, FailureKind::Infra);
    assert_eq!(r2.status, SuiteStatus::Failed);
}

#[test]
fn cut_stream_with_timeout() {
    let nd = "{\"ev\":\"suite_start\",\"discovered\":3,\"matched\":3}\n{\"ev\":\"test_start\",\"id\":\"res://a.gd::test_1\",\"index\":0}\n{\"ev\":\"test_end\",\"id\":\"res://a.gd::test_1\",\"status\":\"passed\"}\n{\"ev\":\"test_start\",\"id\":\"res://a.gd::test_2\",\"index\":1}\n{\"ev\":\"test_end\",\"id\":\"res://a.gd::tes";
    let o = ProcOutcome {
        timed_out: true,
        ..Default::default()
    };
    let r = interpret(nd, &o);
    assert_eq!(r.status, SuiteStatus::Timeout);
    assert_eq!(r.passed, 1);
    assert_eq!(r.not_run, 1);
    assert_eq!(r.failures.len(), 1);
    assert_eq!(r.failures[0].kind, FailureKind::Timeout);
    assert_eq!(r.failures[0].test.as_deref(), Some("game/a.gd::test_2"));
}

#[test]
fn no_suite_start_is_infra_with_tail() {
    let o = ProcOutcome {
        exit_code: Some(1),
        output_tail: s(&["Unable to create DisplayServer"]),
        ..Default::default()
    };
    let r = interpret("", &o);
    assert_eq!(r.failures.len(), 1);
    assert_eq!(r.failures[0].kind, FailureKind::Infra);
    assert!(r.failures[0].message.contains("DisplayServer"));
    assert_eq!(r.failures[0].logs, o.output_tail);
}

#[test]
fn suite_start_without_end_is_crash() {
    let nd = "{\"ev\":\"suite_start\",\"discovered\":2,\"matched\":2}\n{\"ev\":\"test_start\",\"id\":\"res://a.gd::test_1\",\"index\":0}\n";
    let o = ProcOutcome {
        exit_code: Some(139),
        output_tail: s(&["segfault"]),
        ..Default::default()
    };
    let r = interpret(nd, &o);
    assert_eq!(r.status, SuiteStatus::Crashed);
    assert_eq!(r.failures[0].kind, FailureKind::Crash);
    assert_eq!(r.failures[0].logs, s(&["segfault"]));
    assert_eq!(r.not_run, 1);
}

#[test]
fn precheck_rules() {
    let none = env("linux", &[]);
    assert!(display_precheck(Mode::Render, &s(&["xvfb-run"]), &none).is_ok());
    assert!(display_precheck(Mode::Headless, &[], &none).is_ok());
    assert!(display_precheck(Mode::Render, &[], &env("macos", &[])).is_ok());
    assert!(display_precheck(Mode::Render, &[], &env("linux", &[("DISPLAY", ":0")])).is_ok());
    assert!(display_precheck(
        Mode::Render,
        &[],
        &env("linux", &[("WAYLAND_DISPLAY", "w")])
    )
    .is_ok());
    let f = display_precheck(Mode::Render, &[], &none).unwrap_err();
    assert_eq!(f.kind, FailureKind::Infra);
    assert!(f.message.contains("render_command_prefix"));
}

#[test]
fn argv_shapes() {
    let m = Path::new("/tmp/x/manifest.json");
    let h = godot_argv("godot", Path::new(PROJ), Mode::Headless, &[], &[], m);
    assert_eq!(
        h,
        s(&[
            "godot",
            "--path",
            "/ws/game",
            "--headless",
            "res://addons/godot_bridge/testing/runner.tscn",
            "--",
            "--gb-manifest=/tmp/x/manifest.json"
        ])
    );
    let r = godot_argv(
        "godot",
        Path::new(PROJ),
        Mode::Render,
        &s(&["env", "-u", "WAYLAND_DISPLAY", "xvfb-run", "-a"]),
        &s(&["--rendering-driver", "opengl3"]),
        m,
    );
    assert_eq!(
        r,
        s(&[
            "env",
            "-u",
            "WAYLAND_DISPLAY",
            "xvfb-run",
            "-a",
            "godot",
            "--path",
            "/ws/game",
            "--windowed",
            "--resolution",
            "320x180",
            "--rendering-driver",
            "opengl3",
            "res://addons/godot_bridge/testing/runner.tscn",
            "--",
            "--gb-manifest=/tmp/x/manifest.json"
        ])
    );
    assert!(!r.iter().any(|a| a == "--import" || a == "--editor"));
}

#[test]
fn manifest_shape() {
    let m = build_manifest(
        Suite::Scene,
        Mode::Render,
        Path::new("/tmp/x/events.ndjson"),
        &s(&["res://a.gd"]),
        Some("foo"),
        true,
        false,
        true,
    );
    assert_eq!(
        m,
        json!({"version":1,"suite":"scene","mode":"render","events_path":"/tmp/x/events.ndjson",
               "files":["res://a.gd"],"filter":"foo","fail_fast":true,"include_logs":false,
               "check_orphans":true})
    );
    let m = build_manifest(
        Suite::Gdscript,
        Mode::Headless,
        Path::new("/e"),
        &[],
        None,
        false,
        true,
        false,
    );
    assert!(m.get("filter").is_none());
    assert_eq!(m["suite"], "gdscript");
    assert_eq!(m["mode"], "headless");
    assert_eq!(m["check_orphans"], false);
}

fn gates_from_json(json: &str, strict_override: Option<bool>) -> godot_bridge_mcp::testing::config::CompiledGates {
    let c: Config = serde_json::from_str(json).unwrap();
    compile_gates(strict_override, Some(&c)).unwrap()
}

#[test]
fn leak_kind_and_warning_gates_on_test_end() {
    let nd = r#"{"ev":"suite_start","discovered":2,"matched":2}
{"ev":"test_start","id":"res://t/test_a.gd::test_orphan","index":0}
{"ev":"test_end","id":"res://t/test_a.gd::test_orphan","status":"failed","kind":"leak","message":"test leaked 2 orphan node(s) (before=0, after=2)","orphan_nodes":2}
{"ev":"test_start","id":"res://t/test_a.gd::test_warn","index":1}
{"ev":"test_end","id":"res://t/test_a.gd::test_warn","status":"passed","warnings":["Integer division, decimal part will be discarded."]}
{"ev":"suite_end"}
"#;
    // Default gates: leak fails, warning passes
    let r = interpret(nd, &ProcOutcome::default());
    assert_eq!((r.passed, r.failed), (1, 1));
    assert_eq!(r.failures.len(), 1);
    assert_eq!(r.failures[0].kind, FailureKind::Leak);

    // Critical warning pattern turns passed test into warning failure
    let g = gates_from_json(
        r#"{"gates":{"critical_warning_patterns":["Integer division"]}}"#,
        None,
    );
    let r2 = interpret_events_with_gates(
        nd,
        &ProcOutcome::default(),
        Suite::Gdscript,
        Path::new(WS),
        Path::new(PROJ),
        &g,
    );
    assert_eq!((r2.passed, r2.failed), (0, 2));
    assert_eq!(r2.failures[1].kind, FailureKind::Warning);
    assert!(r2.failures[1].message.contains("Integer division"));
}

#[test]
fn output_gate_ignores_driver_noise_but_never_script_or_user_errors_or_leaks() {
    let nd = "{\"ev\":\"suite_start\",\"discovered\":1,\"matched\":1}\n{\"ev\":\"test_start\",\"id\":\"res://a.gd::test_ok\",\"index\":0}\n{\"ev\":\"test_end\",\"id\":\"res://a.gd::test_ok\",\"status\":\"passed\"}\n{\"ev\":\"suite_end\"}\n";
    let g = gates_from_json(
        r#"{"gates":{"ignore_error_patterns":["ALSA lib",".*"]}}"#,
        None,
    );
    // Even with ".*" in ignore_error_patterns:
    // - generic ERROR: matching pattern is ignored
    // - SCRIPT ERROR:, USER ERROR:, .NET Exception, and shutdown leaks MUST still fail
    let o_ignored = ProcOutcome {
        exit_code: Some(0),
        diagnostic_lines: s(&["ERROR: ALSA lib pcm_dmix.c:1032 unable to open slave"]),
        ..Default::default()
    };
    let r = interpret_events_with_gates(
        nd,
        &o_ignored,
        Suite::Gdscript,
        Path::new(WS),
        Path::new(PROJ),
        &g,
    );
    assert_eq!(r.status, SuiteStatus::Passed);
    assert!(r.failures.is_empty());

    for line in [
        "SCRIPT ERROR: Invalid get index 'foo' (on base: 'Nil').",
        "USER ERROR: assertion exploded",
        "Unhandled exception. System.NullReferenceException: Object reference not set",
    ] {
        let o = ProcOutcome {
            exit_code: Some(0),
            diagnostic_lines: s(&[line]),
            ..Default::default()
        };
        let r = interpret_events_with_gates(
            nd,
            &o,
            Suite::Gdscript,
            Path::new(WS),
            Path::new(PROJ),
            &g,
        );
        assert_eq!(r.status, SuiteStatus::Failed, "line must fail: {line}");
        assert_eq!(r.failures[0].kind, FailureKind::EngineError);
    }

    let o_leak = ProcOutcome {
        exit_code: Some(0),
        diagnostic_lines: s(&[
            "WARNING: ObjectDB instances leaked at exit (run with --verbose for details).",
            "ERROR: 2 RID allocations of type 'N10RendererRD' were leaked at exit.",
        ]),
        ..Default::default()
    };
    let r = interpret_events_with_gates(
        nd,
        &o_leak,
        Suite::Gdscript,
        Path::new(WS),
        Path::new(PROJ),
        &g,
    );
    assert_eq!(r.status, SuiteStatus::Failed);
    assert_eq!(r.failures.len(), 1);
    assert_eq!(r.failures[0].kind, FailureKind::Leak);
    assert_eq!(r.failures[0].engine_errors.len(), 2);

    // Disabling check_shutdown_leaks skips shutdown leak failure
    let g_no_leak = gates_from_json(r#"{"gates":{"check_shutdown_leaks":false}}"#, None);
    let r_no_leak = interpret_events_with_gates(
        nd,
        &o_leak,
        Suite::Gdscript,
        Path::new(WS),
        Path::new(PROJ),
        &g_no_leak,
    );
    assert_eq!(r_no_leak.status, SuiteStatus::Passed);
}

#[test]
fn output_gate_deduplicates_errors_already_reported_on_test_end() {
    let nd = r#"{"ev":"suite_start","discovered":1,"matched":1}
{"ev":"test_start","id":"res://a.gd::test_err","index":0}
{"ev":"test_end","id":"res://a.gd::test_err","status":"failed","kind":"engine_error","message":"boom","engine_errors":["boom"]}
{"ev":"suite_end"}
"#;
    let o = ProcOutcome {
        exit_code: Some(0),
        diagnostic_lines: s(&["USER ERROR: boom"]),
        ..Default::default()
    };
    let r = interpret(nd, &o);
    assert_eq!(r.failures.len(), 1, "should not duplicate per-test error");
    assert_eq!(r.failures[0].test.as_deref(), Some("game/a.gd::test_err"));
}
