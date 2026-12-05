//! `dotnet test` runner (spec §5.1): pure functions that detect the runner, build the
//! command line and turn a process outcome plus TRX into a `SuiteResult`.

use super::report::{Failure, FailureKind, Suite, SuiteResult, SuiteStatus};
use super::ProcOutcome;
use quick_xml::events::Event;
use quick_xml::Reader;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Runner {
    Vstest,
    Mtp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Framework {
    XunitV2,
    XunitV3,
    Mstest,
    Nunit,
    Unknown,
}

/// MTP exit code for "zero tests ran".
const MTP_ZERO_TESTS: i32 = 8;

fn failure(
    kind: FailureKind,
    test: Option<String>,
    message: String,
    key: &str,
    idx: u32,
) -> Failure {
    Failure {
        suite: Suite::Dotnet,
        kind,
        test,
        message,
        file: None,
        line: None,
        engine_errors: vec![],
        logs: vec![],
        stack: vec![],
        sort_key: (key.to_string(), idx),
    }
}

fn infra(message: String, key: &str) -> Failure {
    failure(FailureKind::Infra, None, message, key, 0)
}

/// Nearest `global.json` from `proj`'s directory up to `ws` decides the runner.
/// `cfg_override` (`dotnet_runner` other than `auto`) wins.
pub fn detect_runner(proj: &Path, ws: &Path, cfg_override: Option<Runner>) -> Runner {
    if let Some(r) = cfg_override {
        return r;
    }
    let mut dir: Option<PathBuf> = proj.parent().map(Path::to_path_buf);
    while let Some(d) = dir {
        let gj = d.join("global.json");
        if gj.is_file() {
            let is_mtp = std::fs::read_to_string(&gj)
                .ok()
                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .and_then(|v| v["test"]["runner"].as_str().map(str::to_string))
                .is_some_and(|r| r == "Microsoft.Testing.Platform");
            return if is_mtp { Runner::Mtp } else { Runner::Vstest };
        }
        if d == ws {
            break;
        }
        dir = d.parent().map(Path::to_path_buf);
    }
    Runner::Vstest
}

/// Detects the test framework from the `.csproj` text.
pub fn detect_framework(csproj: &str) -> Framework {
    let l = csproj.to_ascii_lowercase();
    let has_pkg = |name: &str| {
        l.contains(&format!("include=\"{name}\""))
            || l.contains(&format!("include='{name}'"))
            || l.contains(&format!("update=\"{name}\""))
    };
    if has_pkg("xunit.v3") || has_pkg("xunit.v3.core") || has_pkg("xunit.v3.mtp-v2") {
        Framework::XunitV3
    } else if has_pkg("xunit") {
        Framework::XunitV2
    } else if l.contains("mstest.sdk")
        || has_pkg("mstest")
        || has_pkg("mstest.testframework")
        || has_pkg("mstest.testadapter")
    {
        Framework::Mstest
    } else if has_pkg("nunit") {
        Framework::Nunit
    } else {
        Framework::Unknown
    }
}

fn escape_filter(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        if "\\()&|=!~".contains(c) {
            o.push('\\');
        }
        o.push(c);
    }
    o
}

/// Full argv (starting with `dotnet`). Never drops a user filter silently.
#[allow(clippy::result_large_err)] // `Failure` is the shared error type of the report model
pub fn test_command(
    proj: &Path,
    runner: Runner,
    fw: Framework,
    filter: Option<&str>,
    results_dir: &Path,
    trx_name: &str,
) -> Result<Vec<String>, Failure> {
    let proj_s = proj.to_string_lossy().to_string();
    let dir_s = results_dir.to_string_lossy().to_string();
    let mut c: Vec<String> = ["dotnet", "test"].map(String::from).to_vec();
    match runner {
        Runner::Vstest => {
            c.push(proj_s);
            c.extend(["--nologo", "--verbosity", "minimal"].map(String::from));
            c.extend(["--results-directory".to_string(), dir_s]);
            c.extend([
                "--logger".to_string(),
                format!("trx;LogFileName={trx_name}.trx"),
            ]);
            if let Some(f) = filter {
                c.extend([
                    "--filter".to_string(),
                    format!("FullyQualifiedName~{}", escape_filter(f)),
                ]);
            }
        }
        Runner::Mtp => {
            c.extend(["--project".to_string(), proj_s]);
            c.extend(["--results-directory".to_string(), dir_s]);
            c.push("--report-trx".into());
            c.extend([
                "--report-trx-filename".to_string(),
                format!("{trx_name}.trx"),
            ]);
            if let Some(f) = filter {
                match fw {
                    Framework::Mstest | Framework::Nunit => c.extend([
                        "--filter".to_string(),
                        format!("FullyQualifiedName~{}", escape_filter(f)),
                    ]),
                    Framework::XunitV3 => {
                        c.extend(["--filter-method".to_string(), format!("*{f}*")])
                    }
                    Framework::XunitV2 | Framework::Unknown => {
                        return Err(infra(
                            format!(
                                "filter not supported for {fw:?} under Microsoft.Testing.Platform; \
                                 refusing to run without it (use dotnet_runner \"vstest\" or a different framework)"
                            ),
                            &proj.to_string_lossy(),
                        ))
                    }
                }
            }
        }
    }
    Ok(c)
}

