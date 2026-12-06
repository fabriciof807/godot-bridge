#![cfg(unix)]

use godot_bridge_mcp::testing::report::{FailureKind, Suite, SuiteSel, SuiteStatus};
use godot_bridge_mcp::testing::run::run_tests;
use godot_bridge_mcp::testing::{Env, RunParams};
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

const GD_EXTENDS_REF: &str = "func test_a():\n\tpass\n";
const GD_EXTENDS_NODE: &str = "extends Node\nfunc test_n():\n\tpass\n";

const EVENTS_OK: &str = r#"{"ev":"suite_start","discovered":1,"matched":1}
{"ev":"test_start","id":"res://t/test_a.gd::test_a","index":0}
{"ev":"test_end","id":"res://t/test_a.gd::test_a","status":"passed"}
{"ev":"suite_end"}
"#;

struct Fx {
    _t: tempfile::TempDir,
    ws: PathBuf,
    bin: PathBuf,
    marker: PathBuf,
}

fn write(p: &Path, s: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, s).unwrap();
}

fn script(p: &Path, body: &str) {
    write(p, &format!("#!/bin/sh\n{body}\n"));
    fs::set_permissions(p, fs::Permissions::from_mode(0o755)).unwrap();
}

fn fixture() -> Fx {
    let t = tempfile::tempdir().unwrap();
    let ws = t.path().canonicalize().unwrap();
    let bin = ws.join("fakebin");
    fs::create_dir_all(&bin).unwrap();
    let marker = ws.join("godot_called");
    write(&ws.join("game/project.godot"), "");
    fs::create_dir_all(ws.join("game/.godot/imported")).unwrap();
    Fx {
        _t: t,
        ws,
        bin,
        marker,
    }
}

/// Fake godot: records the call, then writes canned NDJSON next to the manifest.
fn fake_godot(fx: &Fx, events: &str) {
    write(&fx.ws.join("events.canned"), events);
    script(
        &fx.bin.join("godot"),
        &format!(
            "echo called >> '{}'\nfor a in \"$@\"; do case \"$a\" in --gb-manifest=*) m=\"${{a#--gb-manifest=}}\";; esac; done\ncp '{}' \"$(dirname \"$m\")/events.ndjson\"",
            fx.marker.display(),
            fx.ws.join("events.canned").display()
        ),
    );
}

fn env(fx: &Fx, display: bool) -> Env {
    let mut vars = BTreeMap::new();
    vars.insert("PATH".to_string(), fx.bin.to_string_lossy().into_owned());
    if display {
        vars.insert("DISPLAY".to_string(), ":0".to_string());
    }
    Env {
        vars,
        cwd: fx.ws.clone(),
        os: "linux",
    }
}

fn params(v: serde_json::Value) -> RunParams {
    let mut v = v;
    v["project"] = json!("");
    let mut p = RunParams::from_json(&v).unwrap();
    p.project = None;
    p
}

fn params_ws(fx: &Fx, v: serde_json::Value) -> RunParams {
    let mut p = params(v);
    p.project = Some(fx.ws.clone());
    p
}

#[tokio::test]
async fn gdscript_only_project_never_needs_dotnet() {
    let fx = fixture();
    write(&fx.ws.join("game/t/test_a.gd"), GD_EXTENDS_REF);
    fake_godot(&fx, EVENTS_OK);
    let r = run_tests(&params_ws(&fx, json!({})), &env(&fx, true), None)
        .await
        .unwrap();
    assert!(r.ok, "{:?}", r.failures);
    let by = |s: Suite| r.suites.iter().find(|x| x.suite == s).unwrap();
    assert_eq!(by(Suite::Dotnet).status, SuiteStatus::NotDetected);
    assert_eq!(by(Suite::Scene).status, SuiteStatus::NotDetected);
    assert_eq!(by(Suite::Gdscript).status, SuiteStatus::Passed);
    assert_eq!(r.summary.passed, 1);
}

#[tokio::test]
async fn explicit_dotnet_without_project_is_not_detected() {
    let fx = fixture();
    let p = params_ws(&fx, json!({"suite": "dotnet"}));
    let r = run_tests(&p, &env(&fx, true), None).await.unwrap();
    assert!(!r.ok);
    assert_eq!(r.failures[0].kind, FailureKind::NotDetected);
    assert_eq!(r.suite, SuiteSel::One(Suite::Dotnet));
}

fn dotnet_project(fx: &Fx) {
    write(
        &fx.ws.join("tests/Core.Tests/Core.Tests.csproj"),
        "<Project><ItemGroup><PackageReference Include=\"Microsoft.NET.Test.Sdk\" /></ItemGroup></Project>",
    );
    script(
        &fx.bin.join("dotnet"),
        "echo 'Foo.cs(1,2): error CS1002: boom [/x/Core.Tests.csproj]'\nexit 1",
    );
}

#[tokio::test]
async fn fail_fast_marks_remaining_suites_not_run() {
    let fx = fixture();
    dotnet_project(&fx);
    write(&fx.ws.join("game/t/test_a.gd"), GD_EXTENDS_REF);
    write(&fx.ws.join("game/t/test_n.gd"), GD_EXTENDS_NODE);
    fake_godot(&fx, EVENTS_OK);
    let p = params_ws(&fx, json!({"fail_fast": true}));
    let r = run_tests(&p, &env(&fx, true), None).await.unwrap();
    assert!(!r.ok);
    let by = |s: Suite| r.suites.iter().find(|x| x.suite == s).unwrap();
    assert_eq!(by(Suite::Dotnet).status, SuiteStatus::Failed);
    assert_eq!(by(Suite::Gdscript).status, SuiteStatus::NotRun);
    assert_eq!(by(Suite::Scene).status, SuiteStatus::NotRun);
    assert!(!fx.marker.exists(), "godot must not run after fail_fast");
    assert_eq!(r.failures[0].kind, FailureKind::CompileError);

    // Without fail_fast the other suites run.
    let p = params_ws(&fx, json!({}));
    let r = run_tests(&p, &env(&fx, true), None).await.unwrap();
    let by = |s: Suite| r.suites.iter().find(|x| x.suite == s).unwrap();
    assert_eq!(by(Suite::Gdscript).status, SuiteStatus::Passed);
    assert!(fx.marker.exists());
}

