use godot_bridge_mcp::testing::prereq::{
    build_argv, build_inputs, find_game_csproj, game_assembly, import_check, needs_build,
};
use godot_bridge_mcp::testing::report::FailureKind;
use godot_bridge_mcp::testing::BuildMode;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

fn write(p: &Path, s: &str) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, s).unwrap();
}

fn set_mtime(p: &Path, t: SystemTime) {
    let f = File::options().write(true).open(p).unwrap();
    f.set_modified(t).unwrap();
}

fn csproj(refs: &[&str]) -> String {
    let items: String = refs
        .iter()
        .map(|r| format!("<ProjectReference Include=\"{r}\" />"))
        .collect();
    format!("<Project Sdk=\"Godot.NET.Sdk/4.7.2\"><ItemGroup>{items}</ItemGroup></Project>")
}

struct Fx {
    _t: tempfile::TempDir,
    ws: PathBuf,
    game: PathBuf,
    dll: PathBuf,
    base: SystemTime,
}

/// ws/game (Game.csproj -> ../core/Core.csproj), assembly newer than everything.
fn fixture() -> Fx {
    let t = tempfile::tempdir().unwrap();
    let ws = t.path().canonicalize().unwrap();
    let game = ws.join("game");
    write(&game.join("Game.csproj"), &csproj(&["../core/Core.csproj"]));
    write(&game.join("Player.cs"), "class P {}");
    write(&game.join("project.godot"), "");
    write(&ws.join("core/Core.csproj"), &csproj(&[]));
    write(&ws.join("core/Core.cs"), "class C {}");
    write(&ws.join("Directory.Build.props"), "<Project/>");
    let dll = game.join(".godot/mono/temp/bin/Debug/Game.dll");
    write(&dll, "dll");
    let base = SystemTime::now() - Duration::from_secs(1000);
    for p in [
        game.join("Game.csproj"),
        game.join("Player.cs"),
        ws.join("core/Core.csproj"),
        ws.join("core/Core.cs"),
        ws.join("Directory.Build.props"),
    ] {
        set_mtime(&p, base);
    }
    set_mtime(&dll, base + Duration::from_secs(500));
    Fx {
        _t: t,
        ws,
        game,
        dll,
        base,
    }
}

fn newer(fx: &Fx, p: &Path) {
    set_mtime(p, fx.base + Duration::from_secs(900));
}

fn need(fx: &Fx, mode: BuildMode) -> Option<PathBuf> {
    needs_build(mode, &fx.game, &fx.ws)
}

#[test]
fn fresh_assembly_needs_no_build() {
    let fx = fixture();
    assert_eq!(need(&fx, BuildMode::Auto), None);
}

#[test]
fn game_cs_change_triggers_build() {
    let fx = fixture();
    newer(&fx, &fx.game.join("Player.cs"));
    assert_eq!(
        need(&fx, BuildMode::Auto),
        Some(fx.game.join("Game.csproj"))
    );
}

#[test]
fn transitive_reference_cs_triggers_build() {
    let fx = fixture();
    newer(&fx, &fx.ws.join("core/Core.cs"));
    assert!(need(&fx, BuildMode::Auto).is_some());
}

#[test]
fn directory_build_props_triggers_build() {
    let fx = fixture();
    newer(&fx, &fx.ws.join("Directory.Build.props"));
    assert!(need(&fx, BuildMode::Auto).is_some());
}

#[test]
fn generated_files_in_obj_bin_hidden_are_ignored() {
    let fx = fixture();
    for rel in [
        "core/obj/Debug/Core.g.cs",
        "core/bin/x/Foo.cs",
        "core/.hidden/Foo.cs",
        "game/src/obj/Deep.g.cs",
        "game/.godot/Gen.cs",
    ] {
        let p = fx.ws.join(rel);
        write(&p, "x");
        newer(&fx, &p);
    }
    assert_eq!(need(&fx, BuildMode::Auto), None);
}

#[test]
fn missing_assembly_triggers_build() {
    let fx = fixture();
    fs::remove_file(&fx.dll).unwrap();
    assert!(need(&fx, BuildMode::Auto).is_some());
}

#[test]
fn broken_reference_triggers_build() {
    let fx = fixture();
    write(
        &fx.game.join("Game.csproj"),
        &csproj(&["../nope/Nope.csproj"]),
    );
    set_mtime(&fx.game.join("Game.csproj"), fx.base);
    assert!(build_inputs(&fx.game.join("Game.csproj"), &fx.ws).is_err());
    assert!(need(&fx, BuildMode::Auto).is_some());
}