/// First `in <path>:line <n>` frame, preferring user code over `/_/` (deterministic builds).
fn locate(stack: &str) -> (Option<String>, Option<u32>) {
    let mut first = None;
    for l in stack.lines() {
        let Some(i) = l.find(" in ") else { continue };
        let rest = &l[i + 4..];
        let Some(j) = rest.rfind(":line ") else {
            continue;
        };
        let Ok(n) = rest[j + 6..].trim().parse::<u32>() else {
            continue;
        };
        let path = rest[..j].trim().to_string();
        let framework = path.starts_with("/_/") || path.contains("\\_\\");
        if !framework {
            return (Some(path), Some(n));
        }
        first.get_or_insert((Some(path), Some(n)));
    }
    first.unwrap_or((None, None))
}

#[derive(Default)]
struct RawResult {
    test_id: String,
    name: String,
    outcome: String,
    message: String,
    stack: String,
}

/// Returns (passed, failed, skipped, failures). Counts come only from TRX results.
pub fn parse_trx(xml: &str, proj_rel: &str) -> Result<(u32, u32, u32, Vec<Failure>), String> {
    let xml = xml.trim_start_matches('\u{feff}');
    let mut rd = Reader::from_str(xml);
    let mut results: Vec<RawResult> = vec![];
    let mut classes: HashMap<String, String> = HashMap::new();
    let mut cur: Option<RawResult> = None;
    let mut unit_id: Option<String> = None;
    let mut field: Option<&'static str> = None;
    let mut saw_root = false;
    let mut depth = 0i32;

    fn attr(e: &quick_xml::events::BytesStart, key: &str) -> Result<String, String> {
        for a in e.attributes() {
            let a = a.map_err(|e| e.to_string())?;
            if a.key.as_ref() == key.as_bytes() {
                return Ok(a.unescape_value().map_err(|e| e.to_string())?.to_string());
            }
        }
        Ok(String::new())
    }

    loop {
        let ev = rd.read_event().map_err(|e| format!("invalid TRX: {e}"))?;
        let (start, empty) = match &ev {
            Event::Start(e) => (Some(e), false),
            Event::Empty(e) => (Some(e), true),
            _ => (None, false),
        };
        if let Some(e) = start {
            if !empty {
                depth += 1;
            }
            let name = e.local_name();
            match name.as_ref() {
                b"TestRun" => saw_root = true,
                b"UnitTestResult" => {
                    let r = RawResult {
                        test_id: attr(e, "testId")?,
                        name: attr(e, "testName")?,
                        outcome: attr(e, "outcome")?,
                        ..Default::default()
                    };
                    if empty {
                        results.push(r);
                    } else {
                        cur = Some(r);
                    }
                }
                b"UnitTest" => unit_id = Some(attr(e, "id")?),
                b"TestMethod" => {
                    if let Some(id) = &unit_id {
                        let cls = attr(e, "className")?;
                        if !cls.is_empty() {
                            classes.insert(id.clone(), cls);
                        }
                    }
                }
                b"Message" if cur.is_some() => field = Some("message"),
                b"StackTrace" if cur.is_some() => field = Some("stack"),
                _ => {}
            }
        }
        match ev {
            Event::Text(t) => {
                if let (Some(r), Some(f)) = (cur.as_mut(), field) {
                    let s = t.unescape().map_err(|e| e.to_string())?;
                    if f == "message" {
                        r.message.push_str(&s)
                    } else {
                        r.stack.push_str(&s)
                    }
                }
            }
            Event::CData(t) => {
                if let (Some(r), Some(f)) = (cur.as_mut(), field) {
                    let s = String::from_utf8_lossy(&t.into_inner()).to_string();
                    if f == "message" {
                        r.message.push_str(&s)
                    } else {
                        r.stack.push_str(&s)
                    }
                }
            }
            Event::End(e) => {
                depth -= 1;
                match e.local_name().as_ref() {
                    b"UnitTestResult" => results.extend(cur.take()),
                    b"UnitTest" => unit_id = None,
                    b"Message" | b"StackTrace" => field = None,
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if !saw_root || depth != 0 {
        return Err("invalid TRX: missing <TestRun> or unbalanced XML".into());
    }

    let (mut p, mut f, mut s) = (0u32, 0u32, 0u32);
    let mut fails = vec![];
    for (i, r) in results.iter().enumerate() {
        match r.outcome.as_str() {
            "Passed" | "PassedButRunAborted" => p += 1,
            "Failed" | "Error" | "Timeout" | "Aborted" => {
                f += 1;
                let fqn = match classes.get(&r.test_id) {
                    Some(c) if !r.name.starts_with(&format!("{c}.")) => format!("{c}.{}", r.name),
                    _ => r.name.clone(),
                };
                let (file, line) = locate(&r.stack);
                let msg = r.message.trim();
                let kind = if msg.starts_with("Assert")
                    || msg.contains("Assert") && r.stack.contains("Assert")
                {
                    FailureKind::Assertion
                } else {
                    FailureKind::Exception
                };
                let mut fl = failure(
                    kind,
                    Some(format!("{proj_rel}::{fqn}")),
                    msg.to_string(),
                    proj_rel,
                    i as u32,
                );
                fl.file = file;
                fl.line = line;
                fl.stack = r
                    .stack
                    .lines()
                    .take(10)
                    .map(|l| l.trim().to_string())
                    .collect();
                fails.push(fl);
            }
            _ => s += 1,
        }
    }
    Ok((p, f, s, fails))
}

/// `path(l,c): error CSxxxx: msg [proj]` lines, deduplicated; warnings ignored.
pub fn parse_msbuild_errors(lines: &[String]) -> Vec<Failure> {
    let mut out: Vec<Failure> = vec![];
    for raw in lines {
        let l = raw.trim();
        let Some(i) = l.find("): error CS") else {
            continue;
        };
        let head = &l[..i];
        let Some(open) = head.rfind('(') else {
            continue;
        };
        let file = head[..open].trim().to_string();
        let line: Option<u32> = head[open + 1..]
            .split(',')
            .next()
            .and_then(|n| n.trim().parse().ok());
        let (Some(_), false) = (line, file.is_empty()) else {
            continue;
        };
        let mut msg = l[i + 9..].trim();
        // msg = "CSxxxx: text [proj]"
        let code_len = msg.find(':').unwrap_or(0);
        if code_len < 3 || !msg[2..code_len].chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if msg.ends_with(']') {
            if let Some(b) = msg.rfind(" [") {
                msg = msg[..b].trim_end();
            }
        }
        if out
            .iter()
            .any(|f| f.file.as_deref() == Some(&file) && f.line == line && f.message == msg)
        {
            continue;
        }
        let mut f = failure(
            FailureKind::CompileError,
            None,
            msg.to_string(),
            &file,
            line.unwrap_or(0),
        );
        f.file = Some(file);
        f.line = line;
        out.push(f);
    }
    out
}

fn result(status: SuiteStatus, o: &ProcOutcome, failures: Vec<Failure>) -> SuiteResult {
    SuiteResult {
        suite: Suite::Dotnet,
        status,
        passed: 0,
        failed: failures.len() as u32,
        skipped: 0,
        not_run: 0,
        duration_ms: o.duration_ms,
        failures,
        discovered: None,
        matched: None,
    }
}

pub fn interpret(
    runner: Runner,
    outcome: &ProcOutcome,
    trx: Option<String>,
    proj_rel: &str,
) -> SuiteResult {
    let tail = &outcome.output_tail;
    let cs = parse_msbuild_errors(tail);
    if !cs.is_empty() {
        return result(SuiteStatus::Failed, outcome, cs);
    }
    if outcome.timed_out {
        let msg = format!("dotnet test timed out after {} ms", outcome.duration_ms);
        let f = failure(FailureKind::Timeout, None, msg, proj_rel, 0);
        let mut r = result(SuiteStatus::Timeout, outcome, vec![f]);
        r.failed = 0;
        return r;
    }
    let joined = tail.join("\n");
    if joined.contains("Unknown option '--report-trx") {
        let m = "the Microsoft.Testing.Platform runner rejected --report-trx: add a package reference to \
                 Microsoft.Testing.Extensions.TrxReport, or set dotnet_runner to \"vstest\" if the framework allows it";
        return result(
            SuiteStatus::Failed,
            outcome,
            vec![infra(m.into(), proj_rel)],
        );
    }
    if let Some(xml) = trx {
        return match parse_trx(&xml, proj_rel) {
            Ok((p, f, s, failures)) => {
                let mut r = result(
                    if f > 0 {
                        SuiteStatus::Failed
                    } else {
                        SuiteStatus::Passed
                    },
                    outcome,
                    failures,
                );
                (r.passed, r.failed, r.skipped) = (p, f, s);
                r.discovered = Some(p + f + s);
                r
            }
            Err(e) => result(SuiteStatus::Failed, outcome, vec![infra(e, proj_rel)]),
        };
    }
    if runner == Runner::Mtp && outcome.exit_code == Some(MTP_ZERO_TESTS) {
        let mut r = result(SuiteStatus::Passed, outcome, vec![]);
        r.discovered = Some(0);
        return r;
    }
    let msg = format!(
        "dotnet test produced no TRX report (exit code {:?}); output tail:\n{joined}",
        outcome.exit_code
    );
    result(SuiteStatus::Failed, outcome, vec![infra(msg, proj_rel)])
}
