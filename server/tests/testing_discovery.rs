use godot_bridge_mcp::testing::discovery::*;
use godot_bridge_mcp::testing::report::Suite;
use std::fs;
use std::path::{Path, PathBuf};

fn write(root: &Path, rel: &str, body: &str) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, body).unwrap();
}

#[test]
fn absent_extends_is_gdscript() {
    assert_eq!(
        classify_script("func test_a():\n\tpass\n"),
        ScriptClass::Gdscript
    );
}

#[test]
fn refcounted_object_resource_are_gdscript() {
    for b in ["RefCounted", "Object", "Resource"] {
        let s = format!("extends {b}\nfunc test_a():\n\tpass\n");
        assert_eq!(classify_script(&s), ScriptClass::Gdscript, "{b}");
    }
}

#[test]
fn node_like_extends_are_scene() {
    for b in [
        "Node",
        "Node3D",
        "Control",
        "BaseCombatTest",
        "\"res://base.gd\"",
    ] {
        let s = format!("extends {b}\nfunc test_a():\n\tpass\n");
        assert_eq!(classify_script(&s), ScriptClass::Scene, "{b}");
    }
}

#[test]
fn legacy_scenetree_mainloop_ignored() {
    for b in ["SceneTree", "MainLoop"] {
        let s = format!("extends {b}\nfunc test_a():\n\tpass\n");
        assert_eq!(classify_script(&s), ScriptClass::Ignored, "{b}");
    }
}

#[test]
fn no_test_func_is_ignored() {
    assert_eq!(
        classify_script("extends Node\nfunc helper():\n\tpass\n"),
        ScriptClass::Ignored
    );
}

#[test]
fn bom_and_crlf() {
    let s = "\u{feff}extends Node3D\r\nfunc test_a():\r\n\tpass\r\n";
    assert_eq!(classify_script(s), ScriptClass::Scene);
}

#[test]
fn blank_and_comments_before_extends() {
    let s = "\n# c\n## doc\n\n   \nextends Control\nfunc test_a():\n\tpass\n";
    assert_eq!(classify_script(s), ScriptClass::Scene);
}

#[test]
fn annotations_before_extends() {
    let s = "@tool\n@icon(\"res://i.svg\")\nextends Node\nfunc test_a():\n\tpass\n";
    assert_eq!(classify_script(s), ScriptClass::Scene);
    let s = "@tool @static_unload\nextends Node\nfunc test_a():\n\tpass\n";
    assert_eq!(classify_script(s), ScriptClass::Scene);
}

#[test]
fn class_name_and_extends_same_line() {
    let s = "class_name X extends Node\nfunc test_a():\n\tpass\n";
    assert_eq!(classify_script(s), ScriptClass::Scene);
}

#[test]
fn class_name_and_extends_both_orders() {
    let a = "class_name X\nextends Node\nfunc test_a():\n\tpass\n";
    let b = "extends Node\nclass_name X\nfunc test_a():\n\tpass\n";
    assert_eq!(classify_script(a), ScriptClass::Scene);
    assert_eq!(classify_script(b), ScriptClass::Scene);
}

#[test]
fn trailing_comment_stripped() {
    let s = "extends RefCounted # base\nfunc test_a():\n\tpass\n";
    assert_eq!(classify_script(s), ScriptClass::Gdscript);
}

#[test]
fn hash_inside_string_kept() {
    let s = "extends \"res://a#b.gd\" # c\nfunc test_a():\n\tpass\n";
    assert_eq!(classify_script(s), ScriptClass::Scene);
}

#[test]
fn inner_class_extends_does_not_count() {
    let s = "class Inner extends Node:\n\tpass\nfunc test_a():\n\tpass\n";
    assert_eq!(classify_script(s), ScriptClass::Gdscript);
}

#[test]
fn extends_after_statement_does_not_count() {
    let s = "const A = 1\nextends Node\nfunc test_a():\n\tpass\n";
    assert_eq!(classify_script(s), ScriptClass::Gdscript);
}

#[test]
fn dotnet_markers_and_ignored_dirs() {
    let t = tempfile::tempdir().unwrap();
    let r = t.path();
    write(r, "a/A.csproj", "<Project><ItemGroup><PackageReference Include=\"Microsoft.NET.Test.Sdk\"/></ItemGroup></Project>");
    write(r, "b/B.csproj", "<PackageReference Include=\"xunit.v3\"/>");
    write(r, "c/C.csproj", "<Project Sdk=\"MSTest.Sdk/3.0\"/>");
    write(r, "d/D.csproj", "<IsTestProject>true</IsTestProject>");
    write(r, "e/Game.csproj", "<Project Sdk=\"Godot.NET.Sdk\"/>");
    write(r, "obj/O.csproj", "<IsTestProject>true</IsTestProject>");
    write(r, "bin/X.csproj", "<IsTestProject>true</IsTestProject>");
    write(r, ".hidden/H.csproj", "<IsTestProject>true</IsTestProject>");
    write(r, "addons/Z.csproj", "<IsTestProject>true</IsTestProject>");
    write(
        r,
        "node_modules/N.csproj",
        "<IsTestProject>true</IsTestProject>",
    );
    let got = find_dotnet_test_projects(r);
    let want: Vec<PathBuf> = ["a/A.csproj", "b/B.csproj", "c/C.csproj", "d/D.csproj"]
        .iter()
        .map(|p| r.join(p))
        .collect();
    assert_eq!(got, want);
}

