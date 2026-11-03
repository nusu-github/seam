//! Shapes the lowering must produce, one construct each.

use seam::check::check;
use seam::diag;
use seam::emit::emit;
use seam::lower::{Profile, lower};
use seam::source::SourceFile;
use seam::syntax::parser::parse;

const HEADER: &str = "namespace t\nentity Boss : minecraft:zombie {\n  score hp: int = 100\n  tag enraged\n  fn hit(dmg: int) { hp = hp - dmg }\n  async fn phase2() { await 1t }\n}\n";

/// The commands of function `path` after lowering `HEADER` plus `body`.
fn function(body: &str, path: &str) -> Vec<String> {
    compiled(body, path, Profile::Release)
}

/// The same in a debug build.
fn debug(body: &str, path: &str) -> Vec<String> {
    compiled(body, path, Profile::Debug)
}

fn compiled(body: &str, path: &str, profile: Profile) -> Vec<String> {
    let source = format!("{HEADER}{body}");
    let file = SourceFile::new("t.seam", source);
    let module = parse(&file).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let checked = check(&module).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let program =
        lower(&module, &checked, profile).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let pack = emit(&program);
    let key = format!("data/t/function/{path}.mcfunction");
    let text = pack
        .files
        .get(&key)
        .unwrap_or_else(|| panic!("no {key} in {:?}", pack.files.keys().collect::<Vec<_>>()));
    text.lines().skip(1).map(str::to_owned).collect()
}

/// `load` without the build id lines of design 3.8, whose hash changes
/// with the program.
fn without_build(lines: Vec<String>) -> Vec<String> {
    lines
        .into_iter()
        .filter(|line| !line.contains("$build") && !line.contains("_rt/rebuild"))
        .collect()
}

/// The messages of the lowering's diagnostics for `HEADER` plus `body`, in a
/// release build; empty when it lowers.
fn lowering_errors(body: &str) -> Vec<String> {
    let source = format!("{HEADER}{body}");
    let file = SourceFile::new("t.seam", source);
    let module = parse(&file).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let checked = check(&module).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    match lower(&module, &checked, Profile::Release) {
        Ok(_) => Vec::new(),
        Err(diagnostics) => diagnostics.into_iter().map(|d| d.message).collect(),
    }
}

/// The chain cost of function `path`, as `seam cost` prints it, for
/// `HEADER` plus `body` in a release build.
fn cost_of(body: &str, path: &str) -> String {
    let source = format!("{HEADER}{body}");
    let file = SourceFile::new("t.seam", source);
    let module = parse(&file).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let checked = check(&module).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let program = lower(&module, &checked, Profile::Release)
        .unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let id = program
        .functions
        .iter()
        .position(|f| f.path == path)
        .unwrap_or_else(|| panic!("no function {path}"));
    match seam::cost::chain_cost(&program, seam::mir::FnId(id)) {
        Ok(cost) => cost.to_string(),
        Err(error) => format!("unbounded ({error})"),
    }
}

