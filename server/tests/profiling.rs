use godot_bridge_mcp::profiling::{
    build_profile_report, classify_bottleneck, compute_memory_stats, compute_series_stats,
    profile_argv, run_profile, Bottleneck, MemoryStats, ProfileEnvironment, ProfileMetrics,
    ProfileMode, ProfileParams, SeriesStats,
};
use godot_bridge_mcp::testing::config::{compile_gates, Config, ProfileBudgetsCfg};
use godot_bridge_mcp::testing::{Env, ProcOutcome};
use serde_json::json;
use std::path::{Path, PathBuf};

fn env_base(renderer: &str, software: bool, refresh: Option<f64>) -> ProfileEnvironment {
    ProfileEnvironment {
        renderer: renderer.into(),
        video_adapter: if software {
            "llvmpipe".into()
        } else {
            "AMD Radeon".into()
        },
        software_renderer: software,
        refresh_rate_hz: refresh,
        vsync: false,
        unbounded: true,
        seed: 42,
        warmup_frames: 60,
        sample_frames: 180,
        sample_duration_ms: Some(1500),
    }
}

fn s(v: f64) -> SeriesStats {
    SeriesStats {
        mean: v,
        p95: v,
        p99: v,
        max: v,
    }
}

fn metrics_base(frame: f64, proc_ms: f64, phys_ms: f64, r_cpu: Option<f64>, r_gpu: Option<f64>) -> ProfileMetrics {
    ProfileMetrics {
        frame_ms: s(frame),
        process_ms: Some(s(proc_ms)),
        physics_ms: Some(s(phys_ms)),
        render_cpu_ms: r_cpu.map(s),
        render_gpu_ms: r_gpu.map(s),
        draw_calls: Some(s(100.0)),
        primitives: Some(s(5000.0)),
        memory_static_mb: MemoryStats {
            start: 50.0,
            end: 50.5,
            delta: 0.5,
        },
        vram_mb: Some(s(120.0)),
        nodes: s(200.0),
    }
}

#[test]
fn stats_and_memory_computation() {
    let vals: Vec<f64> = (1..=100).map(|i| i as f64).collect();
    let st = compute_series_stats(&vals).unwrap();
    assert_eq!(st.mean, 50.5);
    assert_eq!(st.p95, 95.0);
    assert_eq!(st.p99, 99.0);
    assert_eq!(st.max, 100.0);
    assert!(compute_series_stats(&[]).is_none());

    let mem = compute_memory_stats(&[40.0, 41.2, 42.5]);
    assert_eq!(mem.start, 40.0);
    assert_eq!(mem.end, 42.5);
    assert_eq!(mem.delta, 2.5);
}

#[test]
fn bottleneck_classification_cases() {
    // Headless -> inconclusive_headless
    let d = classify_bottleneck(
        &env_base("headless", false, None),
        &metrics_base(2.0, 1.5, 0.2, None, None),
    );
    assert_eq!(d.bottleneck, Bottleneck::InconclusiveHeadless);

    // Software renderer -> inconclusive_software_gpu
    let d = classify_bottleneck(
        &env_base("gl_compatibility", true, Some(60.0)),
        &metrics_base(25.0, 2.0, 1.0, Some(20.0), None),
    );
    assert_eq!(d.bottleneck, Bottleneck::InconclusiveSoftwareGpu);

    // VSync / compositor capped (pinned at 16.67ms @ 60Hz while CPU & GPU are low)
    let d = classify_bottleneck(
        &env_base("forward_plus", false, Some(60.0)),
        &metrics_base(16.65, 2.5, 0.5, Some(1.0), Some(3.0)),
    );
    assert_eq!(d.bottleneck, Bottleneck::VsyncOrCompositorCapped);

    // CPU script bound (even with render_gpu_ms = None, e.g. OpenGL3)
    let d = classify_bottleneck(
        &env_base("gl_compatibility", false, Some(60.0)),
        &metrics_base(22.0, 16.0, 1.5, Some(2.0), None),
    );
    assert_eq!(d.bottleneck, Bottleneck::CpuScript);

    // CPU physics bound
    let d = classify_bottleneck(
        &env_base("forward_plus", false, Some(60.0)),
        &metrics_base(20.0, 3.0, 11.0, Some(2.0), Some(3.0)),
    );
    assert_eq!(d.bottleneck, Bottleneck::CpuPhysics);

    // GPU render bound
    let d = classify_bottleneck(
        &env_base("forward_plus", false, Some(60.0)),
        &metrics_base(24.0, 3.0, 1.0, Some(2.0), Some(18.0)),
    );
    assert_eq!(d.bottleneck, Bottleneck::GpuRender);
}

