//! Golden test of the parser on the complete example of `docs/syntax.md`.

use mcpp::diag;
use mcpp::source::SourceFile;
use mcpp::syntax::parser::parse;

fn example() -> SourceFile {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/boss.mcpp");
    let text = std::fs::read_to_string(path).expect("examples/boss.mcpp exists");
    SourceFile::new("examples/boss.mcpp", text)
}

#[test]
fn boss_example_parses() {
    let file = example();
    let module = match parse(&file) {
        Ok(module) => module,
        Err(diagnostics) => panic!("{}", diag::render(&file, &diagnostics)),
    };
    assert_eq!(module.namespace.name, "boss_fight");
    insta::assert_debug_snapshot!(module);
}
