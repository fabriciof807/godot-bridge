//! Discovery of .NET test projects and GDScript tests, plus `extends` classification (spec §5.1, §5.3).

use super::report::Suite;
use std::fs;
use std::path::{Component, Path, PathBuf};

const SKIP_DIRS: [&str; 5] = ["bin", "obj", ".godot", "addons", "node_modules"];
const CSPROJ_MARKERS: [&str; 4] = [
    "Microsoft.NET.Test.Sdk",
    "xunit.v3",
    "MSTest.Sdk",
    "<IsTestProject>true</IsTestProject>",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptClass {
    Gdscript,
    Scene,
    Ignored,
    UnsupportedFramework(&'static str),
}

fn skipped_dir(name: &str) -> bool {
    name.starts_with('.') || SKIP_DIRS.contains(&name)
}

/// Recursively collects files accepted by `want`, skipping ignored directories (and symlinked dirs).
fn walk(dir: &Path, want: &dyn Fn(&Path) -> bool, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else { continue };
        let name = entry.file_name().to_string_lossy().into_owned();
        if ft.is_dir() {
            if !skipped_dir(&name) {
                walk(&path, want, out);
            }
        } else if ft.is_file() && want(&path) {
            out.push(path);
        }
    }
}

pub fn find_dotnet_test_projects(ws: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    walk(
        ws,
        &|p| {
            p.extension().is_some_and(|e| e == "csproj")
                && fs::read_to_string(p)
                    .map(|s| CSPROJ_MARKERS.iter().any(|m| s.contains(m)))
                    .unwrap_or(false)
        },
        &mut out,
    );
    out.sort();
    out
}

/// Removes a trailing `#` comment, ignoring `#` inside string literals.
fn strip_comment(line: &str) -> &str {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
        } else if c == '"' || c == '\'' {
            quote = Some(c);
        } else if c == '#' {
            return &line[..i];
        }
    }
    line
}

fn is_ident_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// If `s` starts with keyword `kw` followed by whitespace/quote, returns the remainder.
fn keyword<'a>(s: &'a str, kw: &str) -> Option<&'a str> {
    let rest = s.strip_prefix(kw)?;
    match rest.chars().next() {
        Some(c) if c.is_whitespace() || c == '"' || c == '\'' => Some(rest),
        _ => None,
    }
}

/// Skips a balanced `( ... )` group (string-aware). Input starts right after `@name`.
fn skip_args(s: &str) -> &str {
    let t = s.trim_start();
    if !t.starts_with('(') {
        return s;
    }
    let (mut depth, mut quote, mut escaped) = (0usize, None::<char>, false);
    for (i, c) in t.char_indices() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == q {
                quote = None;
            }
        } else if c == '"' || c == '\'' {
            quote = Some(c);
        } else if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
            if depth == 0 {
                return &t[i + 1..];
            }
        }
    }
    ""
}

enum Extends {
    Ident(String),
    Path(String),
}

/// Finds the top-level `extends`, stopping at the first non-header statement.
fn top_level_extends(source: &str) -> Option<Extends> {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    for raw in source.lines() {
        let mut rest = strip_comment(raw).trim();
        while !rest.is_empty() {
            if let Some(a) = rest.strip_prefix('@') {
                let end = a.find(|c: char| !is_ident_char(c)).unwrap_or(a.len());
                rest = skip_args(&a[end..]).trim_start();
            } else if let Some(r) = keyword(rest, "class_name") {
                let r = r.trim_start();
                let end = r.find(|c: char| !is_ident_char(c)).unwrap_or(r.len());
                rest = r[end..].trim_start();
            } else {
                let r = keyword(rest, "extends")?.trim_start();
                if let Some(q) = r.chars().next().filter(|&c| c == '"' || c == '\'') {
                    let after = &r[1..];
                    let path = after
                        .find(q)
                        .map(|i| after[..i].to_string())
                        .unwrap_or_default();
                    return Some(Extends::Path(path));
                }
                let end = r
                    .find(|c: char| !(is_ident_char(c) || c == '.'))
                    .unwrap_or(r.len());
                return (end > 0).then(|| Extends::Ident(r[..end].to_string()));
            }
        }
    }
    None
}

/// Detects third-party GDScript test frameworks (e.g. GUT, GdUnit4) that `runner.gd` cannot execute.
pub fn detect_unsupported_framework(source: &str) -> Option<&'static str> {
    match top_level_extends(source)? {
        Extends::Ident(name) => match name.as_str() {
            "GutTest" => Some("GUT"),
            "GdUnitTestSuite" => Some("GdUnit4"),
            _ => None,
        },
        Extends::Path(path) => {
            let lower = path.to_ascii_lowercase();
            if lower.contains("addons/gut/") {
                Some("GUT")
            } else if lower.contains("addons/gdunit4/") {
                Some("GdUnit4")
            } else {
                None
            }
        }
    }
}

