//! Fast, pure-Rust static integrity checks for `.tscn`, `.tres`, and `project.godot`.

use super::{CheckIssue, CheckKind, CheckResult, CheckStatus, IssueKind};
use crate::testing::report::workspace_relative;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

const SKIP_DIRS: [&str; 5] = ["bin", "obj", ".godot", "addons", "node_modules"];
const UID_INDEX_SKIP_DIRS: [&str; 4] = ["bin", "obj", ".godot", "node_modules"];

fn skipped_dir(name: &str, skip_addons: bool) -> bool {
    if name.starts_with('.') {
        return true;
    }
    if skip_addons {
        SKIP_DIRS.contains(&name)
    } else {
        UID_INDEX_SKIP_DIRS.contains(&name)
    }
}

fn walk_files(dir: &Path, skip_addons: bool, out: &mut Vec<PathBuf>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        if ft.is_dir() {
            if !skipped_dir(&name, skip_addons) {
                walk_files(&path, skip_addons, out);
            }
        } else if ft.is_file() {
            out.push(path);
        }
    }
}

fn to_res_path(project_dir: &Path, abs: &Path) -> Option<String> {
    let rel = abs.strip_prefix(project_dir).ok()?;
    let s = rel.to_string_lossy().replace('\\', "/");
    Some(format!("res://{s}"))
}

fn res_exists(project_dir: &Path, res_path: &str) -> bool {
    let Some(rel) = res_path.strip_prefix("res://") else {
        return false;
    };
    if rel.is_empty() {
        return true;
    }
    project_dir.join(rel).exists()
}

/// Extracts `attr="value"` from a Godot header line (e.g. `[ext_resource ... path="res://..."]`).
fn extract_attr<'a>(line: &'a str, attr: &str) -> Option<&'a str> {
    let needle = format!("{attr}=\"");
    let mut search = line;
    while let Some(pos) = search.find(&needle) {
        let preceded_ok = pos == 0
            || search[..pos]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_whitespace() || c == '[');
        let after = &search[pos + needle.len()..];
        if preceded_ok {
            let end = after.find('"')?;
            return Some(&after[..end]);
        }
        search = after;
    }
    None
}

