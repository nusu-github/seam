//! The rules of several files and `import` (spec 3.10, D38): the loader
//! reads the root and the files it names once each, one namespace per pack,
//! `namespace` optional in an imported file, and diagnostics name the file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use seam::check::check;
use seam::diag;
use seam::load::{Loaded, load};
use seam::syntax::ast::Item;

/// Load `root` from files held in memory, keyed by path.
fn load_mem(files: &[(&str, &str)], root: &str) -> Result<Loaded, String> {
    let files: HashMap<PathBuf, String> = files
        .iter()
        .map(|(path, text)| (normalize(Path::new(path)), (*text).to_owned()))
        .collect();
    let mut read = |path: &Path| {
        files
            .get(&normalize(path))
            .cloned()
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no such file"))
    };
    load(Path::new(root), &mut read)
        .map_err(|(map, diagnostics)| diag::render_map(&map, &diagnostics))
}

fn normalize(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut out = PathBuf::new();
    for component in absolute.components() {
        match component {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// The errors of checking the loaded program, rendered.
fn check_errors(loaded: &Loaded) -> String {
    match check(&loaded.module) {
        Ok(_) => String::new(),
        Err(diagnostics) => diag::render_map(&loaded.map, &diagnostics),
    }
}

#[test]
fn an_imported_file_inherits_the_namespace_and_its_items_come_first() {
    let loaded = load_mem(
        &[
            ("/p/main.seam", "namespace t\nimport \"lib/zone\"\nimport \"waves.seam\"\nscore a: int\ntick { a = 1 }\n"),
            ("/p/lib/zone.seam", "const R = 2\ntick { }\n"),
            ("/p/waves.seam", "namespace t\nimport \"main\"\nscore b: int\n"),
        ],
        "/p/main.seam",
    )
    .unwrap();
    assert_eq!(loaded.module.namespace.as_ref().unwrap().name, "t");
    assert_eq!(loaded.map.files().len(), 3);
    let kinds: Vec<&str> = loaded
        .module
        .items
        .iter()
        .map(|item| match item {
            Item::Const(_) => "const",
            Item::Tick(_) => "tick",
            Item::Global(decl) => decl.name.name.as_str(),
            Item::Import(_) => panic!("imports are resolved"),
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["const", "tick", "b", "a", "tick"]);
    assert_eq!(check_errors(&loaded), "");
}

#[test]
fn the_root_must_declare_the_namespace() {
    let rendered = load_mem(&[("/p/main.seam", "score a: int\n")], "/p/main.seam").unwrap_err();
    assert!(
        rendered.contains("the root file `") && rendered.contains("declares no `namespace`"),
        "{rendered}"
    );
}

#[test]
fn an_imported_file_may_not_declare_another_namespace() {
    let rendered = load_mem(
        &[
            ("/p/main.seam", "namespace t\nimport \"other\"\n"),
            ("/p/other.seam", "namespace u\nscore a: int\n"),
        ],
        "/p/main.seam",
    )
    .unwrap_err();
    assert!(
        rendered.contains("declares namespace `u`, but the root file is `t`"),
        "{rendered}"
    );
    // The label is drawn in the imported file.
    assert!(rendered.contains("other.seam:1:11"), "{rendered}");
}

#[test]
fn a_missing_file_is_reported_at_the_import() {
    let rendered = load_mem(
        &[("/p/main.seam", "namespace t\nimport \"lib/none\"\n")],
        "/p/main.seam",
    )
    .unwrap_err();
    assert!(rendered.contains("cannot read `"), "{rendered}");
    assert!(rendered.contains("imported here"), "{rendered}");
    assert!(rendered.contains("main.seam:2:8"), "{rendered}");
}

#[test]
fn a_file_cannot_import_itself_and_imports_go_first() {
    let rendered = load_mem(
        &[("/p/main.seam", "namespace t\nimport \"main\"\n")],
        "/p/main.seam",
    )
    .unwrap_err();
    assert!(
        rendered.contains("a file cannot import itself"),
        "{rendered}"
    );
    let rendered = load_mem(
        &[("/p/main.seam", "namespace t\nscore a: int\nimport \"x\"\n")],
        "/p/main.seam",
    )
    .unwrap_err();
    assert!(
        rendered.contains("`import` goes at the top of the file"),
        "{rendered}"
    );
}

#[test]
fn a_name_declared_in_two_files_is_an_error_at_the_second() {
    let loaded = load_mem(
        &[
            (
                "/p/main.seam",
                "namespace t\nimport \"other\"\nscore a: int\n",
            ),
            ("/p/other.seam", "score a: int\n"),
        ],
        "/p/main.seam",
    )
    .unwrap();
    let rendered = check_errors(&loaded);
    assert!(rendered.contains("`a` is already declared"), "{rendered}");
    // The imported file's items come first, so the root's is the second.
    assert!(rendered.contains("main.seam:3:7"), "{rendered}");
}

#[test]
fn a_diagnostic_in_an_imported_file_points_into_that_file() {
    let loaded = load_mem(
        &[
            ("/p/main.seam", "namespace t\nimport \"other\"\n"),
            (
                "/p/other.seam",
                "// a comment line\nfn f() { particle minecraft:flame ~ ~ ~ 0 0 0 0 1 }\n",
            ),
        ],
        "/p/main.seam",
    )
    .unwrap();
    let rendered = check_errors(&loaded);
    assert!(rendered.contains("other.seam:2:"), "{rendered}");
    assert!(
        rendered.contains("requires a position")
            || rendered.contains("needs a position")
            || rendered.contains("position"),
        "{rendered}"
    );
}

#[test]
fn an_imported_file_reads_the_roots_constants() {
    // The imported file's items come first, so its constant reads one the
    // root declares later (spec 3.4).
    let loaded = load_mem(
        &[
            (
                "/p/main.seam",
                "namespace t\nimport \"ring\"\nconst R = 3.0\nconst N = 16\n",
            ),
            (
                "/p/ring.seam",
                "const STEP = 6.2831853 / float(N)\nfn ring() at { const for i in 0..N { const dx = cos(float(i) * STEP) * R\n particle minecraft:flame ~${dx} ~ ~ 0 0 0 0 1 } }\n",
            ),
        ],
        "/p/main.seam",
    )
    .unwrap();
    assert_eq!(check_errors(&loaded), "");
}

#[test]
fn summon_recognizes_a_class_declared_in_another_file() {
    let loaded = load_mem(
        &[
            (
                "/p/main.seam",
                "namespace t\nimport \"mobs\"\nfn spawn() at { summon Grunt\n summon Grunt { hp = 50 } }\n",
            ),
            (
                "/p/mobs.seam",
                "entity Grunt : minecraft:zombie { score hp: int = 20 }\n",
            ),
        ],
        "/p/main.seam",
    )
    .unwrap();
    assert_eq!(check_errors(&loaded), "");
}
