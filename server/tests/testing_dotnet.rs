#![allow(clippy::result_large_err)]
use godot_bridge_mcp::testing::dotnet::*;
use godot_bridge_mcp::testing::report::{FailureKind, Suite, SuiteStatus};
use godot_bridge_mcp::testing::ProcOutcome;
use std::path::Path;

fn fx(name: &str) -> String {
    let p = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/dotnet")
        .join(name);
    std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("{p:?}: {e}"))
}

fn lines(s: &str) -> Vec<String> {
    s.lines().map(str::to_string).collect()
}

fn outcome(code: i32, tail: &[&str]) -> ProcOutcome {
    ProcOutcome {
        exit_code: Some(code),
        timed_out: false,
        output_tail: tail.iter().map(|s| s.to_string()).collect(),
        diagnostic_lines: vec![],
        duration_ms: 77,
    }
}

#[test]
fn trx_vstest_counts_and_failures() {
    let (p, f, s, fails) = parse_trx(&fx("vstest_pass_fail_skip.trx"), "tests/G.csproj").unwrap();
    assert_eq!((p, f, s), (2, 2, 1));
    assert_eq!(fails.len(), 2);
    assert_eq!(
        fails[0].test.as_deref(),
        Some("tests/G.csproj::Game.Tests.InventoryTests.Removes_Items")
    );
    assert_eq!(fails[0].kind, FailureKind::Assertion);
    assert_eq!(fails[0].suite, Suite::Dotnet);
    assert_eq!(
        fails[0].file.as_deref(),
        Some("C:\\src\\game\\tests\\InventoryTests.cs")
    );
    assert_eq!(fails[0].line, Some(42));
    assert!(fails[0].message.contains("Values differ"));
    assert_eq!(fails[1].kind, FailureKind::Exception);
    assert_eq!(fails[1].file.as_deref(), Some("/src/game/Inventory.cs"));
    assert_eq!(fails[1].line, Some(17));
    assert!(fails[1].message.contains("& so on"));
}

#[test]
fn trx_mtp_with_bom_uses_class_name_and_skips_framework_frames() {
    let (p, f, s, fails) = parse_trx(&fx("mtp_fail.trx"), "T/T.csproj").unwrap();
    assert_eq!((p, f, s), (1, 1, 1));
    assert_eq!(fails[0].test.as_deref(), Some("T/T.csproj::T.Test1.Boom"));
    assert_eq!(fails[0].line, Some(4));
    assert!(fails[0].file.as_deref().unwrap().ends_with("T/Test1.cs"));
}

#[test]
fn trx_setup_error_is_a_failure() {
    let (p, f, s, fails) = parse_trx(&fx("setup_error.trx"), "a.csproj").unwrap();
    assert_eq!((p, f, s), (0, 1, 0));
    assert_eq!(fails.len(), 1);
    assert!(fails[0].message.contains("ClassInitialize"));
    assert!(fails[0].file.is_none());
}

#[test]
fn trx_invalid_xml_is_err() {
    assert!(parse_trx("<TestRun><Results></TestRun>", "a.csproj").is_err());
    assert!(parse_trx("not xml", "a.csproj").is_err());
}

#[test]
fn msbuild_errors_unique_windows_and_unix() {
    let fails = parse_msbuild_errors(&lines(&fx("msbuild_errors.txt")));
    assert_eq!(fails.len(), 2);
    assert!(fails.iter().all(|f| f.kind == FailureKind::CompileError));
    assert_eq!(fails[0].file.as_deref(), Some("/src/game/Inventory.cs"));
    assert_eq!(fails[0].line, Some(12));
    assert_eq!(fails[0].message, "CS1002: ; expected");
    assert_eq!(fails[1].file.as_deref(), Some("C:\\src\\game\\Player.cs"));
    assert_eq!(fails[1].line, Some(7));
    assert_eq!(
        fails[1].message,
        "CS0103: The name 'foo' does not exist in the current context"
    );
}

