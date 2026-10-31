//! The lowering reproduces the worked example of `docs/design.md` section 5
//! from source, and lowers the complete example of the syntax document.

use seam::check::check;
use seam::diag;
use seam::emit::emit;
use seam::examples;
use seam::lower::{Profile, lower};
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

fn compile(name: &str, text: &str, profile: Profile) -> seam::mir::Program {
    let file = SourceFile::new(name, text);
    let module = parse(&file).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let checked = check(&module).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    lower(&module, &checked, profile).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)))
}

#[test]
fn the_design_example_lowers_to_the_hand_built_program() {
    let from_source = emit(&compile("design.seam", DESIGN_EXAMPLE, Profile::Release));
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
    let pack = emit(&compile("examples/boss.seam", &text, Profile::Release));
    insta::assert_snapshot!(pack.dump());
}

/// The commands of one function of a pack, without the header line.
fn commands(pack: &seam::emit::Datapack, path: &str) -> Vec<String> {
    let key = format!("data/ns/function/{path}.mcfunction");
    pack.files
        .get(&key)
        .unwrap_or_else(|| panic!("no {key}"))
        .lines()
        .skip(1)
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_design_example_in_debug_wraps_the_contracts() {
    let pack = emit(&compile("design.seam", DESIGN_EXAMPLE, Profile::Debug));
    assert_eq!(
        commands(&pack, "boss/hit"),
        [
            "execute unless score #boss.hit.dmg seam matches 1.. run return run function ns:_dbg/boss.hit.requires",
            "execute unless score @s hp matches 0.. run return run function ns:_dbg/boss.invariant",
            "scoreboard players operation #boss.hit.old.hp seam = @s hp",
            "function ns:boss/hit.body",
            r##"execute unless predicate {type:"minecraft:int_value_check",value:{type:"minecraft:score",target:"this",score:"hp",fallback:{type:"minecraft:div",left:1,right:0}},test:{type:"minecraft:sub",left:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#boss.hit.old.hp"},score:"seam",fallback:{type:"minecraft:div",left:1,right:0}},right:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#boss.hit.dmg"},score:"seam",fallback:{type:"minecraft:div",left:1,right:0}}}} unless score @s hp matches 0 run function ns:_dbg/boss.hit.ensures"##,
            "execute unless score @s hp matches 0.. run function ns:_dbg/boss.invariant",
        ]
    );
    assert_eq!(
        commands(&pack, "boss/hit.body"),
        [
            r##"execute store result score @s hp run compute default integer {type:"minecraft:max",inputs:[{type:"minecraft:sub",left:{type:"minecraft:score",target:"this",score:"hp",fallback:{type:"minecraft:div",left:1,right:0}},right:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#boss.hit.dmg"},score:"seam",fallback:{type:"minecraft:div",left:1,right:0}}},0]}"##,
            "execute if score @s hp matches ..99 run tag @s add enraged",
        ]
    );
    insta::assert_snapshot!(pack.dump());
}

#[test]
fn the_syntax_example_lowers_in_debug() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/boss.seam");
    let text = std::fs::read_to_string(path).expect("examples/boss.seam exists");
    let pack = emit(&compile("examples/boss.seam", &text, Profile::Debug));
    insta::assert_snapshot!(pack.dump());
}