#[test]
fn report_gates_without_and_with_budgets() {
    let raw = json!({
        "ok": true,
        "scene": "res://main.tscn",
        "environment": {
            "renderer": "gl_compatibility",
            "video_adapter": "AMD Radeon",
            "software_renderer": false,
            "refresh_rate_hz": 60.0,
            "vsync": false,
            "unbounded": true,
            "seed": 42,
            "warmup_frames": 10,
            "sample_frames": 4
        },
        "samples": {
            "frame_ms": [10.0, 12.0, 14.0, 20.0],
            "process_ms": [7.0, 8.0, 10.0, 15.0],
            "physics_ms": [1.0, 1.0, 1.0, 1.0],
            "render_cpu_ms": [1.0, 1.0, 1.0, 1.0],
            "render_gpu_ms": null,
            "draw_calls": [100.0, 110.0, 120.0, 130.0],
            "primitives": [1000.0, 1000.0, 1000.0, 1000.0],
            "memory_static_mb": [50.0, 50.2, 50.4, 50.5],
            "vram_mb": [80.0, 80.0, 80.0, 80.0],
            "nodes": [10.0, 10.0, 10.0, 10.0]
        },
        "leaks": {
            "orphan_nodes_start": 0,
            "orphan_nodes_end": 0,
            "orphan_nodes_after_teardown": 0
        },
        "logs": { "errors": [], "warnings": [] }
    });

    let cfg: Config =
        serde_json::from_str(r#"{"gates":{"ignore_error_patterns":["ALSA lib"]}}"#).unwrap();
    let gates = compile_gates(None, Some(&cfg)).unwrap();

    // Clean run without budgets -> ok=true, render_gpu_ms stays None
    let outcome_noise = ProcOutcome {
        exit_code: Some(0),
        diagnostic_lines: vec!["ERROR: ALSA lib unable to open slave".into()],
        ..Default::default()
    };
    let rep = build_profile_report(
        ProfileMode::Isolated,
        &raw,
        Some(&outcome_noise),
        250,
        &gates,
        None,
    );
    assert!(rep.ok, "{rep:?}");
    assert!(rep.metrics.as_ref().unwrap().render_gpu_ms.is_none());

    // Shutdown leak fails even without budgets
    let outcome_leak = ProcOutcome {
        exit_code: Some(0),
        diagnostic_lines: vec!["WARNING: ObjectDB instances leaked at exit.".into()],
        ..Default::default()
    };
    let rep_leak = build_profile_report(
        ProfileMode::Isolated,
        &raw,
        Some(&outcome_leak),
        250,
        &gates,
        None,
    );
    assert!(!rep_leak.ok);
    assert_eq!(rep_leak.leaks.as_ref().unwrap().shutdown_leaks.len(), 1);

    // Orphan node after teardown fails even without budgets
    let mut raw_orphan = raw.clone();
    raw_orphan["leaks"]["orphan_nodes_after_teardown"] = json!(2);
    let rep_orphan = build_profile_report(
        ProfileMode::Isolated,
        &raw_orphan,
        None,
        250,
        &gates,
        None,
    );
    assert!(!rep_orphan.ok);
    assert_eq!(
        rep_orphan.budget_violations[0].metric,
        "leaks.orphan_nodes_after_teardown"
    );

    // Explicit budget violation fails cleanly
    let budgets = ProfileBudgetsCfg {
        frame_ms_p95: Some(16.6),
        ..Default::default()
    };
    let rep_budget = build_profile_report(
        ProfileMode::Isolated,
        &raw,
        None,
        250,
        &gates,
        Some(&budgets),
    );
    assert!(!rep_budget.ok);
    assert_eq!(
        rep_budget.budget_violations[0].metric,
        "frame_ms.p95"
    );

    // Short run (< 1000ms) with stale 101ms TIME_PROCESS must drop process_ms/physics_ms
    // and classify as InconclusiveShortRun instead of CpuScript.
    let raw_short = json!({
        "ok": true,
        "scene": "res://main.tscn",
        "environment": {
            "renderer": "forward_plus",
            "video_adapter": "AMD Radeon",
            "software_renderer": false,
            "refresh_rate_hz": 60.0,
            "vsync": false,
            "unbounded": true,
            "seed": 42,
            "warmup_frames": 10,
            "sample_frames": 30,
            "sample_duration_ms": 400
        },
        "samples": {
            "frame_ms": [10.0, 12.0, 15.0],
            "process_ms": [101.0, 101.0, 101.0],
            "physics_ms": [5.0, 5.0, 5.0],
            "render_cpu_ms": [1.0, 1.0, 1.0],
            "render_gpu_ms": [2.0, 2.0, 2.0],
            "draw_calls": [100.0, 100.0, 100.0],
            "primitives": [1000.0, 1000.0, 1000.0],
            "memory_static_mb": [50.0, 50.0, 50.0],
            "vram_mb": [80.0, 80.0, 80.0],
            "nodes": [10.0, 10.0, 10.0]
        },
        "leaks": {
            "orphan_nodes_start": 0,
            "orphan_nodes_end": 0,
            "orphan_nodes_after_teardown": 0
        },
        "logs": { "errors": [], "warnings": [] }
    });
    let rep_short = build_profile_report(
        ProfileMode::Isolated,
        &raw_short,
        None,
        500,
        &gates,
        None,
    );
    let m_short = rep_short.metrics.as_ref().unwrap();
    assert!(m_short.process_ms.is_none());
    assert!(m_short.physics_ms.is_none());
    assert_eq!(
        rep_short.diagnosis.as_ref().unwrap().bottleneck,
        Bottleneck::InconclusiveShortRun
    );

    // Even without sample_duration_ms, constant stale process_ms > 1.5x frame_ms.max is dropped.
    let mut raw_stale = raw_short.clone();
    raw_stale["environment"].as_object_mut().unwrap().remove("sample_duration_ms");
    let rep_stale = build_profile_report(
        ProfileMode::Isolated,
        &raw_stale,
        None,
        500,
        &gates,
        None,
    );
    assert!(rep_stale.metrics.as_ref().unwrap().process_ms.is_none());
    assert_eq!(
        rep_stale.diagnosis.as_ref().unwrap().bottleneck,
        Bottleneck::InconclusiveShortRun
    );
}

#[test]
fn profile_argv_shape() {
    let a = profile_argv(
        "godot",
        Path::new("/ws/game"),
        false,
        &[],
        &[],
        Path::new("/tmp/m.json"),
    );
    assert!(a.contains(&"--headless".to_string()));
    assert!(a.contains(&"res://addons/godot_bridge/profiling/collector.tscn".to_string()));
}

#[tokio::test]
#[ignore = "requires godot on PATH"]
async fn run_profile_real_godot_smoke_isolated() {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../tests/fixtures");
    let xdg = tempfile::tempdir().unwrap();
    let mut env = Env::from_process();
    env.vars.insert(
        "XDG_DATA_HOME".into(),
        xdg.path().to_string_lossy().into_owned(),
    );
    let params = ProfileParams {
        mode: Some(ProfileMode::Isolated),
        scene: Some("res://main.tscn".into()),
        smoke_only: true,
        warmup_frames: Some(5),
        sample_frames: Some(15),
        project: Some(fixture),
        ..Default::default()
    };
    let rep = run_profile(&params, &env, None, None).await.unwrap();
    assert!(rep.ok, "{rep:?}");
    assert_eq!(rep.mode, ProfileMode::Isolated);
    assert_eq!(rep.logs.errors, 0);
    let env = rep.environment.as_ref().unwrap();
    assert_eq!(env.renderer, "headless");
    assert_eq!(env.sample_frames, 15);
    let m = rep.metrics.as_ref().unwrap();
    assert!(m.render_gpu_ms.is_none());
    assert!(m.draw_calls.is_none());
    let l = rep.leaks.as_ref().unwrap();
    assert_eq!(l.orphan_nodes_after_teardown, Some(0));
    assert!(l.shutdown_leaks.is_empty());
    assert_eq!(
        rep.diagnosis.as_ref().unwrap().bottleneck,
        Bottleneck::InconclusiveHeadless
    );
}
