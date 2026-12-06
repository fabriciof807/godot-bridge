//! Opt-in integration test for the embedded GDScript runner (ticket 08).
//! Requires `godot` on PATH and an imported fixture project:
//! `godot --headless --path tests/fixtures --import`.

use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Command;

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures")
}

fn run_runner(tag: &str, extra: Value) -> Vec<Value> {
    let tmp = std::env::temp_dir().join(format!("gb_runner_{}_{}", tag, std::process::id()));
    std::fs::create_dir_all(&tmp).unwrap();
    let manifest = tmp.join("manifest.json");
    let events = tmp.join("events.ndjson");
    let mut m = json!({
        "version": 1,
        "suite": "gdscript",
        "mode": "headless",
        "events_path": events.to_str().unwrap(),
        "files": [
            "res://gb_tests/test_basic.gd",
            "res://gb_tests/test_parse_error.gd",
            "res://gb_tests/test_scene_cleanup.gd"
        ],
        "fail_fast": false,
        "include_logs": false
    });
    for (k, v) in extra.as_object().unwrap() {
        m[k] = v.clone();
    }
    std::fs::write(&manifest, m.to_string()).unwrap();
    let out = Command::new("godot")
        .arg("--headless")
        .arg("--path")
        .arg(fixture_dir())
        .arg("res://addons/godot_bridge/testing/runner.tscn")
        .arg("--")
        .arg(format!("--gb-manifest={}", manifest.display()))
        .output()
        .expect("godot must be on PATH");
    assert!(out.status.success(), "godot exited with {:?}", out.status);
    let text = std::fs::read_to_string(&events).expect("events file");
    let _ = std::fs::remove_dir_all(&tmp);
    text.lines()
        .map(|l| serde_json::from_str(l).expect("valid ndjson line"))
        .collect()
}

fn ends(evs: &[Value]) -> Vec<&Value> {
    evs.iter().filter(|e| e["ev"] == "test_end").collect()
}

fn find<'a>(evs: &'a [Value], name: &str) -> &'a Value {
    evs.iter()
        .find(|e| e["ev"] == "test_end" && e["id"].as_str().unwrap().ends_with(name))
        .unwrap_or_else(|| panic!("no test_end for {name}"))
}

#[test]
#[ignore]
fn runner_executes_fixture_and_emits_events() {
    let evs = run_runner("full", json!({}));
    assert_eq!(evs.first().unwrap()["ev"], "suite_start");
    assert_eq!(evs.first().unwrap()["discovered"], 9);
    assert_eq!(evs.first().unwrap()["matched"], 9);
    assert_eq!(evs.last().unwrap()["ev"], "suite_end");

    let fe: Vec<_> = evs.iter().filter(|e| e["ev"] == "file_error").collect();
    assert_eq!(fe.len(), 1);
    assert_eq!(fe[0]["file"], "res://gb_tests/test_parse_error.gd");
    assert_eq!(fe[0]["kind"], "compile_error");

    // Declaration order.
    let ids: Vec<String> = ends(&evs)
        .iter()
        .map(|e| {
            e["id"]
                .as_str()
                .unwrap()
                .rsplit("::")
                .next()
                .unwrap()
                .to_string()
        })
        .collect();
    assert_eq!(
        ids,
        [
            "test_pass",
            "test_eq_fails",
            "test_approx",
            "test_push_error",
            "test_null_access",
            "test_coroutine",
            "test_hooks_count",
            "test_a_leaves_leak",
            "test_b_leak_gone"
        ]
    );

    assert_eq!(find(&evs, "test_pass")["status"], "passed");
    let eqf = find(&evs, "test_eq_fails");
    assert_eq!(eqf["status"], "failed");
    assert_eq!(eqf["kind"], "assertion");
    assert_eq!(eqf["line"], 20);
    assert_eq!(eqf["file"], "res://gb_tests/test_basic.gd");
    assert_eq!(find(&evs, "test_approx")["status"], "passed");
    assert_eq!(find(&evs, "test_coroutine")["status"], "passed");
    assert_eq!(find(&evs, "test_hooks_count")["status"], "passed");

    // push_error is attributed to the test that emitted it, not the next one.
    let pe = find(&evs, "test_push_error");
    assert_eq!(pe["kind"], "engine_error");
    assert!(pe["message"].as_str().unwrap().contains("gb boom"));
    let na = find(&evs, "test_null_access");
    assert_eq!(na["kind"], "engine_error");
    assert!(na["message"].as_str().unwrap().contains("missing_prop"));
    assert!(na["engine_errors"].as_array().unwrap().len() == 1);

    // Children of the test node are freed between tests.
    assert_eq!(find(&evs, "test_a_leaves_leak")["status"], "failed");
    assert_eq!(find(&evs, "test_b_leak_gone")["status"], "passed");
}

#[test]
#[ignore]
fn runner_filter_and_fail_fast() {
    let evs = run_runner("filter", json!({"filter": "test_basic.gd::test_pass"}));
    assert_eq!(evs[0]["discovered"], 9);
    assert_eq!(evs[0]["matched"], 1);
    assert_eq!(ends(&evs).len(), 1);

    let evs = run_runner("ff", json!({"fail_fast": true}));
    let e = ends(&evs);
    assert_eq!(e.len(), 2); // test_pass, then test_eq_fails stops the run
    assert_eq!(e[1]["status"], "failed");
    assert_eq!(evs.last().unwrap()["ev"], "suite_end");
}

#[test]
#[ignore]
fn runner_detects_orphan_leak_and_ignores_queue_free() {
    let evs = run_runner(
        "orphan_on",
        json!({
            "files": ["res://gb_orphan/test_orphan_gate.gd"],
            "check_orphans": true
        }),
    );
    assert_eq!(find(&evs, "test_queue_free_is_not_orphan")["status"], "passed");
    let leak = find(&evs, "test_leaks_orphan_node");
    assert_eq!(leak["status"], "failed");
    assert_eq!(leak["kind"], "leak");
    assert_eq!(leak["orphan_nodes"], 1);

    let evs_off = run_runner(
        "orphan_off",
        json!({
            "files": ["res://gb_orphan/test_orphan_gate.gd"],
            "check_orphans": false
        }),
    );
    assert_eq!(find(&evs_off, "test_queue_free_is_not_orphan")["status"], "passed");
    assert_eq!(find(&evs_off, "test_leaks_orphan_node")["status"], "passed");
}
