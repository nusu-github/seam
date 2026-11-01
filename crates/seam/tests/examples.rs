//! Every program in `examples/` and `tools/programs/` compiles in both
//! profiles, and its data pack is pinned: a change in what the compiler
//! writes for any of them shows up as a snapshot diff, reviewed with
//! `cargo insta review`.

use std::path::Path;

use seam::check::check;
use seam::diag;
use seam::emit::emit;
use seam::lower::{Profile, lower};
use seam::source::SourceFile;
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
    let checked = check(&module).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let mut out = String::new();
    for (label, profile) in [("release", Profile::Release), ("debug", Profile::Debug)] {
        let program = lower(&module, &checked, profile)
            .unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
        let pack = emit(&program);
        assert!(!pack.files.is_empty());
        out.push_str(&format!("######## {label}\n\n"));
        out.push_str(&pack.dump());
    }
    out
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
