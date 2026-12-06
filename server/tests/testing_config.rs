use godot_bridge_mcp::testing::config::*;
use godot_bridge_mcp::testing::report::Suite;
use godot_bridge_mcp::testing::{BuildMode, EditorInfo, Env};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

fn env(cwd: &Path, vars: &[(&str, &str)]) -> Env {
    Env {
        vars: vars
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<BTreeMap<_, _>>(),
        cwd: cwd.to_path_buf(),
        os: "linux",
    }
}

fn cfg(json: &str) -> Config {
    serde_json::from_str(json).unwrap()
}

#[test]
fn load_missing_is_none() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(load(d.path()).unwrap(), None);
}

#[test]
fn load_parses_full_config() {
    let d = tempfile::tempdir().unwrap();
    fs::write(
        d.path().join("godot-bridge.json"),
        r#"{"godot_project_dir":"game","timeout_ms":5000,"build":"never","dotnet_runner":"mtp",
        "tests":{"dotnet":{"projects":["a.csproj"]},"scene":{"render":true,"godot_args":["x"]}}}"#,
    )
    .unwrap();
    let c = load(d.path()).unwrap().unwrap();
    assert_eq!(c.godot_project_dir.as_deref(), Some("game"));
    assert_eq!(c.dotnet_runner, Some(DotnetRunner::Mtp));
    assert_eq!(effective_build(None, Some(&c)), BuildMode::Never);
}

#[test]
fn unknown_key_in_scene_names_key() {
    let d = tempfile::tempdir().unwrap();
    fs::write(
        d.path().join("godot-bridge.json"),
        r#"{"tests":{"scene":{"bogus_key":1}}}"#,
    )
    .unwrap();
    let e = load(d.path()).unwrap_err();
    assert!(e.contains("bogus_key"), "{e}");
}

#[test]
fn unknown_top_level_and_invalid_json_err() {
    let d = tempfile::tempdir().unwrap();
    fs::write(d.path().join("godot-bridge.json"), r#"{"nope":1}"#).unwrap();
    assert!(load(d.path()).unwrap_err().contains("nope"));
    fs::write(d.path().join("godot-bridge.json"), "{").unwrap();
    assert!(load(d.path()).is_err());
}

#[test]
fn workspace_root_walks_up_to_config() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("repo");
    let sub = root.join("a/b");
    fs::create_dir_all(&sub).unwrap();
    fs::create_dir_all(root.join(".git")).unwrap();
    fs::write(root.join("a/godot-bridge.json"), "{}").unwrap();
    assert_eq!(find_workspace_root(&env(&sub, &[]), None), root.join("a"));
}

#[test]
fn workspace_root_stops_at_git_and_falls_back_to_cwd() {
    let d = tempfile::tempdir().unwrap();
    // config above the git root must be ignored
    fs::write(d.path().join("godot-bridge.json"), "{}").unwrap();
    let root = d.path().join("repo");
    let sub = root.join("a");
    fs::create_dir_all(&sub).unwrap();
    fs::create_dir_all(root.join(".git")).unwrap();
    assert_eq!(find_workspace_root(&env(&sub, &[]), None), sub);
}

#[test]
fn workspace_root_explicit_wins() {
    let d = tempfile::tempdir().unwrap();
    let p = PathBuf::from("/some/where");
    assert_eq!(find_workspace_root(&env(d.path(), &[]), Some(&p)), p);
}

