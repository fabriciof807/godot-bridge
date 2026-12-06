use godot_bridge_mcp::checking::resources::{build_uid_index, run_resource_check};
use godot_bridge_mcp::checking::{
    gdscript_check_argv, interpret_gdscript_check, run_check, CheckKind, CheckParams, CheckStatus,
    IssueKind,
};
use godot_bridge_mcp::testing::{BuildMode, Env, ProcOutcome};
use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn env(cwd: &Path) -> Env {
    Env {
        vars: BTreeMap::new(),
        cwd: cwd.to_path_buf(),
        os: "linux",
    }
}

#[test]
fn check_params_from_json_valid_and_errors() {
    let p = CheckParams::from_json(&json!({})).unwrap();
    assert!(p.checks.is_empty());
    assert!(p.paths.is_empty());
    assert_eq!(p.build, None);

    let p = CheckParams::from_json(&json!({
        "checks": ["resources", "gdscript", "resources"],
        "paths": ["scenes/main.tscn"],
        "build": "never",
        "timeout_ms": 5000,
        "project": "/tmp/p"
    }))
    .unwrap();
    assert_eq!(p.checks, vec![CheckKind::Resources, CheckKind::Gdscript]);
    assert_eq!(p.paths, vec!["scenes/main.tscn".to_string()]);
    assert_eq!(p.build, Some(BuildMode::Never));
    assert_eq!(p.timeout_ms, Some(5000));
    assert_eq!(p.project, Some(PathBuf::from("/tmp/p")));

    assert!(CheckParams::from_json(&json!({"bogus": 1})).is_err());
    assert!(CheckParams::from_json(&json!({"checks": ["arch"]})).is_err());
    assert!(CheckParams::from_json(&json!({"build": "bad"})).is_err());
    assert!(CheckParams::from_json(&json!({"timeout_ms": 500})).is_err());
}

#[test]
fn resource_check_passes_valid_project_and_indexes_addon_uids() {
    let d = tempfile::tempdir().unwrap();
    let proj = d.path().join("game");
    fs::create_dir_all(proj.join("scenes")).unwrap();
    fs::create_dir_all(proj.join("scripts")).unwrap();
    fs::create_dir_all(proj.join("addons/my_plugin")).unwrap();

    fs::write(proj.join("scripts/player.gd"), "extends Node\n").unwrap();
    fs::write(proj.join("scripts/player.gd.uid"), "uid://player123\n").unwrap();
    fs::write(proj.join("addons/my_plugin/helper.gd"), "extends Node\n").unwrap();
    fs::write(
        proj.join("addons/my_plugin/helper.gd.uid"),
        "uid://addonhelper\n",
    )
    .unwrap();
    // Broken scene inside addons/ must NOT be linted.
    fs::write(
        proj.join("addons/my_plugin/ignored.tscn"),
        "[gd_scene]\n[ext_resource type=\"Script\" path=\"res://does_not_exist.gd\" id=\"1\"]\n",
    )
    .unwrap();

    fs::write(
        proj.join("scenes/main.tscn"),
        "[gd_scene load_steps=2 format=3 uid=\"uid://mainscene\"]\n\
         [ext_resource type=\"Script\" uid=\"uid://player123\" path=\"res://scripts/player.gd\" id=\"1\"]\n\
         [ext_resource type=\"Script\" uid=\"uid://addonhelper\" path=\"res://addons/my_plugin/helper.gd\" id=\"2\"]\n",
    )
    .unwrap();
    fs::write(
        proj.join("project.godot"),
        "[application]\nrun/main_scene=\"uid://mainscene\"\n[autoload]\nPlayer=\"*res://scripts/player.gd\"\n",
    )
    .unwrap();

    let uid_idx = build_uid_index(&proj);
    assert_eq!(
        uid_idx.get("uid://mainscene").map(String::as_str),
        Some("res://scenes/main.tscn")
    );
    assert_eq!(
        uid_idx.get("uid://addonhelper").map(String::as_str),
        Some("res://addons/my_plugin/helper.gd")
    );

    let (res, issues) = run_resource_check(&proj, d.path(), &[]);
    assert_eq!(res.status, CheckStatus::Passed);
    assert_eq!(res.files_checked, 2); // project.godot + scenes/main.tscn
    assert!(issues.is_empty(), "{issues:?}");
}