pub fn classify_script(source: &str) -> ScriptClass {
    if !source.lines().any(|l| l.contains("func test_")) {
        return ScriptClass::Ignored;
    }
    if let Some(fw) = detect_unsupported_framework(source) {
        return ScriptClass::UnsupportedFramework(fw);
    }
    match top_level_extends(source) {
        None => ScriptClass::Gdscript,
        Some(Extends::Path(_)) => ScriptClass::Scene,
        Some(Extends::Ident(name)) => match name.as_str() {
            "RefCounted" | "Object" | "Resource" => ScriptClass::Gdscript,
            "SceneTree" | "MainLoop" => ScriptClass::Ignored,
            _ => ScriptClass::Scene,
        },
    }
}

fn is_test_gd(p: &Path) -> bool {
    p.extension().is_some_and(|e| e == "gd")
        && p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("test_"))
}

fn lexical_normalize(p: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for c in p.components() {
        match c {
            Component::ParentDir => {
                if !out.pop() {
                    return None;
                }
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    Some(out)
}

fn to_res(project_dir: &Path, p: &Path) -> Option<String> {
    let rel = p.strip_prefix(project_dir).ok()?;
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    Some(format!("res://{}", parts.join("/")))
}

/// Resolves a directory given relative to the project (or absolute) and checks it is inside it.
fn resolve_in_project(project_dir: &Path, d: &Path) -> Result<PathBuf, String> {
    let joined = if d.is_absolute() {
        d.to_path_buf()
    } else {
        project_dir.join(d)
    };
    let norm = lexical_normalize(&joined)
        .ok_or_else(|| format!("`{}` is outside the Godot project", d.display()))?;
    let base = lexical_normalize(project_dir).unwrap_or_else(|| project_dir.to_path_buf());
    if norm.starts_with(&base) {
        Ok(norm)
    } else {
        Err(format!(
            "`{}` is outside the Godot project `{}`",
            d.display(),
            project_dir.display()
        ))
    }
}

pub fn discover_gd_tests(
    project_dir: &Path,
    dirs: Option<&[PathBuf]>,
    suite: Suite,
) -> Result<Vec<String>, String> {
    let mut files = Vec::new();
    match dirs {
        Some(dirs) => {
            for d in dirs {
                let abs = resolve_in_project(project_dir, d)?;
                walk(&abs, &is_test_gd, &mut files);
            }
        }
        None => {
            walk(project_dir, &is_test_gd, &mut files);
            files.retain(|p| {
                let class = fs::read(p)
                    .map(|b| classify_script(&String::from_utf8_lossy(&b)))
                    .unwrap_or(ScriptClass::Ignored);
                matches!(
                    (class, suite),
                    (ScriptClass::Gdscript, Suite::Gdscript)
                        | (ScriptClass::Scene, Suite::Scene)
                        | (ScriptClass::UnsupportedFramework(_), Suite::Scene)
                )
            });
        }
    }
    let mut out: Vec<String> = files
        .iter()
        .filter_map(|p| to_res(&lexical_normalize(project_dir)?, p))
        .collect();
    out.sort();
    out.dedup();
    Ok(out)
}

/// Splits the `paths` tool parameter into dotnet targets and GDScript `res://` test files.
pub fn classify_explicit_paths(
    paths: &[String],
    ws: &Path,
    project_dir: &Path,
) -> Result<(Vec<PathBuf>, Vec<String>), String> {
    let mut dotnet = Vec::new();
    let mut gd = Vec::new();
    for p in paths {
        let abs = if let Some(rel) = p.strip_prefix("res://") {
            project_dir.join(rel)
        } else if Path::new(p).is_absolute() {
            PathBuf::from(p)
        } else {
            ws.join(p)
        };
        let abs = lexical_normalize(&abs).ok_or_else(|| format!("invalid path `{p}`"))?;
        if !abs.exists() {
            return Err(format!("path `{p}` does not exist"));
        }
        let ext = abs.extension().and_then(|e| e.to_str()).unwrap_or("");
        if abs.is_dir() {
            let mut files = Vec::new();
            walk(&abs, &is_test_gd, &mut files);
            for f in files {
                gd.push(to_res(project_dir, &f).ok_or_else(|| {
                    format!(
                        "`{p}` is outside the Godot project `{}`",
                        project_dir.display()
                    )
                })?);
            }
        } else if matches!(ext, "csproj" | "sln" | "slnx") {
            dotnet.push(abs);
        } else if ext == "gd" {
            gd.push(to_res(project_dir, &abs).ok_or_else(|| {
                format!(
                    "`{p}` is outside the Godot project `{}`",
                    project_dir.display()
                )
            })?);
        } else {
            return Err(format!(
                "unsupported path `{p}` (expected .csproj, .sln, .slnx, .gd or a directory)"
            ));
        }
    }
    gd.sort();
    gd.dedup();
    Ok((dotnet, gd))
}