#[test]
fn project_two_candidates_err_then_config_resolves() {
    let d = tempfile::tempdir().unwrap();
    for n in ["one", "two", "node_modules/x", ".hidden"] {
        fs::create_dir_all(d.path().join(n)).unwrap();
        fs::write(d.path().join(n).join("project.godot"), "").unwrap();
    }
    let e = resolve_godot_project(d.path(), None, None).unwrap_err();
    assert!(e.contains("one") && e.contains("two") && e.contains("godot_project_dir"));
    assert!(!e.contains("node_modules") && !e.contains(".hidden"));
    let c = cfg(r#"{"godot_project_dir":"two"}"#);
    assert_eq!(
        resolve_godot_project(d.path(), Some(&c), None).unwrap(),
        Some(d.path().join("two"))
    );
}

#[test]
fn project_editor_then_search_and_depth() {
    let d = tempfile::tempdir().unwrap();
    assert_eq!(resolve_godot_project(d.path(), None, None).unwrap(), None);
    fs::create_dir_all(d.path().join("a/b/c/d")).unwrap();
    fs::write(d.path().join("a/b/c/d/project.godot"), "").unwrap();
    assert_eq!(resolve_godot_project(d.path(), None, None).unwrap(), None);
    fs::write(d.path().join("a/b/c/project.godot"), "").unwrap();
    assert_eq!(
        resolve_godot_project(d.path(), None, None).unwrap(),
        Some(d.path().join("a/b/c"))
    );
    let ed = EditorInfo {
        executable: None,
        project_dir: Some(PathBuf::from("/ed")),
    };
    assert_eq!(
        resolve_godot_project(d.path(), None, Some(&ed)).unwrap(),
        Some(PathBuf::from("/ed"))
    );
}

#[cfg(unix)]
#[test]
fn executable_resolution_order() {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir().unwrap();
    let bin = d.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let g = bin.join("godot4");
    fs::write(&g, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&g, fs::Permissions::from_mode(0o755)).unwrap();
    let path = bin.to_str().unwrap();
    let ed = EditorInfo {
        executable: Some(PathBuf::from("/ed/godot")),
        project_dir: None,
    };
    let c = cfg(r#"{"godot_executable":"/cfg/godot"}"#);
    let e = env(d.path(), &[("GODOT_BIN", "/env/godot"), ("PATH", path)]);
    assert_eq!(
        resolve_godot_executable(Some(&c), &e, Some(&ed)),
        Some(PathBuf::from("/cfg/godot"))
    );
    assert_eq!(
        resolve_godot_executable(None, &e, Some(&ed)),
        Some(PathBuf::from("/env/godot"))
    );
    let e2 = env(d.path(), &[("PATH", path)]);
    assert_eq!(
        resolve_godot_executable(None, &e2, Some(&ed)),
        Some(PathBuf::from("/ed/godot"))
    );
    assert_eq!(resolve_godot_executable(None, &e2, None), Some(g));
    assert_eq!(
        resolve_godot_executable(None, &env(d.path(), &[]), None),
        None
    );
}

#[test]
fn timeout_precedence() {
    let c = cfg(r#"{"timeout_ms":2000,"tests":{"scene":{"timeout_ms":3000}}}"#);
    assert_eq!(effective_timeout(Some(1000), Some(&c), Suite::Scene), 1000);
    assert_eq!(effective_timeout(None, Some(&c), Suite::Scene), 3000);
    assert_eq!(effective_timeout(None, Some(&c), Suite::Dotnet), 2000);
    assert_eq!(effective_timeout(None, None, Suite::Gdscript), 60000);
}

#[test]
fn render_and_build_precedence() {
    let c = cfg(r#"{"build":"always","tests":{"scene":{"render":true}}}"#);
    assert!(!effective_render(Some(false), Some(&c)));
    assert!(effective_render(None, Some(&c)));
    assert!(!effective_render(None, None));
    assert_eq!(
        effective_build(Some(BuildMode::Never), Some(&c)),
        BuildMode::Never
    );
    assert_eq!(effective_build(None, Some(&c)), BuildMode::Always);
    assert_eq!(effective_build(None, None), BuildMode::Auto);
}

#[test]
fn gates_config_parsing_defaults_and_invalid_regex() {
    let d = tempfile::tempdir().unwrap();
    fs::write(
        d.path().join("godot-bridge.json"),
        r#"{
            "gates": {
                "ignore_error_patterns": ["ALSA lib", "X11:.*DRI3"],
                "strict_warnings": true,
                "critical_warning_patterns": ["Integer division"],
                "check_orphans": false,
                "check_shutdown_leaks": false
            }
        }"#,
    )
    .unwrap();
    let c = load(d.path()).unwrap().unwrap();
    assert!(effective_strict_warnings(None, Some(&c)));
    assert!(!effective_strict_warnings(Some(false), Some(&c)));
    assert!(!effective_check_orphans(Some(&c)));
    assert!(!effective_check_shutdown_leaks(Some(&c)));

    let compiled = compile_gates(None, Some(&c)).unwrap();
    assert_eq!(compiled.ignore_error_patterns.len(), 2);
    assert_eq!(compiled.critical_warning_patterns.len(), 1);
    assert!(compiled.strict_warnings);
    assert!(!compiled.check_orphans);
    assert!(!compiled.check_shutdown_leaks);

    // Defaults when gates block is absent
    assert!(!effective_strict_warnings(None, None));
    assert!(effective_strict_warnings(Some(true), None));
    assert!(effective_check_orphans(None));
    assert!(effective_check_shutdown_leaks(None));

    // Invalid regex fails on load
    fs::write(
        d.path().join("godot-bridge.json"),
        r#"{"gates": {"ignore_error_patterns": ["[unclosed"]}}"#,
    )
    .unwrap();
    let err = load(d.path()).unwrap_err();
    assert!(err.contains("ignore_error_patterns"), "{err}");

    fs::write(
        d.path().join("godot-bridge.json"),
        r#"{"gates": {"critical_warning_patterns": ["(bad"]}}"#,
    )
    .unwrap();
    let err = load(d.path()).unwrap_err();
    assert!(err.contains("critical_warning_patterns"), "{err}");

    // Unknown field inside gates is rejected
    fs::write(
        d.path().join("godot-bridge.json"),
        r#"{"gates": {"bogus_gate": true}}"#,
    )
    .unwrap();
    let err = load(d.path()).unwrap_err();
    assert!(err.contains("bogus_gate"), "{err}");

    // Optional profile + budgets block parses cleanly and rejects unknown keys
    fs::write(
        d.path().join("godot-bridge.json"),
        r#"{
            "profile": {
                "scene": "res://scenes/bench.tscn",
                "render": true,
                "unbounded": true,
                "seed": 123,
                "warmup_frames": 30,
                "sample_frames": 120,
                "budgets": {
                    "frame_ms_p95": 16.6,
                    "draw_calls_p95": 500,
                    "max_orphan_nodes": 0
                }
            }
        }"#,
    )
    .unwrap();
    let c = load(d.path()).unwrap().unwrap();
    let p = c.profile.as_ref().unwrap();
    assert_eq!(p.scene.as_deref(), Some("res://scenes/bench.tscn"));
    assert_eq!(p.seed, Some(123));
    assert_eq!(p.budgets.as_ref().unwrap().frame_ms_p95, Some(16.6));

    fs::write(
        d.path().join("godot-bridge.json"),
        r#"{"profile": {"budgets": {"unknown_budget": 1}}}"#,
    )
    .unwrap();
    assert!(load(d.path()).unwrap_err().contains("unknown_budget"));
}
