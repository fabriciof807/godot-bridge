//! Shared result types and `finalize()`, which builds the final JSON report (spec §4).

use serde::ser::SerializeMap;
use serde::{Serialize, Serializer};
use std::path::Path;

const MAX_MESSAGE_CHARS: usize = 500;
const MAX_FAILURES: usize = 50;
const MAX_ENGINE_ERRORS: usize = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Suite {
    Dotnet,
    Gdscript,
    Scene,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuiteSel {
    All,
    One(Suite),
}

impl Serialize for SuiteSel {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            SuiteSel::All => s.serialize_str("all"),
            SuiteSel::One(suite) => suite.serialize(s),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SuiteStatus {
    Passed,
    Failed,
    Timeout,
    Crashed,
    NotDetected,
    NotRun,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureKind {
    Assertion,
    Exception,
    EngineError,
    CompileError,
    Leak,
    Warning,
    Timeout,
    Crash,
    NoTestsRun,
    NotDetected,
    Infra,
}

#[derive(Debug, Clone, Serialize)]
pub struct Failure {
    pub suite: Suite,
    pub kind: FailureKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub test: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub engine_errors: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub logs: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub stack: Vec<String>,
    /// (file/project, declaration order) used for deterministic ordering.
    #[serde(skip)]
    pub sort_key: (String, u32),
}

#[derive(Debug, Clone)]
pub struct SuiteResult {
    pub suite: Suite,
    pub status: SuiteStatus,
    pub passed: u32,
    pub failed: u32,
    pub skipped: u32,
    pub not_run: u32,
    pub duration_ms: u64,
    pub failures: Vec<Failure>,
    pub discovered: Option<u32>,
    pub matched: Option<u32>,
}

impl Serialize for SuiteResult {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let mut m = s.serialize_map(None)?;
        m.serialize_entry("name", &self.suite)?;
        m.serialize_entry("status", &self.status)?;
        if !matches!(self.status, SuiteStatus::NotDetected | SuiteStatus::NotRun) {
            m.serialize_entry("passed", &self.passed)?;
            m.serialize_entry("failed", &self.failed)?;
            if self.skipped > 0 {
                m.serialize_entry("skipped", &self.skipped)?;
            }
            if self.not_run > 0 {
                m.serialize_entry("not_run", &self.not_run)?;
            }
            m.serialize_entry("duration_ms", &self.duration_ms)?;
            if let Some(d) = self.discovered {
                m.serialize_entry("discovered", &d)?;
            }
            if let Some(d) = self.matched {
                m.serialize_entry("matched", &d)?;
            }
        }
        m.end()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Summary {
    pub total: u32,
    pub passed: u32,
    pub failed: u32,
    pub skipped: u32,
    pub not_run: u32,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RunReport {
    pub ok: bool,
    pub suite: SuiteSel,
    pub summary: Summary,
    pub suites: Vec<SuiteResult>,
    pub failures: Vec<Failure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub failures_truncated: Option<u32>,
}

fn truncate_chars(s: &mut String, max: usize) {
    if let Some((idx, _)) = s.char_indices().nth(max) {
        s.truncate(idx);
    }
}

/// Builds the final report: ordering, truncation, log stripping and the `ok` rule (§4).
pub fn finalize(
    sel: SuiteSel,
    filter: Option<&str>,
    include_logs: bool,
    mut results: Vec<SuiteResult>,
) -> RunReport {
    results.sort_by_key(|r| r.suite);

    let mut summary = Summary::default();
    for r in &results {
        summary.passed += r.passed;
        summary.failed += r.failed;
        summary.skipped += r.skipped;
        summary.not_run += r.not_run;
        summary.duration_ms += r.duration_ms;
    }
    summary.total = summary.passed + summary.failed + summary.skipped + summary.not_run;

    let mut failures: Vec<Failure> = results
        .iter_mut()
        .flat_map(|r| std::mem::take(&mut r.failures))
        .collect();

    if summary.total == 0 && failures.is_empty() {
        let suite = match sel {
            SuiteSel::One(s) => s,
            SuiteSel::All => results.first().map(|r| r.suite).unwrap_or(Suite::Dotnet),
        };
        let discovered = results
            .iter()
            .find(|r| r.suite == suite)
            .and_then(|r| r.discovered);
        let message = match (filter, discovered) {
            (Some(f), Some(d)) => format!("0 of {d} discovered tests matched filter '{f}'"),
            (Some(f), None) => format!("no tests matched filter '{f}'"),
            (None, Some(d)) => format!("0 tests ran ({d} discovered)"),
            (None, None) => "no tests were discovered".to_string(),
        };
        failures.push(Failure {
            suite,
            kind: FailureKind::NoTestsRun,
            test: None,
            message,
            file: None,
            line: None,
            engine_errors: vec![],
            logs: vec![],
            stack: vec![],
            sort_key: (String::new(), 0),
        });
    }

    failures.sort_by(|a, b| (a.suite, &a.sort_key).cmp(&(b.suite, &b.sort_key)));

    let ok = summary.failed == 0
        && summary.total > 0
        && !results
            .iter()
            .any(|r| matches!(r.status, SuiteStatus::Timeout | SuiteStatus::Crashed))
        && !failures.iter().any(|f| {
            matches!(
                f.kind,
                FailureKind::CompileError
                    | FailureKind::EngineError
                    | FailureKind::Leak
                    | FailureKind::Warning
                    | FailureKind::Infra
                    | FailureKind::Timeout
                    | FailureKind::Crash
                    | FailureKind::NoTestsRun
            )
        });

    let failures_truncated = if failures.len() > MAX_FAILURES {
        let n = (failures.len() - MAX_FAILURES) as u32;
        failures.truncate(MAX_FAILURES);
        Some(n)
    } else {
        None
    };

    for f in &mut failures {
        truncate_chars(&mut f.message, MAX_MESSAGE_CHARS);
        let mut seen = std::collections::HashSet::new();
        f.engine_errors.retain(|e| seen.insert(e.clone()));
        f.engine_errors.truncate(MAX_ENGINE_ERRORS);
        if !include_logs && !matches!(f.kind, FailureKind::Crash | FailureKind::Infra) {
            f.logs.clear();
            f.stack.clear();
        }
    }

    RunReport {
        ok,
        suite: sel,
        summary,
        suites: results,
        failures,
        failures_truncated,
    }
}

/// Strips the engine timestamp: `"E 0:00:01:0240 x"` -> `"ERROR x"`, `"W ..."` -> `"WARNING ..."`.
/// Idempotent.
pub fn normalize_engine_error(line: &str) -> String {
    let line = line.trim();
    for (prefix, label) in [("E ", "ERROR"), ("W ", "WARNING")] {
        if let Some(rest) = line.strip_prefix(prefix) {
            let rest = rest.trim_start();
            let (stamp, tail) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            if stamp.contains(':') && stamp.chars().all(|c| c.is_ascii_digit() || c == ':') {
                let tail = tail.trim_start();
                return if tail.is_empty() {
                    label.to_string()
                } else {
                    format!("{label} {tail}")
                };
            }
        }
    }
    line.to_string()
}

/// Converts `res://` and absolute paths into paths relative to the workspace root.
/// Paths outside the workspace are returned unchanged (with `/` separators).
pub fn workspace_relative(path: &str, workspace_root: &Path, godot_project_dir: &Path) -> String {
    let absolute = match path.strip_prefix("res://") {
        Some(rest) => godot_project_dir.join(rest),
        None => Path::new(path).to_path_buf(),
    };
    let shown = if absolute.is_absolute() {
        absolute
            .strip_prefix(workspace_root)
            .map(Path::to_path_buf)
            .unwrap_or(absolute)
    } else {
        absolute
    };
    shown.to_string_lossy().replace('\\', "/")
}