fn gd_project() -> tempfile::TempDir {
    let t = tempfile::tempdir().unwrap();
    let r = t.path();
    write(r, "project.godot", "");
    write(
        r,
        "tests/test_b.gd",
        "extends Node\nfunc test_x():\n\tpass\n",
    );
    write(
        r,
        "tests/test_a.gd",
        "extends RefCounted\nfunc test_x():\n\tpass\n",
    );
    write(
        r,
        "tests/test_legacy.gd",
        "extends SceneTree\nfunc test_x():\n\tpass\n",
    );
    write(
        r,
        "tests/helper.gd",
        "extends Node\nfunc test_x():\n\tpass\n",
    );
    write(r, "addons/p/test_addon.gd", "func test_x():\n\tpass\n");
    write(r, ".godot/test_cache.gd", "func test_x():\n\tpass\n");
    write(r, ".hid/test_h.gd", "func test_x():\n\tpass\n");
    t
}

#[test]
fn discover_classifies_and_sorts() {
    let t = gd_project();
    assert_eq!(
        discover_gd_tests(t.path(), None, Suite::Gdscript).unwrap(),
        vec!["res://tests/test_a.gd"]
    );
    assert_eq!(
        discover_gd_tests(t.path(), None, Suite::Scene).unwrap(),
        vec!["res://tests/test_b.gd"]
    );
}

#[test]
fn discover_dirs_override_skips_classification() {
    let t = gd_project();
    let dirs = [PathBuf::from("tests")];
    let got = discover_gd_tests(t.path(), Some(&dirs), Suite::Scene).unwrap();
    assert_eq!(
        got,
        vec![
            "res://tests/test_a.gd",
            "res://tests/test_b.gd",
            "res://tests/test_legacy.gd"
        ]
    );
}

#[test]
fn discover_dir_outside_project_errs() {
    let t = gd_project();
    let other = tempfile::tempdir().unwrap();
    let dirs = [other.path().to_path_buf()];
    assert!(discover_gd_tests(t.path(), Some(&dirs), Suite::Scene).is_err());
    let dirs = [PathBuf::from("../escape")];
    assert!(discover_gd_tests(t.path(), Some(&dirs), Suite::Scene).is_err());
}

#[test]
fn explicit_paths_split() {
    let t = tempfile::tempdir().unwrap();
    let ws = t.path();
    let proj = ws.join("game");
    write(ws, "tests/T.csproj", "");
    write(ws, "All.sln", "");
    write(ws, "All.slnx", "");
    write(ws, "game/project.godot", "");
    write(ws, "game/t/test_a.gd", "");
    write(ws, "game/d/test_z.gd", "");
    write(ws, "game/d/test_y.gd", "");
    let paths: Vec<String> = [
        "tests/T.csproj",
        "All.sln",
        "All.slnx",
        "game/t/test_a.gd",
        "res://d",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let (dn, gd) = classify_explicit_paths(&paths, ws, &proj).unwrap();
    assert_eq!(
        dn,
        vec![
            ws.join("tests/T.csproj"),
            ws.join("All.sln"),
            ws.join("All.slnx")
        ]
    );
    assert_eq!(
        gd,
        vec![
            "res://d/test_y.gd",
            "res://d/test_z.gd",
            "res://t/test_a.gd"
        ]
    );
}

#[test]
fn explicit_missing_path_errs() {
    let t = tempfile::tempdir().unwrap();
    let paths = vec!["nope.gd".to_string()];
    assert!(classify_explicit_paths(&paths, t.path(), t.path()).is_err());
}

#[test]
fn detects_unsupported_frameworks() {
    for (src, fw) in [
        ("extends GutTest\nfunc test_a():\n\tassert_eq(1, 2)\n", "GUT"),
        ("extends \"res://addons/gut/test.gd\"\nfunc test_a():\n\tpass\n", "GUT"),
        ("extends GdUnitTestSuite\nfunc test_a():\n\tpass\n", "GdUnit4"),
        ("extends 'res://addons/gdUnit4/src/GdUnitTestSuite.gd'\nfunc test_a():\n\tpass\n", "GdUnit4"),
    ] {
        assert_eq!(detect_unsupported_framework(src), Some(fw), "{src}");
        assert_eq!(
            classify_script(src),
            ScriptClass::UnsupportedFramework(fw),
            "{src}"
        );
    }
    assert_eq!(
        detect_unsupported_framework("extends Node\nfunc test_a():\n\tpass\n"),
        None
    );
}