#[test]
fn compile_include_outside_project_is_error() {
    let fx = fixture();
    write(
        &fx.game.join("Game.csproj"),
        "<Project><ItemGroup><Compile Include=\"..\\core\\Core.cs\" /></ItemGroup></Project>",
    );
    assert!(build_inputs(&fx.game.join("Game.csproj"), &fx.ws).is_err());
}

#[test]
fn diamond_is_scanned_once_and_cycle_terminates() {
    let fx = fixture();
    // Game -> A, B ; A -> Core ; B -> Core ; Core -> Game (cycle)
    write(
        &fx.game.join("Game.csproj"),
        &csproj(&["../a/A.csproj", "../b/B.csproj"]),
    );
    write(&fx.ws.join("a/A.csproj"), &csproj(&["../core/Core.csproj"]));
    write(
        &fx.ws.join("b/B.csproj"),
        &csproj(&["../core/./Core.csproj"]),
    );
    write(
        &fx.ws.join("core/Core.csproj"),
        &csproj(&["../game/Game.csproj"]),
    );
    let inputs = build_inputs(&fx.game.join("Game.csproj"), &fx.ws).unwrap();
    let count = |name: &str| {
        inputs
            .iter()
            .filter(|p| p.file_name().unwrap() == name)
            .count()
    };
    assert_eq!(count("Core.cs"), 1);
    assert_eq!(count("Core.csproj"), 1);
    assert_eq!(count("Game.csproj"), 1);
    assert_eq!(count("Directory.Build.props"), 1);
}

#[cfg(unix)]
#[test]
fn symlinked_reference_is_a_single_node() {
    let fx = fixture();
    std::os::unix::fs::symlink(fx.ws.join("core"), fx.ws.join("core_link")).unwrap();
    write(
        &fx.game.join("Game.csproj"),
        &csproj(&["../core/Core.csproj", "../core_link/Core.csproj"]),
    );
    let inputs = build_inputs(&fx.game.join("Game.csproj"), &fx.ws).unwrap();
    assert_eq!(
        inputs
            .iter()
            .filter(|p| p.file_name().unwrap() == "Core.cs")
            .count(),
        1
    );
}

#[test]
fn no_csproj_or_never_means_no_build() {
    let fx = fixture();
    assert_eq!(need(&fx, BuildMode::Never), None);
    let empty = tempfile::tempdir().unwrap();
    assert_eq!(find_game_csproj(empty.path()), None);
    assert_eq!(
        needs_build(BuildMode::Always, empty.path(), empty.path()),
        None
    );
    assert_eq!(
        find_game_csproj(&fx.game),
        Some(fx.game.join("Game.csproj"))
    );
}

#[test]
fn always_builds() {
    let fx = fixture();
    assert!(need(&fx, BuildMode::Always).is_some());
}

#[test]
fn game_assembly_uses_assembly_name_and_newest() {
    let fx = fixture();
    let cs = fx.game.join("Game.csproj");
    assert_eq!(game_assembly(&fx.game, &cs), Some(fx.dll.clone()));
    write(
        &cs,
        "<Project><PropertyGroup><AssemblyName>Custom</AssemblyName></PropertyGroup></Project>",
    );
    assert_eq!(game_assembly(&fx.game, &cs), None);
    let a = fx.game.join(".godot/mono/temp/bin/Debug/Custom.dll");
    let b = fx.game.join(".godot/mono/temp/bin/Release/Custom.dll");
    write(&a, "");
    write(&b, "");
    set_mtime(&a, fx.base);
    set_mtime(&b, fx.base + Duration::from_secs(10));
    assert_eq!(game_assembly(&fx.game, &cs), Some(b));
}

#[test]
fn build_argv_shape() {
    let argv = build_argv(Path::new("/p/Game.csproj"));
    assert_eq!(
        argv,
        [
            "dotnet",
            "build",
            "/p/Game.csproj",
            "-nodeReuse:false",
            "--nologo",
            "--verbosity",
            "minimal"
        ]
    );
}

#[test]
fn import_check_messages() {
    let t = tempfile::tempdir().unwrap();
    let open = import_check(t.path(), true).unwrap_err();
    let closed = import_check(t.path(), false).unwrap_err();
    assert_eq!(open.kind, FailureKind::Infra);
    assert_eq!(closed.kind, FailureKind::Infra);
    assert_ne!(open.message, closed.message);
    assert!(closed.message.contains("--headless --import"));
    fs::create_dir_all(t.path().join(".godot/imported")).unwrap();
    assert!(import_check(t.path(), false).is_ok());
}