#[test]
fn resource_check_detects_broken_paths_uid_mismatch_and_project_godot_refs() {
    let d = tempfile::tempdir().unwrap();
    let proj = d.path().join("game");
    fs::create_dir_all(proj.join("scenes")).unwrap();
    fs::create_dir_all(proj.join("scripts")).unwrap();

    fs::write(proj.join("scripts/a.gd"), "extends Node\n").unwrap();
    fs::write(proj.join("scripts/a.gd.uid"), "uid://script_a\n").unwrap();
    fs::write(proj.join("scripts/b.gd"), "extends Node\n").unwrap();

    fs::write(
        proj.join("scenes/broken.tscn"),
        "[gd_scene format=3]\n\
         [ext_resource type=\"Script\" path=\"res://scripts/missing.gd\" id=\"1\"]\n\
         [ext_resource type=\"Script\" uid=\"uid://script_a\" path=\"res://scripts/b.gd\" id=\"2\"]\n\
         [ext_resource type=\"Texture2D\" uid=\"uid://unknown_uid\" id=\"3\"]\n",
    )
    .unwrap();
    fs::write(
        proj.join("project.godot"),
        "[application]\nrun/main_scene=\"res://scenes/nope.tscn\"\n\
         [autoload]\nBroken=\"*uid://missing_autoload\"\n",
    )
    .unwrap();

    let (res, issues) = run_resource_check(&proj, d.path(), &[]);
    assert_eq!(res.status, CheckStatus::Failed);
    assert_eq!(issues.len(), 5, "{issues:?}");

    let kinds: Vec<IssueKind> = issues.iter().map(|i| i.kind).collect();
    assert!(kinds.contains(&IssueKind::BrokenPath));
    assert!(kinds.contains(&IssueKind::UidMismatch));
    assert!(kinds.contains(&IssueKind::BrokenUid));
    assert!(issues
        .iter()
        .any(|i| i.file.as_deref() == Some("game/scenes/broken.tscn") && i.line == Some(2)));
    assert!(issues
        .iter()
        .any(|i| i.file.as_deref() == Some("game/scenes/broken.tscn") && i.line == Some(3)));
    assert!(issues
        .iter()
        .any(|i| i.file.as_deref() == Some("game/project.godot") && i.line == Some(2)));
}

#[test]
fn gdscript_check_argv_and_interpretation() {
    let argv = gdscript_check_argv("godot", Path::new("/ws/game"), Path::new("/tmp/m.json"));
    assert_eq!(
        argv,
        vec![
            "godot",
            "--headless",
            "--path",
            "/ws/game",
            "-s",
            "res://addons/godot_bridge/checking/gdscript_check.gd",
            "--",
            "--gb-check-manifest=/tmp/m.json"
        ]
    );

    let nd = r#"{"ev":"check_start","total":2}
{"ev":"file_error","file":"res://bad.gd","line":4,"message":"Parse Error: unexpected token"}
{"ev":"check_end","checked":2}
"#;
    let outcome = ProcOutcome {
        exit_code: Some(0),
        duration_ms: 120,
        ..Default::default()
    };
    let (res, issues) =
        interpret_gdscript_check(nd, &outcome, 2, Path::new("/ws"), Path::new("/ws/game"));
    assert_eq!(res.status, CheckStatus::Failed);
    assert_eq!(res.files_checked, 2);
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].kind, IssueKind::CompileError);
    assert_eq!(issues[0].file.as_deref(), Some("game/bad.gd"));
    assert_eq!(issues[0].line, Some(4));

    // Fallback for Godot 4.2-4.4 (no file_error event, only SCRIPT ERROR on stderr)
    let nd_clean = "{\"ev\":\"check_start\",\"total\":1}\n{\"ev\":\"check_end\",\"checked\":1}\n";
    let outcome_fallback = ProcOutcome {
        exit_code: Some(0),
        diagnostic_lines: vec!["SCRIPT ERROR: Parse Error: bad syntax".into()],
        ..Default::default()
    };
    let (res2, issues2) = interpret_gdscript_check(
        nd_clean,
        &outcome_fallback,
        1,
        Path::new("/ws"),
        Path::new("/ws/game"),
    );
    assert_eq!(res2.status, CheckStatus::Failed);
    assert_eq!(issues2.len(), 1);
    assert_eq!(issues2[0].kind, IssueKind::CompileError);
}

#[tokio::test]
async fn run_check_resources_only_succeeds_without_godot() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("project.godot"), "[application]\n").unwrap();
    let params = CheckParams {
        checks: vec![CheckKind::Resources],
        ..Default::default()
    };
    let rep = run_check(&params, &env(d.path()), None).await.unwrap();
    assert!(rep.ok);
    assert_eq!(rep.checks.len(), 1);
    assert_eq!(rep.checks[0].name, CheckKind::Resources);
    assert_eq!(rep.checks[0].status, CheckStatus::Passed);
}

#[tokio::test]
#[ignore = "requires godot on PATH"]
async fn run_check_real_godot_catches_parse_error_in_single_process() {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures");
    let params = CheckParams {
        checks: vec![CheckKind::Resources, CheckKind::Gdscript],
        paths: vec![
            "gb_tests/test_basic.gd".into(),
            "gb_tests/test_parse_error.gd".into(),
            "main.tscn".into(),
        ],
        project: Some(fixture.clone()),
        ..Default::default()
    };
    let rep = run_check(&params, &Env::from_process(), None)
        .await
        .unwrap();
    assert!(!rep.ok);
    assert_eq!(rep.checks[0].name, CheckKind::Resources);
    assert_eq!(rep.checks[0].status, CheckStatus::Passed);
    assert_eq!(rep.checks[1].name, CheckKind::Gdscript);
    assert_eq!(rep.checks[1].status, CheckStatus::Failed);
    assert_eq!(rep.checks[1].files_checked, 2);
    assert_eq!(rep.issues.len(), 1, "{:?}", rep.issues);
    assert_eq!(rep.issues[0].kind, IssueKind::CompileError);
    assert_eq!(
        rep.issues[0].file.as_deref(),
        Some("gb_tests/test_parse_error.gd")
    );
}