/// Maps known `uid://...` definitions across the project (including `addons/`) to `res://...` paths.
pub fn build_uid_index(project_dir: &Path) -> BTreeMap<String, String> {
    let mut files = Vec::new();
    walk_files(project_dir, false, &mut files);
    let mut index = BTreeMap::new();

    for path in files {
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        match ext {
            "uid" => {
                // e.g. `foo.gd.uid` -> `foo.gd`
                let Some(stem) = path.file_stem() else {
                    continue;
                };
                let target = path.with_file_name(stem);
                let Some(res) = to_res_path(project_dir, &target) else {
                    continue;
                };
                if let Ok(content) = fs::read_to_string(&path) {
                    let uid = content.trim();
                    if uid.starts_with("uid://") {
                        index.insert(uid.to_string(), res);
                    }
                }
            }
            "import" => {
                let Some(stem) = path.file_stem() else {
                    continue;
                };
                let target = path.with_file_name(stem);
                let Some(res) = to_res_path(project_dir, &target) else {
                    continue;
                };
                if let Ok(content) = fs::read_to_string(&path) {
                    for line in content.lines().take(20) {
                        let t = line.trim();
                        if let Some(rest) = t.strip_prefix("uid=\"") {
                            if let Some(uid) = rest.strip_suffix('"') {
                                if uid.starts_with("uid://") {
                                    index.insert(uid.to_string(), res);
                                    break;
                                }
                            }
                        }
                    }
                }
            }
            "tscn" | "tres" => {
                let Some(res) = to_res_path(project_dir, &path) else {
                    continue;
                };
                if let Ok(content) = fs::read_to_string(&path) {
                    if let Some(first) = content.lines().find(|l| !l.trim().is_empty()) {
                        if first.starts_with("[gd_scene") || first.starts_with("[gd_resource") {
                            if let Some(uid) = extract_attr(first, "uid") {
                                if uid.starts_with("uid://") {
                                    index.insert(uid.to_string(), res);
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    index
}

fn collect_targets(project_dir: &Path, ws: &Path, filter_paths: &[String]) -> Vec<PathBuf> {
    let mut all = Vec::new();
    if filter_paths.is_empty() {
        walk_files(project_dir, true, &mut all);
    } else {
        let mut set = BTreeSet::new();
        for p in filter_paths {
            let candidate = if let Some(rest) = p.strip_prefix("res://") {
                project_dir.join(rest)
            } else {
                let pb = PathBuf::from(p);
                if pb.is_absolute() {
                    pb
                } else {
                    ws.join(pb)
                }
            };
            if candidate.is_dir() {
                let mut sub = Vec::new();
                walk_files(&candidate, true, &mut sub);
                set.extend(sub);
            } else if candidate.is_file() {
                set.insert(candidate);
            }
        }
        all.extend(set);
    }

    all.into_iter()
        .filter(|p| {
            p.file_name().is_some_and(|n| n == "project.godot")
                || matches!(
                    p.extension().and_then(|e| e.to_str()),
                    Some("tscn" | "tres")
                )
        })
        .collect()
}

fn check_scene_or_resource(
    path: &Path,
    project_dir: &Path,
    ws: &Path,
    uid_index: &BTreeMap<String, String>,
    issues: &mut Vec<CheckIssue>,
) {
    let Ok(content) = fs::read_to_string(path) else {
        return;
    };
    let rel_file = workspace_relative(&path.to_string_lossy(), ws, project_dir);

    for (idx, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if !trimmed.starts_with("[ext_resource") {
            continue;
        }
        let line_no = (idx + 1) as u32;
        let res_path = extract_attr(trimmed, "path");
        let uid = extract_attr(trimmed, "uid");

        match (res_path, uid) {
            (Some(rp), opt_uid) => {
                if rp.starts_with("res://") && !res_exists(project_dir, rp) {
                    issues.push(CheckIssue {
                        check: CheckKind::Resources,
                        kind: IssueKind::BrokenPath,
                        file: Some(rel_file.clone()),
                        line: Some(line_no),
                        message: format!("missing resource '{rp}'"),
                    });
                } else if let Some(u) = opt_uid.filter(|u| u.starts_with("uid://")) {
                    if let Some(target) = uid_index.get(u) {
                        if target != rp {
                            issues.push(CheckIssue {
                                check: CheckKind::Resources,
                                kind: IssueKind::UidMismatch,
                                file: Some(rel_file.clone()),
                                line: Some(line_no),
                                message: format!("uid '{u}' maps to '{target}', not '{rp}'"),
                            });
                        }
                    }
                }
            }
            (None, Some(u)) if u.starts_with("uid://") => match uid_index.get(u) {
                None => issues.push(CheckIssue {
                    check: CheckKind::Resources,
                    kind: IssueKind::BrokenUid,
                    file: Some(rel_file.clone()),
                    line: Some(line_no),
                    message: format!("unresolved uid '{u}' without fallback path"),
                }),
                Some(target) if !res_exists(project_dir, target) => issues.push(CheckIssue {
                    check: CheckKind::Resources,
                    kind: IssueKind::BrokenUid,
                    file: Some(rel_file.clone()),
                    line: Some(line_no),
                    message: format!("uid '{u}' points to missing resource '{target}'"),
                }),
                _ => {}
            },
            _ => {}
        }
    }
}

/// Extracts quoted string literals from a `project.godot` value line.
fn extract_quoted_strings(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = s;
    while let Some(start) = rest.find('"') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('"') else {
            break;
        };
        out.push(&after[..end]);
        rest = &after[end + 1..];
    }
    out
}

fn check_project_godot(
    path: &Path,
    project_dir: &Path,
    ws: &Path,
    uid_index: &BTreeMap<String, String>,
    issues: &mut Vec<CheckIssue>,
) {
    let Ok(content) = fs::read_to_string(path) else {
        return;
    };
    let rel_file = workspace_relative(&path.to_string_lossy(), ws, project_dir);

    for (idx, line) in content.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with(';')
            || trimmed.starts_with('#')
            || trimmed.starts_with('[')
        {
            continue;
        }
        let Some((_key, val)) = trimmed.split_once('=') else {
            continue;
        };
        let line_no = (idx + 1) as u32;
        for lit in extract_quoted_strings(val) {
            // Autoload entries prefix enabled singletons with `*` (e.g. `*res://...`).
            let cleaned = lit.strip_prefix('*').unwrap_or(lit);
            if cleaned.starts_with("res://") {
                if !res_exists(project_dir, cleaned) {
                    issues.push(CheckIssue {
                        check: CheckKind::Resources,
                        kind: IssueKind::BrokenPath,
                        file: Some(rel_file.clone()),
                        line: Some(line_no),
                        message: format!("missing resource '{cleaned}' in project.godot"),
                    });
                }
            } else if cleaned.starts_with("uid://") {
                match uid_index.get(cleaned) {
                    None => issues.push(CheckIssue {
                        check: CheckKind::Resources,
                        kind: IssueKind::BrokenUid,
                        file: Some(rel_file.clone()),
                        line: Some(line_no),
                        message: format!("unresolved uid '{cleaned}' in project.godot"),
                    }),
                    Some(target) if !res_exists(project_dir, target) => issues.push(CheckIssue {
                        check: CheckKind::Resources,
                        kind: IssueKind::BrokenUid,
                        file: Some(rel_file.clone()),
                        line: Some(line_no),
                        message: format!(
                            "uid '{cleaned}' points to missing resource '{target}' in project.godot"
                        ),
                    }),
                    _ => {}
                }
            }
        }
    }
}

/// Runs pure-Rust resource & UID integrity checks across `.tscn`, `.tres`, and `project.godot`.
pub fn run_resource_check(
    project_dir: &Path,
    ws: &Path,
    filter_paths: &[String],
) -> (CheckResult, Vec<CheckIssue>) {
    let start = Instant::now();
    let uid_index = build_uid_index(project_dir);
    let targets = collect_targets(project_dir, ws, filter_paths);
    let mut issues = Vec::new();

    for path in &targets {
        if path.file_name().is_some_and(|n| n == "project.godot") {
            check_project_godot(path, project_dir, ws, &uid_index, &mut issues);
        } else {
            check_scene_or_resource(path, project_dir, ws, &uid_index, &mut issues);
        }
    }

    let status = if targets.is_empty() {
        CheckStatus::NotDetected
    } else if issues.is_empty() {
        CheckStatus::Passed
    } else {
        CheckStatus::Failed
    };

    let result = CheckResult {
        name: CheckKind::Resources,
        status,
        files_checked: targets.len() as u32,
        issues: issues.len() as u32,
        duration_ms: start.elapsed().as_millis() as u64,
    };
    (result, issues)
}
