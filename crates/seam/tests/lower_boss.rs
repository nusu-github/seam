//! The lowering reproduces the worked example of `docs/design.md` section 5
//! from source, and lowers the complete example of the syntax document.

use seam::check::check;
use seam::diag;
use seam::emit::emit;
use seam::examples;
use seam::lower::lower;
use seam::source::SourceFile;
use seam::syntax::parser::parse;

const DESIGN_EXAMPLE: &str = "namespace ns

entity Boss : minecraft:zombie {
    score hp: int
    tag   enraged
    invariant hp >= 0

    fn hit(dmg: int)
        requires dmg > 0
        ensures  hp == old(hp) - dmg || hp == 0
    {
        hp = max(hp - dmg, 0)
        if hp < 100 { enraged = true }
    }
}

fn pulse() at {
    for b in @e[Boss, distance <= 10] { b.hit(5) }
}

tick {
    for p in @a at p { pulse() }
}
";

fn compile(name: &str, text: &str) -> seam::mir::Program {
    let file = SourceFile::new(name, text);
    let module = parse(&file).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let checked = check(&module).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    lower(&module, &checked).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)))
}

#[test]
fn the_design_example_lowers_to_the_hand_built_program() {
    let from_source = emit(&compile("design.seam", DESIGN_EXAMPLE));
    let hand_built = emit(&examples::boss());
    for path in [
        "data/ns/function/boss/hit.mcfunction",
        "data/ns/function/pulse.mcfunction",
        "data/ns/function/tick.mcfunction",
    ] {
        assert_eq!(
            from_source.files.get(path),
            hand_built.files.get(path),
            "{path}"
        );
    }
    assert_eq!(
        from_source
            .files
            .get("data/ns/function/load.mcfunction")
            .map(String::as_str),
        Some(
            "# ns:load  {}\nscoreboard objectives add hp dummy\nscoreboard objectives add seam dummy\n"
        )
    );
    insta::assert_snapshot!(from_source.dump());
}

#[test]
fn the_syntax_example_lowers() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/boss.seam");
    let text = std::fs::read_to_string(path).expect("examples/boss.seam exists");
    let pack = emit(&compile("examples/boss.seam", &text));
    insta::assert_snapshot!(pack.dump());
}
