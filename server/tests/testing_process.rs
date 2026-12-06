#![cfg(unix)]

use godot_bridge_mcp::testing::process::run_with_timeout;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

fn sh(script: &str) -> Vec<String> {
    vec!["sh".into(), "-c".into(), script.into()]
}

fn alive_now(pattern: &str) -> bool {
    // Zombies (state Z) are already dead; they only await reaping by init.
    let out = Command::new("ps")
        .args(["-eo", "stat=,args="])
        .output()
        .expect("ps");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .any(|l| !l.trim_start().starts_with('Z') && l.contains(pattern))
}

/// Polls briefly: killed orphans may linger as zombies until init reaps them.
async fn gone(pattern: &str) -> bool {
    for _ in 0..50 {
        if !alive_now(pattern) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

#[tokio::test]
async fn timeout_kills_whole_tree() {
    let start = Instant::now();
    let out = run_with_timeout(
        &sh("sleep 311 & sleep 311"),
        Path::new("."),
        &[],
        &[],
        Duration::from_millis(500),
    )
    .await
    .unwrap();
    assert!(start.elapsed() < Duration::from_secs(2));
    assert!(out.timed_out);
    assert_eq!(out.exit_code, None);
    assert!(gone("sleep 311").await);
}

#[tokio::test]
async fn keeps_last_200_lines() {
    let out = run_with_timeout(
        &sh("i=1; while [ $i -le 1000 ]; do echo line$i; i=$((i+1)); done"),
        Path::new("."),
        &[],
        &[],
        Duration::from_secs(10),
    )
    .await
    .unwrap();
    assert!(!out.timed_out);
    assert_eq!(out.exit_code, Some(0));
    assert_eq!(out.output_tail.len(), 200);
    assert_eq!(out.output_tail[0], "line801");
    assert_eq!(out.output_tail[199], "line1000");
}

#[tokio::test]
async fn captures_stderr_and_exit_code() {
    let out = run_with_timeout(
        &sh("echo err >&2; exit 3"),
        Path::new("."),
        &[],
        &[],
        Duration::from_secs(10),
    )
    .await
    .unwrap();
    assert_eq!(out.exit_code, Some(3));
    assert_eq!(out.output_tail, vec!["err".to_string()]);
}

#[tokio::test]
async fn dropped_future_kills_group() {
    let argv = sh("sleep 312 & sleep 312");
    let fut = run_with_timeout(&argv, Path::new("."), &[], &[], Duration::from_secs(60));
    let _ = tokio::time::timeout(Duration::from_millis(500), fut).await;
    assert!(gone("sleep 312").await);
}

#[tokio::test]
async fn env_set_and_unset() {
    std::env::set_var("GB_PROC_TEST_VAR", "parent");
    let out = run_with_timeout(
        &sh("echo \"v=${GB_PROC_TEST_VAR-unset} w=$GB_PROC_OTHER\""),
        Path::new("."),
        &[("GB_PROC_OTHER".into(), "x".into())],
        &["GB_PROC_TEST_VAR".into()],
        Duration::from_secs(10),
    )
    .await
    .unwrap();
    assert_eq!(out.output_tail, vec!["v=unset w=x".to_string()]);
}

#[tokio::test]
async fn spawn_error_is_io_error() {
    let r = run_with_timeout(
        &["/nonexistent/binary".into()],
        Path::new("."),
        &[],
        &[],
        Duration::from_secs(1),
    )
    .await;
    assert!(r.is_err());
}

#[tokio::test]
async fn captures_diagnostic_lines_even_before_200_line_tail() {
    let script = "\
echo 'SCRIPT ERROR: early failure' >&2; \
echo '   at: foo (res://a.gd:10)' >&2; \
i=1; while [ $i -le 300 ]; do echo \"noise $i\"; i=$((i+1)); done; \
echo 'WARNING: ObjectDB instances leaked at exit.' >&2";
    let out = run_with_timeout(&sh(script), Path::new("."), &[], &[], Duration::from_secs(10))
        .await
        .unwrap();
    assert_eq!(out.output_tail.len(), 200);
    assert!(!out.output_tail.iter().any(|l| l.contains("early failure")));
    assert_eq!(
        out.diagnostic_lines,
        vec![
            "SCRIPT ERROR: early failure".to_string(),
            "   at: foo (res://a.gd:10)".to_string(),
            "WARNING: ObjectDB instances leaked at exit.".to_string(),
        ]
    );
}
