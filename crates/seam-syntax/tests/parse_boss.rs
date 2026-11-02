//! Golden test of the parser on the complete example of `docs/syntax.md`.

use seam_base::diag;
use seam_base::source::SourceFile;
use seam_syntax::parser::parse;

fn example() -> SourceFile {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/boss.seam");
    let text = std::fs::read_to_string(path).expect("examples/boss.seam exists");
    SourceFile::new("examples/boss.seam", text)
}

#[test]
fn boss_example_parses() {
    let file = example();
    let module = match parse(&file) {
        Ok(module) => module,
        Err(diagnostics) => panic!("{}", diag::render(&file, &diagnostics)),
    };
    assert_eq!(module.namespace.as_ref().unwrap().name, "boss_fight");
    insta::assert_debug_snapshot!(module);
}