#[test]
fn runner_detection() {
    let ws = tempfile::tempdir().unwrap();
    let proj_dir = ws.path().join("a/b");
    std::fs::create_dir_all(&proj_dir).unwrap();
    let proj = proj_dir.join("T.csproj");
    assert_eq!(detect_runner(&proj, ws.path(), None), Runner::Vstest);

    std::fs::write(
        ws.path().join("global.json"),
        r#"{"test":{"runner":"Microsoft.Testing.Platform"}}"#,
    )
    .unwrap();
    assert_eq!(detect_runner(&proj, ws.path(), None), Runner::Mtp);
    assert_eq!(
        detect_runner(&proj, ws.path(), Some(Runner::Vstest)),
        Runner::Vstest
    );

    // closest global.json wins
    std::fs::write(
        proj_dir.join("global.json"),
        r#"{"sdk":{"version":"10.0.100"}}"#,
    )
    .unwrap();
    assert_eq!(detect_runner(&proj, ws.path(), None), Runner::Vstest);

    // a global.json above the workspace is ignored
    let outer = tempfile::tempdir().unwrap();
    std::fs::write(
        outer.path().join("global.json"),
        r#"{"test":{"runner":"Microsoft.Testing.Platform"}}"#,
    )
    .unwrap();
    let ws2 = outer.path().join("ws");
    std::fs::create_dir_all(&ws2).unwrap();
    assert_eq!(
        detect_runner(&ws2.join("T.csproj"), &ws2, None),
        Runner::Vstest
    );
}

