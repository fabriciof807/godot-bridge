//! Performance profiling and controlled smoke-run verification (`godot_profile` MCP tool +
//! `godot-bridge-mcp profile` CLI), supporting both `isolated` and `live` modes.

use crate::checking::resources::build_uid_index;
use crate::testing::config::{self, CompiledGates, ProfileBudgetsCfg};
use crate::testing::godot::{display_precheck, Mode as GodotMode};
use crate::testing::process::run_with_timeout;
use crate::testing::report::normalize_engine_error;
use crate::testing::{EditorInfo, Env, ProcOutcome};
use crate::ws_client::WsClient;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

const COLLECTOR_SCENE: &str = "res://addons/godot_bridge/profiling/collector.tscn";
const DEFAULT_TIMEOUT_MS: u64 = 60_000;
const DEFAULT_SEED: u64 = 42;
const DEFAULT_WARMUP_FRAMES: u32 = 60;
const DEFAULT_SAMPLE_FRAMES: u32 = 180;
const SMOKE_WARMUP_FRAMES: u32 = 10;
const SMOKE_SAMPLE_FRAMES: u32 = 30;
const MAX_ERROR_SAMPLES: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ProfileMode {
    Isolated,
    Live,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileParams {
    pub mode: Option<ProfileMode>,
    pub scene: Option<String>,
    pub smoke_only: bool,
    pub render: Option<bool>,
    pub unbounded: Option<bool>,
    pub seed: Option<u64>,
    pub warmup_frames: Option<u32>,
    pub sample_frames: Option<u32>,
    pub timeout_ms: Option<u64>,
    pub strict_warnings: Option<bool>,
    pub project: Option<PathBuf>,
}

const KNOWN_KEYS: [&str; 11] = [
    "mode",
    "scene",
    "smoke_only",
    "render",
    "unbounded",
    "seed",
    "warmup_frames",
    "sample_frames",
    "timeout_ms",
    "strict_warnings",
    "project",
];

impl ProfileParams {
    pub fn from_json(v: &Value) -> Result<Self, String> {
        let obj = v
            .as_object()
            .ok_or_else(|| "arguments must be an object".to_string())?;
        if let Some(k) = obj.keys().find(|k| !KNOWN_KEYS.contains(&k.as_str())) {
            return Err(format!("unknown parameter `{k}`"));
        }
        let mode = match obj.get("mode") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) => match s.as_str() {
                "isolated" => Some(ProfileMode::Isolated),
                "live" => Some(ProfileMode::Live),
                other => {
                    return Err(format!(
                        "invalid `mode` `{other}` (expected isolated|live)"
                    ))
                }
            },
            Some(_) => return Err("`mode` must be a string".into()),
        };
        let opt_str = |k: &str| -> Result<Option<String>, String> {
            match obj.get(k) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(s)) => Ok(Some(s.clone())),
                Some(_) => Err(format!("`{k}` must be a string")),
            }
        };
        let opt_bool = |k: &str| -> Result<Option<bool>, String> {
            match obj.get(k) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::Bool(b)) => Ok(Some(*b)),
                Some(_) => Err(format!("`{k}` must be a boolean")),
            }
        };
        let opt_u32 = |k: &str, min: u32| -> Result<Option<u32>, String> {
            match obj.get(k) {
                None | Some(Value::Null) => Ok(None),
                Some(n) => match n.as_u64() {
                    Some(v) if v >= min as u64 && v <= u32::MAX as u64 => Ok(Some(v as u32)),
                    _ => Err(format!("`{k}` must be an integer >= {min}")),
                },
            }
        };
        let seed = match obj.get("seed") {
            None | Some(Value::Null) => None,
            Some(n) => match n.as_u64() {
                Some(v) => Some(v),
                None => return Err("`seed` must be a non-negative integer".into()),
            },
        };
        let timeout_ms = match obj.get("timeout_ms") {
            None | Some(Value::Null) => None,
            Some(n) => match n.as_u64() {
                Some(v) if v >= 1000 => Some(v),
                _ => return Err("`timeout_ms` must be an integer >= 1000".into()),
            },
        };
        Ok(ProfileParams {
            mode,
            scene: opt_str("scene")?,
            smoke_only: opt_bool("smoke_only")?.unwrap_or(false),
            render: opt_bool("render")?,
            unbounded: opt_bool("unbounded")?,
            seed,
            warmup_frames: opt_u32("warmup_frames", 0)?,
            sample_frames: opt_u32("sample_frames", 1)?,
            timeout_ms,
            strict_warnings: opt_bool("strict_warnings")?,
            project: opt_str("project")?.map(PathBuf::from),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SeriesStats {
    pub mean: f64,
    pub p95: f64,
    pub p99: f64,
    pub max: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MemoryStats {
    pub start: f64,
    pub end: f64,
    pub delta: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProfileEnvironment {
    pub renderer: String,
    pub video_adapter: String,
    pub software_renderer: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub refresh_rate_hz: Option<f64>,
    pub vsync: bool,
    pub unbounded: bool,
    pub seed: u64,
    pub warmup_frames: u32,
    pub sample_frames: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sample_duration_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProfileMetrics {
    pub frame_ms: SeriesStats,
    pub process_ms: Option<SeriesStats>,
    pub physics_ms: Option<SeriesStats>,
    pub render_cpu_ms: Option<SeriesStats>,
    pub render_gpu_ms: Option<SeriesStats>,
    pub draw_calls: Option<SeriesStats>,
    pub primitives: Option<SeriesStats>,
    pub memory_static_mb: MemoryStats,
    pub vram_mb: Option<SeriesStats>,
    pub nodes: SeriesStats,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProfileLeaks {
    pub orphan_nodes_start: u64,
    pub orphan_nodes_end: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orphan_nodes_after_teardown: Option<u64>,
    pub shutdown_leaks: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProfileLogs {
    pub errors: u32,
    pub warnings: u32,
    pub critical_warnings: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub error_samples: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warning_samples: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Bottleneck {
    CpuScript,
    CpuPhysics,
    RenderCpu,
    GpuRender,
    VsyncOrCompositorCapped,
    Balanced,
    InconclusiveHeadless,
    InconclusiveSoftwareGpu,
    InconclusiveShortRun,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProfileDiagnosis {
    pub bottleneck: Bottleneck,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BudgetViolation {
    pub metric: String,
    pub budget: f64,
    pub actual: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ProfileReport {
    pub ok: bool,
    pub mode: ProfileMode,
    pub scene: String,
    pub duration_ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub environment: Option<ProfileEnvironment>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metrics: Option<ProfileMetrics>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leaks: Option<ProfileLeaks>,
    pub logs: ProfileLogs,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub diagnosis: Option<ProfileDiagnosis>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub budget_violations: Vec<BudgetViolation>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

pub fn compute_series_stats(values: &[f64]) -> Option<SeriesStats> {
    if values.is_empty() {
        return None;
    }
    let mut sorted: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if sorted.is_empty() {
        return None;
    }
    sorted.sort_by(|a, b| a.total_cmp(b));
    let n = sorted.len();
    let sum: f64 = sorted.iter().sum();
    let mean = sum / (n as f64);
    let pct = |p: f64| -> f64 {
        let idx = ((n as f64 - 1.0) * p).round() as usize;
        sorted[idx.min(n - 1)]
    };
    Some(SeriesStats {
        mean: round2(mean),
        p95: round2(pct(0.95)),
        p99: round2(pct(0.99)),
        max: round2(sorted[n - 1]),
    })
}

pub fn compute_memory_stats(values: &[f64]) -> MemoryStats {
    let finite: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if finite.is_empty() {
        return MemoryStats {
            start: 0.0,
            end: 0.0,
            delta: 0.0,
        };
    }
    let start = finite[0];
    let end = *finite.last().unwrap();
    MemoryStats {
        start: round2(start),
        end: round2(end),
        delta: round2(end - start),
    }
}

fn fmt_opt_ms(s: Option<&SeriesStats>) -> String {
    match s {
        Some(v) => format!("{}ms", v.p95),
        None => "n/a".to_string(),
    }
}

/// Classifies the dominant bottleneck from aggregated metrics and environment metadata.
pub fn classify_bottleneck(env: &ProfileEnvironment, m: &ProfileMetrics) -> ProfileDiagnosis {
    if env.renderer == "headless" {
        return ProfileDiagnosis {
            bottleneck: Bottleneck::InconclusiveHeadless,
            summary: format!(
                "headless mode: CPU process p95={}, physics p95={} (GPU/render metrics unavailable)",
                fmt_opt_ms(m.process_ms.as_ref()),
                fmt_opt_ms(m.physics_ms.as_ref())
            ),
        };
    }
    if env.software_renderer {
        return ProfileDiagnosis {
            bottleneck: Bottleneck::InconclusiveSoftwareGpu,
            summary: format!(
                "software renderer ({}): draw_calls p95={}, CPU process p95={} (GPU timing not representative)",
                env.video_adapter,
                m.draw_calls.as_ref().map_or(0.0, |d| d.p95),
                fmt_opt_ms(m.process_ms.as_ref())
            ),
        };
    }

    let (Some(proc_stats), Some(phys_stats)) = (m.process_ms.as_ref(), m.physics_ms.as_ref()) else {
        return ProfileDiagnosis {
            bottleneck: Bottleneck::InconclusiveShortRun,
            summary: format!(
                "sample window too short ({}ms) or stale CPU monitor: Godot TIME_PROCESS/TIME_PHYSICS_PROCESS update once per second",
                env.sample_duration_ms.unwrap_or(0)
            ),
        };
    };
    if env.sample_duration_ms.is_some_and(|d| d < 1000) {
        return ProfileDiagnosis {
            bottleneck: Bottleneck::InconclusiveShortRun,
            summary: format!(
                "sample window ({}ms < 1000ms) too short for reliable 1s CPU monitors",
                env.sample_duration_ms.unwrap_or(0)
            ),
        };
    }

    let frame_mean = m.frame_ms.mean.max(0.01);
    let frame_p95 = m.frame_ms.p95.max(0.01);
    let render_cpu_p95 = m.render_cpu_ms.as_ref().map_or(0.0, |r| r.p95);
    let render_gpu_p95 = m.render_gpu_ms.as_ref().map(|r| r.p95);
    let cpu_total_p95 = proc_stats.p95 + phys_stats.p95 + render_cpu_p95;

    // Detect VSync / compositor pacing cap when frame_ms stays pinned to refresh interval
    // while measured CPU and GPU work are both well below the frame duration.
    let target_hz = env.refresh_rate_hz.filter(|&hz| hz > 0.0).unwrap_or(60.0);
    let refresh_ms = 1000.0 / target_hz;
    let near_refresh = (frame_mean - refresh_ms).abs() / refresh_ms <= 0.10;
    let gpu_low = render_gpu_p95.is_none_or(|g| g < 0.70 * frame_mean);
    if near_refresh && cpu_total_p95 < 0.70 * frame_mean && gpu_low {
        return ProfileDiagnosis {
            bottleneck: Bottleneck::VsyncOrCompositorCapped,
            summary: format!(
                "frame_ms mean ({}ms) is pinned near {:.1}Hz refresh ({:.2}ms) while CPU ({:.2}ms) and GPU are low",
                m.frame_ms.mean, target_hz, refresh_ms, cpu_total_p95
            ),
        };
    }

    if let Some(gpu_p95) = render_gpu_p95 {
        if gpu_p95 >= 0.50 * frame_p95 && gpu_p95 > proc_stats.p95 {
            return ProfileDiagnosis {
                bottleneck: Bottleneck::GpuRender,
                summary: format!(
                    "p95 frame_ms ({}ms) dominated by GPU render ({}ms)",
                    m.frame_ms.p95, gpu_p95
                ),
            };
        }
    }

    if proc_stats.p95 >= 0.50 * frame_p95 && proc_stats.p95 >= phys_stats.p95 {
        return ProfileDiagnosis {
            bottleneck: Bottleneck::CpuScript,
            summary: format!(
                "p95 frame_ms ({}ms) dominated by TIME_PROCESS ({}ms)",
                m.frame_ms.p95, proc_stats.p95
            ),
        };
    }

    if phys_stats.p95 >= 0.40 * frame_p95 {
        return ProfileDiagnosis {
            bottleneck: Bottleneck::CpuPhysics,
            summary: format!(
                "p95 frame_ms ({}ms) dominated by TIME_PHYSICS_PROCESS ({}ms)",
                m.frame_ms.p95, phys_stats.p95
            ),
        };
    }

    if render_cpu_p95 >= 0.40 * frame_p95 {
        return ProfileDiagnosis {
            bottleneck: Bottleneck::RenderCpu,
            summary: format!(
                "p95 frame_ms ({}ms) dominated by render CPU submission ({}ms)",
                m.frame_ms.p95, render_cpu_p95
            ),
        };
    }

    ProfileDiagnosis {
        bottleneck: Bottleneck::Balanced,
        summary: format!(
            "balanced frame_ms p95={}ms (process={}ms, physics={}ms, render_cpu={}ms)",
            m.frame_ms.p95, proc_stats.p95, phys_stats.p95, render_cpu_p95
        ),
    }
}

fn evaluate_budgets(
    budgets: Option<&ProfileBudgetsCfg>,
    gates: &CompiledGates,
    metrics: &ProfileMetrics,
    leaks: &ProfileLeaks,
) -> Vec<BudgetViolation> {
    let mut out = Vec::new();
    let mut check = |metric: &str, budget: Option<f64>, actual: Option<f64>| {
        if let (Some(b), Some(a)) = (budget, actual) {
            if a > b {
                out.push(BudgetViolation {
                    metric: metric.to_string(),
                    budget: b,
                    actual: a,
                });
            }
        }
    };

    if let Some(b) = budgets {
        check("frame_ms.p95", b.frame_ms_p95, Some(metrics.frame_ms.p95));
        check("frame_ms.p99", b.frame_ms_p99, Some(metrics.frame_ms.p99));
        check(
            "process_ms.p95",
            b.process_ms_p95,
            metrics.process_ms.as_ref().map(|x| x.p95),
        );
        check(
            "physics_ms.p95",
            b.physics_ms_p95,
            metrics.physics_ms.as_ref().map(|x| x.p95),
        );
        check(
            "draw_calls.p95",
            b.draw_calls_p95,
            metrics.draw_calls.as_ref().map(|d| d.p95),
        );
        check(
            "memory_static_mb.delta",
            b.memory_static_delta_mb,
            Some(metrics.memory_static_mb.delta),
        );
        check(
            "vram_mb.max",
            b.vram_max_mb,
            metrics.vram_mb.as_ref().map(|v| v.max),
        );
    }

    // Orphan node leak gate: enforced by default when `gates.check_orphans` is true,
    // or when `budgets.max_orphan_nodes` is explicitly set.
    let orphan_budget = budgets
        .and_then(|b| b.max_orphan_nodes)
        .or(if gates.check_orphans { Some(0) } else { None });
    if let Some(max_orphans) = orphan_budget {
        let (metric_name, actual) = match leaks.orphan_nodes_after_teardown {
            Some(after) => ("leaks.orphan_nodes_after_teardown", after),
            None => (
                "leaks.orphan_nodes_delta",
                leaks.orphan_nodes_end.saturating_sub(leaks.orphan_nodes_start),
            ),
        };
        if actual > max_orphans {
            out.push(BudgetViolation {
                metric: metric_name.to_string(),
                budget: max_orphans as f64,
                actual: actual as f64,
            });
        }
    }

    out
}

fn parse_f64_array(v: Option<&Value>) -> Option<Vec<f64>> {
    let arr = v?.as_array()?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        if let Some(f) = item.as_f64() {
            out.push(f);
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn scan_output_for_profile(
    outcome: Option<&ProcOutcome>,
    raw_errors: &[String],
    raw_warnings: &[String],
    gates: &CompiledGates,
) -> (ProfileLogs, Vec<String>) {
    let mut error_samples: Vec<String> = Vec::new();
    let mut warning_samples: Vec<String> = Vec::new();
    let mut shutdown_leaks: Vec<String> = Vec::new();
    let mut seen_errors: HashSet<String> = HashSet::new();
    let mut seen_warnings: HashSet<String> = HashSet::new();
    let mut total_warnings: u32 = 0;

    for e in raw_errors {
        let norm = normalize_engine_error(e);
        if seen_errors.insert(norm.clone()) {
            error_samples.push(norm);
        }
    }
    for w in raw_warnings {
        total_warnings += 1;
        let norm = normalize_engine_error(w);
        let triggered = gates.strict_warnings
            || gates
                .critical_warning_patterns
                .iter()
                .any(|re| re.is_match(w) || re.is_match(&norm));
        if triggered && seen_warnings.insert(norm.clone()) {
            warning_samples.push(norm);
        }
    }

    if let Some(o) = outcome {
        let lines = if !o.diagnostic_lines.is_empty() {
            &o.diagnostic_lines
        } else {
            &o.output_tail
        };
        for raw in lines {
            let t = raw.trim();
            if t.is_empty() || t.starts_with("at: ") {
                continue;
            }
            if t.contains("ObjectDB instances leaked")
                || t.contains("RID allocations")
                || t.contains("Orphan StringName")
                || t.contains("leaked at exit")
                || t.contains("Leaked instance:")
            {
                if gates.check_shutdown_leaks {
                    let norm = normalize_engine_error(t);
                    if !shutdown_leaks.contains(&norm) {
                        shutdown_leaks.push(norm);
                    }
                }
                continue;
            }
            if t.starts_with("SCRIPT ERROR:")
                || t.starts_with("USER ERROR:")
                || t.starts_with("Unhandled exception")
                || t.starts_with("Unhandled Exception")
                || (t.contains("Exception:") && (t.contains("System.") || t.contains("Godot.")))
            {
                let norm = normalize_engine_error(t);
                let already = seen_errors
                    .iter()
                    .any(|s| norm.contains(s.as_str()) || s.contains(norm.as_str()));
                if !already && seen_errors.insert(norm.clone()) {
                    error_samples.push(norm);
                }
                continue;
            }
            if t.starts_with("ERROR:") || t.starts_with("SHADER ERROR:") {
                let ignored = gates
                    .ignore_error_patterns
                    .iter()
                    .any(|re| re.is_match(t));
                if !ignored {
                    let norm = normalize_engine_error(t);
                    let already = seen_errors
                        .iter()
                        .any(|s| norm.contains(s.as_str()) || s.contains(norm.as_str()));
                    if !already && seen_errors.insert(norm.clone()) {
                        error_samples.push(norm);
                    }
                }
                continue;
            }
            if t.starts_with("WARNING:") || t.starts_with("USER WARNING:") {
                total_warnings += 1;
                let norm = normalize_engine_error(t);
                let triggered = gates.strict_warnings
                    || gates
                        .critical_warning_patterns
                        .iter()
                        .any(|re| re.is_match(t) || re.is_match(&norm));
                if triggered && seen_warnings.insert(norm.clone()) {
                    warning_samples.push(norm);
                }
            }
        }
    }

    let errors = error_samples.len() as u32;
    let critical_warnings = warning_samples.len() as u32;
    error_samples.truncate(MAX_ERROR_SAMPLES);
    warning_samples.truncate(MAX_ERROR_SAMPLES);

    (
        ProfileLogs {
            errors,
            warnings: total_warnings,
            critical_warnings,
            error_samples,
            warning_samples,
        },
        shutdown_leaks,
    )
}

fn cpu_monitors_are_stale(
    sample_duration_ms: Option<u64>,
    frame_ms: &SeriesStats,
    proc_vals: Option<&[f64]>,
) -> bool {
    if sample_duration_ms.is_some_and(|d| d < 1000) {
        return true;
    }
    if let Some(vals) = proc_vals {
        if !vals.is_empty() {
            let mut min_v = f64::INFINITY;
            let mut max_v = f64::NEG_INFINITY;
            let mut sum = 0.0;
            let mut count = 0usize;
            for &v in vals {
                if v.is_finite() {
                    if v < min_v {
                        min_v = v;
                    }
                    if v > max_v {
                        max_v = v;
                    }
                    sum += v;
                    count += 1;
                }
            }
            if count > 0 && (max_v - min_v) < 0.01 {
                let mean = sum / (count as f64);
                if frame_ms.max > 0.0 && mean > frame_ms.max * 1.5 {
                    return true;
                }
            }
        }
    }
    false
}

/// Builds a compact `ProfileReport` from the raw collector/probe JSON payload + optional process outcome.
pub fn build_profile_report(
    mode: ProfileMode,
    raw: &Value,
    outcome: Option<&ProcOutcome>,
    duration_ms: u64,
    gates: &CompiledGates,
    budgets: Option<&ProfileBudgetsCfg>,
) -> ProfileReport {
    let scene = raw
        .get("scene")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let raw_errors: Vec<String> = raw
        .pointer("/logs/errors")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let raw_warnings: Vec<String> = raw
        .pointer("/logs/warnings")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    let (logs, shutdown_leaks) = scan_output_for_profile(outcome, &raw_errors, &raw_warnings, gates);

    if raw.get("ok").and_then(Value::as_bool) != Some(true) {
        let err = raw
            .get("error")
            .and_then(Value::as_str)
            .unwrap_or("profiler collector failed")
            .to_string();
        return ProfileReport {
            ok: false,
            mode,
            scene,
            duration_ms,
            environment: None,
            metrics: None,
            leaks: None,
            logs,
            diagnosis: None,
            budget_violations: vec![],
            error: Some(err),
        };
    }

    let env_v = raw.get("environment").unwrap_or(&Value::Null);
    let environment = ProfileEnvironment {
        renderer: env_v
            .get("renderer")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string(),
        video_adapter: env_v
            .get("video_adapter")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        software_renderer: env_v
            .get("software_renderer")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        refresh_rate_hz: env_v.get("refresh_rate_hz").and_then(Value::as_f64),
        vsync: env_v.get("vsync").and_then(Value::as_bool).unwrap_or(false),
        unbounded: env_v
            .get("unbounded")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        seed: env_v.get("seed").and_then(Value::as_u64).unwrap_or(DEFAULT_SEED),
        warmup_frames: env_v
            .get("warmup_frames")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32,
        sample_frames: env_v
            .get("sample_frames")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32,
        sample_duration_ms: env_v.get("sample_duration_ms").and_then(Value::as_u64),
    };

    let s = raw.get("samples").unwrap_or(&Value::Null);
    let frame_ms = parse_f64_array(s.get("frame_ms"))
        .and_then(|v| compute_series_stats(&v))
        .unwrap_or(SeriesStats {
            mean: 0.0,
            p95: 0.0,
            p99: 0.0,
            max: 0.0,
        });
    let proc_raw = parse_f64_array(s.get("process_ms"));
    let phys_raw = parse_f64_array(s.get("physics_ms"));
    let stale_cpu = cpu_monitors_are_stale(
        environment.sample_duration_ms,
        &frame_ms,
        proc_raw.as_deref(),
    );
    let process_ms = if stale_cpu {
        None
    } else {
        proc_raw.and_then(|v| compute_series_stats(&v))
    };
    let physics_ms = if stale_cpu {
        None
    } else {
        phys_raw.and_then(|v| compute_series_stats(&v))
    };
    let render_cpu_ms =
        parse_f64_array(s.get("render_cpu_ms")).and_then(|v| compute_series_stats(&v));
    let render_gpu_ms =
        parse_f64_array(s.get("render_gpu_ms")).and_then(|v| compute_series_stats(&v));
    let draw_calls = parse_f64_array(s.get("draw_calls")).and_then(|v| compute_series_stats(&v));
    let primitives = parse_f64_array(s.get("primitives")).and_then(|v| compute_series_stats(&v));
    let memory_static_mb =
        compute_memory_stats(&parse_f64_array(s.get("memory_static_mb")).unwrap_or_default());
    let vram_mb = parse_f64_array(s.get("vram_mb")).and_then(|v| compute_series_stats(&v));
    let nodes = parse_f64_array(s.get("nodes"))
        .and_then(|v| compute_series_stats(&v))
        .unwrap_or(SeriesStats {
            mean: 0.0,
            p95: 0.0,
            p99: 0.0,
            max: 0.0,
        });

    let metrics = ProfileMetrics {
        frame_ms,
        process_ms,
        physics_ms,
        render_cpu_ms,
        render_gpu_ms,
        draw_calls,
        primitives,
        memory_static_mb,
        vram_mb,
        nodes,
    };

    let l = raw.get("leaks").unwrap_or(&Value::Null);
    let leaks = ProfileLeaks {
        orphan_nodes_start: l
            .get("orphan_nodes_start")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        orphan_nodes_end: l
            .get("orphan_nodes_end")
            .and_then(Value::as_u64)
            .unwrap_or(0),
        orphan_nodes_after_teardown: l.get("orphan_nodes_after_teardown").and_then(Value::as_u64),
        shutdown_leaks,
    };

    let diagnosis = classify_bottleneck(&environment, &metrics);
    let budget_violations = evaluate_budgets(budgets, gates, &metrics, &leaks);
    let ok = logs.errors == 0
        && logs.critical_warnings == 0
        && leaks.shutdown_leaks.is_empty()
        && budget_violations.is_empty();

    ProfileReport {
        ok,
        mode,
        scene,
        duration_ms,
        environment: Some(environment),
        metrics: Some(metrics),
        leaks: Some(leaks),
        logs,
        diagnosis: Some(diagnosis),
        budget_violations,
        error: None,
    }
}

/// Resolves `application/run/main_scene` from `project.godot` (including `uid://` lookup).
pub fn resolve_main_scene(project_dir: &Path) -> Option<String> {
    let text = fs::read_to_string(project_dir.join("project.godot")).ok()?;
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("run/main_scene=") {
            let val = rest.trim().trim_matches('"');
            if val.starts_with("res://") {
                return Some(val.to_string());
            }
            if val.starts_with("uid://") {
                let idx = build_uid_index(project_dir);
                if let Some(res) = idx.get(val) {
                    return Some(res.clone());
                }
                return Some(val.to_string());
            }
        }
    }
    None
}

struct TmpDir(PathBuf);

impl TmpDir {
    fn create(env: &Env) -> std::io::Result<Self> {
        static N: AtomicU64 = AtomicU64::new(0);
        let base = env
            .vars
            .get("TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = base.join(format!(
            "godot-bridge-profile-{}-{nanos}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir)?;
        Ok(TmpDir(dir))
    }
}

impl Drop for TmpDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn absolute_workspace(env: &Env, explicit: Option<&Path>) -> PathBuf {
    let ws = config::find_workspace_root(env, explicit);
    if ws.is_absolute() {
        ws
    } else {
        env.cwd.join(ws)
    }
}

pub fn profile_argv(
    exe: &str,
    project_dir: &Path,
    render: bool,
    prefix: &[String],
    godot_args: &[String],
    manifest: &Path,
) -> Vec<String> {
    let mut v: Vec<String> = prefix.to_vec();
    v.push(exe.to_string());
    v.push("--path".into());
    v.push(project_dir.to_string_lossy().into_owned());
    if render {
        v.push("--windowed".into());
        v.push("--resolution".into());
        v.push("640x360".into());
    } else {
        v.push("--headless".into());
    }
    v.extend(godot_args.iter().cloned());
    v.push(COLLECTOR_SCENE.into());
    v.push("--".into());
    v.push(format!("--gb-profile-manifest={}", manifest.to_string_lossy()));
    v
}

/// Runs `godot_profile` in either `isolated` (child process) or `live` (via `RuntimeProbe`) mode.
pub async fn run_profile(
    params: &ProfileParams,
    env: &Env,
    editor: Option<&EditorInfo>,
    ws_client: Option<&mut WsClient>,
) -> Result<ProfileReport, String> {
    let ws = absolute_workspace(env, params.project.as_deref());
    let cfg = config::load(&ws)?;
    let cfg = cfg.as_ref();
    let pcfg = cfg.and_then(|c| c.profile.as_ref());
    let gates = config::compile_gates(params.strict_warnings, cfg)?;
    let budgets = pcfg.and_then(|p| p.budgets.as_ref());

    let mode = params.mode.unwrap_or(ProfileMode::Isolated);
    let seed = params
        .seed
        .or_else(|| pcfg.and_then(|p| p.seed))
        .unwrap_or(DEFAULT_SEED);
    let warmup_frames = params
        .warmup_frames
        .or_else(|| {
            if params.smoke_only {
                None
            } else {
                pcfg.and_then(|p| p.warmup_frames)
            }
        })
        .unwrap_or(if params.smoke_only {
            SMOKE_WARMUP_FRAMES
        } else {
            DEFAULT_WARMUP_FRAMES
        });
    let sample_frames = params
        .sample_frames
        .or_else(|| {
            if params.smoke_only {
                None
            } else {
                pcfg.and_then(|p| p.sample_frames)
            }
        })
        .unwrap_or(if params.smoke_only {
            SMOKE_SAMPLE_FRAMES
        } else {
            DEFAULT_SAMPLE_FRAMES
        });
    let unbounded = params
        .unbounded
        .or_else(|| {
            if params.smoke_only {
                Some(false)
            } else {
                pcfg.and_then(|p| p.unbounded)
            }
        })
        .unwrap_or(!params.smoke_only);

    let min_warmup_ms: u64 = if params.smoke_only { 0 } else { 1100 };
    let min_sample_ms: u64 = if params.smoke_only { 0 } else { 1100 };

    if mode == ProfileMode::Live {
        let Some(ws_cli) = ws_client else {
            return Err("live profiling requires an active WebSocket connection to the Godot Editor".into());
        };
        let start = std::time::Instant::now();
        let raw = ws_cli
            .call(
                "runtime.profile",
                &json!({
                    "warmup_frames": warmup_frames,
                    "sample_frames": sample_frames,
                    "min_warmup_ms": min_warmup_ms,
                    "min_sample_ms": min_sample_ms,
                    "unbounded": unbounded,
                    "seed": seed,
                }),
            )
            .await
            .map_err(|e| format!("runtime.profile failed: {}", e.message))?;
        return Ok(build_profile_report(
            ProfileMode::Live,
            &raw,
            None,
            start.elapsed().as_millis() as u64,
            &gates,
            budgets,
        ));
    }

    // Isolated mode
    let project_dir = config::resolve_godot_project(&ws, cfg, editor)?.ok_or_else(|| {
        "no Godot project found (project.godot); set godot_project_dir in godot-bridge.json"
            .to_string()
    })?;
    let scene = params
        .scene
        .clone()
        .or_else(|| pcfg.and_then(|p| p.scene.clone()))
        .or_else(|| resolve_main_scene(&project_dir))
        .ok_or_else(|| {
            "no target scene specified: pass `scene`, set `profile.scene` in godot-bridge.json, or configure `application/run/main_scene` in project.godot"
                .to_string()
        })?;

    let render = params
        .render
        .or_else(|| pcfg.and_then(|p| p.render))
        .unwrap_or(false);
    let scene_cfg = cfg
        .and_then(|c| c.tests.as_ref())
        .and_then(|t| t.scene.as_ref());
    let prefix: Vec<String> = if render {
        pcfg.and_then(|p| p.render_command_prefix.clone())
            .or_else(|| scene_cfg.and_then(|s| s.render_command_prefix.clone()))
            .unwrap_or_default()
    } else {
        vec![]
    };
    let godot_args: Vec<String> = pcfg
        .and_then(|p| p.godot_args.clone())
        .or_else(|| scene_cfg.and_then(|s| s.godot_args.clone()))
        .unwrap_or_default();

    let godot_mode = if render {
        GodotMode::Render
    } else {
        GodotMode::Headless
    };
    if let Err(f) = display_precheck(godot_mode, &prefix, env) {
        return Ok(ProfileReport {
            ok: false,
            mode: ProfileMode::Isolated,
            scene,
            duration_ms: 0,
            environment: None,
            metrics: None,
            leaks: None,
            logs: ProfileLogs {
                errors: 1,
                warnings: 0,
                critical_warnings: 0,
                error_samples: vec![f.message.clone()],
                warning_samples: vec![],
            },
            diagnosis: None,
            budget_violations: vec![],
            error: Some(f.message),
        });
    }

    let Some(exe) = config::resolve_godot_executable(cfg, env, editor) else {
        let msg = "Godot executable not found: set godot_executable in godot-bridge.json, GODOT_BIN, or put `godot` in PATH".to_string();
        return Ok(ProfileReport {
            ok: false,
            mode: ProfileMode::Isolated,
            scene,
            duration_ms: 0,
            environment: None,
            metrics: None,
            leaks: None,
            logs: ProfileLogs {
                errors: 1,
                warnings: 0,
                critical_warnings: 0,
                error_samples: vec![msg.clone()],
                warning_samples: vec![],
            },
            diagnosis: None,
            budget_violations: vec![],
            error: Some(msg),
        });
    };

    let timeout_ms = params
        .timeout_ms
        .or_else(|| pcfg.and_then(|p| p.timeout_ms))
        .or_else(|| cfg.and_then(|c| c.timeout_ms))
        .unwrap_or(DEFAULT_TIMEOUT_MS);

    let tmp = TmpDir::create(env).map_err(|e| format!("cannot create temp dir: {e}"))?;
    let manifest_path = tmp.0.join("profile_manifest.json");
    let result_path = tmp.0.join("profile_result.json");
    let manifest = json!({
        "version": 1,
        "scene": scene,
        "result_path": result_path.to_string_lossy(),
        "warmup_frames": warmup_frames,
        "sample_frames": sample_frames,
        "min_warmup_ms": min_warmup_ms,
        "min_sample_ms": min_sample_ms,
        "unbounded": unbounded,
        "seed": seed,
    });
    fs::write(&manifest_path, manifest.to_string())
        .map_err(|e| format!("cannot write profile manifest: {e}"))?;

    let argv = profile_argv(
        &exe.to_string_lossy(),
        &project_dir,
        render,
        &prefix,
        &godot_args,
        &manifest_path,
    );
    let mut env_set: Vec<(String, String)> = Vec::new();
    if let Some(xdg) = env.vars.get("XDG_DATA_HOME") {
        env_set.push(("XDG_DATA_HOME".into(), xdg.clone()));
    }
    let outcome = run_with_timeout(&argv, &ws, &env_set, &[], Duration::from_millis(timeout_ms))
        .await
        .map_err(|e| format!("failed to start `{}`: {e}", exe.display()))?;

    if outcome.timed_out {
        return Ok(ProfileReport {
            ok: false,
            mode: ProfileMode::Isolated,
            scene,
            duration_ms: outcome.duration_ms,
            environment: None,
            metrics: None,
            leaks: None,
            logs: ProfileLogs {
                errors: 1,
                warnings: 0,
                critical_warnings: 0,
                error_samples: vec![format!("profile run timed out after {timeout_ms}ms")],
                warning_samples: vec![],
            },
            diagnosis: None,
            budget_violations: vec![],
            error: Some(format!("profile run timed out after {timeout_ms}ms")),
        });
    }

    let raw_text = fs::read_to_string(&result_path).unwrap_or_default();
    let raw: Value = serde_json::from_str(&raw_text).unwrap_or_else(|_| {
        json!({
            "ok": false,
            "scene": scene,
            "error": format!(
                "Godot exited without writing profile result (exit code {:?})",
                outcome.exit_code
            )
        })
    });

    Ok(build_profile_report(
        ProfileMode::Isolated,
        &raw,
        Some(&outcome),
        outcome.duration_ms,
        &gates,
        budgets,
    ))
}
