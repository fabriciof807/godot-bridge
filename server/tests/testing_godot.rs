use godot_bridge_mcp::testing::godot::{
    build_manifest, display_precheck, godot_argv, interpret_events, Mode,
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
    );
    assert_eq!(
        m,
        json!({"version":1,"suite":"scene","mode":"render","events_path":"/tmp/x/events.ndjson",
               "files":["res://a.gd"],"filter":"foo","fail_fast":true,"include_logs":false})
    );
    let m = build_manifest(
        Suite::Gdscript,
        Mode::Headless,
        Path::new("/e"),
        &[],
        None,
        false,
        true,
    );
    assert!(m.get("filter").is_none());
    assert_eq!(m["suite"], "gdscript");
    assert_eq!(m["mode"], "headless");
}