#[tokio::test]
async fn hanging_godot_times_out_and_leaves_no_process() {
    let fx = fixture();
    write(&fx.ws.join("game/t/test_a.gd"), GD_EXTENDS_REF);
    script(
        &fx.bin.join("godot"),
        "for a in \"$@\"; do case \"$a\" in --gb-manifest=*) m=\"${a#--gb-manifest=}\";; esac; done\n\
         printf '%s\\n' '{\"ev\":\"suite_start\",\"discovered\":1,\"matched\":1}' '{\"ev\":\"test_start\",\"id\":\"res://t/test_a.gd::test_a\",\"index\":0}' > \"$(dirname \"$m\")/events.ndjson\"\n\
         sleep 31.337 &\nsleep 31.337",
    );
    let p = params_ws(&fx, json!({"timeout_ms": 1000}));
    let t0 = std::time::Instant::now();
    let r = run_tests(&p, &env(&fx, true), None).await.unwrap();
    assert!(t0.elapsed().as_secs() < 10);
    assert!(!r.ok);
    let s = r
        .suites
        .iter()
        .find(|s| s.suite == Suite::Gdscript)
        .unwrap();
    assert_eq!(s.status, SuiteStatus::Timeout);
    let f = &r.failures[0];
    assert_eq!(f.kind, FailureKind::Timeout);
    assert!(f.test.as_deref().unwrap().ends_with("test_a.gd::test_a"));
    let mut alive = true;
    for _ in 0..20 {
        // Ignore zombies (state Z): they are dead, just not reaped yet.
        let out = std::process::Command::new("ps")
            .args(["-eo", "stat=,args="])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        alive = text
            .lines()
            .any(|l| l.contains("sleep 31.337") && !l.trim_start().starts_with('Z'));
        if !alive {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(!alive, "child process survived the timeout");
}

#[tokio::test]
async fn filter_without_match_is_no_tests_run() {
    let fx = fixture();
    write(&fx.ws.join("game/t/test_a.gd"), GD_EXTENDS_REF);
    fake_godot(
        &fx,
        "{\"ev\":\"suite_start\",\"discovered\":1,\"matched\":0}\n{\"ev\":\"suite_end\"}\n",
    );
    let p = params_ws(&fx, json!({"filter": "nope"}));
    let r = run_tests(&p, &env(&fx, true), None).await.unwrap();
    assert!(!r.ok);
    assert!(r.failures.iter().any(|f| f.kind == FailureKind::NoTestsRun));
}

#[tokio::test]
async fn render_without_display_or_prefix_is_infra_and_skips_godot() {
    let fx = fixture();
    write(&fx.ws.join("game/t/test_n.gd"), GD_EXTENDS_NODE);
    fake_godot(&fx, EVENTS_OK);
    let p = params_ws(&fx, json!({"suite": "scene", "render": true}));
    let r = run_tests(&p, &env(&fx, false), None).await.unwrap();
    assert!(!r.ok);
    assert_eq!(r.failures[0].kind, FailureKind::Infra);
    assert!(!fx.marker.exists());
}

#[tokio::test]
async fn missing_godot_is_infra() {
    let fx = fixture();
    write(&fx.ws.join("game/t/test_a.gd"), GD_EXTENDS_REF);
    let p = params_ws(&fx, json!({"suite": "gdscript"}));
    let r = run_tests(&p, &env(&fx, true), None).await.unwrap();
    assert!(!r.ok);
    assert_eq!(r.failures[0].kind, FailureKind::Infra);
}

#[tokio::test]
async fn unimported_project_is_infra() {
    let fx = fixture();
    fs::remove_dir_all(fx.ws.join("game/.godot")).unwrap();
    write(&fx.ws.join("game/t/test_a.gd"), GD_EXTENDS_REF);
    fake_godot(&fx, EVENTS_OK);
    let p = params_ws(&fx, json!({"suite": "gdscript"}));
    let r = run_tests(&p, &env(&fx, true), None).await.unwrap();
    assert_eq!(r.failures[0].kind, FailureKind::Infra);
    assert!(!fx.marker.exists());
}

#[tokio::test]
async fn invalid_config_is_err() {
    let fx = fixture();
    write(&fx.ws.join("godot-bridge.json"), "{\"bogus\": 1}");
    let p = params_ws(&fx, json!({}));
    assert!(run_tests(&p, &env(&fx, true), None).await.is_err());
}

#[tokio::test]
async fn gut_test_is_rejected_as_infra_and_never_reports_passed() {
    let fx = fixture();
    write(
        &fx.ws.join("game/t/test_gut.gd"),
        "extends GutTest\nfunc test_bad():\n\tassert_eq(1, 2)\n",
    );
    fake_godot(&fx, EVENTS_OK);
    let r = run_tests(&params_ws(&fx, json!({})), &env(&fx, true), None)
        .await
        .unwrap();
    assert!(!r.ok);
    assert_eq!(r.summary.passed, 0);
    assert_eq!(r.failures.len(), 1);
    assert_eq!(r.failures[0].kind, FailureKind::Infra);
    assert!(r.failures[0].message.contains("GUT"), "{:?}", r.failures[0]);
    assert!(!fx.marker.exists(), "Godot runner should not be spawned for unsupported-only suite");
}
