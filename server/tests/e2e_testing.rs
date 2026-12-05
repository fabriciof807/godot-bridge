//! Opt-in end-to-end tests with real `dotnet` and Godot (ticket 13, spec §8).
//! Run with `cargo test --test e2e_testing -- --ignored`.
//! Needs the .NET SDK (+ NuGet access to restore fixtures), `godot`, `xvfb-run` and an
//! imported fixture project (`godot --headless --path tests/fixtures --import`).

use godot_bridge_mcp::testing::report::{FailureKind, RunReport, Suite, SuiteStatus};
use godot_bridge_mcp::testing::run::run_tests;
use godot_bridge_mcp::testing::{Env, RunParams};
use serde_json::{json, Value};
use std::path::PathBuf;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .canonicalize()
        .unwrap()
}

async fn run_in(ws: PathBuf, params: Value) -> RunReport {
    let mut p = RunParams::from_json(&params).unwrap();
    p.project = Some(ws.clone());
    let mut env = Env::from_process();
    env.cwd = ws;
    run_tests(&p, &env, None).await.expect("run_tests")
}

async fn dotnet(name: &str) -> RunReport {
    let ws = repo().join("tests/fixtures_dotnet").join(name);
    run_in(ws, json!({"suite": "dotnet", "timeout_ms": 180000})).await
}

fn assert_pass_and_fail(r: &RunReport, proj: &str, fqn: &str) {
    assert!(!r.ok, "{r:?}");
    assert_eq!(r.summary.passed, 1, "{r:?}");
    assert_eq!(r.summary.failed, 1, "{r:?}");
    let f = r
        .failures
        .iter()
        .find(|f| f.kind == FailureKind::Assertion)
        .unwrap_or_else(|| panic!("no assertion failure: {:?}", r.failures));
    assert_eq!(f.test.as_deref(), Some(format!("{proj}::{fqn}").as_str()));
}

#[tokio::test]
#[ignore = "requires the .NET SDK and NuGet access"]
async fn dotnet_vstest_reports_failing_xunit_test() {
    let r = dotnet("vstest").await;
    assert_pass_and_fail(&r, "VsFix.csproj", "VsFix.SampleTests.Fails");
}

#[tokio::test]
#[ignore = "requires the .NET SDK and NuGet access"]
async fn dotnet_mtp_reports_failing_mstest_test_via_trx() {
    let r = dotnet("mtp").await;
    assert_pass_and_fail(&r, "MtpFix.csproj", "MtpFix.SampleTests.Fails");
}

#[tokio::test]
#[ignore = "requires the .NET SDK and NuGet access"]
async fn dotnet_mtp_without_trx_extension_is_infra() {
    let r = dotnet("mtp_no_trx").await;
    assert!(!r.ok, "{r:?}");
    let f = r
        .failures
        .iter()
        .find(|f| f.kind == FailureKind::Infra)
        .unwrap_or_else(|| panic!("no infra failure: {:?}", r.failures));
    assert!(
        f.message.contains("Microsoft.Testing.Extensions.TrxReport"),
        "{}",
        f.message
    );
}

#[tokio::test]
#[ignore = "requires the .NET SDK and NuGet access"]
async fn dotnet_compile_error_has_location_and_no_duplicates() {
    let r = dotnet("compile_error").await;
    assert!(!r.ok, "{r:?}");
    let ce: Vec<_> = r
        .failures
        .iter()
        .filter(|f| f.kind == FailureKind::CompileError)
        .collect();
    assert_eq!(ce.len(), 1, "{:?}", r.failures);
    assert!(ce[0]
        .file
        .as_deref()
        .is_some_and(|f| f.ends_with("Broken.cs")));
    assert_eq!(ce[0].line, Some(5));
    assert!(ce[0].message.contains("CS0029"), "{}", ce[0].message);
}

#[tokio::test]
#[ignore = "requires godot, xvfb-run and an imported tests/fixtures project"]
async fn scene_render_reports_shader_error_under_xvfb() {
    let ws = std::env::temp_dir().join(format!("gb_e2e_render_{}", std::process::id()));
    std::fs::create_dir_all(&ws).unwrap();
    let cfg = json!({
        "godot_project_dir": repo().join("tests/fixtures"),
        "tests": {"scene": {
            "render_command_prefix": ["env", "-u", "WAYLAND_DISPLAY", "xvfb-run", "-a"],
            "godot_args": ["--rendering-driver", "opengl3"]
        }}
    });
    std::fs::write(ws.join("godot-bridge.json"), cfg.to_string()).unwrap();
    let r = run_in(
        ws.clone(),
        json!({
            "suite": "scene",
            "render": true,
            "paths": ["res://gb_render/test_bad_shader.gd"],
            "timeout_ms": 90000
        }),
    )
    .await;
    let _ = std::fs::remove_dir_all(&ws);
    assert!(!r.ok, "{r:?}");
    let s = r.suites.iter().find(|s| s.suite == Suite::Scene).unwrap();
    assert_eq!(s.status, SuiteStatus::Failed, "{r:?}");
    let f = r
        .failures
        .iter()
        .find(|f| f.kind == FailureKind::EngineError)
        .unwrap_or_else(|| panic!("no engine_error: {:?}", r.failures));
    assert!(
        f.engine_errors
            .iter()
            .any(|e| e.contains("undefined_identifier_gb")),
        "{:?}",
        f.engine_errors
    );
}