#[test]
fn arithmetic_is_destination_driven() {
    insta::assert_snapshot!(function("fn f() as Boss { hp = hp - 3 }\n", "f").join("\n"), @"scoreboard players remove @s hp 3");
    insta::assert_snapshot!(function("fn f() as Boss { hp = max(hp - 3, 0) }\n", "f").join("\n"), @r#"execute store result score @s hp run compute default integer {type:"minecraft:max",inputs:[{type:"minecraft:sub",left:{type:"minecraft:score",target:"this",score:"hp"},right:3},0]}"#);
    insta::assert_snapshot!(function("fn f() as Boss { score x = 2; hp = x * hp }\n", "f").join("\n"), @r##"
    scoreboard players set #f.x t.seam 2
    execute store result score @s hp run compute default integer {type:"minecraft:mul",inputs:[{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#f.x"},score:"t.seam"},{type:"minecraft:score",target:"this",score:"hp"}]}
    "##);
    insta::assert_snapshot!(function("score g: int\nfn f() { g = g * 7 }\n", "f").join("\n"), @"scoreboard players operation #g t.seam *= #$c7 t.seam");
    insta::assert_snapshot!(without_build(function("score g: int\nfn f() { g = g * 7 }\n", "load")).join("\n"), @"
    scoreboard objectives add hp dummy
    scoreboard objectives add t.co.boss.phase2.pc dummy
    scoreboard objectives add t.co.boss.phase2.wake dummy
    scoreboard objectives add t.seam dummy
    scoreboard players set #$c7 t.seam 7
    execute unless score #g t.seam = #g t.seam run scoreboard players set #g t.seam 0
    ");
}

#[test]
fn conditions_fold_into_execute() {
    insta::assert_snapshot!(function(
            "fn f() as Boss { if hp < 100 && !enraged { enraged = true } }\n",
            "f"
        ).join("\n"), @"execute if score @s hp matches ..99 unless entity @s[tag=enraged] run tag @s add enraged");
    insta::assert_snapshot!(function("fn f() as Boss { if hp < 1 || hp > 9 { kill @s } }\n", "f").join("\n"), @"
    scoreboard players set #f.$t0 t.seam 0
    execute if score @s hp matches ..0 run scoreboard players set #f.$t0 t.seam 1
    execute if score @s hp matches 10.. run scoreboard players set #f.$t0 t.seam 1
    execute if score #f.$t0 t.seam matches 1 run kill @s
    ");
    insta::assert_snapshot!(function(
            "fn f() as Boss { if hp < 5 { hp = 5 } else { hp = 1 } }\n",
            "f"
        ).join("\n"), @"
    execute store success score #f.$t0 t.seam if score @s hp matches ..4
    execute if score #f.$t0 t.seam matches 1 run scoreboard players set @s hp 5
    execute if score #f.$t0 t.seam matches 0 run scoreboard players set @s hp 1
    ");
}

#[test]
fn forks_inline_one_command_and_hoist_constant_arguments() {
    insta::assert_snapshot!(function(
            "fn f() at { for b in @e[Boss, distance <= 4] { b.hit(2) } }\n",
            "f"
        ).join("\n"), @"
    scoreboard players set #boss.hit.dmg t.seam 2
    execute as @e[type=zombie,tag=t.Boss,distance=..4] run function t:boss/hit
    ");
    insta::assert_snapshot!(function(
            "fn f() { for b in @e[Boss] at b { b.hp = 1; kill @s } }\n",
            "f"
        ).join("\n"), @"execute as @e[type=zombie,tag=t.Boss] at @s run function t:f.0");
    insta::assert_snapshot!(function(
            "fn f() { for b in @e[Boss] at b { b.hp = 1; kill @s } }\n",
            "f.0"
        ).join("\n"), @"
    scoreboard players set @s hp 1
    kill @s
    ");
}

const NESTED: &str = "entity Inner : minecraft:zombie {\n  score hp: int\n  fn leaf(x: int) { hp = hp - x }\n  fn mid() { this.leaf(9) }\n}\n";

#[test]
fn an_argument_stays_in_the_fork_when_another_call_can_overwrite_it() {
    for (body, expected) in [
        (
            "b.leaf(5); b.mid()",
            [
                "scoreboard players set #inner.leaf.x t.seam 5",
                "function t:inner/leaf",
                "function t:inner/mid",
            ],
        ),
        (
            "b.mid(); b.leaf(5)",
            [
                "function t:inner/mid",
                "scoreboard players set #inner.leaf.x t.seam 5",
                "function t:inner/leaf",
            ],
        ),
    ] {
        let source = format!("{NESTED}fn f() {{ for b in @e[Inner] {{ {body} }} }}\n");
        assert_eq!(function(&source, "f.0"), expected, "{body}");
        assert_eq!(
            function(&source, "f"),
            ["execute as @e[type=zombie,tag=t.Inner] run function t:f.0"],
            "{body}"
        );
    }
}

#[test]
fn a_set_that_is_not_an_argument_runs_only_when_the_fork_matches() {
    insta::assert_snapshot!(function(
            "score found: int\nfn f() { if let b = @e[Boss, limit = 1] { found = 1 } }\n",
            "f"
        ).join("\n"), @"execute as @e[type=zombie,tag=t.Boss,limit=1] run scoreboard players set #found t.seam 1");
    insta::assert_snapshot!(function("fn f() { score n = 0; for b in @e[Boss] { n = 1 } }\n", "f").join("\n"), @"
    scoreboard players set #f.n t.seam 0
    execute as @e[type=zombie,tag=t.Boss] run scoreboard players set #f.n t.seam 1
    ");
    insta::assert_snapshot!(function(
            "score g: int\nfn bump() { g = g + 1 }\nfn f() { for b in @e[Boss] { g = 5; bump() } }\n",
            "f.0"
        ).join("\n"), @"
    scoreboard players set #g t.seam 5
    function t:bump
    ");
}

#[test]
fn if_let_uses_a_flag_when_there_is_an_else() {
    insta::assert_snapshot!(function(
            "fn f() as Boss { if let a = this.attacker { kill @s } }\n",
            "f"
        ).join("\n"), @"execute on attacker run kill @s");
    insta::assert_snapshot!(function(
            "fn f() as Boss { if let a = this.attacker { kill @s } else { hp = 0 } }\n",
            "f"
        ).join("\n"), @"
    scoreboard players set #f.$t0 t.seam 0
    execute on attacker run function t:f.0
    execute if score #f.$t0 t.seam matches 0 run scoreboard players set @s hp 0
    ");
    insta::assert_snapshot!(function(
            "fn f() as Boss { if let a = this.attacker { kill @s } else { hp = 0 } }\n",
            "f.0"
        ).join("\n"), @"
    scoreboard players set #f.$t0 t.seam 1
    kill @s
    ");
}

#[test]
fn min_and_max_at_the_ends_of_the_32_bits_neither_wrap_nor_overflow() {
    let program = |call: &str| {
        format!("score g: int\nfn f() {{\n  score x: int = g\n  x = {call}\n  g = x\n}}\n")
    };
    // The bound that leaves every score as it is emits nothing.
    insta::assert_snapshot!(function(&program("max(x, -2147483647 - 1)"), "f").join("\n"), @"
    scoreboard players operation #f.x t.seam = #g t.seam
    scoreboard players operation #g t.seam = #f.x t.seam
    ");
    insta::assert_snapshot!(function(&program("min(x, 2147483647)"), "f").join("\n"), @"
    scoreboard players operation #f.x t.seam = #g t.seam
    scoreboard players operation #g t.seam = #f.x t.seam
    ");
    // One step inside, the strict range reaches the end of the 32 bits.
    insta::assert_snapshot!(function(&program("max(x, -2147483647)"), "f").join("\n"), @"
    scoreboard players operation #f.x t.seam = #g t.seam
    execute if score #f.x t.seam matches ..-2147483648 run scoreboard players set #f.x t.seam -2147483647
    scoreboard players operation #g t.seam = #f.x t.seam
    ");
    insta::assert_snapshot!(function(&program("min(x, 2147483646)"), "f").join("\n"), @"
    scoreboard players operation #f.x t.seam = #g t.seam
    execute if score #f.x t.seam matches 2147483647.. run scoreboard players set #f.x t.seam 2147483646
    scoreboard players operation #g t.seam = #f.x t.seam
    ");
    // A `for` that ends at the lowest score never runs, and its test parses.
    insta::assert_snapshot!(function(
            "fn f() { score n = 0\n for i in 0..(-2147483647 - 1) { n = n + i } }\n",
            "f"
        ).join("\n"), @"
    scoreboard players set #f.n t.seam 0
    scoreboard players set #f.i t.seam 0
    execute if score #f.i t.seam < #f.i t.seam run function t:f.0
    ");
}

#[test]
fn loops_become_recursive_functions() {
    insta::assert_snapshot!(function(
            "fn f() { score n = 0\n for i in 0..3 { n = n + i } }\n",
            "f"
        ).join("\n"), @"
    scoreboard players set #f.n t.seam 0
    scoreboard players set #f.i t.seam 0
    execute if score #f.i t.seam matches ..2 run function t:f.0
    ");
    insta::assert_snapshot!(function(
            "fn f() { score n = 0\n for i in 0..3 { n = n + i } }\n",
            "f.0"
        ).join("\n"), @"
    scoreboard players operation #f.n t.seam += #f.i t.seam
    scoreboard players add #f.i t.seam 1
    execute if score #f.i t.seam matches ..2 run function t:f.0
    ");
    insta::assert_snapshot!(function("fn f() { score n = 5\n while n > 0 { n = n - 1 } }\n", "f").join("\n"), @"
    scoreboard players set #f.n t.seam 5
    execute if score #f.n t.seam matches 1.. run function t:f.0
    ");
}

#[test]
fn summon_calls_the_constructor_then_the_body() {
    insta::assert_snapshot!(function("fn f() at { summon Boss }\n", "f").join("\n"), @"execute summon zombie run function t:boss/new");
    insta::assert_snapshot!(function("fn f() at { summon Boss }\n", "boss/new").join("\n"), @"
    tag @s add t.Boss
    scoreboard players set @s hp 100
    ");
    insta::assert_snapshot!(function(
            "fn f() at { summon Boss { hp = 7; enraged = true } }\n",
            "f"
        ).join("\n"), @"execute summon zombie run function t:f.0");
    insta::assert_snapshot!(function(
            "fn f() at { summon Boss { hp = 7; enraged = true } }\n",
            "f.0"
        ).join("\n"), @"
    function t:boss/new
    scoreboard players set @s hp 7
    tag @s add enraged
    ");
}

#[test]
fn cancel_by_name_lowers_as_cancel_of_a_call() {
    // #138: the arguments of a call were never used.
    let elite = "entity Elite : Boss {\n  async fn rage(n: int) { await 20t }\n}\n";
    let lowered = |cancel: &str| function(&format!("{elite}fn f() as Elite {{ {cancel} }}\n"), "f");
    assert_eq!(lowered("cancel rage"), lowered("cancel rage(1)"));
    insta::assert_snapshot!(lowered("cancel rage").join("\n"), @"tag @s remove t.co.elite.rage");
    insta::assert_snapshot!(function(&format!("{elite}fn f() {{ for b in @e[Elite] {{ cancel b.rage }} }}\n"), "f").join("\n"), @"execute as @e[type=zombie,tag=t.Elite] run tag @s remove t.co.elite.rage");
}

#[test]
fn coroutines_become_state_machines() {
    let body = "entity Elite : Boss {\n  async fn rage() {\n    hp = 1\n    await 20t\n    hp = 2\n    await until hp == 0\n    kill @s\n  }\n}\nfn f() as Elite { start rage(); cancel rage() }\n";
    insta::assert_snapshot!(function(body, "f").join("\n"), @"
    function t:elite/rage
    tag @s remove t.co.elite.rage
    ");
    insta::assert_snapshot!(function(body, "elite/rage").join("\n"), @"
    tag @s add t.co.elite.rage
    scoreboard players set @s hp 1
    scoreboard players set @s t.co.elite.rage.pc 1
    execute store result score @s t.co.elite.rage.wake run time query gametime
    scoreboard players add @s t.co.elite.rage.wake 20
    schedule function t:elite/rage.wake 20t append
    ");
    insta::assert_snapshot!(function(body, "elite/rage.wake").join("\n"), @"
    execute store result score #$now t.seam run time query gametime
    execute as @e[type=zombie,tag=t.Elite,tag=t.co.elite.rage] at @s if score @s t.co.elite.rage.wake <= #$now t.seam run function t:elite/rage.resume
    ");
    insta::assert_snapshot!(function(body, "elite/rage.resume").join("\n"), @"
    execute if score @s t.co.elite.rage.pc matches 1 run return run function t:elite/rage.s1
    execute if score @s t.co.elite.rage.pc matches 2 run return run function t:elite/rage.s2
    ");
    insta::assert_snapshot!(function(body, "elite/rage.s1").join("\n"), @"
    scoreboard players set @s hp 2
    scoreboard players set @s t.co.elite.rage.pc 2
    execute store result score @s t.co.elite.rage.wake run time query gametime
    scoreboard players add @s t.co.elite.rage.wake 1
    schedule function t:elite/rage.poll 1t replace
    ");
    insta::assert_snapshot!(function(body, "elite/rage.s2").join("\n"), @"
    execute unless score @s hp matches 0 run return run function t:elite/rage.s2_wait
    kill @s
    tag @s remove t.co.elite.rage
    ");
    insta::assert_snapshot!(function(body, "elite/rage.s2_wait").join("\n"), @"
    execute store result score @s t.co.elite.rage.wake run time query gametime
    scoreboard players add @s t.co.elite.rage.wake 1
    schedule function t:elite/rage.poll 1t replace
    ");
}

#[test]
fn command_results_and_splices() {
    insta::assert_snapshot!(function(
            "const N = 3\nfn f() { score t = result of time query gametime\n say ${N} }\n",
            "f"
        ).join("\n"), @"
    execute store result score #f.t t.seam run time query gametime
    say 3
    ");
}

#[test]
fn debug_builds_wrap_contracts() {
    let elite = "entity Elite : Boss {\n  invariant hp >= 0\n  fn hurt(dmg: int) -> int requires dmg > 0 ensures hp == old(hp) - dmg || hp == 0 {\n    hp = max(hp - dmg, 0)\n    return hp\n  }\n}\n";
    let body = [
        r##"execute store result score @s hp run compute default integer {type:"minecraft:max",inputs:[{type:"minecraft:sub",left:{type:"minecraft:score",target:"this",score:"hp"},right:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#elite.hurt.dmg"},score:"t.seam"}},0]}"##,
        "return run scoreboard players get @s hp",
    ];
    // In debug the `compute` is watched: a failure is reported, and the
    // report of the body comes first in the numbering.
    let body_debug = [
        r##"execute store success score #elite.hurt.$ok t.seam store result score @s hp run compute default integer {type:"minecraft:max",inputs:[{type:"minecraft:sub",left:{type:"minecraft:score",target:"this",score:"hp"},right:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#elite.hurt.dmg"},score:"t.seam"}},0]}"##,
        "execute if score #elite.hurt.$ok t.seam matches 0 run function t:_dbg/elite.hurt.arith",
        "return run scoreboard players get @s hp",
    ];
    // A release build has no wrapper.
    assert_eq!(function(elite, "elite/hurt"), body);
    assert_eq!(
        debug(elite, "elite/hurt"),
        [
            "execute unless score @s hp = @s hp run return run function t:_dbg/elite.unset",
            "execute unless score #elite.hurt.dmg t.seam matches 1.. run return run function t:_dbg/elite.hurt.requires",
            "execute unless score @s hp matches 0.. run return run function t:_dbg/elite.invariant",
            "scoreboard players operation #elite.hurt.$old.hp t.seam = @s hp",
            "execute store result score #elite.hurt.$ret t.seam run function t:elite/hurt.body",
            // `old(hp) - dmg` is evaluated first, where its failure is
            // seen; inside a predicate it would read as false.
            r##"execute store success score #elite.hurt.$ok t.seam store result score #elite.hurt.$t0 t.seam run compute default integer {type:"minecraft:sub",left:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#elite.hurt.$old.hp"},score:"t.seam"},right:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#elite.hurt.dmg"},score:"t.seam"}}"##,
            "execute if score #elite.hurt.$ok t.seam matches 0 run function t:_dbg/elite.hurt.arith.1",
            "execute unless score @s hp = #elite.hurt.$t0 t.seam unless score @s hp matches 0 run function t:_dbg/elite.hurt.ensures",
            "execute if score @s hp = @s hp unless score @s hp matches 0.. run function t:_dbg/elite.invariant",
            "return run scoreboard players get #elite.hurt.$ret t.seam",
        ]
    );
    assert_eq!(debug(elite, "elite/hurt.body"), body_debug);
    insta::assert_snapshot!(debug(elite, "_dbg/elite.hurt.requires").join("\n"), @r##"
    tellraw @a ["",{"color":"red","text":"[seam] "},{"text":"elite/hurt: requires dmg > 0 failed"},{"text":": dmg = "},{"score":{"name":"#elite.hurt.dmg","objective":"t.seam"}}]
    return fail
    "##);
    insta::assert_snapshot!(debug(elite, "_dbg/elite.hurt.ensures").join("\n"), @r##"
    tellraw @a ["",{"color":"red","text":"[seam] "},{"text":"elite/hurt: ensures hp == old(hp) - dmg || hp == 0 failed"},{"text":": hp = "},{"score":{"name":"@s","objective":"hp"}},{"text":", old(hp) = "},{"score":{"name":"#elite.hurt.$old.hp","objective":"t.seam"}},{"text":", dmg = "},{"score":{"name":"#elite.hurt.dmg","objective":"t.seam"}}]
    return fail
    "##);
    insta::assert_snapshot!(debug(elite, "_dbg/elite.invariant").join("\n"), @r#"
    tellraw @a ["",{"color":"red","text":"[seam] "},{"text":"Elite: invariant hp >= 0 failed"},{"text":": hp = "},{"score":{"name":"@s","objective":"hp"}}]
    return fail
    "#);
}

#[test]
fn entry_checks_keep_the_body_in_place() {
    let source = "fn f() at assume count(@e[Boss]) <= 8 { say hi }\n";
    insta::assert_snapshot!(function(source, "f").join("\n"), @"say hi");
    insta::assert_snapshot!(debug(source, "f").join("\n"), @"
    execute store result score #f.$t0 t.seam if entity @e[type=zombie,tag=t.Boss]
    execute unless score #f.$t0 t.seam matches ..8 run function t:_dbg/f.assume
    say hi
    ");
    insta::assert_snapshot!(debug(source, "_dbg/f.assume").join("\n"), @r##"
    execute store result score #_dbg.f.assume.$t0 t.seam if entity @e[type=zombie,tag=t.Boss]
    tellraw @a ["",{"color":"red","text":"[seam] "},{"text":"f: assume count(@e[Boss]) <= 8 failed"},{"text":": count(@e[Boss]) = "},{"score":{"name":"#_dbg.f.assume.$t0","objective":"t.seam"}}]
    return fail
    "##);
    let alive = "fn g() as Boss requires alive requires hp > 0 { kill @s }\n";
    insta::assert_snapshot!(debug(alive, "g").join("\n"), @"
    execute unless entity @s run return run function t:_dbg/g.requires.0
    execute unless score @s hp matches 1.. run return run function t:_dbg/g.requires.1
    kill @s
    ");
}

#[test]
fn coroutines_check_contracts_at_start_and_resume() {
    let source = "entity Elite : Boss {\n  invariant hp >= 0\n  async fn rage(n: int) requires n > 0 {\n    hp = n\n    await 20t\n    hp = 2\n  }\n}\n";
    insta::assert_snapshot!(debug(source, "elite/rage").join("\n"), @"
    execute unless score @s hp = @s hp run return run function t:_dbg/elite.unset
    execute unless score #elite.rage.n t.seam matches 1.. run return run function t:_dbg/elite.rage.requires
    execute unless score @s hp matches 0.. run return run function t:_dbg/elite.invariant
    tag @s add t.co.elite.rage
    scoreboard players operation @s hp = #elite.rage.n t.seam
    scoreboard players set @s t.co.elite.rage.pc 1
    execute store result score @s t.co.elite.rage.wake run time query gametime
    scoreboard players add @s t.co.elite.rage.wake 20
    schedule function t:elite/rage.wake 20t append
    ");
    insta::assert_snapshot!(debug(source, "elite/rage.s1").join("\n"), @"
    execute if score @s hp = @s hp unless score @s hp matches 0.. run function t:_dbg/elite.invariant
    scoreboard players set @s hp 2
    tag @s remove t.co.elite.rage
    ");
}

#[test]
fn a_cost_the_compiler_cannot_count_is_marked() {
    // The line counts as one; what it runs is unknown (design 3.9, #47).
    assert_eq!(cost_of("fn f() { function other:thing }\n", "f"), "2 + ?");
    assert_eq!(cost_of("fn f() { `function other:thing` }\n", "f"), "2 + ?");
    assert_eq!(cost_of("fn f() { function #t:things }\n", "f"), "2 + ?");
    // An unchecked line is not taken apart, so its fork is unknown too; a
    // checked one is counted (D25).
    assert_eq!(
        cost_of("fn f() { `execute as @e[tag=x] run say hi` }\n", "f"),
        "2 + ?"
    );
    assert_eq!(
        cost_of("fn f() { execute as @e[tag=x] run say hi }\n", "f"),
        "2 + |@e[tag=x]|"
    );
    // A `result of` over such a line is marked too: the call, the zeroing
    // set, and the stored line (its `store` modifier and the line).
    assert_eq!(
        cost_of("fn f() { score r = result of function other:thing }\n", "f"),
        "4 + ?"
    );
    // The mark survives the calls that reach the line.
    assert_eq!(
        cost_of(
            "fn g() { function other:thing }\nfn f() { say hi; g() }\n",
            "f"
        ),
        "4 + ?"
    );
    // A vanilla `execute` that does not fork is counted as the game counts
    // it: the call, the `if`, the command.
    assert_eq!(
        cost_of(
            "fn f() { execute if score #x t.seam matches 1 run say hi }\n",
            "f"
        ),
        "3"
    );
}

#[test]
fn cost_budgets_are_checked_against_the_chain_cost() {
    let bounded = "fn f() at assume count(@e[Boss, distance <= 4]) <= 8 cost <= 30 { for b in @e[Boss, distance <= 4] { b.hit(2) } }\n";
    assert_eq!(lowering_errors(bounded), Vec::<String>::new());
    let tight = "fn f() at assume count(@e[Boss, distance <= 4]) <= 8 cost <= 9 { for b in @e[Boss, distance <= 4] { b.hit(2) } }\n";
    let errors = lowering_errors(tight);
    assert!(
        errors
            .iter()
            .any(|m| m.contains("costs up to 19 commands per chain, more than its budget of 9")),
        "{errors:?}"
    );
    let unassumed = "fn f() at cost <= 30 { for b in @e[Boss, distance <= 4] { b.hit(2) } }\n";
    let errors = lowering_errors(unassumed);
    assert!(
        errors
            .iter()
            .any(|m| m.contains("nothing bounds |@e[type=zombie,tag=t.Boss,distance=..4]|")),
        "{errors:?}"
    );
    let looping = "fn g() cost <= 5 { score n = 3\n while n > 0 { n = n - 1 } }\n";
    let errors = lowering_errors(looping);
    assert!(
        errors
            .iter()
            .any(|m| m.contains("the cost of `g` is unbounded")),
        "{errors:?}"
    );
    let players = "fn h() assume count(@a) <= 4 && 8 >= count(@e[Boss]) cost <= 80 { for p in @a { for b in @e[Boss] { b.hit(1) } } }\n";
    assert_eq!(lowering_errors(players), Vec::<String>::new());
}

#[test]
fn returns_inside_blocks_raise_a_flag_the_callers_check() {
    let early = "fn f(x: int) -> int { if x > 0 { return 1 }\n return 0 }\n";
    insta::assert_snapshot!(function(early, "f").join("\n"), @"
    scoreboard players set #f.$returned t.seam 0
    execute if score #f.x t.seam matches 1.. run function t:f.0
    execute if score #f.$returned t.seam matches 1 run return run scoreboard players get #f.$ret t.seam
    return 0
    ");
    insta::assert_snapshot!(function(early, "f.0").join("\n"), @"
    scoreboard players set #f.$ret t.seam 1
    scoreboard players set #f.$returned t.seam 1
    return 1
    ");
    let search = "fn g() -> int { for i in 0..10 { if i == 3 { return i } }\n return -1 }\n";
    insta::assert_snapshot!(function(search, "g").join("\n"), @"
    scoreboard players set #g.$returned t.seam 0
    scoreboard players set #g.i t.seam 0
    execute if score #g.i t.seam matches ..9 run function t:g.1
    execute if score #g.$returned t.seam matches 1 run return run scoreboard players get #g.$ret t.seam
    return -1
    ");
    insta::assert_snapshot!(function(search, "g.1").join("\n"), @"
    execute if score #g.i t.seam matches 3 run function t:g.0
    execute if score #g.$returned t.seam matches 1 run return run scoreboard players get #g.$ret t.seam
    scoreboard players add #g.i t.seam 1
    execute if score #g.i t.seam matches ..9 run function t:g.1
    ");
    insta::assert_snapshot!(function(search, "g.0").join("\n"), @"
    scoreboard players operation #g.$ret t.seam = #g.i t.seam
    scoreboard players set #g.$returned t.seam 1
    return 1
    ");
    let unit = "fn h(x: int) as Boss { at this { if x > 0 { return } }\n say after }\n";
    insta::assert_snapshot!(function(unit, "h").join("\n"), @"
    scoreboard players set #h.$returned t.seam 0
    execute at @s run function t:h.1
    execute if score #h.$returned t.seam matches 1 run return 1
    say after
    ");
    insta::assert_snapshot!(function(unit, "h.1").join("\n"), @"
    execute if score #h.x t.seam matches 1.. run function t:h.0
    execute if score #h.$returned t.seam matches 1 run return 1
    ");
    insta::assert_snapshot!(function(unit, "h.0").join("\n"), @"
    scoreboard players set #h.$returned t.seam 1
    return 1
    ");
}

#[test]
fn a_return_in_a_coroutine_ends_the_instance() {
    let body = "entity Elite : Boss {\n  async fn rage() {\n    hp = 1\n    await 20t\n    if hp == 0 { return }\n    hp = 2\n  }\n}\n";
    insta::assert_snapshot!(function(body, "elite/rage.s1").join("\n"), @"
    scoreboard players set #elite.rage.$returned t.seam 0
    execute if score @s hp matches 0 run function t:elite/rage.s1.0
    execute if score #elite.rage.$returned t.seam matches 1 run return 1
    scoreboard players set @s hp 2
    tag @s remove t.co.elite.rage
    ");
    insta::assert_snapshot!(function(body, "elite/rage.s1.0").join("\n"), @"
    tag @s remove t.co.elite.rage
    scoreboard players set #elite.rage.$returned t.seam 1
    return 1
    ");
}

#[test]
fn awaits_inside_blocks_split_the_coroutine_into_continuations() {
    let body = "entity Elite : Boss {\n  async fn rage() {\n    hp = 1\n    if enraged {\n      await 10t\n      hp = 2\n    }\n    hp = 3\n  }\n}\n";
    insta::assert_snapshot!(function(body, "elite/rage").join("\n"), @"
    tag @s add t.co.elite.rage
    scoreboard players set @s hp 1
    execute store success score #elite.rage.$t0 t.seam if entity @s[tag=enraged]
    execute if score #elite.rage.$t0 t.seam matches 1 run function t:elite/rage.0
    execute if score #elite.rage.$t0 t.seam matches 0 run function t:elite/rage.k1
    ");
    insta::assert_snapshot!(function(body, "elite/rage.0").join("\n"), @"
    scoreboard players set @s t.co.elite.rage.pc 1
    execute store result score @s t.co.elite.rage.wake run time query gametime
    scoreboard players add @s t.co.elite.rage.wake 10
    schedule function t:elite/rage.wake 10t append
    ");
    insta::assert_snapshot!(function(body, "elite/rage.s1").join("\n"), @"
    scoreboard players set @s hp 2
    function t:elite/rage.k1
    ");
    insta::assert_snapshot!(function(body, "elite/rage.k1").join("\n"), @"
    scoreboard players set @s hp 3
    tag @s remove t.co.elite.rage
    ");
    insta::assert_snapshot!(function(body, "elite/rage.resume").join("\n"), @"execute if score @s t.co.elite.rage.pc matches 1 run return run function t:elite/rage.s1");
}

#[test]
fn a_loop_that_awaits_resumes_into_its_head() {
    let pace = "entity Elite : Boss {\n  async fn pace() {\n    while hp > 0 {\n      hp = hp - 1\n      await 1t\n    }\n  }\n}\n";
    insta::assert_snapshot!(function(pace, "elite/pace").join("\n"), @"
    tag @s add t.co.elite.pace
    function t:elite/pace.0
    ");
    insta::assert_snapshot!(function(pace, "elite/pace.0").join("\n"), @"
    execute store success score #elite.pace.$t0 t.seam if score @s hp matches 1..
    execute if score #elite.pace.$t0 t.seam matches 1 run function t:elite/pace.0.0
    execute if score #elite.pace.$t0 t.seam matches 0 run tag @s remove t.co.elite.pace
    ");
    insta::assert_snapshot!(function(pace, "elite/pace.0.0").join("\n"), @"
    scoreboard players remove @s hp 1
    scoreboard players set @s t.co.elite.pace.pc 1
    execute store result score @s t.co.elite.pace.wake run time query gametime
    scoreboard players add @s t.co.elite.pace.wake 1
    schedule function t:elite/pace.wake 1t append
    ");
    insta::assert_snapshot!(function(pace, "elite/pace.resume").join("\n"), @"execute if score @s t.co.elite.pace.pc matches 1 run return run function t:elite/pace.0");
    let count = "entity Elite : Boss {\n  async fn count(n: int) {\n    for i in 0..n { await 5t }\n    hp = 9\n  }\n}\n";
    insta::assert_snapshot!(function(count, "elite/count").join("\n"), @"
    tag @s add t.co.elite.count
    scoreboard players operation @s t.co.elite.count.n = #elite.count.n t.seam
    scoreboard players set @s t.co.elite.count.i 0
    scoreboard players operation @s t.co.elite.count.i.bound = @s t.co.elite.count.n
    function t:elite/count.0
    ");
    insta::assert_snapshot!(function(count, "elite/count.0").join("\n"), @"
    execute if score @s t.co.elite.count.i < @s t.co.elite.count.i.bound run function t:elite/count.0.1
    execute unless score @s t.co.elite.count.i < @s t.co.elite.count.i.bound run function t:elite/count.k1
    ");
    insta::assert_snapshot!(function(count, "elite/count.0.0").join("\n"), @"
    scoreboard players add @s t.co.elite.count.i 1
    function t:elite/count.0
    ");
    insta::assert_snapshot!(function(count, "elite/count.0.1").join("\n"), @"
    scoreboard players set @s t.co.elite.count.pc 1
    execute store result score @s t.co.elite.count.wake run time query gametime
    scoreboard players add @s t.co.elite.count.wake 5
    schedule function t:elite/count.wake 5t append
    ");
    insta::assert_snapshot!(function(count, "elite/count.resume").join("\n"), @"execute if score @s t.co.elite.count.pc matches 1 run return run function t:elite/count.0.0");
    insta::assert_snapshot!(without_build(function(count, "load")).join("\n"), @"
    scoreboard objectives add hp dummy
    scoreboard objectives add t.co.boss.phase2.pc dummy
    scoreboard objectives add t.co.boss.phase2.wake dummy
    scoreboard objectives add t.co.elite.count.i dummy
    scoreboard objectives add t.co.elite.count.i.bound dummy
    scoreboard objectives add t.co.elite.count.n dummy
    scoreboard objectives add t.co.elite.count.pc dummy
    scoreboard objectives add t.co.elite.count.wake dummy
    scoreboard objectives add t.seam dummy
    ");
}

#[test]
fn recursive_calls_save_the_callers_registers_on_the_nbt_stack() {
    let fact = "fn fact(n: int) -> int { if n <= 1 { return 1 }\n return n * fact(n - 1) }\n";
    insta::assert_snapshot!(function(fact, "fact").join("\n"), @r##"
    scoreboard players set #fact.$returned t.seam 0
    execute if score #fact.n t.seam matches ..1 run function t:fact.0
    execute if score #fact.$returned t.seam matches 1 run return run scoreboard players get #fact.$ret t.seam
    scoreboard players operation #fact.$t0 t.seam = #fact.n t.seam
    data modify storage t:seam/stack frames append value {}
    execute store result storage t:seam/stack frames[-1]."#fact.n" int 1 run scoreboard players get #fact.n t.seam
    execute store result storage t:seam/stack frames[-1]."#fact.$t0" int 1 run scoreboard players get #fact.$t0 t.seam
    scoreboard players remove #fact.n t.seam 1
    execute store result score #fact.$t1 t.seam run function t:fact
    execute store result score #fact.n t.seam run data get storage t:seam/stack frames[-1]."#fact.n"
    execute store result score #fact.$t0 t.seam run data get storage t:seam/stack frames[-1]."#fact.$t0"
    data remove storage t:seam/stack frames[-1]
    scoreboard players set #fact.$returned t.seam 0
    scoreboard players operation #fact.$t0 t.seam *= #fact.$t1 t.seam
    return run scoreboard players get #fact.$t0 t.seam
    "##);
    // Mutual recursion frames both directions; a call out of the cycle does not.
    let pair = "fn even(n: int) -> bool { if n == 0 { return true }\n return odd(n - 1) }\nfn odd(n: int) -> bool { if n == 0 { return false }\n return even(n - 1) }\nfn f() -> bool { return even(4) }\n";
    assert!(
        function(pair, "even")
            .contains(&"data modify storage t:seam/stack frames append value {}".to_owned())
    );
    assert!(
        function(pair, "odd")
            .contains(&"data modify storage t:seam/stack frames append value {}".to_owned())
    );
    insta::assert_snapshot!(function(pair, "f").join("\n"), @"
    scoreboard players set #even.n t.seam 4
    execute store result score #f.$t0 t.seam run function t:even
    return run scoreboard players get #f.$t0 t.seam
    ");
}

#[test]
fn debug_builds_watch_every_arithmetic_operation() {
    // One scoreboard command in release; a watched `compute` in debug, so
    // that an overflow or a division by zero is reported instead of
    // wrapping or storing 0 silently.
    insta::assert_snapshot!(function("fn f() as Boss { hp += 1 }\n", "f").join("\n"), @"scoreboard players add @s hp 1");
    insta::assert_snapshot!(debug("fn f() as Boss { hp += 1 }\n", "f").join("\n"), @r#"
    execute store success score #f.$ok t.seam store result score @s hp run compute default integer {type:"minecraft:add",inputs:[{type:"minecraft:score",target:"this",score:"hp"},1]}
    execute if score #f.$ok t.seam matches 0 run function t:_dbg/f.arith
    "#);
    insta::assert_snapshot!(debug("fn f() as Boss { hp += 1 }\n", "_dbg/f.arith").join("\n"), @r#"tellraw @a ["",{"color":"red","text":"[seam] "},{"text":"f: hp + 1 overflowed or divided by zero; the result is 0"}]"#);
    // A comparison with arithmetic: one predicate in release; in debug the
    // sides are evaluated first, because a leaf that fails inside a
    // predicate reads as false.
    let body = "fn f(d: int) as Boss { if hp / d > 2 { enraged = true } }\n";
    let release = function(body, "f");
    assert_eq!(release.len(), 1);
    assert!(
        release[0].starts_with("execute if predicate "),
        "{release:?}"
    );
    insta::assert_snapshot!(debug(body, "f").join("\n"), @r##"
    execute store success score #f.$ok t.seam store result score #f.$t0 t.seam run compute default integer {type:"minecraft:floor_div",left:{type:"minecraft:score",target:"this",score:"hp"},right:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#f.d"},score:"t.seam"}}
    execute if score #f.$ok t.seam matches 0 run function t:_dbg/f.arith
    execute if score #f.$t0 t.seam matches 3.. run tag @s add enraged
    "##);
    // A leaf without a provider, such as a call, is evaluated into a
    // temporary and the arithmetic around it is still one watched compute.
    let call = "fn g() -> int { return 7 }\nfn f() as Boss { hp = g() * 2 }\n";
    let lowered = debug(call, "f");
    assert_eq!(
        lowered[0],
        "execute store result score #f.$t0 t.seam run function t:g"
    );
    assert!(lowered[1].contains(r##"{type:"minecraft:mul",inputs:[{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#f.$t0"},score:"t.seam"},2]}"##), "{lowered:?}");
    // Wrapping is the meaning of the wrapping built-ins: no watch.
    let wrapping = "fn f() as Boss { hp = wrapping_add(hp, 1) }\n";
    assert_eq!(debug(wrapping, "f"), function(wrapping, "f"));
    assert!(!debug(wrapping, "f").iter().any(|c| c.contains("compute")));
}

#[test]
fn assumed_bounds_are_rechecked_where_the_query_forks() {
    // The body summons, so the count at entry is not the count at the fork.
    let body = "fn f() at assume count(@e[Boss, distance <= 4]) <= 8 { summon Boss\n for b in @e[Boss, distance <= 4] { b.hit(2) } }\n";
    let checks = |commands: Vec<String>| {
        commands
            .iter()
            .filter(|c| c.ends_with("run function t:_dbg/f.assume"))
            .count()
    };
    assert_eq!(checks(function(body, "f")), 0);
    let lowered = debug(body, "f");
    assert_eq!(checks(lowered.clone()), 2, "{lowered:?}");
    let position = |prefix: &str| {
        lowered
            .iter()
            .position(|c| c.starts_with(prefix))
            .unwrap_or_else(|| panic!("no {prefix} in {lowered:?}"))
    };
    let summon = position("execute summon zombie");
    let fork = position("execute as @e[type=zombie,tag=t.Boss,distance=..4] run");
    let recheck =
        position("execute unless score #f.$t1 t.seam matches ..8 run function t:_dbg/f.assume");
    assert!(summon < recheck && recheck < fork, "{lowered:?}");
}

#[test]
fn constructors_check_the_invariants_in_debug_builds() {
    let imp = "entity Imp : minecraft:zombie {\n  score hp: int\n  invariant hp > 0\n}\nfn f() at { summon Imp }\n";
    insta::assert_snapshot!(function(imp, "f").join("\n"), @"execute summon zombie run function t:imp/new");
    insta::assert_snapshot!(debug(imp, "f").join("\n"), @"execute summon zombie run function t:f.0");
    insta::assert_snapshot!(debug(imp, "f.0").join("\n"), @"
    function t:imp/new
    execute unless score @s hp matches 1.. run function t:_dbg/imp.invariant
    ");
}

#[test]
fn a_function_result_is_zero_when_the_function_returns_nothing() {
    // `execute store` is untouched by a function without a result (design
    // 2.2), so the target is zeroed first; a command always has a result.
    insta::assert_snapshot!(function("fn f() { score x = result of function other:task }\n", "f").join("\n"), @"
    scoreboard players set #f.x t.seam 0
    execute store result score #f.x t.seam run function other:task
    ");
    insta::assert_snapshot!(function("fn f() { score y = result of time query gametime }\n", "f").join("\n"), @"execute store result score #f.y t.seam run time query gametime");
}

#[test]
fn vanilla_function_calls_and_forks_make_a_budget_unknown() {
    let errors = lowering_errors("fn f() cost <= 5 { function other:task }\n");
    assert!(
        errors
            .iter()
            .any(|m| m.contains("the cost of `f` is unknown")),
        "{errors:?}"
    );
    let errors = lowering_errors("fn g() { function other:task }\nfn f() cost <= 5 { g() }\n");
    assert!(
        errors
            .iter()
            .any(|m| m.contains("the cost of `f` is unknown")),
        "{errors:?}"
    );
    // A checked fork is counted, so it needs a bound like any selector; an
    // unchecked one is unknown (D25).
    let errors = lowering_errors("fn f() cost <= 5 { execute as @e[tag=x] run say hi }\n");
    assert!(
        errors
            .iter()
            .any(|m| m.contains("nothing bounds |@e[tag=x]|")),
        "{errors:?}"
    );
    assert_eq!(
        lowering_errors(
            "fn f() cost <= 5 assume count(@e[tag=x]) <= 3 { execute as @e[tag=x] run say hi }\n"
        ),
        Vec::<String>::new()
    );
    let errors = lowering_errors("fn f() cost <= 5 { `execute as @e[tag=x] run say hi` }\n");
    assert!(
        errors
            .iter()
            .any(|m| m.contains("forks through `execute as`")),
        "{errors:?}"
    );
    assert_eq!(
        lowering_errors("fn f() cost <= 5 { execute if score #x t.seam matches 1 run say hi }\n"),
        Vec::<String>::new()
    );
    // A call of this program's function is followed into the budget.
    assert_eq!(
        lowering_errors("fn g() { say a; say b }\nfn f() cost <= 5 { function t:g }\n"),
        Vec::<String>::new()
    );
    let errors =
        lowering_errors("fn g() { say a; say b; say c }\nfn f() cost <= 4 { function t:g }\n");
    assert!(
        errors
            .iter()
            .any(|m| m.contains("costs up to 5 commands per chain")),
        "{errors:?}"
    );
}

#[test]
fn a_vanilla_execute_is_taken_apart_and_emitted_as_written() {
    // The forks of a checked `execute` are counted and the line is emitted
    // as written (D25): the modifiers, a nested chain, a `store` wrapped
    // around a chain, and a `function` of this program in the body or in
    // an `if`.
    let body = "fn g() { say a; say b }\nfn f() as Boss {\n execute as @e[tag=x] at @s positioned as @e[tag=y] run execute align xyz run say hi\n execute if function t:g run function t:g\n execute as @a store result score #r t.seam run function t:g\n score r = result of execute as @a run time query gametime\n function t:g {a:1}\n execute on passengers run say hi\n}\n";
    insta::assert_snapshot!(function(body, "f").join("\n"), @"
    execute as @e[tag=x] at @s positioned as @e[tag=y] run execute align xyz run say hi
    execute if function t:g run function t:g
    execute as @a store result score #r t.seam run function t:g
    execute store result score #f.r t.seam run execute as @a run time query gametime
    function t:g {a:1}
    execute on passengers run say hi
    ");
    // The call, then per line: 3 modifiers and the inner line's 2 per x
    // per y (`at @s` forks nothing); 1 + g's 2 + the call's 3; 2 + 3 per
    // player; the `store`, the `as` and 1 per player; the call's 3; 1 and
    // 1 per passenger.
    assert_eq!(
        cost_of(body, "f"),
        "18 + 4*|@a| + 2*|@e[tag=x]|*|@e[tag=y]| + |on passengers|"
    );
    // A method is named by its class in lower case.
    assert_eq!(
        cost_of("fn f() as Boss { function t:boss/hit }\n", "f"),
        "3"
    );
    assert_eq!(
        cost_of(
            "fn f() { execute as @e[tag=t.Boss] run function t:boss/hit }\n",
            "f"
        ),
        "2 + 2*|@e[tag=t.Boss]|"
    );
    // A single-entity selector forks nothing.
    assert_eq!(
        cost_of(
            "fn f() { execute as @e[tag=x,limit=1] at @s run say hi }\n",
            "f"
        ),
        "4"
    );
    // Recursion through a vanilla call is seen.
    assert!(cost_of("fn f() { function t:f }\n", "f").starts_with("unbounded (recursion through"),);
}

#[test]
fn a_return_in_the_else_of_an_if_let_leaves_the_function() {
    let body = "fn f() -> int as Boss { if let a = this.attacker { kill @s } else { return 0 }\n return 1 }\n";
    let lowered = function(body, "f");
    assert!(
        lowered
            .iter()
            .any(|c| c.contains("#f.$returned t.seam matches 1")),
        "{lowered:?}"
    );
}

#[test]
fn continue_and_break_leave_the_body_function() {
    // The loop body moves into its own function, so that the `return 1` of
    // the exit leaves the body and the loop function goes on: it clears
    // the continue flag, consumes the break flag, then increments.
    let range = "score n: int\nfn f() { for i in 0..3 { if i == 1 { continue }\n n += i } }\n";
    insta::assert_snapshot!(function(range, "f").join("\n"), @"
    scoreboard players set #f.i t.seam 0
    execute if score #f.i t.seam matches ..2 run function t:f.2
    ");
    insta::assert_snapshot!(function(range, "f.2").join("\n"), @"
    function t:f.1
    scoreboard players set #f.$continued t.seam 0
    scoreboard players add #f.i t.seam 1
    execute if score #f.i t.seam matches ..2 run function t:f.2
    ");
    insta::assert_snapshot!(function(range, "f.1").join("\n"), @"
    execute if score #f.i t.seam matches 1 run function t:f.0
    execute if score #f.$continued t.seam matches 1 run return 1
    scoreboard players operation #n t.seam += #f.i t.seam
    ");
    insta::assert_snapshot!(function(range, "f.0").join("\n"), @"
    scoreboard players set #f.$continued t.seam 1
    return 1
    ");
    let while_loop = "score n: int\nfn g() { while n > 0 { n -= 1\n if n == 2 { break } } }\n";
    insta::assert_snapshot!(function(while_loop, "g.0").join("\n"), @"
    function t:g.2
    execute if score #g.$broke t.seam matches 1 run return run scoreboard players set #g.$broke t.seam 0
    execute if score #n t.seam matches 1.. run function t:g.0
    ");
    insta::assert_snapshot!(function(while_loop, "g.2").join("\n"), @"
    scoreboard players remove #n t.seam 1
    execute if score #n t.seam matches 2 run function t:g.1
    execute if score #g.$broke t.seam matches 1 run return 1
    ");
    // In a fork, each iteration starts with the flag cleared, and the fork
    // clears it when it is done, so that nothing stale leaks out.
    let fork = "fn h() { for b in @e[Boss] { if b.hp == 0 { continue }\n b.hit(1) } }\n";
    insta::assert_snapshot!(function(fork, "h").join("\n"), @"
    execute as @e[type=zombie,tag=t.Boss] run function t:h.1
    scoreboard players set #h.$continued t.seam 0
    ");
    insta::assert_snapshot!(function(fork, "h.1").join("\n"), @"
    scoreboard players set #h.$continued t.seam 0
    execute if score @s hp matches 0 run function t:h.0
    execute if score #h.$continued t.seam matches 1 run return 1
    scoreboard players set #boss.hit.dmg t.seam 1
    function t:boss/hit
    ");
}

#[test]
fn attach_adds_the_class_to_an_existing_entity() {
    let program = "entity Adventurer : Player {\n  score mana: int = 100\n}\nfn f() { for p in @a { attach Adventurer { mana = 5 } } }\nfn g() { for p in @a { attach Adventurer\n detach Adventurer } }\n";
    // The guarded call is one command, so the fork inlines it.
    insta::assert_snapshot!(function(program, "f").join("\n"), @"execute as @a[tag=!t.Adventurer] if entity @s[type=player] run function t:f.0");
    insta::assert_snapshot!(function(program, "f.0").join("\n"), @"
    function t:adventurer/attach
    scoreboard players set @s mana 5
    ");
    insta::assert_snapshot!(function(program, "adventurer/attach").join("\n"), @"
    tag @s add t.Adventurer
    execute unless score @s mana = @s mana run scoreboard players set @s mana 100
    ");
    insta::assert_snapshot!(function(program, "g.0").join("\n"), @"
    execute if entity @s[type=player] unless entity @s[tag=t.Adventurer] run function t:adventurer/attach
    tag @s remove t.Adventurer
    ");
}

#[test]
fn relations_narrow_with_a_class_filter() {
    insta::assert_snapshot!(function(
            "fn f() as Boss { if let p = this.attacker[Player] { kill @s } }\n",
            "f"
        ).join("\n"), @"execute on attacker if entity @s[type=player] run kill @s");
    insta::assert_snapshot!(function(
            "fn f() as Boss { if let b = this.attacker[Boss] { b.hit(1) } }\n",
            "f"
        ).join("\n"), @"
    scoreboard players set #boss.hit.dmg t.seam 1
    execute on attacker if entity @s[type=zombie,tag=t.Boss] run function t:boss/hit
    ");
}

#[test]
fn a_return_inside_an_if_let_body_leaves_the_function() {
    let body = "fn f() -> int as Boss { if let a = this.attacker { return 2 }\n return 1 }\n";
    insta::assert_snapshot!(function(body, "f").join("\n"), @"
    scoreboard players set #f.$returned t.seam 0
    execute on attacker run function t:f.0
    execute if score #f.$returned t.seam matches 1 run return run scoreboard players get #f.$ret t.seam
    return 1
    ");
    insta::assert_snapshot!(function(body, "f.0").join("\n"), @"
    scoreboard players set #f.$ret t.seam 2
    scoreboard players set #f.$returned t.seam 1
    return 1
    ");
}

#[test]
fn splices_fill_in_places_selectors_and_values() {
    // A constant is its text; a score variable, a field of `this` and a
    // global are their places; an expression is computed into a temporary.
    let body = "const K = 7\nscore g: int\nfn f(x: int) as Boss { scoreboard players set #a t.seam ${K}\n execute store result bossbar b value run scoreboard players get ${hp}\n scoreboard players operation #a t.seam += ${x}\n scoreboard players operation #a t.seam += ${g}\n execute store result bossbar b value run scoreboard players get ${hp * 100 / 500} }\n";
    insta::assert_snapshot!(function(body, "f").join("\n"), @r#"
    scoreboard players set #a t.seam 7
    execute store result bossbar b value run scoreboard players get @s hp
    scoreboard players operation #a t.seam += #f.x t.seam
    scoreboard players operation #a t.seam += #g t.seam
    execute store result score #f.$t0 t.seam run compute default integer {type:"minecraft:floor_div",left:{type:"minecraft:mul",inputs:[{type:"minecraft:score",target:"this",score:"hp"},100]},right:500}
    execute store result bossbar b value run scoreboard players get #f.$t0 t.seam
    "#);
    // An entity splice is its selector: `this`, a bound name, a query.
    let entities = "fn f() as Boss at this { let q = @e[Boss, distance <= 4]\n tp ${this} ~ ~1 ~\n kill ${q}\n for b in q { tp ${b} ${@e[Boss, limit = 1]} } }\n";
    insta::assert_snapshot!(function(entities, "f").join("\n"), @"
    tp @s ~ ~1 ~
    kill @e[type=zombie,tag=t.Boss,distance=..4]
    execute as @e[type=zombie,tag=t.Boss,distance=..4] run tp @s @e[type=zombie,tag=t.Boss,limit=1]
    ");
    // `result of` splices too.
    insta::assert_snapshot!(function(
            "fn f(x: int) { score y = result of scoreboard players get ${x} }\n",
            "f"
        ).join("\n"), @"execute store result score #f.y t.seam run scoreboard players get #f.x t.seam");
}

#[test]
fn an_outer_executor_used_in_a_fork_is_captured_by_its_id() {
    // Before the fork: the executor gets an id if it has none, and the id
    // is copied into a register. Inside: every use of `me` is a fork over
    // the class filtered by the id.
    let body = "fn f() as Boss { let me = this\n for b in @e[Boss] { me.hp = b.hp\n me.hit(1)\n if me.enraged { me.hp += 2 } } }\n";
    insta::assert_snapshot!(function(body, "f").join("\n"), @"
    execute unless score @s t.id = @s t.id run function t:_rt/id
    scoreboard players operation #f.$cap0 t.seam = @s t.id
    execute as @e[type=zombie,tag=t.Boss] run function t:f.0
    ");
    // `b.hp` moves into a register first, since `@s` is `me` inside the
    // forked write; a compound assignment is one forked `add`.
    insta::assert_snapshot!(function(body, "f.0").join("\n"), @"
    scoreboard players operation #f.$t0 t.seam = @s hp
    execute as @e[type=zombie,tag=t.Boss] if score @s t.id = #f.$cap0 t.seam run scoreboard players operation @s hp = #f.$t0 t.seam
    scoreboard players set #boss.hit.dmg t.seam 1
    execute as @e[type=zombie,tag=t.Boss] if score @s t.id = #f.$cap0 t.seam run function t:boss/hit
    execute store success score #f.$t1 t.seam as @e[type=zombie,tag=t.Boss] if score @s t.id = #f.$cap0 t.seam if entity @s[tag=enraged]
    execute if score #f.$t1 t.seam matches 1 as @e[type=zombie,tag=t.Boss] if score @s t.id = #f.$cap0 t.seam run scoreboard players add @s hp 2
    ");
    insta::assert_snapshot!(function(body, "_rt/id").join("\n"), @"
    scoreboard players add #$id t.seam 1
    scoreboard players operation @s t.id = #$id t.seam
    ");
    assert!(function(body, "load").contains(&"scoreboard objectives add t.id dummy".to_owned()));
    // A captured entity as a command target: a scoped tag around the command.
    let target = "fn f() as Boss { let me = this\n for p in @a { tp ${p} ${me} } }\n";
    insta::assert_snapshot!(function(target, "f.0").join("\n"), @"
    execute as @e[type=zombie,tag=t.Boss] if score @s t.id = #f.$cap0 t.seam run tag @s add t.sel1
    tp @s @e[tag=t.sel1,limit=1]
    tag @e[tag=t.sel1] remove t.sel1
    ");
    // A player captured from a player fork: the class query is `@a`.
    let player = "fn f() { for p in @a { let me = this\n for b in @e[Boss] { tp ${b} ${me} } } }\n";
    // Sub-functions are numbered as they are created: the inner body first.
    insta::assert_snapshot!(function(player, "f.1").join("\n"), @"
    execute unless score @s t.id = @s t.id run function t:_rt/id
    scoreboard players operation #f.$cap0 t.seam = @s t.id
    execute as @e[type=zombie,tag=t.Boss] run function t:f.0
    ");
    insta::assert_snapshot!(function(player, "f.0").join("\n"), @"
    execute as @a if score @s t.id = #f.$cap0 t.seam run tag @s add t.sel1
    tp @s @e[tag=t.sel1,limit=1]
    tag @e[tag=t.sel1] remove t.sel1
    ");
}

#[test]
fn nbt_values_live_in_storage_and_floats_are_providers() {
    let body = "nbt f: float = 1.5\nnbt s: string = \"abc\"\nnbt n: int\nfn g() {\n f = f * 2.0 + sqrt(16.0)\n nbt h: float = -f\n score i = int(f)\n nbt k: float = float(i) / 3.0\n if f > 2.0 { n = 1 }\n if s == \"abc\" { n = 2 }\n score l = len(s)\n s = \"x\\\"y\"\n nbt t: string = s\n n += i\n f += 1.0\n}\n";
    insta::assert_snapshot!(function(body, "g").join("\n"), @r##"
    data modify storage t:seam g.f set compute default float {type:"minecraft:add",inputs:[{type:"minecraft:mul",inputs:[{type:"minecraft:storage",storage:"t:seam",path:"g.f"},2.0]},{type:"minecraft:sqrt",input:16.0}]}
    data modify storage t:seam f.g.h set compute default float {type:"minecraft:negate",input:{type:"minecraft:storage",storage:"t:seam",path:"g.f"}}
    execute store result score #g.$t0 t.seam run compute default integer {type:"minecraft:from_float",input:{type:"minecraft:storage",storage:"t:seam",path:"g.f"}}
    scoreboard players operation #g.i t.seam = #g.$t0 t.seam
    data modify storage t:seam f.g.k set compute default float {type:"minecraft:div",left:{type:"minecraft:from_int",input:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#g.i"},score:"t.seam"}},right:3.0}
    execute unless predicate {type:"minecraft:float_value_check",value:{type:"minecraft:storage",storage:"t:seam",path:"g.f"},test:{max:2.0}} run data modify storage t:seam g.n set value 1
    execute if data storage t:seam {g:{s:"abc"}} run data modify storage t:seam g.n set value 2
    execute store result score #g.$t1 t.seam run data get storage t:seam g.s
    scoreboard players operation #g.l t.seam = #g.$t1 t.seam
    data modify storage t:seam g.s set value "x\"y"
    data modify storage t:seam f.g.t set from storage t:seam g.s
    execute store result score #g.$t2 t.seam run data get storage t:seam g.n
    scoreboard players operation #g.$t2 t.seam += #g.i t.seam
    execute store result storage t:seam g.n int 1 run scoreboard players get #g.$t2 t.seam
    data modify storage t:seam g.f set compute default float {type:"minecraft:add",inputs:[{type:"minecraft:storage",storage:"t:seam",path:"g.f"},1.0]}
    "##);
    // Globals on load: a value with an initializer, the type's zero once
    // without one.
    let load = function(body, "load");
    assert!(
        load.contains(&"data modify storage t:seam g.f set value 1.5f".to_owned()),
        "{load:?}"
    );
    assert!(
        load.contains(&r##"data modify storage t:seam g.s set value "abc""##.to_owned()),
        "{load:?}"
    );
    assert!(
        load.contains(&"execute unless data storage t:seam g.n run data modify storage t:seam g.n set value 0".to_owned()),
        "{load:?}"
    );
    // An `nbt` int is a storage leaf inside a provider, and an `nbt` place
    // splices as `storage <id> <path>`.
    let ints = "nbt n: int\nfn g() as Boss { hp = n * 2 + 1\n execute store result score #a t.seam run data get ${n} }\n";
    insta::assert_snapshot!(function(ints, "g").join("\n"), @r#"
    execute store result score @s hp run compute default integer {type:"minecraft:add",inputs:[{type:"minecraft:mul",inputs:[{type:"minecraft:storage",storage:"t:seam",path:"g.n"},2]},1]}
    execute store result score #a t.seam run data get storage t:seam g.n
    "#);
    // Float and string constants.
    let consts = "const PI = 3.5\nconst NAME = \"boss\"\nnbt f: float\nnbt s: string\nfn g() { f = PI * 2.0\n s = NAME\n if s != NAME { f = 0.0 } }\n";
    insta::assert_snapshot!(function(consts, "g").join("\n"), @r#"
    data modify storage t:seam g.f set compute default float {type:"minecraft:mul",inputs:[3.5,2.0]}
    data modify storage t:seam g.s set value "boss"
    execute unless data storage t:seam {g:{s:"boss"}} run data modify storage t:seam g.f set value 0.0f
    "#);
}

#[test]
fn entity_nbt_fields_live_in_records_behind_one_macro_per_statement() {
    let program = "entity Mage : minecraft:zombie {\n  nbt mana: float = 1.0\n  nbt title: string = \"apprentice\"\n  nbt uses: int\n  fn cast() {\n    mana -= 0.5\n    uses += 1\n    if mana < 0.25 { title = \"spent\" }\n  }\n}\nfn f() as Mage { if mana > 0.25 { cast() } }\nfn g() as Mage {\n  let me = this\n  for b in @e[Mage] { b.mana = me.mana }\n}\n";
    // The constructor gives the entity an id and writes the defaults into
    // its record through a macro; `attach` keeps what is set.
    insta::assert_snapshot!(function(program, "mage/new").join("\n"), @"
    tag @s add t.Mage
    function t:_rt/id
    execute store result storage t:seam/args mage.new.m0.id0 int 1 run scoreboard players get @s t.id
    function t:mage/new.m0 with storage t:seam/args mage.new.m0
    ");
    insta::assert_snapshot!(function(program, "mage/new.m0").join("\n"), @r#"
    $data modify storage t:seam/e/$(id0) mana set value 1.0f
    $data modify storage t:seam/e/$(id0) title set value "apprentice"
    $data modify storage t:seam/e/$(id0) uses set value 0
    "#);
    insta::assert_snapshot!(function(program, "mage/attach.m0").join("\n"), @r#"
    $execute unless data storage t:seam/e/$(id0) mana run data modify storage t:seam/e/$(id0) mana set value 1.0f
    $execute unless data storage t:seam/e/$(id0) title run data modify storage t:seam/e/$(id0) title set value "apprentice"
    $execute unless data storage t:seam/e/$(id0) uses run data modify storage t:seam/e/$(id0) uses set value 0
    "#);
    // Each statement that touches a field becomes a macro: the id is
    // given if missing, written into the macro's compound, and the macro
    // names the record as `$(id0)`.
    insta::assert_snapshot!(function(program, "mage/cast").join("\n"), @"
    execute unless score @s t.id = @s t.id run function t:_rt/id
    execute store result storage t:seam/args mage.cast.m0.id0 int 1 run scoreboard players get @s t.id
    function t:mage/cast.m0 with storage t:seam/args mage.cast.m0
    execute unless score @s t.id = @s t.id run function t:_rt/id
    execute store result storage t:seam/args mage.cast.m1.id0 int 1 run scoreboard players get @s t.id
    function t:mage/cast.m1 with storage t:seam/args mage.cast.m1
    execute unless score @s t.id = @s t.id run function t:_rt/id
    execute store result storage t:seam/args mage.cast.m3.id0 int 1 run scoreboard players get @s t.id
    function t:mage/cast.m3 with storage t:seam/args mage.cast.m3
    ");
    insta::assert_snapshot!(function(program, "mage/cast.m0").join("\n"), @r#"$data modify storage t:seam/e/$(id0) mana set compute default float {type:"minecraft:sub",left:{type:"minecraft:storage",storage:"t:seam/e/$(id0)",path:"mana"},right:0.5}"#);
    insta::assert_snapshot!(function(program, "mage/cast.m1").join("\n"), @"
    $execute store result score #mage.cast.$t0 t.seam run data get storage t:seam/e/$(id0) uses
    scoreboard players add #mage.cast.$t0 t.seam 1
    $execute store result storage t:seam/e/$(id0) uses int 1 run scoreboard players get #mage.cast.$t0 t.seam
    ");
    // The `if` is a macro whose body is lowered first and is a macro too.
    insta::assert_snapshot!(function(program, "mage/cast.m3").join("\n"), @r#"$execute unless predicate {type:"minecraft:float_value_check",value:{type:"minecraft:storage",storage:"t:seam/e/$(id0)",path:"mana"},test:{min:0.25}} run function t:mage/cast.0"#);
    insta::assert_snapshot!(function(program, "mage/cast.m2").join("\n"), @r#"$data modify storage t:seam/e/$(id0) title set value "spent""#);
    insta::assert_snapshot!(function(program, "f.m0").join("\n"), @r#"$execute unless predicate {type:"minecraft:float_value_check",value:{type:"minecraft:storage",storage:"t:seam/e/$(id0)",path:"mana"},test:{max:0.25}} run function t:mage/cast"#);
    // A captured entity's record is named by its register, an argument
    // of its own.
    insta::assert_snapshot!(function(program, "g.0").join("\n"), @"
    execute unless score @s t.id = @s t.id run function t:_rt/id
    execute store result storage t:seam/args g.m0.id0 int 1 run scoreboard players get @s t.id
    execute store result storage t:seam/args g.m0.cap0 int 1 run scoreboard players get #g.$cap0 t.seam
    function t:g.m0 with storage t:seam/args g.m0
    ");
    insta::assert_snapshot!(function(program, "g.m0").join("\n"), @"$data modify storage t:seam/e/$(id0) mana set from storage t:seam/e/$(cap0) mana");
    // No objective for an `nbt` field; the id objective exists.
    let load = function(program, "load");
    assert!(
        load.contains(&"scoreboard objectives add t.id dummy".to_owned()),
        "{load:?}"
    );
    assert!(
        !load.iter().any(|c| c.contains("add mana ")
            || c.contains("add title ")
            || c.contains("add uses ")),
        "{load:?}"
    );
}

#[test]
fn dyn_splices_pass_values_through_a_macro() {
    // The command becomes a macro function with `$(a<n>)` for each `dyn`
    // splice; the call site writes the values into the macro's compound.
    let program = "const K = 7\nnbt s: string = \"abc\"\nfn f(x: int) { tellraw @a \"x is dyn ${x}, k is dyn ${K}, s is dyn ${s}\" }\n";
    insta::assert_snapshot!(function(program, "f").join("\n"), @"
    execute store result storage t:seam/args f.m0.a0 int 1 run scoreboard players get #f.x t.seam
    data modify storage t:seam/args f.m0.a1 set value 7
    data modify storage t:seam/args f.m0.a2 set from storage t:seam g.s
    function t:f.m0 with storage t:seam/args f.m0
    ");
    insta::assert_snapshot!(function(program, "f.m0").join("\n"), @r#"$tellraw @a "x is $(a0), k is $(a1), s is $(a2)""#);
    // `result of` with a `dyn` splice is a macro too.
    let result = "fn g(x: int) { score y = result of scoreboard players get ${x}\n score z = result of data get storage t:other dyn ${x} }\n";
    insta::assert_snapshot!(function(result, "g").join("\n"), @"
    execute store result score #g.y t.seam run scoreboard players get #g.x t.seam
    execute store result storage t:seam/args g.m0.a0 int 1 run scoreboard players get #g.x t.seam
    function t:g.m0 with storage t:seam/args g.m0
    ");
    insta::assert_snapshot!(function(result, "g.m0").join("\n"), @"$execute store result score #g.z t.seam run data get storage t:other $(a0)");
}

#[test]
fn float_and_string_parameters_and_results_pass_through_storage() {
    let program = "fn scale(x: float, k: float) -> float { return x * k }\nfn name(s: string) -> string { return s }\nfn use() {\n nbt a: float = 1.5\n nbt b: float = scale(a, 2.0)\n nbt c: float = scale(scale(a, 2.0), 3.0)\n nbt t: string = name(\"boss\")\n}\n";
    // A `float` result is written to `f.<function>.$ret`, then `return 1`.
    insta::assert_snapshot!(function(program, "scale").join("\n"), @r#"
    data modify storage t:seam f.scale.$ret set compute default float {type:"minecraft:mul",inputs:[{type:"minecraft:storage",storage:"t:seam",path:"f.scale.x"},{type:"minecraft:storage",storage:"t:seam",path:"f.scale.k"}]}
    return 1
    "#);
    insta::assert_snapshot!(function(program, "name").join("\n"), @"
    data modify storage t:seam f.name.$ret set from storage t:seam f.name.s
    return 1
    ");
    // Arguments go to `f.<callee>.<param>`; with a call among them, into
    // temporaries first; the caller copies the result place.
    insta::assert_snapshot!(function(program, "use").join("\n"), @r#"
    data modify storage t:seam f.use.a set value 1.5f
    data modify storage t:seam f.scale.x set from storage t:seam f.use.a
    data modify storage t:seam f.scale.k set value 2.0f
    function t:scale
    data modify storage t:seam f.use.b set from storage t:seam f.scale.$ret
    data modify storage t:seam f.scale.x set from storage t:seam f.use.a
    data modify storage t:seam f.scale.k set value 2.0f
    function t:scale
    data modify storage t:seam f.use.$f0 set from storage t:seam f.scale.$ret
    data modify storage t:seam f.use.$f1 set value 3.0f
    data modify storage t:seam f.scale.x set from storage t:seam f.use.$f0
    data modify storage t:seam f.scale.k set from storage t:seam f.use.$f1
    function t:scale
    data modify storage t:seam f.use.c set from storage t:seam f.scale.$ret
    data modify storage t:seam f.name.s set value "boss"
    function t:name
    data modify storage t:seam f.use.t set from storage t:seam f.name.$ret
    "#);
    // A recursive call saves the `float` parameters in the frame too.
    let rec =
        "fn pw(x: float, n: int) -> float { if n == 0 { return 1.0 }\n return x * pw(x, n - 1) }\n";
    let lowered = function(rec, "pw");
    assert!(
        lowered.contains(&r##"data modify storage t:seam/stack frames[-1]."f.pw.x" set from storage t:seam f.pw.x"##.to_owned()),
        "{lowered:?}"
    );
    assert!(
        lowered.contains(&r##"data modify storage t:seam f.pw.x set from storage t:seam/stack frames[-1]."f.pw.x""##.to_owned()),
        "{lowered:?}"
    );
    // `old()` of a `float` is a snapshot in storage, read by the predicate.
    let contract = "fn bump(x: float) -> float ensures result >= old(x) { return x + 1.0 }\n";
    let wrapper = debug(contract, "bump");
    assert!(
        wrapper.contains(
            &"data modify storage t:seam f.bump.$old.x set from storage t:seam f.bump.x".to_owned()
        ),
        "{wrapper:?}"
    );
    assert!(
        wrapper.iter().any(|c| c.contains("float_value_check")
            && c.contains("f.bump.$old.x")
            && c.contains("f.bump.$ret")),
        "{wrapper:?}"
    );
}

#[test]
fn a_global_coroutine_is_a_singleton_in_registers() {
    let program = "score ticks: int\nasync fn pulse() {\n  ticks = 1\n  await 20t\n  ticks = 2\n  await until ticks == 5\n  ticks = 3\n}\nfn go() {\n  start pulse()\n  cancel pulse()\n}\n";
    // The start sets the running flag; the state is `$pc` and `$wake`.
    insta::assert_snapshot!(function(program, "pulse").join("\n"), @"
    scoreboard players set #pulse.$running t.seam 1
    scoreboard players set #ticks t.seam 1
    scoreboard players set #pulse.$pc t.seam 1
    execute store result score #pulse.$wake t.seam run time query gametime
    scoreboard players add #pulse.$wake t.seam 20
    schedule function t:pulse.wake 20t append
    ");
    // The wake tests the flag and the time, without a fork.
    insta::assert_snapshot!(function(program, "pulse.wake").join("\n"), @"
    execute store result score #$now t.seam run time query gametime
    execute if score #pulse.$running t.seam matches 1 if score #pulse.$wake t.seam <= #$now t.seam run function t:pulse.resume
    ");
    insta::assert_snapshot!(function(program, "pulse.s2").join("\n"), @"
    execute unless score #ticks t.seam matches 5 run return run function t:pulse.s2_wait
    scoreboard players set #ticks t.seam 3
    scoreboard players set #pulse.$running t.seam 0
    ");
    // `cancel` clears the flag.
    insta::assert_snapshot!(function(program, "go").join("\n"), @"
    function t:pulse
    scoreboard players set #pulse.$running t.seam 0
    ");
    // A changed program cancels every instance on load: the build id is a
    // hash of the program, kept in storage.
    let load = function(program, "load");
    assert!(
        load.iter().any(
            |c| c.starts_with("execute unless data storage t:seam {\"$build\":\"")
                && c.ends_with("\"} run function t:_rt/rebuild")
        ),
        "{load:?}"
    );
    assert!(
        load.iter()
            .any(|c| c.starts_with("data modify storage t:seam $build set value \"")),
        "{load:?}"
    );
    insta::assert_snapshot!(function(program, "_rt/rebuild").join("\n"), @"
    tag @e[tag=t.co.boss.phase2] remove t.co.boss.phase2
    scoreboard players set #pulse.$running t.seam 0
    ");
}

#[test]
fn an_awaited_coroutine_is_inlined_with_its_locals_under_the_caller() {
    let body = "entity Elite : Boss {\n  async fn charge(n: int) requires n > 0 {\n    score k = 0\n    while k < n {\n      hp += 1\n      k += 1\n      await 1t\n    }\n    if hp < 5 { return }\n    hp += 10\n  }\n  async fn cast() {\n    score k = 100\n    await charge(3)\n    hp = k\n  }\n}\n";
    // The arguments go to the callee's places, namespaced under the caller;
    // the caller's own `k` is untouched.
    insta::assert_snapshot!(function(body, "elite/cast").join("\n"), @"
    tag @s add t.co.elite.cast
    scoreboard players set @s t.co.elite.cast.k 100
    scoreboard players set @s t.co.elite.cast.charge.n 3
    scoreboard players set @s t.co.elite.cast.charge.k 0
    function t:elite/cast.0
    ");
    // The callee's loop is cut into the caller's automaton.
    insta::assert_snapshot!(function(body, "elite/cast.0").join("\n"), @"
    execute store success score #elite.cast.$t0 t.seam if score @s t.co.elite.cast.charge.k < @s t.co.elite.cast.charge.n
    execute if score #elite.cast.$t0 t.seam matches 1 run function t:elite/cast.0.0
    execute if score #elite.cast.$t0 t.seam matches 0 run function t:elite/cast.k2
    ");
    insta::assert_snapshot!(function(body, "elite/cast.0.0").join("\n"), @"
    scoreboard players add @s hp 1
    scoreboard players add @s t.co.elite.cast.charge.k 1
    scoreboard players set @s t.co.elite.cast.pc 1
    execute store result score @s t.co.elite.cast.wake run time query gametime
    scoreboard players add @s t.co.elite.cast.wake 1
    schedule function t:elite/cast.wake 1t append
    ");
    // A `return` in the callee runs the caller's continuation; the end of
    // the callee falls into it.
    insta::assert_snapshot!(function(body, "elite/cast.k2").join("\n"), @"
    scoreboard players set #elite.cast.$returned t.seam 0
    execute if score @s hp matches ..4 run function t:elite/cast.k2.0
    execute if score #elite.cast.$returned t.seam matches 1 run return 1
    scoreboard players add @s hp 10
    function t:elite/cast.k1
    ");
    insta::assert_snapshot!(function(body, "elite/cast.k2.0").join("\n"), @"
    function t:elite/cast.k1
    scoreboard players set #elite.cast.$returned t.seam 1
    return 1
    ");
    insta::assert_snapshot!(function(body, "elite/cast.k1").join("\n"), @"
    scoreboard players operation @s hp = @s t.co.elite.cast.k
    tag @s remove t.co.elite.cast
    ");
    // The same callee started on its own keeps its own places.
    insta::assert_snapshot!(function(body, "elite/charge").join("\n"), @"
    tag @s add t.co.elite.charge
    scoreboard players operation @s t.co.elite.charge.n = #elite.charge.n t.seam
    scoreboard players set @s t.co.elite.charge.k 0
    function t:elite/charge.0
    ");
    // In a debug build the callee's `requires` is checked at the inline
    // point, with a report named after the inlined copy.
    let cast = debug(body, "elite/cast");
    assert!(
        cast.contains(&"execute unless score @s t.co.elite.cast.charge.n matches 1.. run return run function t:_dbg/elite.cast.charge.requires".to_owned()),
        "{cast:?}"
    );
    // A global coroutine awaiting a global one: registers only.
    let global = "score ticks: int\nasync fn beat() {\n  ticks += 1\n  await 1t\n  ticks += 1\n}\nasync fn drum() {\n  await beat()\n  ticks = 0\n}\n";
    insta::assert_snapshot!(function(global, "drum").join("\n"), @"
    scoreboard players set #drum.$running t.seam 1
    scoreboard players add #ticks t.seam 1
    scoreboard players set #drum.$pc t.seam 1
    execute store result score #drum.$wake t.seam run time query gametime
    scoreboard players add #drum.$wake t.seam 1
    schedule function t:drum.wake 1t append
    ");
    insta::assert_snapshot!(function(global, "drum.s1").join("\n"), @"
    scoreboard players add #ticks t.seam 1
    function t:drum.k1
    ");
    insta::assert_snapshot!(function(global, "drum.k1").join("\n"), @"
    scoreboard players set #ticks t.seam 0
    scoreboard players set #drum.$running t.seam 0
    ");
}

#[test]
fn a_call_to_itself_reads_its_parameters_before_writing_them() {
    let lines = function(
        "fn h(n: int, a: int, b: int) {\n  if n == 0 { return }\n  h(n - 1, b, a)\n}\n",
        "h",
    );
    let write_a = lines
        .iter()
        .position(|line| line.starts_with("scoreboard players operation #h.a t.seam ="))
        .expect("a is written");
    let write_b = lines
        .iter()
        .position(|line| line.starts_with("scoreboard players operation #h.b t.seam ="))
        .expect("b is written");
    assert!(!lines[write_a].ends_with("= #h.b t.seam"), "{lines:#?}");
    assert!(!lines[write_b].ends_with("= #h.a t.seam"), "{lines:#?}");
}

#[test]
fn selector_ranges_take_fractions() {
    let lines = function(
        "const NEAR = 2.5\nfn near() at {\n  for b in @e[Boss, distance <= 1.5] { b.hit(1) }\n  for b in @e[Boss, 0.5 <= distance <= NEAR] { b.hit(1) }\n}\n",
        "near",
    );
    let text = lines.join("\n");
    assert!(text.contains("distance=..1.5"), "{text}");
    assert!(text.contains("distance=0.5..2.5"), "{text}");
}

#[test]
fn a_splice_in_a_text_component_becomes_a_component() {
    // A quoted string with a run-time value becomes a component array, the
    // constants folded into the text; a splice in component position the
    // component object; `nbt` values and entities their components; a
    // string of constants alone stays a string; the JSON escapes of the
    // text survive (D26, #16).
    let body = "const MAX = 500\nnbt s: string = \"x\"\nfn f() as Boss {\n tellraw @a \"HP: ${hp} / ${MAX}\"\n tellraw @a [\"\",{\"text\":\"HP: \",\"color\":\"red\"},${hp}]\n tellraw @a \"name ${s} me ${this} q ${@e[Boss]}\"\n tellraw @a \"max ${MAX}\"\n tellraw @a \"say \\\"hi\\\" ${hp}\"\n}\n";
    insta::assert_snapshot!(function(body, "f").join("\n"), @r#"
    tellraw @a ["HP: ",{"score":{"name":"@s","objective":"hp"}}," / 500"]
    tellraw @a ["",{"text":"HP: ","color":"red"},{"score":{"name":"@s","objective":"hp"}}]
    tellraw @a ["name ",{"interpret":true,"nbt":"g.s","storage":"t:seam"}," me ",{"selector":"@s"}," q ",{"selector":"@e[type=zombie,tag=t.Boss]"}]
    tellraw @a "max 500"
    tellraw @a ["say \"hi\" ",{"score":{"name":"@s","objective":"hp"}}]
    "#);
    // The same in a debug build: one command, no macro.
    let dbg = debug(body, "f");
    assert!(
        dbg.iter().any(|line| {
            line == "tellraw @a [\"HP: \",{\"score\":{\"name\":\"@s\",\"objective\":\"hp\"}},\" / 500\"]"
        }),
        "{dbg:?}"
    );
    // An expression is evaluated into a temporary first.
    let lines = function("fn f() as Boss { tellraw @a \"x ${hp * 2}\" }\n", "f");
    assert_eq!(
        lines.last().map(String::as_str),
        Some("tellraw @a [\"x \",{\"score\":{\"name\":\"#f.$t0\",\"objective\":\"t.seam\"}}]"),
        "{lines:?}"
    );
    // A `dyn` splice stays the macro's value, next to a component.
    let macro_fn = function(
        "fn f() as Boss { tellraw @a \"a ${hp} b dyn ${hp}\" }\n",
        "f.m0",
    );
    assert_eq!(
        macro_fn,
        ["$tellraw @a [\"a \",{\"score\":{\"name\":\"@s\",\"objective\":\"hp\"}},\" b $(a1)\"]"]
    );
    // A bound entity inside its fork is the executor.
    let lines = function(
        "fn f() { for b in @e[Boss] { tellraw @a \"boss ${b} hp ${b.hp}\" } }\n",
        "f",
    );
    assert_eq!(
        lines,
        [
            "execute as @e[type=zombie,tag=t.Boss] run tellraw @a [\"boss \",{\"selector\":\"@s\"},\" hp \",{\"score\":{\"name\":\"@s\",\"objective\":\"hp\"}}]"
        ]
    );
}

#[test]
fn match_lowers_to_a_matches_chain() {
    // One `execute if score ... matches` per contiguous run of an arm's
    // values, the body inlined or a sub-function as an `if` body is, `_`
    // as the `unless` chain over the listed ranges (D27).
    let header = "enum Phase { Idle, Charge = 5, Laser, Exhausted }\nentity Mob : minecraft:zombie {\n score phase: Phase = Phase.Idle\n score n: int\n}\n";
    let body = format!(
        "{header}fn step() as Mob {{\n match phase {{\n  Idle => {{ say idle }}\n  Charge, Laser => {{ say busy; n = 1 }}\n  _ => {{ say rest }}\n }}\n}}\n"
    );
    insta::assert_snapshot!(function(&body, "step").join("\n"), @"
    execute if score @s phase matches 0 run say idle
    execute if score @s phase matches 5..6 run function t:step.0
    execute unless score @s phase matches 0 unless score @s phase matches 5..6 run say rest
    ");
    insta::assert_snapshot!(function(&body, "step.0").join("\n"), @"
    say busy
    scoreboard players set @s n 1
    ");
    // The value is read once: an arm that writes it makes a copy first,
    // so that the later arms still test the original.
    let body = format!(
        "{header}fn next() as Mob {{\n match phase {{\n  Idle => {{ phase = Phase.Charge }}\n  Charge => {{ phase = Phase.Laser }}\n  Laser, Exhausted => {{ phase = Phase.Idle }}\n }}\n}}\n"
    );
    insta::assert_snapshot!(function(&body, "next").join("\n"), @"
    scoreboard players operation #next.$t0 t.seam = @s phase
    execute if score #next.$t0 t.seam matches 0 run scoreboard players set @s phase 5
    execute if score #next.$t0 t.seam matches 5 run scoreboard players set @s phase 6
    execute if score #next.$t0 t.seam matches 6..7 run scoreboard players set @s phase 0
    ");
    // An `int` match: a one-command arm is written once per run of its
    // values; without `_` nothing runs for the rest.
    let body = "score k: int\nfn f() {\n match k {\n  0..10, 20 => { say low }\n  10..20 => { say mid; say more }\n }\n}\n";
    insta::assert_snapshot!(function(body, "f").join("\n"), @"
    execute if score #k t.seam matches 0..9 run say low
    execute if score #k t.seam matches 20 run say low
    execute if score #k t.seam matches 10..19 run function t:f.0
    ");
    // A constant is folded: only the arm it selects is lowered, in place.
    let body =
        "const K = 7\nfn f() {\n match K {\n  7 => { say seven }\n  _ => { say other }\n }\n}\n";
    assert_eq!(function(body, "f"), ["say seven"]);
    // The first variant is the default of a field without an initializer;
    // a selector compares with the variant's value.
    let header2 =
        "enum Mode { Off = 3, On }\nentity Lamp : minecraft:marker {\n score mode: Mode\n}\n";
    let lines = function(
        &format!("{header2}fn f() at {{ summon Lamp }}\n"),
        "lamp/new",
    );
    assert!(
        lines.contains(&"scoreboard players set @s mode 3".to_owned()),
        "{lines:?}"
    );
    assert_eq!(
        function(
            &format!("{header2}fn f() {{ kill ${{@e[Lamp, mode == On]}} }}\n"),
            "f"
        ),
        ["kill @e[type=marker,tag=t.Lamp,scores={mode=4}]"]
    );
    // A debug build checks an enum field against the hull of its variants
    // on entry to a method, and names the variant in a report.
    let with_methods = "enum Phase { Idle, Charge = 5, Laser, Exhausted }\nentity Mob : minecraft:zombie {\n score phase: Phase = Phase.Idle\n score n: int\n fn step() requires n > 0 { match phase { _ => { say x } } }\n fn check() requires phase == Phase.Idle { say x }\n}\n";
    let dbg = debug(with_methods, "mob/step");
    assert!(
        dbg.contains(
            &"execute unless score @s phase matches 0..7 run return run function t:_dbg/mob.enum"
                .to_owned()
        ),
        "{dbg:?}"
    );
    let report = debug(with_methods, "_dbg/mob.check.requires");
    assert!(
        report.iter().any(|line| line
            == "execute if score @s phase matches 5 run tellraw @a [{\"text\":\"  phase = Phase.Charge\"}]"),
        "{report:?}"
    );
}

#[test]
fn debug_builds_watch_float_results() {
    // A float result that is not finite stores `0.0f` and succeeds, so a
    // debug build evaluates the provider once more with `/compute float`,
    // which fails on it (D29), before the store, which may change what the
    // provider reads (#245); `int(f)` is watched on its own `compute`; a
    // comparison evaluates the computing side first.
    let body = "nbt f: float\nscore n: int\nfn g() {\n f = f * 2.0\n n = int(f)\n if f / 2.0 > 1.0 { n = 1 }\n}\n";
    insta::assert_snapshot!(function(body, "g").join("\n"), @r#"
    data modify storage t:seam g.f set compute default float {type:"minecraft:mul",inputs:[{type:"minecraft:storage",storage:"t:seam",path:"g.f"},2.0]}
    execute store result score #g.$t0 t.seam run compute default integer {type:"minecraft:from_float",input:{type:"minecraft:storage",storage:"t:seam",path:"g.f"}}
    scoreboard players operation #n t.seam = #g.$t0 t.seam
    execute unless predicate {type:"minecraft:float_value_check",value:{type:"minecraft:div",left:{type:"minecraft:storage",storage:"t:seam",path:"g.f"},right:2.0},test:{max:1.0}} run scoreboard players set #n t.seam 1
    "#);
    insta::assert_snapshot!(debug(body, "g").join("\n"), @r#"
    execute store success score #g.$ok t.seam run compute default float {type:"minecraft:mul",inputs:[{type:"minecraft:storage",storage:"t:seam",path:"g.f"},2.0]} 0
    execute if score #g.$ok t.seam matches 0 run function t:_dbg/g.arith
    data modify storage t:seam g.f set compute default float {type:"minecraft:mul",inputs:[{type:"minecraft:storage",storage:"t:seam",path:"g.f"},2.0]}
    execute store success score #g.$ok t.seam store result score #g.$t0 t.seam run compute default integer {type:"minecraft:from_float",input:{type:"minecraft:storage",storage:"t:seam",path:"g.f"}}
    execute if score #g.$ok t.seam matches 0 run function t:_dbg/g.arith.1
    scoreboard players operation #n t.seam = #g.$t0 t.seam
    execute store success score #g.$ok t.seam run compute default float {type:"minecraft:div",left:{type:"minecraft:storage",storage:"t:seam",path:"g.f"},right:2.0} 0
    execute if score #g.$ok t.seam matches 0 run function t:_dbg/g.arith.2
    data modify storage t:seam f.g.$f0 set compute default float {type:"minecraft:div",left:{type:"minecraft:storage",storage:"t:seam",path:"g.f"},right:2.0}
    execute unless predicate {type:"minecraft:float_value_check",value:{type:"minecraft:storage",storage:"t:seam",path:"f.g.$f0"},test:{max:1.0}} run scoreboard players set #n t.seam 1
    "#);
    insta::assert_snapshot!(debug(body, "_dbg/g.arith").join("\n"), @r#"tellraw @a ["",{"color":"red","text":"[seam] "},{"text":"g: f * 2.0 is not a finite number; 0.0 was stored"}]"#);
    insta::assert_snapshot!(debug(body, "_dbg/g.arith.1").join("\n"), @r#"tellraw @a ["",{"color":"red","text":"[seam] "},{"text":"g: int(f) has no int value (not finite, or outside 32 bits); the result is 0"}]"#);
    insta::assert_snapshot!(debug(body, "_dbg/g.arith.2").join("\n"), @r#"tellraw @a ["",{"color":"red","text":"[seam] "},{"text":"g: f / 2.0 is not a finite number; 0.0 was stored"}]"#);
    // A copy, a literal, `-f`, `float(i)` and `floor` of a stored value
    // cannot produce a result that is not finite: nothing is watched.
    let plain = "nbt f: float\nnbt h: float\nscore i: int\nfn g() {\n h = -f\n f = 1.5\n h = float(i)\n f = floor(h)\n if h > -3.0 { i = 1 }\n}\n";
    assert_eq!(debug(plain, "g"), function(plain, "g"));
    // A negation or a `floor` of an expression that computes is watched.
    let nested = "nbt f: float\nfn g() {\n f = -(f * 2.0)\n f = floor(f / 3.0)\n}\n";
    let lowered = debug(nested, "g");
    assert_eq!(
        lowered.iter().filter(|line| line.ends_with(" 0")).count(),
        2,
        "{lowered:?}"
    );
}

#[test]
fn a_kill_of_the_executor_drops_its_record() {
    // D30: a `kill` of the executor, as a whole statement, calls
    // `<class>/drop` first, which removes the `nbt` fields of the class
    // and its ancestors through a macro naming the record; an entity
    // without an id has no record and skips the macro.
    let mage = "entity Mage : minecraft:zombie {\n nbt mana: float = 1.0\n nbt title: string = \"x\"\n fn die() { kill @s }\n fn vanish() { kill ${this} }\n}\nentity Arch : Mage {\n nbt depth: int\n fn die() { kill }\n}\nfn cull() { for m in @e[Mage] { kill @s } }\n";
    insta::assert_snapshot!(function(mage, "mage/die").join("\n"), @"
    function t:mage/drop
    kill @s
    ");
    assert_eq!(function(mage, "mage/vanish"), function(mage, "mage/die"));
    insta::assert_snapshot!(function(mage, "mage/drop").join("\n"), @"
    execute store result storage t:seam/args mage.drop.m0.id0 int 1 run scoreboard players get @s t.id
    execute if score @s t.id = @s t.id run function t:mage/drop.m0 with storage t:seam/args mage.drop.m0
    ");
    insta::assert_snapshot!(function(mage, "mage/drop.m0").join("\n"), @"
    $data remove storage t:seam/e/$(id0) mana
    $data remove storage t:seam/e/$(id0) title
    ");
    // A subclass drops its own fields and the inherited ones.
    insta::assert_snapshot!(function(mage, "arch/drop.m0").join("\n"), @"
    $data remove storage t:seam/e/$(id0) mana
    $data remove storage t:seam/e/$(id0) title
    $data remove storage t:seam/e/$(id0) depth
    ");
    insta::assert_snapshot!(function(mage, "cull.0").join("\n"), @"
    function t:mage/drop
    kill @s
    ");
    // Nothing to drop: a class without `nbt` fields, a filtered or another
    // target, a `kill` under a prefix, a player.
    assert_eq!(
        function("fn f() as Boss { kill @s }\n", "f"),
        vec!["kill @s"]
    );
    let others = "entity Mage : minecraft:zombie {\n nbt mana: float\n fn f() { kill @s[tag=x]\n kill @e[tag=x]\n execute if score @s hp matches ..0 run kill @s }\n}\nentity Hero : Player {\n nbt gold: int\n fn g() { kill @s }\n}\n";
    assert!(
        function(others, "mage/f")
            .iter()
            .all(|line| !line.contains("drop")),
        "{:?}",
        function(others, "mage/f")
    );
    assert_eq!(function(others, "hero/g"), vec!["kill @s"]);
}

#[test]
fn return_result_of_is_the_games_return_run() {
    // D33: `return result of <command>` at the top of a function is one
    // `return run <command>`; `success of`, a `function` command, and a
    // return inside a block go through a register as `return expr` does.
    insta::assert_snapshot!(function("fn f() -> int { return result of time query gametime }\n", "f").join("\n"), @"return run time query gametime");
    insta::assert_snapshot!(function("fn g() -> bool { return success of execute if entity @e[type=zombie] }\n", "g").join("\n"), @"
    execute store success score #g.$t0 t.seam run execute if entity @e[type=zombie]
    return run scoreboard players get #g.$t0 t.seam
    ");
    insta::assert_snapshot!(function("fn k() -> int { return 7 }\nfn c() -> int { return result of function t:k }\n", "c").join("\n"), @"
    scoreboard players set #c.$t0 t.seam 0
    execute store result score #c.$t0 t.seam run function t:k
    return run scoreboard players get #c.$t0 t.seam
    ");
    insta::assert_snapshot!(function("fn h(x: int) -> int { if x > 0 { return result of time query gametime }\n return 0 }\n", "h.0").join("\n"), @"
    execute store result score #h.$ret t.seam run time query gametime
    scoreboard players set #h.$returned t.seam 1
    return 1
    ");
    // `return run` has the command's own cost: one line.
    assert_eq!(
        function(
            "fn f() -> int { return result of time query gametime }\n",
            "f"
        )
        .len(),
        1
    );
}

#[test]
fn a_box_selector_folds_its_constants_and_needs_no_position() {
    // #88: point keys are single numbers; with `x`, `y`, `z` given, `tick`
    // may use the box without `at`.
    let body = "const X0 = 100\ntick {\n  for b in @e[Boss, x = X0 + 16, y = 64.5, z = -32, dx = 15, dy = 10.0, dz = 15] { b.hit(1) }\n  for p in @a[x = 0, y = 64, z = 0, distance <= 24] { tellraw @s \"in\" }\n}\n";
    let lines = function(body, "tick");
    assert!(
        lines
            .iter()
            .any(|line| line
                .contains("@e[type=zombie,tag=t.Boss,x=116,y=64.5,z=-32,dx=15,dy=10,dz=15]")),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("@a[x=0,y=64,z=0,distance=..24]")),
        "{lines:?}"
    );
}

#[test]
fn a_coroutine_declared_at_this_is_started_at_the_executor() {
    // #80: the start is wrapped in `at @s`, so the body and every resume
    // share the row `{ this: T, at: this }`.
    let body = "entity Elite : Boss {\n  async fn launch() at this {\n    particle minecraft:flame ~ ~1 ~ 0 0 0 0 1\n    await 1t\n    particle minecraft:flame ~ ~2 ~ 0 0 0 0 1\n  }\n}\nfn f() { for b in @e[Elite] { start b.launch() } }\nfn g() as Elite { start launch() }\n";
    let f = function(body, "f");
    assert!(
        f.iter().any(|line| line
            == "execute as @e[type=zombie,tag=t.Elite] at @s run function t:elite/launch"),
        "{f:?}"
    );
    let g = function(body, "g");
    assert!(
        g.iter()
            .any(|line| line == "execute at @s run function t:elite/launch"),
        "{g:?}"
    );
    let start = function(body, "elite/launch");
    assert!(
        start
            .iter()
            .any(|line| line.starts_with("particle minecraft:flame ~ ~1 ~")),
        "{start:?}"
    );
}

#[test]
fn a_handler_is_a_reward_function_that_revokes_its_advancement_first() {
    // Events (D39): `on Player.kill of Boss` lowers to an advancement under
    // `advancement/on/` and a reward function whose first line is the
    // `revoke`; the class filters are `entity_properties` over the class
    // tag (and the vanilla type), read off the 26.3 server.
    let body = "score kills: int\nentity Hero : Player { score coins: int }\non Player.kill of Boss at this { kills = kills + 1 }\non Hero.consume minecraft:golden_apple { coins = coins + 1 }\non Player.place #minecraft:logs { kills = 0 }\non Player.advancement minecraft:shot_crossbow `{\"rate\": 2}` { kills = 7 }\n";
    let kill = function(body, "on/kill_0");
    assert_eq!(
        kill[0], "advancement revoke @s only t:on/kill_0",
        "{kill:?}"
    );
    assert!(kill.len() > 1, "{kill:?}");
    let pack = pack_of(body);
    let advancement = pack
        .files
        .get("data/t/advancement/on/kill_0.json")
        .expect("the advancement is written");
    let json: serde_json::Value = serde_json::from_str(advancement).unwrap();
    assert_eq!(
        json["criteria"]["k"]["trigger"],
        "minecraft:player_killed_entity"
    );
    assert_eq!(
        json["criteria"]["k"]["conditions"]["entity"]["type"],
        "minecraft:entity_properties"
    );
    assert_eq!(
        json["criteria"]["k"]["conditions"]["entity"]["predicate"]["entity_type"],
        "minecraft:zombie"
    );
    assert_eq!(
        json["criteria"]["k"]["conditions"]["entity"]["predicate"]["entity_tags"]["all_of"][0],
        "t.Boss"
    );
    assert!(
        json["criteria"]["k"]["conditions"].get("player").is_none(),
        "{json}"
    );
    assert_eq!(json["rewards"]["function"], "t:on/kill_0");
    assert!(json.get("display").is_none() && json.get("parent").is_none());
    let consume: serde_json::Value =
        serde_json::from_str(&pack.files["data/t/advancement/on/consume_0.json"]).unwrap();
    assert_eq!(
        consume["criteria"]["k"]["conditions"]["player"]["predicate"]["entity_tags"]["all_of"][0],
        "t.Hero"
    );
    assert_eq!(
        consume["criteria"]["k"]["conditions"]["item"]["items"],
        "minecraft:golden_apple"
    );
    let place: serde_json::Value =
        serde_json::from_str(&pack.files["data/t/advancement/on/place_0.json"]).unwrap();
    assert_eq!(
        place["criteria"]["k"]["conditions"]["location"]["type"],
        "minecraft:location_check"
    );
    assert_eq!(
        place["criteria"]["k"]["conditions"]["location"]["predicate"]["block"]["blocks"],
        "#minecraft:logs"
    );
    let hatch: serde_json::Value =
        serde_json::from_str(&pack.files["data/t/advancement/on/advancement_0.json"]).unwrap();
    assert_eq!(hatch["criteria"]["k"]["trigger"], "minecraft:shot_crossbow");
    assert_eq!(hatch["criteria"]["k"]["conditions"]["rate"], 2);
    // The cost of a handler counts the revoke.
    assert_eq!(cost_of(body, "on/kill_0"), "3");
}

#[test]
fn a_counted_event_is_scanned_first_in_the_tick_and_resets_its_score() {
    // #90, D40: one handler on `Player` resets the score itself and the scan
    // calls it; `@e` does not select a player who has not respawned yet.
    let body = "score n: int\non Player.death at this { n = n + 1 }\non Player.stat minecraft.custom:minecraft.jump { n = 0 }\ntick { n = 9 }\n";
    assert_eq!(
        function(body, "_ev/scan"),
        [
            "execute as @e[type=player,scores={t.ev.death=1..}] at @s run function t:on/death_0",
            "execute as @e[type=player,scores={t.ev.minecraft.custom+minecraft.jump=1..}] at @s run function t:on/stat_0",
        ]
    );
    let tick = function(body, "tick");
    assert_eq!(tick[0], "function t:_ev/scan", "{tick:?}");
    assert_eq!(
        tick[1], "scoreboard players set #n t.seam 9",
        "the user's block comes after the scan: {tick:?}"
    );
    let death = function(body, "on/death_0");
    assert_eq!(death[0], "scoreboard players set @s t.ev.death 0");
    let load = function(body, "load");
    for line in [
        "scoreboard objectives add t.ev.death deathCount",
        "scoreboard objectives add t.ev.minecraft.custom+minecraft.jump minecraft.custom:minecraft.jump",
    ] {
        assert!(load.iter().any(|l| l == line), "{line} in {load:?}");
    }
    // No advancement: the game pushes nothing here.
    assert!(
        !pack_of(body)
            .files
            .keys()
            .any(|key| key.contains("advancement")),
        "a scanned event has no advancement"
    );
    assert!(cost_of(body, "on/death_0") == "3");
}

#[test]
fn several_readers_of_a_score_go_through_one_function_that_resets_it_for_everyone() {
    // A class handler or a second handler: `_ev/<event>` resets first and
    // calls in declaration order, so that a player's old death does not fire
    // `on Hero.death` when they become a `Hero`.
    let body = "score n: int\nentity Hero : Player { }\non Hero.death { n = 1 }\n";
    assert_eq!(
        function(body, "_ev/scan"),
        ["execute as @e[type=player,scores={t.ev.death=1..}] at @s run function t:_ev/death"]
    );
    assert_eq!(
        function(body, "_ev/death"),
        [
            "scoreboard players set @s t.ev.death 0",
            "execute if entity @s[tag=t.Hero] run function t:on/death_0",
        ]
    );
    assert_eq!(
        function(body, "on/death_0"),
        ["scoreboard players set #n t.seam 1"]
    );
    let body = "score n: int\nentity Hero : Player { }\non Player.death { n = 1 }\non Hero.death { n = 2 }\non Player.death { n = 3 }\n";
    assert_eq!(
        function(body, "_ev/death"),
        [
            "scoreboard players set @s t.ev.death 0",
            "function t:on/death_0",
            "execute if entity @s[tag=t.Hero] run function t:on/death_1",
            "function t:on/death_2",
        ]
    );
}

#[test]
fn a_counted_score_with_capitals_has_a_function_path_the_game_can_load() {
    // `deathCount` is the game's only spelling, and a path has no capitals.
    let body = "score n: int\non Player.stat deathCount { n = 1 }\non Player.stat deathCount { n = 2 }\non Player.stat minecraft.custom:minecraft.jump { n = 3 }\non Player.stat minecraft.custom:minecraft.jump { n = 4 }\non Player.death { n = 5 }\n";
    let scan = function(body, "_ev/scan");
    assert_eq!(
        scan,
        [
            "execute as @e[type=player,scores={t.ev.death=1..}] at @s run function t:on/death_0",
            "execute as @e[type=player,scores={t.ev.deathCount=1..}] at @s run function t:_ev/stat_0",
            "execute as @e[type=player,scores={t.ev.minecraft.custom+minecraft.jump=1..}] at @s run function t:_ev/stat_1",
        ]
    );
}

#[test]
fn two_functions_on_one_path_are_an_error() {
    let errors = lowering_errors("entity On : Player { fn death_0() { } }\non Player.death { }\n");
    assert!(
        errors.iter().any(|m| m.contains("would be `t:on/death_0`")),
        "{errors:?}"
    );
}

#[test]
fn a_trigger_rests_at_zero_and_a_parameter_takes_every_other_value() {
    // `enable` makes an unset score 0, so the all-values selector of the
    // first design would fire every tick (`facts-events-10.txt`).
    let body = "score n: int\non trigger ready { n = 1 }\non trigger menu(choice: int) cost <= 5 { n = choice }\n";
    assert_eq!(
        function(body, "_ev/scan"),
        [
            "execute as @e[type=player,scores={t.t.ready=1..}] at @s run function t:on/trigger_ready",
            "scoreboard players enable @a t.t.ready",
            "execute as @e[type=player,scores={t.t.menu=1..}] at @s run function t:on/trigger_menu",
            "execute as @e[type=player,scores={t.t.menu=..-1}] at @s run function t:on/trigger_menu",
            "scoreboard players enable @a t.t.menu",
        ]
    );
    assert_eq!(
        function(body, "on/trigger_ready")[0],
        "scoreboard players set @s t.t.ready 0"
    );
    assert_eq!(
        function(body, "on/trigger_menu"),
        [
            "scoreboard players operation #on.trigger_menu.choice t.seam = @s t.t.menu",
            "scoreboard players set @s t.t.menu 0",
            "scoreboard players operation #n t.seam = #on.trigger_menu.choice t.seam",
        ]
    );
    let load = function(body, "load");
    assert!(
        load.iter()
            .any(|l| l == "scoreboard objectives add t.t.menu trigger"),
        "{load:?}"
    );
}

#[test]
fn join_and_leave_read_the_generation_and_leave_game() {
    // Two signals: `leave_game` is not written when the server stops with a
    // player online, which is how a single-player world closes.
    let body = "score n: int\nentity Hero : Player { }\non Player.join { n = 1 }\non Hero.leave { n = 2 }\non Player.leave { n = 3 }\n";
    assert_eq!(
        function(body, "_ev/scan"),
        [
            "execute as @e[type=player] unless score @s t.ev.epoch = #$epoch t.seam at @s run function t:_ev/back",
            "execute as @e[type=player,scores={t.ev.leave=1..}] at @s run function t:_ev/back",
        ]
    );
    assert_eq!(
        function(body, "_ev/back"),
        [
            "execute store success score #$back t.seam if score @s t.ev.epoch = @s t.ev.epoch",
            "scoreboard players operation @s t.ev.epoch = #$epoch t.seam",
            "scoreboard players set @s t.ev.leave 0",
            "execute if score #$back t.seam matches 1 if entity @s[tag=t.Hero] run function t:on/leave_0",
            "execute if score #$back t.seam matches 1 run function t:on/leave_1",
            "function t:on/join_0",
        ]
    );
    let load = function(body, "load");
    let add = load
        .iter()
        .position(|l| l == "scoreboard players add #$epoch t.seam 0")
        .expect("the generation always has a value");
    assert_eq!(
        load[add + 1],
        "execute unless entity @a run scoreboard players add #$epoch t.seam 1"
    );
    let objective = load
        .iter()
        .position(|l| l == "scoreboard objectives add t.seam dummy")
        .expect("the registers' objective");
    assert!(objective < add, "{load:?}");
    assert!(
        load.iter()
            .any(|l| l
                == "scoreboard objectives add t.ev.leave minecraft.custom:minecraft.leave_game"),
        "{load:?}"
    );
}

#[test]
fn a_changed_instance_settles_its_shadow_and_then_runs_its_handlers() {
    // #91, D41: an instance that has not changed pays one command per tick.
    // A single handler is what the scan calls; it keeps the old value in a
    // register and settles the shadow first. The user's `tick` comes after.
    let body = "score n: int\nentity G : minecraft:zombie { score hp: int = 20\n on change hp { n = hp - old(hp) } }\ntick { n = 9 }\n";
    assert_eq!(
        function(body, "tick"),
        [
            "execute as @e[type=zombie,tag=t.G,scores={hp=-2147483648..}] unless score @s hp = @s t.prev.hp at @s run function t:g/change_hp_0",
            "scoreboard players set #n t.seam 9",
        ]
    );
    let handler = function(body, "g/change_hp_0");
    assert_eq!(
        handler[..2],
        [
            "scoreboard players operation #$old.hp t.seam = @s t.prev.hp",
            "scoreboard players operation @s t.prev.hp = @s hp",
        ]
    );
    assert!(
        handler[2].contains("#$old.hp"),
        "old() reads the register: {handler:?}"
    );
    let load = function(body, "load");
    assert!(
        load.iter()
            .any(|l| l == "scoreboard objectives add t.prev.hp dummy"),
        "{load:?}"
    );
}

#[test]
fn several_handlers_of_a_field_share_one_function_for_the_class_and_its_subclasses() {
    let body = "score n: int\nentity G : minecraft:zombie { score hp: int\n on change hp { n = 1 }\n on change hp at this { n = 2 } }\nentity E : G { on change hp { n = 3 } }\n";
    assert_eq!(
        function(body, "tick"),
        [
            "execute as @e[type=zombie,tag=t.G,scores={hp=-2147483648..}] unless score @s hp = @s t.prev.hp at @s run function t:_ev/change_g_hp"
        ]
    );
    assert_eq!(
        function(body, "_ev/change_g_hp"),
        [
            "scoreboard players operation #$old.hp t.seam = @s t.prev.hp",
            "scoreboard players operation @s t.prev.hp = @s hp",
            "function t:g/change_hp_0",
            "function t:g/change_hp_1",
            "execute if entity @s[tag=t.E] run function t:e/change_hp_0",
        ]
    );
    assert_eq!(
        function(body, "g/change_hp_0"),
        ["scoreboard players set #n t.seam 1"]
    );
    // Two subclasses, no handler on the parent: one line each.
    let body = "entity G : minecraft:zombie { score hp: int\n score mp: int }\nentity E : G { on change hp { } }\nentity F : G { on change hp { } }\n";
    assert_eq!(
        function(body, "tick"),
        [
            "execute as @e[type=zombie,tag=t.E,scores={hp=-2147483648..}] unless score @s hp = @s t.prev.hp at @s run function t:e/change_hp_0",
            "execute as @e[type=zombie,tag=t.F,scores={hp=-2147483648..}] unless score @s hp = @s t.prev.hp at @s run function t:f/change_hp_0",
        ]
    );
}

#[test]
fn a_new_instance_starts_up_to_date_and_an_attached_one_keeps_a_pending_change() {
    // After the block, in a function of its own so that leaving the block early
    // does not skip it; an `attach` copies only an unset shadow, because the
    // entity may already be watched through another class.
    let body = "entity G : minecraft:zombie { score hp: int = 20\n on change hp { } }\nentity E : G { }\nfn s() at { summon G }\nfn b() at { summon E { hp = 40 } }\nfn a() as G { attach E }\n";
    assert_eq!(
        function(body, "s.0"),
        [
            "function t:g/new",
            "scoreboard players operation @s t.prev.hp = @s hp",
        ]
    );
    assert_eq!(
        function(body, "b.1"),
        [
            "function t:e/new",
            "function t:b.0",
            "scoreboard players operation @s t.prev.hp = @s hp",
        ],
    );
    assert_eq!(function(body, "b.0"), ["scoreboard players set @s hp 40"]);
    let attach = function(body, "a.0");
    assert_eq!(
        attach.last().map(String::as_str),
        Some(
            "execute unless score @s t.prev.hp = @s t.prev.hp run scoreboard players operation @s t.prev.hp = @s hp"
        ),
        "{attach:?}"
    );
    // A class that nothing watches is untouched.
    let lines = function(body, "boss/new");
    assert!(!lines.iter().any(|l| l.contains("prev")), "{lines:?}");
}

#[test]
fn every_reschedules_itself_first_and_load_starts_each_at_its_phase() {
    // #92, D42.
    let body = "score n: int\nload { n = 1 }\nevery 1s { n = 2 }\nevery 5t { n = 3 }\nevery 5t { n = 4 }\nevery 1t { n = 5 }\n";
    assert_eq!(
        function(body, "every/0"),
        [
            "schedule function t:every/0 20t replace",
            "scoreboard players set #n t.seam 2",
        ]
    );
    assert_eq!(
        function(body, "every/2")[0],
        "schedule function t:every/2 5t replace"
    );
    let load = function(body, "load");
    let starts: Vec<&String> = load.iter().filter(|l| l.starts_with("schedule")).collect();
    // The phase counts among the blocks of one period.
    assert_eq!(
        starts,
        [
            "schedule function t:every/0 1t replace",
            "schedule function t:every/1 1t replace",
            "schedule function t:every/2 2t replace",
            "schedule function t:every/3 1t replace",
        ]
    );
    // Before the user's `load`, which may return early or run out of chain.
    let user = load
        .iter()
        .position(|l| l == "scoreboard players set #n t.seam 1")
        .expect("the user's load");
    let last = load
        .iter()
        .rposition(|l| l.starts_with("schedule"))
        .unwrap();
    assert!(last < user, "{load:?}");
    // One command, the reschedule, and the body.
    assert_eq!(cost_of(body, "every/0"), "3");
}

/// `seam cost --tick` of `HEADER` plus `body`.
fn tick_report_of(body: &str) -> String {
    let source = format!("{HEADER}{body}");
    let file = SourceFile::new("t.seam", source);
    let module = parse(&file).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let checked = check(&module).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let program = lower(&module, &checked, Profile::Release)
        .unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    seam::tick::tick_report(&program)
}

#[test]
fn the_tick_report_adds_up_the_entry_points_and_counts_the_scans() {
    // #94, D43: `tick` split into what the compiler wrote and the user's
    // blocks; `every` amortized; `@e` over a class is a scan, over players or
    // with `limit=1` not; events apart.
    let body = "score n: int\non Player.death { n = 1 }\nentity G : minecraft:zombie { score hp: int\n on change hp { n = 2 } }\non Player.kill of Boss { n = 3 }\ntick { for b in @e[Boss] { b.hit(1) } }\nevery 1s { kill @e[tag=t.Boss,limit=1] }\nevery 5t { for b in @e[Boss] { b.hit(2) } }\n";
    let report = tick_report_of(body);
    let row = |label: &str| {
        report
            .lines()
            .find(|line| line.trim_start().starts_with(label))
            .map(|line| line.trim_start()[label.len()..].trim().to_owned())
            .unwrap_or_else(|| panic!("no {label} in {report}"))
    };
    assert_eq!(
        row("_ev/scan"),
        "3 + 3*|@e[type=player,scores={t.ev.death=1..}]|",
        "{report}"
    );
    assert!(
        row("on change").contains("|@e[type=zombie,tag=t.G,scores={hp=-2147483648..}]|"),
        "{report}"
    );
    assert!(row("every/0 (20t)").ends_with("/ 20"), "{report}");
    assert!(row("every/1 (5t)").contains(") / 5"), "{report}");
    // The `on change` line, the user's fork, `Boss`'s coroutine wake and poll
    // (in `HEADER`), and a fork per period of `every/1`.
    assert_eq!(row("scans per tick"), "4 + 1 / 5", "{report}");
    assert_eq!(row("chain limit"), "65536 (the default)", "{report}");
    assert_eq!(row("on Player.kill of Boss"), "3", "{report}");
    assert_eq!(row("on Player.death"), "3", "{report}");
    assert_eq!(row("on change hp (G)"), "4", "{report}");
    assert!(
        report.find("per tick").unwrap() < report.find("per event").unwrap(),
        "{report}"
    );
    // No handler, no scan: only the tick's own row and the total.
    let report = tick_report_of("score n: int\ntick { n = 1 }\n");
    assert!(
        !report.contains("_ev/scan") && !report.contains("per event"),
        "{report}"
    );
}

#[test]
fn count_is_a_run_less_execute_the_cost_model_reads() {
    // #187: `count` and `exists` store the same shape of line, so both
    // cost their two modifiers, on top of the function's own one; `count`
    // also copies its temporary.
    let count = "score n: int\nfn f() { n = count(@e[Boss]) }\n";
    let exists = "score b: bool\nfn f() { b = exists(@a) }\n";
    insta::assert_snapshot!(function(count, "f").join("\n"), @"
    execute store result score #f.$t0 t.seam if entity @e[type=zombie,tag=t.Boss]
    scoreboard players operation #n t.seam = #f.$t0 t.seam
    ");
    insta::assert_snapshot!(function(exists, "f").join("\n"), @"execute store success score #b t.seam if entity @a");
    assert_eq!(cost_of(count, "f"), "4");
    assert_eq!(cost_of(exists, "f"), "3");
}

#[test]
fn exists_stops_at_the_first_match() {
    // #208: one match decides `exists`, so an `@e` query takes `limit=1` and
    // drops its order, and the game walks no further than the first match.
    let body = "score n: int\nscore b: bool\nfn f() at {\n  if exists(@e[Boss]) { n = 1 }\n  if !exists(@e[Boss, sort = nearest]) { n = 2 }\n  if exists(@e[Boss, limit = 3]) { n = 3 }\n  b = exists(@e[Boss, enraged])\n  if exists(@a[level >= 5]) { n = 4 }\n}\n";
    insta::assert_snapshot!(function(body, "f").join("\n"), @"
    execute if entity @e[type=zombie,tag=t.Boss,limit=1] run scoreboard players set #n t.seam 1
    execute unless entity @e[type=zombie,tag=t.Boss,limit=1] run scoreboard players set #n t.seam 2
    execute if entity @e[type=zombie,tag=t.Boss,limit=1] run scoreboard players set #n t.seam 3
    execute store success score #b t.seam if entity @e[type=zombie,tag=t.Boss,tag=enraged,limit=1]
    execute if entity @a[level=5..] run scoreboard players set #n t.seam 4
    ");
    let scans = |body: &str| {
        let report = tick_report_of(body);
        report
            .lines()
            .find_map(|line| line.trim_start().strip_prefix("scans per tick"))
            .map(|rest| rest.trim().to_owned())
            .unwrap_or_else(|| panic!("no scans in {report}"))
    };
    assert_eq!(
        scans(
            "score n: int\nscore b: bool\ntick {\n  if exists(@e[Boss]) { n = 1 }\n  b = exists(@e[Boss, enraged, limit = 2])\n}\n"
        ),
        scans("score n: int\ntick { n = 1 }\n")
    );
}

#[test]
fn a_sweep_indexes_records_and_drops_them_after_grace() {
    // #22, D49: a write to the record of a class whose instance cannot be a
    // player indexes it, once, through the record's key `$ix`; `_rt/sweep`
    // looks up 32 ids a run, stamps a missing one and deletes its record
    // once the stamp is the grace old.
    let body = "sweep every 10s grace 1d\nentity Mage : minecraft:husk {\n nbt mana: int = 3\n fn die() { kill @s }\n fn rename() { mana = 4 }\n}\nentity Pet : minecraft:husk { nbt bond: int }\nentity Hero : Player { nbt gold: int }\nentity Mark : minecraft:player { nbt level: int }\nfn adopt() as Mage { attach Pet }\nfn hire() as Player { attach Hero }\nfn mark() as Player { attach Mark }\nfn spread() as Mage { let me = this\n for p in @e[Pet] { p.bond = 1 } }\n";
    insta::assert_snapshot!(function(body, "mage/new.m0").join("\n"), @"
    $execute unless data storage t:seam/e/$(id0) $ix store success storage t:seam/e/$(id0) $ix byte 1 run data modify storage t:seam ids append value {id:$(id0)}
    $data modify storage t:seam/e/$(id0) mana set value 3
    ");
    insta::assert_snapshot!(function(body, "pet/attach.m0").join("\n"), @"
    $execute unless data storage t:seam/e/$(id0) $ix store success storage t:seam/e/$(id0) $ix byte 1 run data modify storage t:seam ids append value {id:$(id0)}
    $execute unless data storage t:seam/e/$(id0) bond run data modify storage t:seam/e/$(id0) bond set value 0
    ");
    // A method's write: the record may have been dropped by the sweep, or
    // started by this method, which gave the entity its id.
    insta::assert_snapshot!(function(body, "mage/rename.m0").join("\n"), @"
    $execute unless data storage t:seam/e/$(id0) $ix store success storage t:seam/e/$(id0) $ix byte 1 run data modify storage t:seam ids append value {id:$(id0)}
    $data modify storage t:seam/e/$(id0) mana set value 4
    ");
    // Through a binding, the binding's record.
    insta::assert_snapshot!(function(body, "spread.m0").join("\n"), @"
    $execute unless data storage t:seam/e/$(id0) $ix store success storage t:seam/e/$(id0) $ix byte 1 run data modify storage t:seam ids append value {id:$(id0)}
    $data modify storage t:seam/e/$(id0) bond set value 1
    ");
    // A player's record outlives a logout (D30): never indexed, whether the
    // class is under `Player` or has the type `minecraft:player`.
    // Nor dropped at a `kill` (D30): every instance of `Mark` is a player.
    let marked = "entity Mark : minecraft:player {\n nbt level: int\n fn die() { kill @s }\n}\n";
    assert_eq!(function(marked, "mark/die"), ["kill @s"]);
    for path in ["hero/attach.m0", "mark/attach.m0"] {
        assert!(
            function(body, path)
                .iter()
                .all(|line| !line.contains("ids")),
            "{path}"
        );
    }
    // A program `kill` drops the whole record, `$ix` and the entry.
    insta::assert_snapshot!(function(body, "mage/drop.m0").join("\n"), @"
    $data remove storage t:seam/e/$(id0) mana
    $data remove storage t:seam/e/$(id0) bond
    $data remove storage t:seam/e/$(id0) $ix
    $data remove storage t:seam ids[{id:$(id0)}]
    ");
    let sweep = function(body, "_rt/sweep");
    insta::assert_snapshot!(sweep[..5].join("\n"), @"
    schedule function t:_rt/sweep 200t replace
    execute if data storage t:seam $sweep run function t:_rt/sweep.heal with storage t:seam $sweep
    execute store result score #$now t.seam run time query gametime
    execute store result score #$sweep.n t.seam run data get storage t:seam ids
    execute if score #$sweep.n t.seam matches 1.. run function t:_rt/sweep.one
    ");
    assert_eq!(sweep.len(), 4 + 32, "{sweep:?}");
    assert!(sweep[4..].iter().all(|line| *line == sweep[4]), "{sweep:?}");
    // A run cut short between the moves leaves `$sweep`, put back once.
    insta::assert_snapshot!(function(body, "_rt/sweep.heal").join("\n"), @"
    $execute unless data storage t:seam ids[{id:$(id)}] run data modify storage t:seam ids append from storage t:seam $sweep
    data remove storage t:seam $sweep
    ");
    insta::assert_snapshot!(function(body, "_rt/sweep.one").join("\n"), @"
    scoreboard players remove #$sweep.n t.seam 1
    function t:_rt/sweep.test with storage t:seam ids[0]
    execute if score #$sweep.here t.seam matches 0 run return run function t:_rt/sweep.miss
    data remove storage t:seam ids[0].miss
    data modify storage t:seam $sweep set from storage t:seam ids[0]
    data remove storage t:seam ids[0]
    data modify storage t:seam ids append from storage t:seam $sweep
    data remove storage t:seam $sweep
    ");
    insta::assert_snapshot!(function(body, "_rt/sweep.test").join("\n"), @"$execute store success score #$sweep.here t.seam if entity @e[scores={t.id=$(id)},limit=1]");
    insta::assert_snapshot!(function(body, "_rt/sweep.miss").join("\n"), @"
    execute unless data storage t:seam ids[0].miss store result storage t:seam ids[0].miss int 1 run scoreboard players get #$now t.seam
    execute store result score #$sweep.age t.seam run data get storage t:seam ids[0].miss
    scoreboard players operation #$sweep.age t.seam -= #$now t.seam
    execute if score #$sweep.age t.seam matches 1.. run scoreboard players remove #$sweep.age t.seam 2147483647
    execute if score #$sweep.age t.seam matches ..-24000 run return run function t:_rt/sweep.drop with storage t:seam ids[0]
    data modify storage t:seam $sweep set from storage t:seam ids[0]
    data remove storage t:seam ids[0]
    data modify storage t:seam ids append from storage t:seam $sweep
    data remove storage t:seam $sweep
    ");
    // Every field of a class whose instance cannot be a player, once.
    insta::assert_snapshot!(function(body, "_rt/sweep.drop").join("\n"), @"
    $data remove storage t:seam/e/$(id) mana
    $data remove storage t:seam/e/$(id) bond
    $data remove storage t:seam/e/$(id) $ix
    data remove storage t:seam ids[0]
    ");
    // Started from `load` like `every`, after the `every` blocks.
    let starts = |body: &str| -> Vec<String> {
        function(body, "load")
            .into_iter()
            .filter(|line| line.starts_with("schedule"))
            .collect()
    };
    assert_eq!(
        starts(&format!("every 10s {{ }}\n{body}")),
        [
            "schedule function t:every/0 1t replace",
            "schedule function t:_rt/sweep 2t replace",
        ]
    );
    // The grace defaults to three periods, at most 2147483646 ticks.
    let miss = |body: &str| function(body, "_rt/sweep.miss").join("\n");
    assert!(
        miss("sweep every 7t\nentity M : minecraft:husk { nbt n: int }\n")
            .contains("matches ..-21 run")
    );
    assert!(
        miss("sweep every 1000000000t\nentity M : minecraft:husk { nbt n: int }\n")
            .contains("matches ..-2147483646 run")
    );
    // Without `sweep every`, nothing is indexed.
    let unswept = "entity Mage : minecraft:husk {\n nbt mana: int = 3\n fn die() { kill @s }\n fn rename() { mana = 4 }\n}\n";
    assert!(
        ["mage/new.m0", "mage/drop.m0", "mage/rename.m0"]
            .iter()
            .flat_map(|path| function(unswept, path))
            .all(|line| !line.contains("ids") && !line.contains("$ix")),
    );
}

#[test]
fn build_notes_only_the_classes_that_cannot_be_players() {
    // D49: a class with the type `minecraft:player` is a player's class for
    // the note as for the sweep.
    let source = format!(
        "{HEADER}entity Mage : minecraft:husk {{ nbt mana: int }}\nentity Mark : minecraft:player {{ nbt level: int }}\nentity Hero : Player {{ nbt gold: int }}\n"
    );
    let file = SourceFile::new("t.seam", source);
    let module = parse(&file).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let checked = check(&module).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let program = lower(&module, &checked, Profile::Release)
        .unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    assert_eq!(program.unswept, ["Mage"]);
}

#[test]
fn poll_every_counts_instances_and_wakes_from_its_own_function() {
    // #56, D49: `$active` counts the running instances, once a generation;
    // `<fn>.every` calls the wake while it is above 0, and never re-arms the
    // wake itself, whose pending times belong to other instances.
    let body = "every 5s { }\nentity G : minecraft:husk {\n async fn w() poll every 5s {\n  await 10t\n  if hp_low() { return }\n  await 10t\n }\n fn hp_low() -> bool { return true }\n fn stop() { cancel w() }\n fn die() { kill @s }\n}\nentity E : G { }\nentity Pal : minecraft:husk { fn die() { kill @s } }\nentity Hero : Player {\n async fn r() poll every 1s { await 10t }\n fn die() { kill @s }\n}\nfn x() as E { kill @s }\nfn y() as Boss { kill @s }\nfn smite() as Entity { kill @s }\n";
    insta::assert_snapshot!(function(body, "g/w").join("\n"), @"
    execute unless score @s t.co.g.w-gen = #g.w.$gen t.seam run scoreboard players add #g.w.$active t.seam 1
    scoreboard players operation @s t.co.g.w-gen = #g.w.$gen t.seam
    tag @s add t.co.g.w
    scoreboard players set @s t.co.g.w.pc 1
    execute store result score @s t.co.g.w.wake run time query gametime
    scoreboard players add @s t.co.g.w.wake 10
    schedule function t:g/w.wake 10t append
    ");
    insta::assert_snapshot!(function(body, "g/w.end").join("\n"), @"
    execute if score @s t.co.g.w-gen = #g.w.$gen t.seam run scoreboard players remove #g.w.$active t.seam 1
    scoreboard players reset @s t.co.g.w-gen
    tag @s remove t.co.g.w
    ");
    insta::assert_snapshot!(function(body, "g/w.every").join("\n"), @"
    schedule function t:g/w.every 100t replace
    execute if score #g.w.$active t.seam matches 1.. run function t:g/w.wake
    ");
    // `return`, `cancel`, a `kill` of the owner, of a subclass, or of an
    // entity of the owner's type (a class attached to it) end it.
    assert_eq!(function(body, "g/w.s1.0")[0], "function t:g/w.end");
    insta::assert_snapshot!(function(body, "g/stop").join("\n"), @"function t:g/w.end");
    for path in ["g/die", "x", "pal/die"] {
        assert_eq!(
            function(body, path),
            ["function t:g/w.end", "kill @s"],
            "{path}"
        );
    }
    // Another type's `kill` does not; a player's instance survives its
    // death, so a `kill` that may be of a player ends only the others.
    assert_eq!(function(body, "y"), ["kill @s"]);
    assert_eq!(function(body, "hero/die"), ["kill @s"]);
    assert_eq!(function(body, "smite"), ["function t:g/w.end", "kill @s"]);
    // The wake is scheduled `append`, as without `poll every`.
    assert!(
        function(body, "g/w")
            .iter()
            .chain(&function(body, "g/w.wake"))
            .all(|line| !line.contains("wake") || !line.contains("replace")),
    );
    // The generation's objective is no local's: a free coroutine `watcher`
    // keeps its parameter `watch` in `t.co.watcher.watch`.
    let shared = "entity Watcher : minecraft:husk {\n async fn watch() poll every 20t { await 10t }\n}\nasync fn watcher(watch: int) as Watcher {\n await 5t\n score n = watch\n}\n";
    let start = function(shared, "watcher/watch");
    assert!(
        start[1].starts_with("scoreboard players operation @s t.co.watcher.watch-gen = "),
        "{start:?}"
    );
    assert!(
        function(shared, "watcher")
            .iter()
            .any(|line| line.contains("@s t.co.watcher.watch = ")),
    );
    // A rebuild starts a new generation: an instance it cannot reach is no
    // longer counted, and its restart counts.
    insta::assert_snapshot!(function(body, "_rt/rebuild").join("\n"), @"
    tag @e[tag=t.co.boss.phase2] remove t.co.boss.phase2
    tag @e[tag=t.co.g.w] remove t.co.g.w
    scoreboard players set #g.w.$active t.seam 0
    scoreboard players add #g.w.$gen t.seam 1
    tag @e[tag=t.co.hero.r] remove t.co.hero.r
    scoreboard players set #hero.r.$active t.seam 0
    scoreboard players add #hero.r.$gen t.seam 1
    ");
    // The `every` block keeps its phase; the polls are the next entries of
    // their periods.
    let starts: Vec<String> = function(body, "load")
        .into_iter()
        .filter(|line| line.starts_with("schedule"))
        .collect();
    assert_eq!(
        starts,
        [
            "schedule function t:every/0 1t replace",
            "schedule function t:g/w.every 2t replace",
            "schedule function t:hero/r.every 1t replace",
        ]
    );
    // Without `poll every`, nothing counts.
    assert!(
        function("", "boss/phase2")
            .iter()
            .all(|line| !line.contains("$active")),
    );
}

#[test]
fn the_tick_report_shows_the_sweep_and_the_poll() {
    // D49: the sweep's lookups have `limit=1`, which the scan count passes
    // over, but a missing id has no match to stop at.
    let body = "sweep every 5t\nentity M : minecraft:husk { nbt n: int\n async fn w() poll every 1s { await 30t } }\n";
    let report = tick_report_of(body);
    let row = |label: &str| {
        report
            .lines()
            .find(|line| line.trim_start().starts_with(label))
            .map(|line| line.trim_start()[label.len()..].trim().to_owned())
            .unwrap_or_else(|| panic!("no {label} in {report}"))
    };
    insta::assert_snapshot!(row("_rt/sweep (5t)"), @"872 / 5   (a world scan per missing id, 32 at most)");
    insta::assert_snapshot!(row("m/w.every (20t)"), @"(8 + 8*|@e[type=husk,tag=t.M,tag=t.co.m.w]|) / 20   (`poll every`; the wake while an instance runs)");
    insta::assert_snapshot!(row("scans per tick"), @"4 + 32 / 5 + 1 / 20");
}

#[test]
fn the_chain_limit_is_a_function_first_in_the_load_tag() {
    // A chain reads the limit when it starts, so the rule set inside `load`
    // would not reach `load` itself.
    let source = format!("{HEADER}score n: int\n");
    let file = SourceFile::new("t.seam", source);
    let module = parse(&file).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let checked = check(&module).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let mut program = lower(&module, &checked, Profile::Release)
        .unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    program.set_chain_limit(100_000);
    let pack = emit(&program);
    assert_eq!(
        pack.files["data/t/function/_rt/chain_limit.mcfunction"]
            .lines()
            .nth(1),
        Some("gamerule max_command_sequence_length 100000")
    );
    let tag: serde_json::Value =
        serde_json::from_str(&pack.files["data/minecraft/tags/function/load.json"]).unwrap();
    assert_eq!(tag["values"][0], "t:_rt/chain_limit");
    assert_eq!(tag["values"][1], "t:load");
    let report = seam::tick::tick_report(&program);
    assert!(report.contains("100000 (65536 by default)"), "{report}");
}

#[test]
fn an_event_above_the_chain_limit_is_a_warning() {
    // #181: an action handler's reward is a chain of its own, which the
    // limit cuts short after the game action is done.
    let body = "score n: int\non Player.kill of Boss {\n  n = 1\n  n = 2\n  n = 3\n  n = 4\n}\non Player.death { n = 5 }\non Player.sleep { while n > 0 { n -= 1 } }\n";
    let source = format!("{HEADER}{body}");
    let file = SourceFile::new("t.seam", source);
    let module = parse(&file).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let checked = check(&module).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let mut program = lower(&module, &checked, Profile::Release)
        .unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    program.set_chain_limit(5);
    let report = seam::tick::tick_report(&program);
    let tail = &report[report.find("per event").unwrap()..];
    insta::assert_snapshot!(tail, @"
    per event
      on Player.kill of Boss  6
      on Player.death         3
      on Player.sleep         unbounded
    warning: on Player.kill of Boss: 6 commands in one occurrence is above the chain limit of 5
    note: on Player.sleep: one occurrence has no bound, so the chain limit of 5 may cut it short
    ");
}

#[test]
fn a_clause_the_report_cannot_read_is_no_error_without_a_cost_clause() {
    // `seam cost --tick` reads every `assume`; only `cost <= N` needs one.
    let errors = lowering_errors("fn f(n: int) assume count(@e[Boss, hp <= n]) <= 5 { say a }\n");
    assert!(errors.is_empty(), "{errors:?}");
}

#[test]
fn the_report_substitutes_the_largest_bound_everywhere_and_says_what_it_cannot_count() {
    let report = tick_report_of(
        "fn a() assume count(@e[Boss]) <= 3 { }\nfn b() assume count(@e[Boss]) <= 7 { }\ntick { for b in @e[Boss] { b.hit(1) } }\nevery 5t { for b in @e[Boss] { b.hit(1) } }\n",
    );
    let line = report
        .lines()
        .find(|line| line.trim_start().starts_with("with `assume`"))
        .unwrap_or_else(|| panic!("{report}"));
    assert!(line.contains("/ 5"), "{report}");
    assert!(
        !line.contains("t.Boss]|"),
        "every term is bounded: {report}"
    );
    // A row that recurses leaves the totals as lower bounds, and says so.
    let report = tick_report_of(
        "fn r(n: int) -> int { if n > 0 { return r(n - 1) } return 0 }\nscore s: int\nevery 5t { s = r(3) }\n",
    );
    for label in ["total", "scans per tick"] {
        let line = report
            .lines()
            .find(|line| line.trim_start().starts_with(label))
            .unwrap_or_else(|| panic!("{report}"));
        assert!(line.ends_with("+ unbounded"), "{report}");
    }
}

fn pack_of(body: &str) -> seam::emit::Datapack {
    let source = format!("{HEADER}{body}");
    let file = SourceFile::new("t.seam", source);
    let module = parse(&file).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let checked = check(&module).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let program = lower(&module, &checked, Profile::Release)
        .unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    emit(&program)
}

const GRUNT: &str = "entity Grunt : minecraft:husk {\n  score hp: int = 20\n  score phase: int\n  tag stunned\n  fn attack() when hp > 0 && !stunned { say hit }\n  fn rage() -> int when hp <= 5 { return 7 }\n  fn hurt(n: int) when phase == 2 { hp -= n }\n}\n";

#[test]
fn a_guarded_function_returns_0_first_and_its_callers_test_the_guard() {
    // The callee's first line, for callers outside the program; several
    // tests share one `@s[...]`.
    insta::assert_snapshot!(function(GRUNT, "grunt/attack").join("\n"), @r"
    execute unless entity @s[tag=!stunned,scores={hp=1..}] run return 0
    say hit
    ");
    insta::assert_snapshot!(function(GRUNT, "grunt/rage").join("\n"), @r"
    execute unless score @s hp matches ..5 run return 0
    return 7
    ");
    // A call whose result goes unused tests the guard first.
    let body = format!("{GRUNT}fn f() as Grunt {{ attack() }}\n");
    insta::assert_snapshot!(function(&body, "f").join("\n"), @"execute if score @s hp matches 1.. unless entity @s[tag=stunned] run function t:grunt/attack");
    // A call used as a value leaves it to the callee's `return 0`.
    let body = format!("{GRUNT}fn f() -> int as Grunt {{ return rage() + 1 }}\n");
    insta::assert_snapshot!(function(&body, "f").join("\n"), @r"
    execute store result score #f.$t0 t.seam run function t:grunt/rage
    scoreboard players add #f.$t0 t.seam 1
    return run scoreboard players get #f.$t0 t.seam
    ");
}

#[test]
fn a_fork_moves_the_tests_of_its_one_command_into_its_selector() {
    // A call with constant arguments: the guard joins the selector.
    let body = format!(
        "{GRUNT}fn f() {{ for g in @e[Grunt] {{ g.attack() }}\n for g in @e[Grunt, hp <= 10] at g {{ g.hurt(3) }} }}\n"
    );
    insta::assert_snapshot!(function(&body, "f").join("\n"), @r"
    execute as @e[type=husk,tag=t.Grunt,tag=!stunned,scores={hp=1..}] run function t:grunt/attack
    scoreboard players set #grunt.hurt.n t.seam 3
    execute as @e[type=husk,tag=t.Grunt,scores={hp=..10,phase=2}] at @s run function t:grunt/hurt
    ");
    // An argument read per entity keeps the body, and the guard, inside.
    let body = format!("{GRUNT}fn f() {{ for g in @e[Grunt] {{ g.hurt(g.hp) }} }}\n");
    insta::assert_snapshot!(function(&body, "f.0").join("\n"), @r"
    scoreboard players operation #grunt.hurt.n t.seam = @s hp
    execute if score @s phase matches 2 run function t:grunt/hurt
    ");
    // An `if`: the side of an `&&` a selector can write moves, the rest
    // stays; so does a test that intersects the selector's own.
    let body = format!(
        "{GRUNT}fn f() {{ for g in @e[Grunt, hp <= 10] {{ if g.hp > 2 && g.hp % 2 == 0 && !g.stunned {{ kill @s }} }} }}\n"
    );
    insta::assert_snapshot!(function(&body, "f").join("\n"), @r#"execute as @e[type=husk,tag=t.Grunt,tag=!stunned,scores={hp=3..10}] if predicate {type:"minecraft:int_value_check",value:{type:"minecraft:floor_mod",left:{type:"minecraft:score",target:"this",score:"hp"},right:2},test:0} run kill @s"#);
    // A selector that picks among its matches keeps its tests outside.
    let body = format!(
        "{GRUNT}fn f() at {{ for g in @e[Grunt, limit = 2, sort = nearest] {{ g.attack() }} }}\n"
    );
    insta::assert_snapshot!(function(&body, "f").join("\n"), @"execute as @e[type=husk,tag=t.Grunt,limit=2,sort=nearest] if score @s hp matches 1.. unless entity @s[tag=stunned] run function t:grunt/attack");
}

#[test]
fn a_narrowed_fork_keeps_the_bound_of_its_query() {
    let bounded = format!(
        "{GRUNT}fn f() assume count(@e[Grunt]) <= 8 cost <= 50 {{ for g in @e[Grunt] {{ g.attack() }} }}\n"
    );
    assert_eq!(lowering_errors(&bounded), Vec::<String>::new());
    insta::assert_snapshot!(cost_of(&bounded, "f"), @"2 + 3*|@e[type=husk,tag=t.Grunt,tag=!stunned,scores={hp=1..}]|");
    // So does a narrower query written out.
    let written = format!(
        "{GRUNT}fn f() assume count(@e[Grunt]) <= 8 cost <= 50 {{ for g in @e[Grunt, stunned, hp > 3] {{ kill @s }} }}\n"
    );
    assert_eq!(lowering_errors(&written), Vec::<String>::new());
    // Two tests of one score are one entry: vanilla keeps the last.
    let body = format!("{GRUNT}fn f() {{ for g in @e[Grunt, hp >= 5, hp <= 10] {{ kill @s }} }}\n");
    insta::assert_snapshot!(function(&body, "f").join("\n"), @"execute as @e[type=husk,tag=t.Grunt,scores={hp=5..10}] run kill @s");
    let empty = format!("{GRUNT}fn f() {{ for g in @e[Grunt, hp > 5, hp < 3] {{ kill @s }} }}\n");
    assert!(
        lowering_errors(&empty)
            .iter()
            .any(|m| m.contains("this selector matches no entity")),
        "{:?}",
        lowering_errors(&empty)
    );
}

#[test]
fn the_guard_comes_before_the_entry_checks() {
    let body = "entity Imp : minecraft:husk {\n  score hp: int\n  fn f(n: int) when hp > 0 requires n > 0 { hp -= n }\n}\n";
    let lowered = debug(body, "imp/f");
    assert_eq!(
        lowered[0], "execute unless score @s hp matches 1.. run return 0",
        "{lowered:?}"
    );
}

#[test]
fn a_debug_build_rechecks_the_bound_a_narrowed_fork_relies_on() {
    // The cost check bounds the second fork by the `hp > 0` clause only once
    // its guard is in its selector, so that is where the recheck goes.
    let body = format!(
        "{GRUNT}fn f() assume count(@e[Grunt, hp > 0]) <= 2 {{ for g in @e[Grunt] {{ g.hp = 1 }}\n for g in @e[Grunt] {{ g.attack() }} }}\n"
    );
    let lowered = debug(&body, "f");
    let fork = lowered
        .iter()
        .position(|c| {
            c == "execute as @e[type=husk,tag=t.Grunt,tag=!stunned,scores={hp=1..}] run function t:grunt/attack"
        })
        .unwrap_or_else(|| panic!("no narrowed fork in {lowered:?}"));
    assert!(
        lowered[fork - 1].ends_with("run function t:_dbg/f.assume"),
        "{lowered:?}"
    );
    let checks = lowered
        .iter()
        .filter(|c| c.ends_with("run function t:_dbg/f.assume"))
        .count();
    assert_eq!(
        checks, 2,
        "on entry and before the narrowed fork: {lowered:?}"
    );
}

#[test]
fn a_range_with_no_value_is_an_error() {
    for range in [
        "5 < hp < 6",
        "hp > 2147483647",
        "0.6 <= distance <= 0.5",
        "2 <= level <= 1",
    ] {
        let body = format!("{GRUNT}fn f() at {{ for g in @e[Grunt, {range}] {{ kill @s }} }}\n");
        assert!(
            lowering_errors(&body)
                .iter()
                .any(|m| m.contains("this selector matches no entity")),
            "{range}: {:?}",
            lowering_errors(&body)
        );
    }
    let body = format!("{GRUNT}fn f() {{ for g in @e[Grunt, 1 <= hp <= 1] {{ kill @s }} }}\n");
    insta::assert_snapshot!(function(&body, "f").join("\n"), @"execute as @e[type=husk,tag=t.Grunt,scores={hp=1}] run kill @s");
    // A rotation's range wraps: `170..-170` is the arc across 180.
    let body = format!(
        "{GRUNT}fn f() {{ for g in @e[Grunt, 170 <= y_rotation <= -170] {{ kill @s }} }}\n"
    );
    insta::assert_snapshot!(function(&body, "f").join("\n"), @"execute as @e[type=husk,tag=t.Grunt,y_rotation=170..-170] run kill @s");
}

#[test]
fn a_recheck_comes_before_the_captures_a_clause_could_overwrite() {
    // As on main: the recheck, then the capture, then the fork.
    let body = format!(
        "{GRUNT}fn lim(k: int) -> int {{ return k * 2 }}\nfn f() as Grunt assume count(@e[Grunt]) <= lim(4) {{ let me = this\n for g in @e[Grunt] {{ g.hp = me.hp }} }}\n"
    );
    let lowered = debug(&body, "f");
    let position = |prefix: &str| {
        lowered
            .iter()
            .rposition(|c| c.starts_with(prefix) || c.ends_with(prefix))
            .unwrap_or_else(|| panic!("no {prefix} in {lowered:?}"))
    };
    let recheck = position("run function t:_dbg/f.assume");
    let capture = position("scoreboard players operation #f.$cap0 t.seam = @s t.id");
    let fork = position("execute as @e[type=husk,tag=t.Grunt] run");
    assert!(recheck < capture && capture < fork, "{lowered:?}");
}

#[test]
fn a_recheck_comes_before_the_arguments_a_clause_could_overwrite() {
    let body = format!(
        "{GRUNT}fn lim(k: int) -> int {{ return k * 2 }}\nfn f() assume count(@e[Grunt]) <= lim(4) {{ for g in @e[Grunt] {{ lim(5) }} }}\n"
    );
    let lowered = debug(&body, "f");
    let tail: Vec<&str> = lowered
        .iter()
        .rev()
        .take(2)
        .rev()
        .map(String::as_str)
        .collect();
    assert_eq!(
        tail,
        [
            "scoreboard players set #lim.k t.seam 5",
            "execute as @e[type=husk,tag=t.Grunt] run function t:lim"
        ],
        "{lowered:?}"
    );
}

/// The selector of `for g in @e[Grunt, <args>]` in an `at` function, or the
/// lowering's error messages.
fn grunt_selector(args: &str) -> Result<String, Vec<String>> {
    let body = format!("{GRUNT}fn f() at {{ for g in @e[Grunt, {args}] {{ kill @s }} }}\n");
    let errors = lowering_errors(&body);
    if !errors.is_empty() {
        return Err(errors);
    }
    let line = function(&body, "f").join("\n");
    Ok(line
        .strip_prefix("execute as ")
        .and_then(|rest| rest.strip_suffix(" run kill @s"))
        .unwrap_or_else(|| panic!("{line}"))
        .to_owned())
}

#[test]
fn distance_and_level_have_no_negative_end() {
    // Vanilla refuses a negative end ("Distance cannot be negative", "Level
    // shouldn't be negative"): a negative high end leaves no entity, a
    // negative low end is raised to 0, which keeps the key.
    for args in ["level < 0", "distance <= -1", "-5 <= level <= -1"] {
        let errors = grunt_selector(args).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|m| m.contains("this selector matches no entity")),
            "{args}: {errors:?}"
        );
    }
    assert_eq!(
        grunt_selector("-1 <= distance <= 3").as_deref(),
        Ok("@e[type=husk,tag=t.Grunt,distance=0..3]")
    );
    assert_eq!(
        grunt_selector("level >= -5").as_deref(),
        Ok("@e[type=husk,tag=t.Grunt,level=0..]")
    );
}

#[test]
fn tests_of_one_range_key_are_one_argument() {
    // Vanilla refuses an option written twice ("Option 'distance' isn't
    // applicable here"), and reads one `scores`.
    assert_eq!(
        grunt_selector("distance <= 5, distance >= 1").as_deref(),
        Ok("@e[type=husk,tag=t.Grunt,distance=1..5]")
    );
    assert_eq!(
        grunt_selector("level >= 2, 1 <= level <= 9, level < 7").as_deref(),
        Ok("@e[type=husk,tag=t.Grunt,level=2..6]")
    );
    let errors = grunt_selector("distance <= 1, distance >= 2").unwrap_err();
    assert!(
        errors
            .iter()
            .any(|m| m.contains("this selector matches no entity")),
        "{errors:?}"
    );
    // A rotation's range may be an arc, which a second test could cut in two.
    for (args, key) in [
        ("y_rotation >= 0, y_rotation <= 90", "y_rotation"),
        ("x_rotation >= -30, x_rotation <= 30", "x_rotation"),
    ] {
        let errors = grunt_selector(args).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|m| m.contains(&format!("`{key}` is tested twice"))),
            "{errors:?}"
        );
    }
    // A `scores` written out joins the score fields' tests.
    assert_eq!(
        grunt_selector("scores = {phase=1..}, hp >= 5").as_deref(),
        Ok("@e[type=husk,tag=t.Grunt,scores={phase=1..,hp=5..}]")
    );
    assert_eq!(
        grunt_selector("hp >= 5, scores = {hp=..10}").as_deref(),
        Ok("@e[type=husk,tag=t.Grunt,scores={hp=5..10}]")
    );
    // Read as vanilla reads it: blanks, an optional comma, ends beyond the
    // 32 bits.
    assert_eq!(
        grunt_selector("scores = { phase=1.. hp=..2147483648 }").as_deref(),
        Ok("@e[type=husk,tag=t.Grunt,scores={phase=1..,hp=..2147483647}]")
    );
    let errors = grunt_selector("scores = {hp=..3}, hp >= 5").unwrap_err();
    assert!(
        errors
            .iter()
            .any(|m| m.contains("this selector matches no entity")),
        "{errors:?}"
    );
}

#[test]
fn a_rotation_range_writes_both_ends() {
    // Vanilla reads an open rotation end as 0 or 359 and wraps both ends
    // into -180..180: `x_rotation=..0` matched a pitch of 0 only.
    assert_eq!(
        grunt_selector("x_rotation <= 0").as_deref(),
        Ok("@e[type=husk,tag=t.Grunt,x_rotation=-90..0]")
    );
    assert_eq!(
        grunt_selector("y_rotation >= 90").as_deref(),
        Ok("@e[type=husk,tag=t.Grunt,y_rotation=90..180]")
    );
    assert_eq!(
        grunt_selector("y_rotation == 180").as_deref(),
        Ok("@e[type=husk,tag=t.Grunt,y_rotation=180]")
    );
    // The whole extent passes every entity: `-180..180` wraps to `-180..-180`.
    assert_eq!(
        grunt_selector("-180 <= y_rotation <= 180").as_deref(),
        Ok("@e[type=husk,tag=t.Grunt]")
    );
    // A rotation's range from a higher to a lower end is the arc across 180:
    // for the pitch, its two steep ends.
    assert_eq!(
        grunt_selector("170 <= y_rotation <= -170").as_deref(),
        Ok("@e[type=husk,tag=t.Grunt,y_rotation=170..-170]")
    );
    assert_eq!(
        grunt_selector("45 <= x_rotation <= -45").as_deref(),
        Ok("@e[type=husk,tag=t.Grunt,x_rotation=45..-45]")
    );
    let errors = grunt_selector("0 <= y_rotation <= 360").unwrap_err();
    assert!(
        errors
            .iter()
            .any(|m| m.contains("`y_rotation` lies in -180..180")),
        "{errors:?}"
    );
    let errors = grunt_selector("x_rotation >= -100").unwrap_err();
    assert!(
        errors
            .iter()
            .any(|m| m.contains("`x_rotation` lies in -90..90")),
        "{errors:?}"
    );
}

#[test]
fn a_score_test_beyond_32_bits_is_constant() {
    // Vanilla refuses `matches 2147483648..`; no score passes it.
    let body = "fn f() as Boss { if hp > 2147483647 { say never }\n if !(hp < -2147483647 - 1) { say always } }\n";
    let lowered = function(body, "f");
    assert!(
        lowered
            .iter()
            .all(|c| !c.contains("2147483648") && !c.contains("2147483649")),
        "{lowered:?}"
    );
    insta::assert_snapshot!(lowered.join("\n"), @"
    scoreboard players set #f.$t0 t.seam 0
    execute if score #f.$t0 t.seam matches 1 run say never
    scoreboard players set #f.$t1 t.seam 0
    execute unless score #f.$t1 t.seam matches 1 run say always
    ");
}

#[test]
fn the_ring_unrolls_into_sixteen_particle_lines() {
    // The issue's example (#18): 16 lines, each coordinate the `f32` the
    // game's `cos` and `sin` providers give, times 3, in its shortest
    // digits and never with an exponent.
    let ring = "fn ring() at {\n  const for i in 0..16 {\n    const a = float(i) * (6.2831853 / 16.0)\n    const dx = cos(a) * 3.0\n    const dz = sin(a) * 3.0\n    particle minecraft:flame ~${dx} ~0.5 ~${dz} 0 0 0 0 1\n  }\n}\n";
    let lines = function(ring, "ring");
    assert_eq!(lines.len(), 16);
    // The literal 6.2831853 rounds to the `f32` of τ.
    let step = std::f32::consts::TAU / 16.0;
    for (i, line) in lines.iter().enumerate() {
        let a = i as f32 * step;
        let dx = seam::check::game_cos(a) * 3.0;
        let dz = seam::check::game_sin(a) * 3.0;
        assert_eq!(
            *line,
            format!(
                "particle minecraft:flame ~{} ~0.5 ~{} 0 0 0 0 1",
                seam::mc::snbt::float32(dx),
                seam::mc::snbt::float32(dz)
            )
        );
        let words: Vec<&str> = line.split(' ').collect();
        assert!(!words[2].contains('e') && !words[4].contains('e'), "{line}");
    }
    insta::assert_snapshot!(lines[..5].join("\n"), @"
    particle minecraft:flame ~3.0 ~0.5 ~0.0 0 0 0 0 1
    particle minecraft:flame ~2.7716384 ~0.5 ~1.1480503 0 0 0 0 1
    particle minecraft:flame ~2.1213202 ~0.5 ~2.1213202 0 0 0 0 1
    particle minecraft:flame ~1.1480503 ~0.5 ~2.7716384 0 0 0 0 1
    particle minecraft:flame ~0.00000000000000036739406 ~0.5 ~3.0 0 0 0 0 1
    ");
    // The copies count as written: 16 lines, where one line costs 2.
    let one = "fn ring() at {\n  particle minecraft:flame ~ ~ ~ 0 0 0 0 1\n}\n";
    assert_eq!(cost_of(one, "ring"), "2");
    assert_eq!(cost_of(ring, "ring"), "17");
}

#[test]
fn a_string_constant_in_a_quoted_string_is_escaped_for_it() {
    // #128: the lowering writes, and the checker reads, the constant's text
    // escaped for the quote around it; outside quotes it is as written.
    let body = "const Q = \"a\\\" b\\\\\"\nconst A = \"it's\"\nfn go() as Boss {\n  data modify storage t:x a set value \"${Q}\"\n  give @s stone[item_name=\"${Q}\"]\n  data modify storage t:x b set value '${A}'\n  tellraw @a {\"text\":\"${Q}\"}\n  say ${A}\n}\n";
    insta::assert_snapshot!(function(body, "go").join("\n"), @r#"
    data modify storage t:x a set value "a\" b\\"
    give @s stone[item_name="a\" b\\"]
    data modify storage t:x b set value 'it\'s'
    tellraw @a {"text":"a\" b\\"}
    say it's
    "#);
}

#[test]
fn a_quoted_string_becomes_an_array_only_in_component_position() {
    // #127: `extra`, `with` and a `hover_event`'s `value` read components;
    // `text` and the `name` of a `score` read plain strings.
    let body = "const Q = \"q\"\nfn f() {\n  tellraw @a {\"text\":\"a\",\"extra\":[\"x ${n}\"]}\n  tellraw @a {\"text\":\"\",\"hover_event\":{\"action\":\"show_text\",\"value\":\"x ${n}\"}}\n  tellraw @a {\"text\":\"x ${Q}\"}\n  for b in @e[Boss] { tellraw @a {\"score\":{\"name\":\"${b}\",\"objective\":\"hp\"}} }\n}\n";
    insta::assert_snapshot!(function(&format!("score n: int\n{body}"), "f").join("\n"), @r##"
    tellraw @a {"text":"a","extra":[["x ",{"score":{"name":"#n","objective":"t.seam"}}]]}
    tellraw @a {"text":"","hover_event":{"action":"show_text","value":["x ",{"score":{"name":"#n","objective":"t.seam"}}]}}
    tellraw @a {"text":"x q"}
    execute as @e[type=zombie,tag=t.Boss] run tellraw @a {"score":{"name":"@s","objective":"hp"}}
    "##);
}

#[test]
fn a_string_constant_with_a_space_is_a_component_in_component_position() {
    // #129: the checker reads it quoted there, as the lowering writes it.
    let body =
        "const S = \"hello world\"\nfn f() {\n  tellraw @a ${S}\n  tellraw @a [\"\",${S}]\n}\n";
    insta::assert_snapshot!(function(body, "f").join("\n"), @r#"
    tellraw @a {"text":"hello world"}
    tellraw @a ["",{"text":"hello world"}]
    "#);
}

#[test]
fn a_const_for_folds_each_copy_into_selectors_splices_and_scores() {
    insta::assert_snapshot!(function(
        "score n: int\nfn f() at {\n  const for i in 0..3 {\n    if exists(@e[x = i * 16, y = 64, z = i - 5, distance <= 1]) { n += i }\n  }\n}\n",
        "f"
    ).join("\n"), @"
    execute if entity @e[x=0,y=64,z=-5,distance=..1,limit=1] run scoreboard players add #n t.seam 0
    execute if entity @e[x=16,y=64,z=-4,distance=..1,limit=1] run scoreboard players add #n t.seam 1
    execute if entity @e[x=32,y=64,z=-3,distance=..1,limit=1] run scoreboard players add #n t.seam 2
    ");
    // A string splice of a copy's constant stays a string, not a component.
    insta::assert_snapshot!(function(
        "fn f() {\n  const for i in 0..2 {\n    tellraw @a \"i=${i * 2}\"\n  }\n}\n",
        "f"
    ).join("\n"), @r#"
    tellraw @a "i=0"
    tellraw @a "i=2"
    "#);
    // A local `const` per copy, and a `score` that folds per copy.
    insta::assert_snapshot!(function(
        "score n: int\nfn f() {\n  const for i in 1..3 {\n    const k = i * i\n    score s = k + 1\n    n += s\n  }\n}\n",
        "f"
    ).join("\n"), @"
    scoreboard players set #f.s t.seam 2
    scoreboard players operation #n t.seam += #f.s t.seam
    scoreboard players set #f.s t.seam 5
    scoreboard players operation #n t.seam += #f.s t.seam
    ");
}

#[test]
fn a_const_if_lowers_one_branch() {
    // Chosen once by the checker: no test at run time.
    insta::assert_snapshot!(function(
        "const MODE = \"fast\"\nscore n: int\nfn f() {\n  const if MODE == \"fast\" { n = 1 } else if MODE == \"slow\" { n = 2 } else { n = 3 }\n}\n",
        "f"
    ).join("\n"), @"scoreboard players set #n t.seam 1");
    // Chosen per copy.
    insta::assert_snapshot!(function(
        "score n: int\nfn f() {\n  const for i in 0..4 {\n    const if i % 2 == 0 { n += i } else { n -= 1 }\n  }\n}\n",
        "f"
    ).join("\n"), @"
    scoreboard players add #n t.seam 0
    scoreboard players remove #n t.seam 1
    scoreboard players add #n t.seam 2
    scoreboard players remove #n t.seam 1
    ");
}

#[test]
fn a_copy_that_fails_is_reported_once_with_its_copy() {
    let source = format!(
        "{HEADER}fn f() {{\n  const for i in 0..5 {{\n    const k = 10 / (i - 3)\n  }}\n}}\n"
    );
    let file = SourceFile::new("t.seam", source);
    let module = parse(&file).unwrap();
    let checked = check(&module).unwrap();
    let errors = lower(&module, &checked, Profile::Release).unwrap_err();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].message, "division by zero in a constant");
    assert_eq!(errors[0].notes, ["in the copy where `i = 3`"]);
    // A line that the copy's constant makes invalid: a negative count.
    let errors = lowering_errors(
        "fn f() at {\n  const for i in 0..2 {\n    particle minecraft:flame ~ ~ ~ 0 0 0 0 ${i - 1}\n  }\n}\n",
    );
    assert_eq!(errors, ["`-1` is below the minimum 0 of <count>"]);
    // Nested loops count together, as the copies are made: 65 x 64 is
    // over, and the error names no copy.
    let errors = lowering_diagnostics(
        "score n: int\nfn f() {\n  const for i in 0..65 {\n    const for j in 0..64 {\n      n += 1\n    }\n  }\n}\n",
    );
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(
        errors[0].message,
        "this `const for` makes more than 4096 copies of its body, counting the copies of the loops around it"
    );
    assert!(errors[0].notes.is_empty(), "{:?}", errors[0].notes);
    // A triangle of 0 + 1 + ... + 90 = 4095 copies is within the limit.
    assert_eq!(
        lowering_errors(
            "score n: int\nfn f() {\n  const for i in 0..91 {\n    const for j in 0..i {\n      n += 1\n    }\n  }\n}\n"
        ),
        Vec::<String>::new()
    );
}

/// The diagnostics of the lowering for `HEADER` plus `body`.
fn lowering_diagnostics(body: &str) -> Vec<seam::diag::Diagnostic> {
    let source = format!("{HEADER}{body}");
    let file = SourceFile::new("t.seam", source);
    let module = parse(&file).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let checked = check(&module).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    match lower(&module, &checked, Profile::Release) {
        Ok(_) => Vec::new(),
        Err(diagnostics) => diagnostics,
    }
}

/// The one diagnostic of the lowering, as `message | notes`.
fn one_error(body: &str) -> String {
    let errors = lowering_diagnostics(body);
    assert_eq!(errors.len(), 1, "{errors:?}");
    format!("{} | {}", errors[0].message, errors[0].notes.join("; "))
}

#[test]
fn a_constant_that_fails_in_a_copy_is_an_error_of_the_copy() {
    // A splice, a run-time value and a selector bound of constants that
    // have no value in one copy: one error each, never a run-time value.
    assert_eq!(
        one_error(
            "fn f() at {\n  const for i in 0..2 {\n    particle minecraft:flame ~${10 / i} ~ ~ 0 0 0 0 1\n  }\n}\n"
        ),
        "division by zero in a constant | in the copy where `i = 0`"
    );
    assert_eq!(
        one_error("fn f() {\n  const for i in 0..2 {\n    say v ${2147483647 + i}\n  }\n}\n"),
        "this constant overflows `int` | in the copy where `i = 1`"
    );
    assert_eq!(
        one_error(
            "fn f() {\n  const for i in 0..2 {\n    nbt w: float = sqrt(float(i) - 1.0)\n  }\n}\n"
        ),
        "this constant `float` is not finite | in the copy where `i = 0`"
    );
    assert_eq!(
        one_error(
            "score n: int\nfn f() {\n  const for i in 0..4 {\n    if exists(@a[x = i * 1000000000]) { n += 1 }\n  }\n}\n"
        ),
        "this constant overflows `int` | in the copy where `i = 3`"
    );
    // The rest of the copy is not lowered: no second error for `x`.
    assert_eq!(
        one_error(
            "score n: int\nfn f() {\n  const for i in 0..3 {\n    const x = 10 / (i - 1)\n    n += x\n  }\n}\n"
        ),
        "division by zero in a constant | in the copy where `i = 1`"
    );
}

#[test]
fn every_spliced_line_of_a_copy_is_read_again() {
    // `result of` and `return result of` as well as a statement.
    assert_eq!(
        one_error(
            "fn f() as Boss {\n  const for i in 0..2 {\n    score q = result of effect give @s minecraft:speed ${i} 1\n    hp += q\n  }\n}\n"
        ),
        "`0` is below the minimum 1 of <seconds> | the line reads `effect give @s minecraft:speed 0 1`; in the copy where `i = 0`"
    );
    assert_eq!(
        one_error(
            "fn f() -> int {\n  const for i in 0..2 {\n    const if i == 0 { return result of effect give @a minecraft:speed ${i} 1 }\n  }\n  return 0\n}\n"
        ),
        "`0` is below the minimum 1 of <seconds> | the line reads `effect give @a minecraft:speed 0 1`; in the copy where `i = 0`"
    );
    // A `dyn` splice on the line: its argument is read by shape, the
    // copy's constant in full.
    assert_eq!(
        one_error(
            "fn f() as Boss at {\n  const for i in 0..2 {\n    effect give @s minecraft:speed ${i} dyn ${hp}\n  }\n}\n"
        ),
        "`0` is below the minimum 1 of <seconds> | the line reads `effect give @s minecraft:speed 0 $(a1)`; in the copy where `i = 0`"
    );
    insta::assert_snapshot!(function(
        "fn f() as Boss at {\n  const for i in 1..3 {\n    effect give @s minecraft:speed ${i} dyn ${hp}\n  }\n}\n",
        "f.m1"
    ).join("\n"), @"$effect give @s minecraft:speed 2 $(a1)");
    // An entity record's macro line.
    insta::assert_snapshot!(function(
        "entity Mage : minecraft:zombie {\n  nbt f: float\n  fn show() {\n    const for i in 0..2 {\n      data modify ${f} set value ${i}.5f\n    }\n  }\n}\n",
        "mage/show.m1"
    ).join("\n"), @"$data modify storage t:seam/e/$(id0) f set value 1.5f");
}

#[test]
fn constants_fold_alike_inside_and_outside_a_copy() {
    // A `float` splice of constants outside a `const for` is its value.
    insta::assert_snapshot!(function(
        "const PI = 3.1415927\nconst R = 2.0\nfn f() at {\n  particle minecraft:flame ~${PI / 2.0} ~${-R} ~${sin(R)} 0 0 0 0 1\n  say ${R * 0.5}\n  tellraw @a \"r=${R * 0.5}\"\n}\n",
        "f"
    ).join("\n"), @r#"
    particle minecraft:flame ~1.5707964 ~-2.0 ~0.9093276 0 0 0 0 1
    say 1.0
    tellraw @a "r=1.0"
    "#);
    // The same `float` constant is written alike.
    insta::assert_snapshot!(function(
        "const L = 1.0000001788139343261718749\nnbt g: float\nfn f() {\n  g = L\n  const for i in 0..1 { g = L }\n}\n",
        "f"
    ).join("\n"), @"
    data modify storage t:seam g.g set value 1.0000001788139343f
    data modify storage t:seam g.g set value 1.0000001788139343f
    ");
    // `limit` from a constant, per copy and global.
    insta::assert_snapshot!(function(
        "const Z = 2\nscore n: int\nfn f() {\n  n = count(@e[Boss, limit = Z])\n  const for i in 1..3 {\n    n += count(@e[Boss, limit = i])\n  }\n}\n",
        "f"
    ).join("\n"), @"
    execute store result score #f.$t0 t.seam if entity @e[type=zombie,tag=t.Boss,limit=2]
    scoreboard players operation #n t.seam = #f.$t0 t.seam
    execute store result score #f.$t1 t.seam if entity @e[type=zombie,tag=t.Boss,limit=1]
    scoreboard players operation #n t.seam += #f.$t1 t.seam
    execute store result score #f.$t2 t.seam if entity @e[type=zombie,tag=t.Boss,limit=2]
    scoreboard players operation #n t.seam += #f.$t2 t.seam
    ");
    assert_eq!(
        one_error(
            "score n: int\nfn f() {\n  const for i in 0..2 {\n    n += count(@e[Boss, limit = i])\n  }\n}\n"
        ),
        "`limit` is at least 1 | in the copy where `i = 0`"
    );
}

#[test]
fn a_score_local_of_an_unrolled_body_after_an_await_lives_per_entity() {
    insta::assert_snapshot!(function(
        "entity Mage : minecraft:zombie {\n  async fn cast() {\n    await 1t\n    const for i in 0..2 {\n      score s = i + 1\n      tellraw @a [\"\", ${s}]\n    }\n  }\n}\n",
        "mage/cast.s1"
    ).join("\n"), @r#"
    scoreboard players set @s t.co.mage.cast.s 1
    tellraw @a ["", {"score":{"name":"@s","objective":"t.co.mage.cast.s"}}]
    scoreboard players set @s t.co.mage.cast.s 2
    tellraw @a ["", {"score":{"name":"@s","objective":"t.co.mage.cast.s"}}]
    tag @s remove t.co.mage.cast
    "#);
}

#[test]
fn a_selector_argument_folds_built_ins_outside_a_const_for() {
    insta::assert_snapshot!(function(
        "const R = 2.0\nscore n: int\nfn f() at {\n  n = count(@e[x = R * 2.0, y = 0, z = 0, distance <= sqrt(R) * 1.5])\n}\n",
        "f"
    ).join("\n"), @"
    execute store result score #f.$t0 t.seam if entity @e[x=4,y=0,z=0,distance=..2.1213202476501465]
    scoreboard players operation #n t.seam = #f.$t0 t.seam
    ");
}

#[test]
fn constant_parts_of_a_run_time_float_fold_in_a_copy() {
    // `10.0 / float(i)` is a constant of the copy inside a run-time
    // expression: folded, and at `i = 0` the copy's error.
    insta::assert_snapshot!(function(
        "nbt g: float
nbt w: float
fn f() {
  const for i in 1..3 {
    w = g * (10.0 / float(i))
  }
}
",
        "f"
    ).join("
"), @r#"
    data modify storage t:seam g.w set compute default float {type:"minecraft:mul",inputs:[{type:"minecraft:storage",storage:"t:seam",path:"g.g"},10.0]}
    data modify storage t:seam g.w set compute default float {type:"minecraft:mul",inputs:[{type:"minecraft:storage",storage:"t:seam",path:"g.g"},5.0]}
    "#);
    assert_eq!(
        one_error(
            "nbt g: float
nbt w: float
fn f() {
  const for i in 0..2 {
    w = g * (10.0 / float(i))
  }
}
"
        ),
        "this constant `float` is not finite | in the copy where `i = 0`"
    );
    assert_eq!(
        one_error(
            "nbt g: float
score n: int
fn f() {
  const for i in 0..2 {
    if g > sqrt(float(i) - 1.0) { n += 1 }
  }
}
"
        ),
        "this constant `float` is not finite | in the copy where `i = 0`"
    );
    // A literal beyond the `f32` range in a copy.
    assert_eq!(
        one_error(
            "nbt g: float
fn f() {
  const for i in 0..1 {
    g = 999999999999999999999999999999999999999999.0
  }
}
"
        ),
        "this `float` literal is outside the `f32` range | in the copy where `i = 0`"
    );
}

#[test]
fn a_string_constant_in_quoted_text_is_escaped() {
    insta::assert_snapshot!(function(
        "const Q = \"say \\\"hi\\\"\"
fn f() {
  tellraw @a \"msg: ${Q}\"
}
",
        "f"
    ).join("
"), @r#"tellraw @a "msg: say \"hi\"""#);
}

#[test]
fn an_extern_call_runs_the_other_packs_function() {
    let externs = "extern fn ns:other() at this cost <= 12\nextern fn #bs.math:sin() cost <= 18\nextern fn other:compute() -> int\n";
    insta::assert_snapshot!(
        function(
            &format!("{externs}fn f() as Boss at this {{\n#bs.math:sin()\nns:other()\nscore r = other:compute()\nr += other:compute() * 2\n}}\n"),
            "f"
        )
        .join("\n"),
        @"
    function #bs.math:sin
    function ns:other
    scoreboard players set #f.r t.seam 0
    execute store result score #f.r t.seam run function other:compute
    scoreboard players set #f.$t0 t.seam 0
    execute store result score #f.$t0 t.seam run function other:compute
    scoreboard players operation #f.$t0 t.seam *= #$c2 t.seam
    scoreboard players operation #f.r t.seam += #f.$t0 t.seam
    "
    );
}

#[test]
fn a_declared_extern_cost_counts_its_bound() {
    // Issue #35: one plus the declared bound, marked.
    let externs = "extern fn ns:other() at this cost <= 12\nextern fn ns:free()\n";
    assert_eq!(
        cost_of(
            &format!("{externs}fn f() as Boss at this cost <= 20 {{ ns:other() }}\n"),
            "f"
        ),
        "14 (declared: ns:other)"
    );
    assert_eq!(
        cost_of(&format!("{externs}fn g() {{ ns:free() }}\n"), "g"),
        "2 + ?"
    );
    assert!(
        lowering_errors(&format!(
            "{externs}fn f() as Boss at this cost <= 20 {{ ns:other() }}\n"
        ))
        .is_empty()
    );
    assert_eq!(
        lowering_errors(&format!(
            "{externs}fn f() as Boss at this cost <= 13 {{ ns:other() }}\n"
        )),
        ["`f` costs up to 14 commands per chain, more than its budget of 13"]
    );
    // Without a bound the budget names the call.
    assert_eq!(
        lowering_errors(&format!(
            "{externs}fn g() cost <= 50 {{ score x = 1\n if x > 0 {{ ns:free() }} }}\n"
        )),
        ["the cost of `g` is unknown: `ns:free` is declared without `cost <= N`"]
    );
}

#[test]
fn an_extern_result_reaches_a_field_or_a_global_after_the_call() {
    // The other pack may read the place: it is written after the call, from
    // a register zeroed before it; a local is that register itself.
    let header =
        "score acc: int in \"$acc xl.io\"\nscore g: int\nextern fn xl:inc() -> int cost <= 2\n";
    insta::assert_snapshot!(
        function(
            &format!("{header}fn f() {{\n acc = xl:inc()\n g = xl:inc()\n score r = xl:inc()\n acc = xl:inc() * xl:inc()\n acc = 1 + xl:inc()\n}}\n"),
            "f"
        )
        .join("\n"),
        @"
    scoreboard players set #f.$t0 t.seam 0
    execute store result score #f.$t0 t.seam run function xl:inc
    scoreboard players operation $acc xl.io = #f.$t0 t.seam
    scoreboard players set #f.$t1 t.seam 0
    execute store result score #f.$t1 t.seam run function xl:inc
    scoreboard players operation #g t.seam = #f.$t1 t.seam
    scoreboard players set #f.r t.seam 0
    execute store result score #f.r t.seam run function xl:inc
    scoreboard players set #f.$t2 t.seam 0
    execute store result score #f.$t2 t.seam run function xl:inc
    scoreboard players set #f.$t3 t.seam 0
    execute store result score #f.$t3 t.seam run function xl:inc
    scoreboard players operation #f.$t2 t.seam *= #f.$t3 t.seam
    scoreboard players operation $acc xl.io = #f.$t2 t.seam
    scoreboard players set #f.$t4 t.seam 1
    scoreboard players set #f.$t5 t.seam 0
    execute store result score #f.$t5 t.seam run function xl:inc
    scoreboard players operation #f.$t4 t.seam += #f.$t5 t.seam
    scoreboard players operation $acc xl.io = #f.$t4 t.seam
    "
    );
}

#[test]
fn the_tick_report_names_declared_bounds_once_at_the_end() {
    let body = "extern fn o:x() cost <= 5\nextern fn o:z() cost <= 7\ntick { o:x() }\nevery 20t { o:z() }\n";
    let source = format!("{HEADER}{body}");
    let file = SourceFile::new("t.seam", source);
    let module = parse(&file).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let checked = check(&module).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let program = lower(&module, &checked, Profile::Release)
        .unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    insta::assert_snapshot!(seam::tick::tick_report(&program), @"
    per tick
      tick              7 (declared: o:x)
      boss/phase2.wake  5 + 4*|@e[type=zombie,tag=t.Boss,tag=t.co.boss.phase2]|   (coroutine, when a wake is due)
      boss/phase2.poll  5 + 4*|@e[type=zombie,tag=t.Boss,tag=t.co.boss.phase2]|   (coroutine, while one waits on a condition)
      every/0 (20t)     10 / 20 (declared: o:z)
      total             17 + 8*|@e[type=zombie,tag=t.Boss,tag=t.co.boss.phase2]| + 10 / 20 (declared: o:x, o:z)
      scans per tick    2 + ? + (0 + ?) / 20
      chain limit       65536 (the default)
    ");
}

#[test]
fn a_budget_names_an_extern_in_a_splice() {
    let externs = "extern fn o:u() -> int\n";
    assert_eq!(
        lowering_errors(&format!(
            "{externs}fn f() cost <= 50 {{ say ${{o:u()}} }}\n"
        )),
        ["the cost of `f` is unknown: `o:u` is declared without `cost <= N`"]
    );
    assert_eq!(
        lowering_errors(&format!(
            "{externs}fn f() cost <= 50 {{ score r = result of scoreboard players add ${{o:u()}} 1 }}\n"
        )),
        ["the cost of `f` is unknown: `o:u` is declared without `cost <= N`"]
    );
}

#[test]
fn bound_fields_and_globals_use_their_physical_names() {
    let header = "score sin_x: int in \"$sin.x bs.in\"\nscore sin: int in \"bs.out\"\nentity Mob : minecraft:husk {\n  score hp: int in \"mob_hp\" = 500\n  tag angry in \"mob.angry\"\n  fn hurt() {\n    hp -= 5\n    hp = 10 - hp\n    angry = hp < 50\n    tellraw @a [\"HP: ${hp}\"]\n  }\n}\n";
    insta::assert_snapshot!(function(header, "mob/hurt").join("\n"), @r#"
    scoreboard players remove @s mob_hp 5
    execute store result score @s mob_hp run compute default integer {type:"minecraft:sub",left:10,right:{type:"minecraft:score",target:"this",score:"mob_hp"}}
    execute store success score #mob.hurt.$t0 t.seam if score @s mob_hp matches ..49
    execute if score #mob.hurt.$t0 t.seam matches 1 run tag @s add mob.angry
    execute if score #mob.hurt.$t0 t.seam matches 0 run tag @s remove mob.angry
    tellraw @a [["HP: ",{"score":{"name":"@s","objective":"mob_hp"}}]]
    "#);
    insta::assert_snapshot!(
        function(
            &format!("{header}fn f() {{\n sin_x = 90000\n score r = sin + 1\n for m in @e[Mob, hp < 5, angry] {{ m.hurt() }}\n for m in @e[Mob, !angry] {{ m.hp += 1 }}\n}}\n"),
            "f"
        )
        .join("\n"),
        @r##"
    scoreboard players set $sin.x bs.in 90000
    execute store result score #f.r t.seam run compute default integer {type:"minecraft:add",inputs:[{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#sin"},score:"bs.out"},1]}
    execute as @e[type=husk,tag=t.Mob,tag=mob.angry,scores={mob_hp=..4}] run function t:mob/hurt
    execute as @e[type=husk,tag=t.Mob,tag=!mob.angry] run scoreboard players add @s mob_hp 1
    "##
    );
    insta::assert_snapshot!(function(header, "mob/new").join("\n"), @"
    tag @s add t.Mob
    scoreboard players set @s mob_hp 500
    ");
    insta::assert_snapshot!(without_build(function(header, "load")).join("\n"), @"
    scoreboard objectives add bs.in dummy
    scoreboard objectives add bs.out dummy
    scoreboard objectives add hp dummy
    scoreboard objectives add mob_hp dummy
    scoreboard objectives add t.co.boss.phase2.pc dummy
    scoreboard objectives add t.co.boss.phase2.wake dummy
    scoreboard objectives add t.seam dummy
    execute unless score $sin.x bs.in = $sin.x bs.in run scoreboard players set $sin.x bs.in 0
    execute unless score #sin bs.out = #sin bs.out run scoreboard players set #sin bs.out 0
    ");
}

#[test]
fn a_guard_and_a_change_handler_use_the_bound_objective() {
    let header = "entity Mob : minecraft:husk {\n  score hp: int in \"mob_hp\" = 500\n  tag angry in \"mob.angry\"\n  fn hurt() when hp > 0 && !angry { hp -= 1 }\n  on change hp { if hp < old(hp) { say hurt } }\n}\nfn f() { for m in @e[Mob] { m.hurt() } }\n";
    insta::assert_snapshot!(function(header, "mob/hurt").join("\n"), @"
    execute unless entity @s[tag=!mob.angry,scores={mob_hp=1..}] run return 0
    scoreboard players remove @s mob_hp 1
    ");
    insta::assert_snapshot!(function(header, "f").join("\n"), @"execute as @e[type=husk,tag=t.Mob,tag=!mob.angry,scores={mob_hp=1..}] run function t:mob/hurt");
    insta::assert_snapshot!(function(header, "tick").join("\n"), @"execute as @e[type=husk,tag=t.Mob,scores={mob_hp=-2147483648..}] unless score @s mob_hp = @s t.prev.mob_hp at @s run function t:mob/change_hp_0");
    let handler = function(header, "mob/change_hp_0");
    insta::assert_snapshot!(handler.join("\n"), @"
    scoreboard players operation #$old.mob_hp t.seam = @s t.prev.mob_hp
    scoreboard players operation @s t.prev.mob_hp = @s mob_hp
    execute if score @s mob_hp < #$old.mob_hp t.seam run say hurt
    ");
}

#[test]
fn a_call_is_lowered_once_and_reads_its_destination_before_the_assignment() {
    // An `int` into an `nbt` place runs the call once; a call of a
    // function of this program may read a global as the extern may, so the
    // global is written after it; `result of function` zeroes a register.
    let header = "score g: int\nscore acc: int in \"$acc xl.io\"\nnbt store_n: int = 0\nextern fn xl:inc() -> int cost <= 2\nfn h() -> int { return 4 }\nfn h2() -> int { return xl:inc() }\n";
    insta::assert_snapshot!(
        function(
            &format!("{header}fn f() {{\n store_n = xl:inc()\n g = h() - g\n acc = 1 + h2()\n acc = result of function xl:inc\n}}\n"),
            "f"
        )
        .join("\n"),
        @"
    scoreboard players set #f.$t0 t.seam 0
    execute store result score #f.$t0 t.seam run function xl:inc
    execute store result storage t:seam g.store_n int 1 run scoreboard players get #f.$t0 t.seam
    execute store result score #f.$t1 t.seam run function t:h
    scoreboard players operation #f.$t1 t.seam -= #g t.seam
    scoreboard players operation #g t.seam = #f.$t1 t.seam
    scoreboard players set #f.$t2 t.seam 1
    execute store result score #f.$t3 t.seam run function t:h2
    scoreboard players operation #f.$t2 t.seam += #f.$t3 t.seam
    scoreboard players operation $acc xl.io = #f.$t2 t.seam
    scoreboard players set #f.$t4 t.seam 0
    execute store result score #f.$t4 t.seam run function xl:inc
    scoreboard players operation $acc xl.io = #f.$t4 t.seam
    "
    );
}

#[test]
fn a_coroutine_local_on_the_instance_is_read_before_it_is_written() {
    // `k` lives on the instance across the `await`: a call on the right
    // must not see it overwritten, and `k - k` must not be what is stored.
    let body = "extern fn xl:inc() -> int cost <= 2\nentity Mob : minecraft:husk {\n  score hp: int\n  fn m() -> int { return hp + 1 }\n  async fn run() {\n    score k = 3\n    await 1t\n    k = m() - k\n    k = xl:inc() - k\n    await 1t\n    hp = k\n  }\n}\n";
    insta::assert_snapshot!(function(body, "mob/run.s1").join("\n"), @"
    execute store result score #mob.run.$t0 t.seam run function t:mob/m
    scoreboard players operation #mob.run.$t0 t.seam -= @s t.co.mob.run.k
    scoreboard players operation @s t.co.mob.run.k = #mob.run.$t0 t.seam
    scoreboard players set #mob.run.$t1 t.seam 0
    execute store result score #mob.run.$t1 t.seam run function xl:inc
    scoreboard players operation #mob.run.$t1 t.seam -= @s t.co.mob.run.k
    scoreboard players operation @s t.co.mob.run.k = #mob.run.$t1 t.seam
    scoreboard players set @s t.co.mob.run.pc 2
    execute store result score @s t.co.mob.run.wake run time query gametime
    scoreboard players add @s t.co.mob.run.wake 1
    schedule function t:mob/run.wake 1t append
    ");
}
