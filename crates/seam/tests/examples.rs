//! Every program in `examples/` and `tools/programs/` compiles in both
//! profiles, and its data pack is pinned: a change in what the compiler
//! writes for any of them shows up as a snapshot diff, reviewed with
//! `cargo insta review`. The program in `tools/programs/multi/` is loaded
//! through its imports (spec 3.10).

use std::path::Path;

use seam::check::check;
use seam::diag;
use seam::emit::emit;
use seam::load::load;
use seam::lower::{Profile, lower};
use seam::source::{SourceFile, SourceMap};
use seam::syntax::ast::Module;
use seam::syntax::parser::parse;

/// The release and the debug pack of a source file, one after the other.
fn packs(path: &Path) -> String {
    let text = std::fs::read_to_string(path).expect("the program is readable");
    let name = path
        .file_name()
        .expect("a file")
        .to_string_lossy()
        .into_owned();
    let file = SourceFile::new(name, text);
    let module = parse(&file).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let mut map = SourceMap::default();
    map.add(file);
    packs_of(&map, &module)
}

fn packs_of(map: &SourceMap, module: &Module) -> String {
    let checked = check(module).unwrap_or_else(|d| panic!("{}", diag::render_map(map, &d)));
    let mut out = String::new();
    for (label, profile) in [("release", Profile::Release), ("debug", Profile::Debug)] {
        let program = lower(module, &checked, profile)
            .unwrap_or_else(|d| panic!("{}", diag::render_map(map, &d)));
        let pack = emit(&program);
        assert!(!pack.files.is_empty());
        out.push_str(&format!("######## {label}\n\n"));
        out.push_str(&pack.dump());
    }
    out
}

#[test]
fn a_program_saved_with_crlf_builds_the_pack_of_lf() {
    // #126: the build id hashes spans, which line ends would move.
    let path = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/boss.seam"
    ));
    let text = std::fs::read_to_string(path).expect("the program is readable");
    let lf = text.replace("\r\n", "\n");
    let crlf = lf.replace('\n', "\r\n");
    let pack = |text: &str| {
        let file = SourceFile::new("boss.seam", text);
        let module = parse(&file).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
        let mut map = SourceMap::default();
        map.add(file);
        packs_of(&map, &module)
    };
    assert_eq!(pack(&lf), pack(&crlf));
}

#[test]
fn the_multi_file_program_builds_the_same_pack() {
    let root = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/programs/multi/main.seam"
    ));
    let loaded = load(root, &mut |path| std::fs::read_to_string(path))
        .unwrap_or_else(|(map, d)| panic!("{}", diag::render_map(&map, &d)));
    assert_eq!(loaded.map.files().len(), 3);
    insta::assert_snapshot!(packs_of(&loaded.map, &loaded.module));
}

#[test]
fn the_multi_file_program_reports_its_tick() {
    let root = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/programs/multi/main.seam"
    ));
    let loaded = load(root, &mut |path| std::fs::read_to_string(path))
        .unwrap_or_else(|(map, d)| panic!("{}", diag::render_map(&map, &d)));
    let checked =
        check(&loaded.module).unwrap_or_else(|d| panic!("{}", diag::render_map(&loaded.map, &d)));
    let program = lower(&loaded.module, &checked, Profile::Release)
        .unwrap_or_else(|d| panic!("{}", diag::render_map(&loaded.map, &d)));
    insta::assert_snapshot!(seam::tick::tick_report(&program));
}

#[test]
fn the_arena_example_builds_the_same_pack_and_warns_nothing() {
    let root = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/11_arena/main.seam"
    ));
    let loaded = load(root, &mut |path| std::fs::read_to_string(path))
        .unwrap_or_else(|(map, d)| panic!("{}", diag::render_map(&map, &d)));
    assert_eq!(loaded.map.files().len(), 5);
    let checked =
        check(&loaded.module).unwrap_or_else(|d| panic!("{}", diag::render_map(&loaded.map, &d)));
    assert!(
        checked.warnings.is_empty(),
        "{}",
        diag::render_map(&loaded.map, &checked.warnings)
    );
    insta::assert_snapshot!(packs_of(&loaded.map, &loaded.module));
}

#[test]
fn the_arena_example_reports_its_tick() {
    let root = Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../examples/11_arena/main.seam"
    ));
    let loaded = load(root, &mut |path| std::fs::read_to_string(path))
        .unwrap_or_else(|(map, d)| panic!("{}", diag::render_map(&map, &d)));
    let checked =
        check(&loaded.module).unwrap_or_else(|d| panic!("{}", diag::render_map(&loaded.map, &d)));
    let program = lower(&loaded.module, &checked, Profile::Release)
        .unwrap_or_else(|d| panic!("{}", diag::render_map(&loaded.map, &d)));
    insta::assert_snapshot!(seam::tick::tick_report(&program));
}

/// `seam cost --tick` of a program's release build.
fn tick_of(path: &Path) -> String {
    let text = std::fs::read_to_string(path).expect("the program is readable");
    let file = SourceFile::new("t.seam", text);
    let module = parse(&file).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let checked = check(&module).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let program = lower(&module, &checked, Profile::Release)
        .unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    seam::tick::tick_report(&program)
}

#[test]
fn every_example_reports_its_tick() {
    insta::glob!("../../../examples", "*.seam", |path| {
        insta::assert_snapshot!(tick_of(path));
    });
}

/// Every probe, not a list of those with per-tick code: a probe with none
/// pins that nothing runs per tick (#269).
#[test]
fn every_probe_program_reports_its_tick() {
    insta::glob!("../../../tools/programs", "*.seam", |path| {
        insta::assert_snapshot!(tick_of(path));
    });
}

#[test]
fn every_example_builds_the_same_pack() {
    insta::glob!("../../../examples", "*.seam", |path| {
        insta::assert_snapshot!(packs(path));
    });
}

#[test]
fn every_probe_program_builds_the_same_pack() {
    insta::glob!("../../../tools/programs", "*.seam", |path| {
        insta::assert_snapshot!(packs(path));
    });
}
