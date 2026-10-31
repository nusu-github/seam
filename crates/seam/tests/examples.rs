//! Every program in `examples/` compiles, in both profiles.

use seam::check::check;
use seam::diag;
use seam::emit::emit;
use seam::lower::{Profile, lower};
use seam::source::SourceFile;
use seam::syntax::parser::parse;

#[test]
fn every_example_compiles() {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples");
    let mut seen = 0;
    for entry in std::fs::read_dir(dir).expect("examples/ exists") {
        let path = entry.expect("a directory entry").path();
        if path.extension().is_none_or(|extension| extension != "seam") {
            continue;
        }
        seen += 1;
        let text = std::fs::read_to_string(&path).expect("the example is readable");
        let file = SourceFile::new(path.display().to_string(), text);
        let module = parse(&file).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
        let checked = check(&module).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
        for profile in [Profile::Release, Profile::Debug] {
            let program = lower(&module, &checked, profile)
                .unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
            assert!(!emit(&program).files.is_empty());
        }
    }
    assert!(seen >= 10, "only {seen} examples found");
}
