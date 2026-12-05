//! Build-staleness decision for the game `.csproj` and the import check (spec §5.5).
//! Decisions are by mtime only; this module never runs `dotnet` and never writes to `.godot/`.

use super::report::{Failure, FailureKind, Suite};
use super::BuildMode;
use quick_xml::events::Event;
use quick_xml::Reader;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// Finds a `.csproj` at the root of the Godot project (no recursion).
pub fn find_game_csproj(project_dir: &Path) -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = fs::read_dir(project_dir)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x == "csproj"))
        .collect();
    found.sort();
    found.into_iter().next()
}

#[derive(Default)]
struct CsprojInfo {
    refs: Vec<String>,
    compiles: Vec<String>,
    assembly_name: Option<String>,
}

fn parse_csproj(path: &Path) -> Result<CsprojInfo, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut reader = Reader::from_str(&text);
    let mut info = CsprojInfo::default();
    let mut in_name = false;
    loop {
        match reader.read_event() {
            Ok(Event::Eof) => break,
            Ok(ev @ (Event::Start(_) | Event::Empty(_))) => {
                let (Event::Start(e) | Event::Empty(e)) = &ev else {
                    unreachable!()
                };
                let local = e.local_name();
                let name = local.as_ref();
                if name == b"AssemblyName" && matches!(ev, Event::Start(_)) {
                    in_name = true;
                } else if name == b"ProjectReference" || name == b"Compile" {
                    for a in e.attributes().flatten() {
                        if a.key.as_ref() == b"Include" {
                            let v = a
                                .unescape_value()
                                .map_err(|e| format!("{}: {e}", path.display()))?
                                .into_owned();
                            if name == b"Compile" {
                                info.compiles.push(v);
                            } else {
                                info.refs.push(v);
                            }
                        }
                    }
                }
            }
            Ok(Event::Text(t)) if in_name => {
                let v = t.unescape().map_err(|e| e.to_string())?.trim().to_string();
                if !v.is_empty() {
                    info.assembly_name = Some(v);
                }
            }
            Ok(Event::End(_)) => in_name = false,
            Ok(_) => {}
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
    Ok(info)
}

/// Lexically resolves `rel` (MSBuild paths may use `\`) against `base`.
fn resolve(base: &Path, rel: &str) -> PathBuf {
    let rel = rel.replace('\\', "/");
    let mut out = if Path::new(&rel).is_absolute() {
        PathBuf::new()
    } else {
        base.to_path_buf()
    };
    for c in Path::new(&rel).components() {
        match c {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

fn skip_dir(name: &str) -> bool {
    name.starts_with('.') || name == "bin" || name == "obj"
}

fn collect_cs(dir: &Path, out: &mut BTreeSet<PathBuf>) -> Result<(), String> {
    let rd = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for entry in rd {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        let ft = entry
            .file_type()
            .map_err(|e| format!("{}: {e}", entry.path().display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        if ft.is_dir() {
            if !skip_dir(&name) {
                collect_cs(&path, out)?;
            }
        } else if path.extension().is_some_and(|x| x == "cs") {
            out.insert(path);
        }
    }
    Ok(())
}

/// All files whose mtime decides whether the game assembly is stale.
pub fn build_inputs(game_csproj: &Path, ws: &Path) -> Result<Vec<PathBuf>, String> {
    let ws = fs::canonicalize(ws).map_err(|e| format!("{}: {e}", ws.display()))?;
    let mut inputs: BTreeSet<PathBuf> = BTreeSet::new();
    let mut visited: BTreeSet<PathBuf> = BTreeSet::new();
    let mut stack = vec![game_csproj.to_path_buf()];
    while let Some(cs) = stack.pop() {
        let cs = fs::canonicalize(&cs).map_err(|e| format!("{}: {e}", cs.display()))?;
        if !visited.insert(cs.clone()) {
            continue;
        }
        let dir = cs.parent().ok_or("csproj without parent")?.to_path_buf();
        let info = parse_csproj(&cs)?;
        inputs.insert(cs.clone());
        collect_cs(&dir, &mut inputs)?;
        for inc in &info.compiles {
            if !resolve(&dir, inc).starts_with(&dir) {
                return Err(format!(
                    "{}: <Compile Include=\"{inc}\"> points outside the project",
                    cs.display()
                ));
            }
        }
        for r in &info.refs {
            stack.push(resolve(&dir, r));
        }
        for anc in dir.ancestors() {
            if !anc.starts_with(&ws) {
                if anc == dir {
                    add_props(anc, &mut inputs);
                }
                break;
            }
            add_props(anc, &mut inputs);
        }
    }
    Ok(inputs.into_iter().collect())
}

fn add_props(dir: &Path, inputs: &mut BTreeSet<PathBuf>) {
    for n in [
        "Directory.Build.props",
        "Directory.Build.targets",
        "Directory.Packages.props",
        "global.json",
    ] {
        let p = dir.join(n);
        if p.is_file() {
            inputs.insert(p);
        }
    }
}

/// Newest `.godot/mono/temp/bin/*/<AssemblyName>.dll`.
pub fn game_assembly(project_dir: &Path, csproj: &Path) -> Option<PathBuf> {
    let name = parse_csproj(csproj)
        .ok()
        .and_then(|i| i.assembly_name)
        .or_else(|| csproj.file_stem().map(|s| s.to_string_lossy().into_owned()))?;
    let bin = project_dir.join(".godot/mono/temp/bin");
    fs::read_dir(bin)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path().join(format!("{name}.dll")))
        .filter_map(|p| {
            let m = fs::metadata(&p).ok()?.modified().ok()?;
            Some((m, p))
        })
        .max()
        .map(|(_, p)| p)
}

/// Returns the game csproj when it must be built before running GDScript/scene suites.
pub fn needs_build(mode: BuildMode, project_dir: &Path, ws: &Path) -> Option<PathBuf> {
    if mode == BuildMode::Never {
        return None;
    }
    let cs = find_game_csproj(project_dir)?;
    if mode == BuildMode::Always {
        return Some(cs);
    }
    let Some(asm_mtime) = game_assembly(project_dir, &cs)
        .and_then(|a| fs::metadata(a).ok())
        .and_then(|m| m.modified().ok())
    else {
        return Some(cs);
    };
    let Ok(inputs) = build_inputs(&cs, ws) else {
        return Some(cs);
    };
    for p in inputs {
        match fs::metadata(&p).and_then(|m| m.modified()) {
            Ok(t) if t <= asm_mtime => {}
            _ => return Some(cs),
        }
    }
    None
}

pub fn build_argv(csproj: &Path) -> Vec<String> {
    vec![
        "dotnet".into(),
        "build".into(),
        csproj.to_string_lossy().into_owned(),
        "-nodeReuse:false".into(),
        "--nologo".into(),
        "--verbosity".into(),
        "minimal".into(),
    ]
}

/// Fails with `Infra` when the project has never been imported (`.godot/imported/` missing).
/// The suite is `Gdscript` by default; callers may overwrite `suite` for other suites.
#[allow(clippy::result_large_err)]
pub fn import_check(project_dir: &Path, editor_connected: bool) -> Result<(), Failure> {
    if project_dir.join(".godot/imported").is_dir() {
        return Ok(());
    }
    let message = if editor_connected {
        "Project not imported yet (.godot/imported is missing). The Godot editor is open: wait for it to finish importing the project, then run the tests again."
    } else {
        "Project not imported yet (.godot/imported is missing). Run `godot --headless --import` in the project directory, then run the tests again."
    };
    Err(Failure {
        suite: Suite::Gdscript,
        kind: FailureKind::Infra,
        test: None,
        message: message.into(),
        file: None,
        line: None,
        engine_errors: vec![],
        logs: vec![],
        stack: vec![],
        sort_key: (String::new(), 0),
    })
}