#[test]
fn framework_detection() {
    let r = |n: &str| {
        format!(r#"<ItemGroup><PackageReference Include="{n}" Version="1"/></ItemGroup>"#)
    };
    assert_eq!(detect_framework(&r("xunit.v3")), Framework::XunitV3);
    assert_eq!(detect_framework(&r("xunit")), Framework::XunitV2);
    assert_eq!(detect_framework(&r("MSTest")), Framework::Mstest);
    assert_eq!(
        detect_framework(r#"<Project Sdk="MSTest.Sdk/3.6.0"></Project>"#),
        Framework::Mstest
    );
    assert_eq!(detect_framework(&r("NUnit")), Framework::Nunit);
    assert_eq!(detect_framework("<Project/>"), Framework::Unknown);
}

#[test]
fn command_vstest() {
    let c = test_command(
        Path::new("/w/T.csproj"),
        Runner::Vstest,
        Framework::Mstest,
        Some("A(b)&c=d!e~f|g\\h"),
        Path::new("/tmp/r"),
        "gb",
    )
    .unwrap();
    assert_eq!(
        c,
        vec![
            "dotnet",
            "test",
            "/w/T.csproj",
            "--nologo",
            "--verbosity",
            "minimal",
            "--results-directory",
            "/tmp/r",
            "--logger",
            "trx;LogFileName=gb.trx",
            "--filter",
            "FullyQualifiedName~A\\(b\\)\\&c\\=d\\!e\\~f\\|g\\\\h",
        ]
    );
    let no_filter = test_command(
        Path::new("/w/T.csproj"),
        Runner::Vstest,
        Framework::Unknown,
        None,
        Path::new("/tmp/r"),
        "gb",
    )
    .unwrap();
    assert!(!no_filter.contains(&"--filter".to_string()));
}

#[test]
fn command_mtp_per_framework() {
    let mk = |fw, filter| {
        test_command(
            Path::new("/w/T.csproj"),
            Runner::Mtp,
            fw,
            filter,
            Path::new("/tmp/r"),
            "gb",
        )
    };
    let base = [
        "dotnet",
        "test",
        "--project",
        "/w/T.csproj",
        "--results-directory",
        "/tmp/r",
        "--report-trx",
        "--report-trx-filename",
        "gb.trx",
    ];
    assert_eq!(mk(Framework::Unknown, None).unwrap(), base);
    let ms = mk(Framework::Mstest, Some("Foo")).unwrap();
    assert_eq!(&ms[9..], ["--filter", "FullyQualifiedName~Foo"]);
    let nu = mk(Framework::Nunit, Some("Foo")).unwrap();
    assert_eq!(&nu[9..], ["--filter", "FullyQualifiedName~Foo"]);
    let x3 = mk(Framework::XunitV3, Some("Foo")).unwrap();
    assert_eq!(&x3[9..], ["--filter-method", "*Foo*"]);
    for fw in [Framework::XunitV2, Framework::Unknown] {
        let e = mk(fw, Some("Foo")).unwrap_err();
        assert_eq!(e.kind, FailureKind::Infra);
        assert_eq!(e.suite, Suite::Dotnet);
        assert!(e.message.contains("filter"));
    }
}

#[test]
fn interpret_compile_error() {
    let o = outcome(1, &["/s/A.cs(1,2): error CS1002: ; expected [/s/G.csproj]"]);
    let r = interpret(Runner::Vstest, &o, None, "G.csproj");
    assert_eq!(r.suite, Suite::Dotnet);
    assert_eq!(r.status, SuiteStatus::Failed);
    assert_eq!(r.failures.len(), 1);
    assert_eq!(r.failures[0].kind, FailureKind::CompileError);
    assert_eq!(r.duration_ms, 77);
}

#[test]
fn interpret_trx_report_rejected() {
    let o = outcome(
        5,
        &[
            "Unknown option '--report-trx'",
            "Option '--report-trx' is provided by the 'Microsoft.Testing.Extensions.TrxReport' extension.",
        ],
    );
    let r = interpret(Runner::Mtp, &o, None, "G.csproj");
    assert_eq!(r.failures[0].kind, FailureKind::Infra);
    assert!(r.failures[0]
        .message
        .contains("Microsoft.Testing.Extensions.TrxReport"));
}

#[test]
fn interpret_mtp_zero_tests() {
    let o = outcome(8, &["Zero tests ran"]);
    let r = interpret(Runner::Mtp, &o, None, "G.csproj");
    assert_eq!(r.discovered, Some(0));
    assert!(r.failures.is_empty());
    assert_eq!((r.passed, r.failed), (0, 0));
}

#[test]
fn interpret_timeout() {
    let mut o = outcome(0, &[]);
    o.exit_code = None;
    o.timed_out = true;
    let r = interpret(Runner::Vstest, &o, None, "G.csproj");
    assert_eq!(r.status, SuiteStatus::Timeout);
    assert_eq!(r.failures[0].kind, FailureKind::Timeout);
}

#[test]
fn interpret_trx_counts() {
    let o = outcome(1, &["Failed! - Failed: 99, Passed: 99"]);
    let r = interpret(
        Runner::Vstest,
        &o,
        Some(fx("vstest_pass_fail_skip.trx")),
        "t/G.csproj",
    );
    assert_eq!(r.status, SuiteStatus::Failed);
    assert_eq!((r.passed, r.failed, r.skipped), (2, 2, 1));
    assert_eq!(r.failures.len(), 2);
    let ok = interpret(
        Runner::Vstest,
        &outcome(0, &[]),
        Some(fx("setup_error.trx")),
        "a",
    );
    assert_eq!(ok.status, SuiteStatus::Failed);
}

#[test]
fn interpret_passed_trx() {
    let trx = r#"<TestRun xmlns="http://microsoft.com/schemas/VisualStudio/TeamTest/2010"><Results><UnitTestResult testId="a" testName="A" outcome="Passed"/></Results></TestRun>"#;
    let r = interpret(Runner::Vstest, &outcome(0, &[]), Some(trx.into()), "a");
    assert_eq!(r.status, SuiteStatus::Passed);
    assert_eq!(r.passed, 1);
}

#[test]
fn interpret_no_trx_is_infra_with_tail() {
    let r = interpret(Runner::Vstest, &outcome(1, &["boom happened"]), None, "a");
    assert_eq!(r.failures[0].kind, FailureKind::Infra);
    assert!(r.failures[0].message.contains("boom happened"));
}
