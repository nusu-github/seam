//! The complete example of `docs/syntax.md` passes the checker.

use seam_base::diag;
use seam_base::source::SourceFile;
use seam_check::check;
use seam_syntax::parser::parse;

#[test]
fn boss_example_checks() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/boss.seam");
    let text = std::fs::read_to_string(path).expect("examples/boss.seam exists");
    let file = SourceFile::new("examples/boss.seam", text);
    let module = parse(&file).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let checked = match check(&module) {
        Ok(checked) => checked,
        Err(diagnostics) => panic!("{}", diag::render(&file, &diagnostics)),
    };
    assert!(
        checked.warnings.is_empty(),
        "{}",
        diag::render(&file, &checked.warnings)
    );
    let boss = checked
        .symbols
        .class_named("Boss")
        .expect("Boss is declared");
    assert_eq!(checked.symbols.vanilla_type(boss), Some("minecraft:zombie"));
    assert_eq!(checked.symbols.class(boss).methods.len(), 3);
    assert_eq!(checked.symbols.functions.len(), 2);
    assert!(!checked.types.is_empty());
}
