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

#[test]
fn arithmetic_is_destination_driven() {
    assert_eq!(
        function("fn f() as Boss { hp = hp - 3 }\n", "f"),
        ["scoreboard players remove @s hp 3"]
    );
    assert_eq!(
        function("fn f() as Boss { hp = max(hp - 3, 0) }\n", "f"),
        [
            r##"execute store result score @s hp run compute default integer {type:"minecraft:max",inputs:[{type:"minecraft:sub",left:{type:"minecraft:score",target:"this",score:"hp"},right:3},0]}"##
        ]
    );
    assert_eq!(
        function("fn f() as Boss { score x = 2; hp = x * hp }\n", "f"),
        [
            "scoreboard players set #f.x t.seam 2",
            r##"execute store result score @s hp run compute default integer {type:"minecraft:mul",inputs:[{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#f.x"},score:"t.seam"},{type:"minecraft:score",target:"this",score:"hp"}]}"##,
        ]
    );
    assert_eq!(
        function("score g: int\nfn f() { g = g * 7 }\n", "f"),
        ["scoreboard players operation #g t.seam *= #$c7 t.seam"]
    );
    assert_eq!(
        function("score g: int\nfn f() { g = g * 7 }\n", "load"),
        [
            "scoreboard objectives add hp dummy",
            "scoreboard objectives add t.co.boss.phase2.pc dummy",
            "scoreboard objectives add t.co.boss.phase2.wake dummy",
            "scoreboard objectives add t.seam dummy",
            "scoreboard players set #$c7 t.seam 7",
            "execute unless score #g t.seam = #g t.seam run scoreboard players set #g t.seam 0",
        ]
    );
}

#[test]
fn conditions_fold_into_execute() {
    assert_eq!(
        function(
            "fn f() as Boss { if hp < 100 && !enraged { enraged = true } }\n",
            "f"
        ),
        [
            "execute if score @s hp matches ..99 unless entity @s[tag=enraged] run tag @s add enraged"
        ]
    );
    assert_eq!(
        function("fn f() as Boss { if hp < 1 || hp > 9 { kill @s } }\n", "f"),
        [
            "scoreboard players set #f.$t0 t.seam 0",
            "execute if score @s hp matches ..0 run scoreboard players set #f.$t0 t.seam 1",
            "execute if score @s hp matches 10.. run scoreboard players set #f.$t0 t.seam 1",
            "execute if score #f.$t0 t.seam matches 1 run kill @s",
        ]
    );
    assert_eq!(
        function(
            "fn f() as Boss { if hp < 5 { hp = 5 } else { hp = 1 } }\n",
            "f"
        ),
        [
            "execute store success score #f.$t0 t.seam if score @s hp matches ..4",
            "execute if score #f.$t0 t.seam matches 1 run scoreboard players set @s hp 5",
            "execute if score #f.$t0 t.seam matches 0 run scoreboard players set @s hp 1",
        ]
    );
}

#[test]
fn forks_inline_one_command_and_hoist_constant_arguments() {
    assert_eq!(
        function(
            "fn f() at { for b in @e[Boss, distance <= 4] { b.hit(2) } }\n",
            "f"
        ),
        [
            "scoreboard players set #boss.hit.dmg t.seam 2",
            "execute as @e[type=zombie,tag=t.Boss,distance=..4] run function t:boss/hit"
        ]
    );
    assert_eq!(
        function(
            "fn f() { for b in @e[Boss] at b { b.hp = 1; kill @s } }\n",
            "f"
        ),
        ["execute as @e[type=zombie,tag=t.Boss] at @s run function t:f.0"]
    );
    assert_eq!(
        function(
            "fn f() { for b in @e[Boss] at b { b.hp = 1; kill @s } }\n",
            "f.0"
        ),
        ["scoreboard players set @s hp 1", "kill @s"]
    );
}

#[test]
fn if_let_uses_a_flag_when_there_is_an_else() {
    assert_eq!(
        function(
            "fn f() as Boss { if let a = this.attacker { kill @s } }\n",
            "f"
        ),
        ["execute on attacker run kill @s"]
    );
    assert_eq!(
        function(
            "fn f() as Boss { if let a = this.attacker { kill @s } else { hp = 0 } }\n",
            "f"
        ),
        [
            "scoreboard players set #f.$t0 t.seam 0",
            "execute on attacker run function t:f.0",
            "execute if score #f.$t0 t.seam matches 0 run scoreboard players set @s hp 0",
        ]
    );
    assert_eq!(
        function(
            "fn f() as Boss { if let a = this.attacker { kill @s } else { hp = 0 } }\n",
            "f.0"
        ),
        ["scoreboard players set #f.$t0 t.seam 1", "kill @s"]
    );
}

#[test]
fn loops_become_recursive_functions() {
    assert_eq!(
        function(
            "fn f() { score n = 0\n for i in 0..3 { n = n + i } }\n",
            "f"
        ),
        [
            "scoreboard players set #f.n t.seam 0",
            "scoreboard players set #f.i t.seam 0",
            "execute if score #f.i t.seam matches ..2 run function t:f.0",
        ]
    );
    assert_eq!(
        function(
            "fn f() { score n = 0\n for i in 0..3 { n = n + i } }\n",
            "f.0"
        ),
        [
            "scoreboard players operation #f.n t.seam += #f.i t.seam",
            "scoreboard players add #f.i t.seam 1",
            "execute if score #f.i t.seam matches ..2 run function t:f.0",
        ]
    );
    assert_eq!(
        function("fn f() { score n = 5\n while n > 0 { n = n - 1 } }\n", "f"),
        [
            "scoreboard players set #f.n t.seam 5",
            "execute if score #f.n t.seam matches 1.. run function t:f.0"
        ]
    );
}

#[test]
fn summon_calls_the_constructor_then_the_body() {
    assert_eq!(
        function("fn f() at { summon Boss }\n", "f"),
        ["execute summon zombie run function t:boss/new"]
    );
    assert_eq!(
        function("fn f() at { summon Boss }\n", "boss/new"),
        ["tag @s add t.Boss", "scoreboard players set @s hp 100"]
    );
    assert_eq!(
        function(
            "fn f() at { summon Boss { hp = 7; enraged = true } }\n",
            "f"
        ),
        ["execute summon zombie run function t:f.0"]
    );
    assert_eq!(
        function(
            "fn f() at { summon Boss { hp = 7; enraged = true } }\n",
            "f.0"
        ),
        [
            "function t:boss/new",
            "scoreboard players set @s hp 7",
            "tag @s add enraged"
        ]
    );
}

#[test]
fn coroutines_become_state_machines() {
    let body = "entity Elite : Boss {\n  async fn rage() {\n    hp = 1\n    await 20t\n    hp = 2\n    await until hp == 0\n    kill @s\n  }\n}\nfn f() as Elite { start rage(); cancel rage() }\n";
    assert_eq!(
        function(body, "f"),
        ["function t:elite/rage", "tag @s remove t.co.elite.rage"]
    );
    assert_eq!(
        function(body, "elite/rage"),
        [
            "tag @s add t.co.elite.rage",
            "scoreboard players set @s hp 1",
            "scoreboard players set @s t.co.elite.rage.pc 1",
            "execute store result score @s t.co.elite.rage.wake run time query gametime",
            "scoreboard players add @s t.co.elite.rage.wake 20",
            "schedule function t:elite/rage.wake 20t append",
        ]
    );
    assert_eq!(
        function(body, "elite/rage.wake"),
        [
            "execute store result score #$now t.seam run time query gametime",
            "execute as @e[type=zombie,tag=t.Elite,tag=t.co.elite.rage] at @s if score @s t.co.elite.rage.wake <= #$now t.seam run function t:elite/rage.resume"
        ]
    );
    assert_eq!(
        function(body, "elite/rage.resume"),
        [
            "execute if score @s t.co.elite.rage.pc matches 1 run return run function t:elite/rage.s1",
            "execute if score @s t.co.elite.rage.pc matches 2 run return run function t:elite/rage.s2",
        ]
    );
    assert_eq!(
        function(body, "elite/rage.s1"),
        [
            "scoreboard players set @s hp 2",
            "scoreboard players set @s t.co.elite.rage.pc 2",
            "execute store result score @s t.co.elite.rage.wake run time query gametime",
            "scoreboard players add @s t.co.elite.rage.wake 1",
            "schedule function t:elite/rage.poll 1t replace",
        ]
    );
    assert_eq!(
        function(body, "elite/rage.s2"),
        [
            "execute unless score @s hp matches 0 run return run function t:elite/rage.s2_wait",
            "kill @s",
            "tag @s remove t.co.elite.rage"
        ]
    );
    assert_eq!(
        function(body, "elite/rage.s2_wait"),
        [
            "execute store result score @s t.co.elite.rage.wake run time query gametime",
            "scoreboard players add @s t.co.elite.rage.wake 1",
            "schedule function t:elite/rage.poll 1t replace",
        ]
    );
}

#[test]
fn command_results_and_splices() {
    assert_eq!(
        function(
            "const N = 3\nfn f() { score t = result of time query gametime\n say ${N} }\n",
            "f"
        ),
        [
            "execute store result score #f.t t.seam run time query gametime",
            "say 3"
        ]
    );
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
    assert_eq!(
        debug(elite, "_dbg/elite.hurt.requires"),
        [
            r##"tellraw @a ["",{"color":"red","text":"[seam] "},{"text":"elite/hurt: requires dmg > 0 failed"},{"text":": dmg = "},{"score":{"name":"#elite.hurt.dmg","objective":"t.seam"}}]"##,
            "return fail",
        ]
    );
    assert_eq!(
        debug(elite, "_dbg/elite.hurt.ensures"),
        [
            r##"tellraw @a ["",{"color":"red","text":"[seam] "},{"text":"elite/hurt: ensures hp == old(hp) - dmg || hp == 0 failed"},{"text":": hp = "},{"score":{"name":"@s","objective":"hp"}},{"text":", old(hp) = "},{"score":{"name":"#elite.hurt.$old.hp","objective":"t.seam"}},{"text":", dmg = "},{"score":{"name":"#elite.hurt.dmg","objective":"t.seam"}}]"##,
            "return fail",
        ]
    );
    assert_eq!(
        debug(elite, "_dbg/elite.invariant"),
        [
            r##"tellraw @a ["",{"color":"red","text":"[seam] "},{"text":"Elite: invariant hp >= 0 failed"},{"text":": hp = "},{"score":{"name":"@s","objective":"hp"}}]"##,
            "return fail",
        ]
    );
}

#[test]
fn entry_checks_keep_the_body_in_place() {
    let source = "fn f() at assume count(@e[Boss]) <= 8 { say hi }\n";
    assert_eq!(function(source, "f"), ["say hi"]);
    assert_eq!(
        debug(source, "f"),
        [
            "execute store result score #f.$t0 t.seam if entity @e[type=zombie,tag=t.Boss]",
            "execute unless score #f.$t0 t.seam matches ..8 run function t:_dbg/f.assume",
            "say hi",
        ]
    );
    assert_eq!(
        debug(source, "_dbg/f.assume"),
        [
            "execute store result score #_dbg.f.assume.$t0 t.seam if entity @e[type=zombie,tag=t.Boss]",
            r##"tellraw @a ["",{"color":"red","text":"[seam] "},{"text":"f: assume count(@e[Boss]) <= 8 failed"},{"text":": count(@e[Boss]) = "},{"score":{"name":"#_dbg.f.assume.$t0","objective":"t.seam"}}]"##,
            "return fail",
        ]
    );
    let alive = "fn g() as Boss requires alive requires hp > 0 { kill @s }\n";
    assert_eq!(
        debug(alive, "g"),
        [
            "execute unless entity @s run return run function t:_dbg/g.requires.0",
            "execute unless score @s hp matches 1.. run return run function t:_dbg/g.requires.1",
            "kill @s",
        ]
    );
}

#[test]
fn coroutines_check_contracts_at_start_and_resume() {
    let source = "entity Elite : Boss {\n  invariant hp >= 0\n  async fn rage(n: int) requires n > 0 {\n    hp = n\n    await 20t\n    hp = 2\n  }\n}\n";
    assert_eq!(
        debug(source, "elite/rage"),
        [
            "execute unless score @s hp = @s hp run return run function t:_dbg/elite.unset",
            "execute unless score #elite.rage.n t.seam matches 1.. run return run function t:_dbg/elite.rage.requires",
            "execute unless score @s hp matches 0.. run return run function t:_dbg/elite.invariant",
            "tag @s add t.co.elite.rage",
            "scoreboard players operation @s hp = #elite.rage.n t.seam",
            "scoreboard players set @s t.co.elite.rage.pc 1",
            "execute store result score @s t.co.elite.rage.wake run time query gametime",
            "scoreboard players add @s t.co.elite.rage.wake 20",
            "schedule function t:elite/rage.wake 20t append",
        ]
    );
    assert_eq!(
        debug(source, "elite/rage.s1"),
        [
            "execute if score @s hp = @s hp unless score @s hp matches 0.. run function t:_dbg/elite.invariant",
            "scoreboard players set @s hp 2",
            "tag @s remove t.co.elite.rage",
        ]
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
    assert_eq!(
        function(early, "f"),
        [
            "scoreboard players set #f.$returned t.seam 0",
            "execute if score #f.x t.seam matches 1.. run function t:f.0",
            "execute if score #f.$returned t.seam matches 1 run return run scoreboard players get #f.$ret t.seam",
            "return 0",
        ]
    );
    assert_eq!(
        function(early, "f.0"),
        [
            "scoreboard players set #f.$ret t.seam 1",
            "scoreboard players set #f.$returned t.seam 1",
            "return 1",
        ]
    );
    let search = "fn g() -> int { for i in 0..10 { if i == 3 { return i } }\n return -1 }\n";
    assert_eq!(
        function(search, "g"),
        [
            "scoreboard players set #g.$returned t.seam 0",
            "scoreboard players set #g.i t.seam 0",
            "execute if score #g.i t.seam matches ..9 run function t:g.1",
            "execute if score #g.$returned t.seam matches 1 run return run scoreboard players get #g.$ret t.seam",
            "return -1",
        ]
    );
    assert_eq!(
        function(search, "g.1"),
        [
            "execute if score #g.i t.seam matches 3 run function t:g.0",
            "execute if score #g.$returned t.seam matches 1 run return run scoreboard players get #g.$ret t.seam",
            "scoreboard players add #g.i t.seam 1",
            "execute if score #g.i t.seam matches ..9 run function t:g.1",
        ]
    );
    assert_eq!(
        function(search, "g.0"),
        [
            "scoreboard players operation #g.$ret t.seam = #g.i t.seam",
            "scoreboard players set #g.$returned t.seam 1",
            "return 1",
        ]
    );
    let unit = "fn h(x: int) as Boss { at this { if x > 0 { return } }\n say after }\n";
    assert_eq!(
        function(unit, "h"),
        [
            "scoreboard players set #h.$returned t.seam 0",
            "execute at @s run function t:h.1",
            "execute if score #h.$returned t.seam matches 1 run return 1",
            "say after",
        ]
    );
    assert_eq!(
        function(unit, "h.1"),
        [
            "execute if score #h.x t.seam matches 1.. run function t:h.0",
            "execute if score #h.$returned t.seam matches 1 run return 1",
        ]
    );
    assert_eq!(
        function(unit, "h.0"),
        ["scoreboard players set #h.$returned t.seam 1", "return 1"]
    );
}

#[test]
fn a_return_in_a_coroutine_ends_the_instance() {
    let body = "entity Elite : Boss {\n  async fn rage() {\n    hp = 1\n    await 20t\n    if hp == 0 { return }\n    hp = 2\n  }\n}\n";
    assert_eq!(
        function(body, "elite/rage.s1"),
        [
            "scoreboard players set #elite.rage.$returned t.seam 0",
            "execute if score @s hp matches 0 run function t:elite/rage.s1.0",
            "execute if score #elite.rage.$returned t.seam matches 1 run return 1",
            "scoreboard players set @s hp 2",
            "tag @s remove t.co.elite.rage",
        ]
    );
    assert_eq!(
        function(body, "elite/rage.s1.0"),
        [
            "tag @s remove t.co.elite.rage",
            "scoreboard players set #elite.rage.$returned t.seam 1",
            "return 1",
        ]
    );
}

#[test]
fn awaits_inside_blocks_split_the_coroutine_into_continuations() {
    let body = "entity Elite : Boss {\n  async fn rage() {\n    hp = 1\n    if enraged {\n      await 10t\n      hp = 2\n    }\n    hp = 3\n  }\n}\n";
    assert_eq!(
        function(body, "elite/rage"),
        [
            "tag @s add t.co.elite.rage",
            "scoreboard players set @s hp 1",
            "execute store success score #elite.rage.$t0 t.seam if entity @s[tag=enraged]",
            "execute if score #elite.rage.$t0 t.seam matches 1 run function t:elite/rage.0",
            "execute if score #elite.rage.$t0 t.seam matches 0 run function t:elite/rage.k1",
        ]
    );
    assert_eq!(
        function(body, "elite/rage.0"),
        [
            "scoreboard players set @s t.co.elite.rage.pc 1",
            "execute store result score @s t.co.elite.rage.wake run time query gametime",
            "scoreboard players add @s t.co.elite.rage.wake 10",
            "schedule function t:elite/rage.wake 10t append",
        ]
    );
    assert_eq!(
        function(body, "elite/rage.s1"),
        ["scoreboard players set @s hp 2", "function t:elite/rage.k1"]
    );
    assert_eq!(
        function(body, "elite/rage.k1"),
        [
            "scoreboard players set @s hp 3",
            "tag @s remove t.co.elite.rage"
        ]
    );
    assert_eq!(
        function(body, "elite/rage.resume"),
        ["execute if score @s t.co.elite.rage.pc matches 1 run return run function t:elite/rage.s1"]
    );
}

#[test]
fn a_loop_that_awaits_resumes_into_its_head() {
    let pace = "entity Elite : Boss {\n  async fn pace() {\n    while hp > 0 {\n      hp = hp - 1\n      await 1t\n    }\n  }\n}\n";
    assert_eq!(
        function(pace, "elite/pace"),
        ["tag @s add t.co.elite.pace", "function t:elite/pace.0"]
    );
    assert_eq!(
        function(pace, "elite/pace.0"),
        [
            "execute store success score #elite.pace.$t0 t.seam if score @s hp matches 1..",
            "execute if score #elite.pace.$t0 t.seam matches 1 run function t:elite/pace.0.0",
            "execute if score #elite.pace.$t0 t.seam matches 0 run tag @s remove t.co.elite.pace",
        ]
    );
    assert_eq!(
        function(pace, "elite/pace.0.0"),
        [
            "scoreboard players remove @s hp 1",
            "scoreboard players set @s t.co.elite.pace.pc 1",
            "execute store result score @s t.co.elite.pace.wake run time query gametime",
            "scoreboard players add @s t.co.elite.pace.wake 1",
            "schedule function t:elite/pace.wake 1t append",
        ]
    );
    assert_eq!(
        function(pace, "elite/pace.resume"),
        ["execute if score @s t.co.elite.pace.pc matches 1 run return run function t:elite/pace.0"]
    );
    let count = "entity Elite : Boss {\n  async fn count(n: int) {\n    for i in 0..n { await 5t }\n    hp = 9\n  }\n}\n";
    assert_eq!(
        function(count, "elite/count"),
        [
            "tag @s add t.co.elite.count",
            "scoreboard players operation @s t.co.elite.count.n = #elite.count.n t.seam",
            "scoreboard players set @s t.co.elite.count.i 0",
            "scoreboard players operation @s t.co.elite.count.i.bound = @s t.co.elite.count.n",
            "function t:elite/count.0",
        ]
    );
    assert_eq!(
        function(count, "elite/count.0"),
        [
            "execute if score @s t.co.elite.count.i < @s t.co.elite.count.i.bound run function t:elite/count.0.1",
            "execute unless score @s t.co.elite.count.i < @s t.co.elite.count.i.bound run function t:elite/count.k1",
        ]
    );
    assert_eq!(
        function(count, "elite/count.0.0"),
        [
            "scoreboard players add @s t.co.elite.count.i 1",
            "function t:elite/count.0"
        ]
    );
    assert_eq!(
        function(count, "elite/count.0.1"),
        [
            "scoreboard players set @s t.co.elite.count.pc 1",
            "execute store result score @s t.co.elite.count.wake run time query gametime",
            "scoreboard players add @s t.co.elite.count.wake 5",
            "schedule function t:elite/count.wake 5t append",
        ]
    );
    assert_eq!(
        function(count, "elite/count.resume"),
        [
            "execute if score @s t.co.elite.count.pc matches 1 run return run function t:elite/count.0.0"
        ]
    );
    assert_eq!(
        function(count, "load"),
        [
            "scoreboard objectives add hp dummy",
            "scoreboard objectives add t.co.boss.phase2.pc dummy",
            "scoreboard objectives add t.co.boss.phase2.wake dummy",
            "scoreboard objectives add t.co.elite.count.i dummy",
            "scoreboard objectives add t.co.elite.count.i.bound dummy",
            "scoreboard objectives add t.co.elite.count.n dummy",
            "scoreboard objectives add t.co.elite.count.pc dummy",
            "scoreboard objectives add t.co.elite.count.wake dummy",
            "scoreboard objectives add t.seam dummy",
        ]
    );
}

#[test]
fn recursive_calls_save_the_callers_registers_on_the_nbt_stack() {
    let fact = "fn fact(n: int) -> int { if n <= 1 { return 1 }\n return n * fact(n - 1) }\n";
    assert_eq!(
        function(fact, "fact"),
        [
            "scoreboard players set #fact.$returned t.seam 0",
            "execute if score #fact.n t.seam matches ..1 run function t:fact.0",
            "execute if score #fact.$returned t.seam matches 1 run return run scoreboard players get #fact.$ret t.seam",
            "scoreboard players operation #fact.$t0 t.seam = #fact.n t.seam",
            "data modify storage t:seam/stack frames append value {}",
            r##"execute store result storage t:seam/stack frames[-1]."#fact.n" int 1 run scoreboard players get #fact.n t.seam"##,
            r##"execute store result storage t:seam/stack frames[-1]."#fact.$t0" int 1 run scoreboard players get #fact.$t0 t.seam"##,
            "scoreboard players remove #fact.n t.seam 1",
            "execute store result score #fact.$t1 t.seam run function t:fact",
            r##"execute store result score #fact.n t.seam run data get storage t:seam/stack frames[-1]."#fact.n""##,
            r##"execute store result score #fact.$t0 t.seam run data get storage t:seam/stack frames[-1]."#fact.$t0""##,
            "data remove storage t:seam/stack frames[-1]",
            "scoreboard players set #fact.$returned t.seam 0",
            "scoreboard players operation #fact.$t0 t.seam *= #fact.$t1 t.seam",
            "return run scoreboard players get #fact.$t0 t.seam",
        ]
    );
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
    assert_eq!(
        function(pair, "f"),
        [
            "scoreboard players set #even.n t.seam 4",
            "execute store result score #f.$t0 t.seam run function t:even",
            "return run scoreboard players get #f.$t0 t.seam",
        ]
    );
}

#[test]
fn debug_builds_watch_every_arithmetic_operation() {
    // One scoreboard command in release; a watched `compute` in debug, so
    // that an overflow or a division by zero is reported instead of
    // wrapping or storing 0 silently.
    assert_eq!(
        function("fn f() as Boss { hp += 1 }\n", "f"),
        ["scoreboard players add @s hp 1"]
    );
    assert_eq!(
        debug("fn f() as Boss { hp += 1 }\n", "f"),
        [
            r##"execute store success score #f.$ok t.seam store result score @s hp run compute default integer {type:"minecraft:add",inputs:[{type:"minecraft:score",target:"this",score:"hp"},1]}"##,
            "execute if score #f.$ok t.seam matches 0 run function t:_dbg/f.arith",
        ]
    );
    assert_eq!(
        debug("fn f() as Boss { hp += 1 }\n", "_dbg/f.arith"),
        [
            r##"tellraw @a ["",{"color":"red","text":"[seam] "},{"text":"f: hp + 1 overflowed or divided by zero; the result is 0"}]"##
        ]
    );
    // A comparison with arithmetic: one predicate in release; in debug the
    // sides are evaluated first, because a leaf that fails inside a
    // predicate reads as false.
    let body = "fn f(d: int) as Boss { if hp / d > 2 { enraged = true } }\n";
    let release = function(body, "f");
    assert_eq!(release.len(), 1);
    assert!(release[0].starts_with("execute if predicate "), "{release:?}");
    assert_eq!(
        debug(body, "f"),
        [
            r##"execute store success score #f.$ok t.seam store result score #f.$t0 t.seam run compute default integer {type:"minecraft:floor_div",left:{type:"minecraft:score",target:"this",score:"hp"},right:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#f.d"},score:"t.seam"}}"##,
            "execute if score #f.$ok t.seam matches 0 run function t:_dbg/f.arith",
            "execute if score #f.$t0 t.seam matches 3.. run tag @s add enraged",
        ]
    );
    // A leaf without a provider, such as a call, is evaluated into a
    // temporary and the arithmetic around it is still one watched compute.
    let call = "fn g() -> int { return 7 }\nfn f() as Boss { hp = g() * 2 }\n";
    let lowered = debug(call, "f");
    assert_eq!(lowered[0], "execute store result score #f.$t0 t.seam run function t:g");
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
    let recheck = position("execute unless score #f.$t1 t.seam matches ..8 run function t:_dbg/f.assume");
    assert!(summon < recheck && recheck < fork, "{lowered:?}");
}

#[test]
fn constructors_check_the_invariants_in_debug_builds() {
    let imp = "entity Imp : minecraft:zombie {\n  score hp: int\n  invariant hp > 0\n}\nfn f() at { summon Imp }\n";
    assert_eq!(function(imp, "f"), ["execute summon zombie run function t:imp/new"]);
    assert_eq!(debug(imp, "f"), ["execute summon zombie run function t:f.0"]);
    assert_eq!(
        debug(imp, "f.0"),
        [
            "function t:imp/new",
            "execute unless score @s hp matches 1.. run function t:_dbg/imp.invariant",
        ]
    );
}

#[test]
fn a_function_result_is_zero_when_the_function_returns_nothing() {
    // `execute store` is untouched by a function without a result (design
    // 2.2), so the target is zeroed first; a command always has a result.
    assert_eq!(
        function("fn f() { score x = result of function other:task }\n", "f"),
        [
            "scoreboard players set #f.x t.seam 0",
            "execute store result score #f.x t.seam run function other:task",
        ]
    );
    assert_eq!(
        function("fn f() { score y = result of time query gametime }\n", "f"),
        ["execute store result score #f.y t.seam run time query gametime"]
    );
}

#[test]
fn vanilla_function_calls_and_forks_make_a_budget_unknown() {
    let errors = lowering_errors("fn f() cost <= 5 { function other:task }\n");
    assert!(
        errors.iter().any(|m| m.contains("the cost of `f` is unknown")),
        "{errors:?}"
    );
    let errors = lowering_errors("fn g() { function other:task }\nfn f() cost <= 5 { g() }\n");
    assert!(
        errors.iter().any(|m| m.contains("the cost of `f` is unknown")),
        "{errors:?}"
    );
    let errors = lowering_errors("fn f() cost <= 5 { execute as @e[tag=x] run say hi }\n");
    assert!(
        errors.iter().any(|m| m.contains("forks through `execute as`")),
        "{errors:?}"
    );
    assert_eq!(
        lowering_errors("fn f() cost <= 5 { execute if score #x t.seam matches 1 run say hi }\n"),
        Vec::<String>::new()
    );
}

#[test]
fn a_return_in_the_else_of_an_if_let_leaves_the_function() {
    let body = "fn f() -> int as Boss { if let a = this.attacker { kill @s } else { return 0 }\n return 1 }\n";
    let lowered = function(body, "f");
    assert!(
        lowered.iter().any(|c| c.contains("#f.$returned t.seam matches 1")),
        "{lowered:?}"
    );
}

#[test]
fn continue_and_break_leave_the_body_function() {
    // The loop body moves into its own function, so that the `return 1` of
    // the exit leaves the body and the loop function goes on: it clears
    // the continue flag, consumes the break flag, then increments.
    let range = "score n: int\nfn f() { for i in 0..3 { if i == 1 { continue }\n n += i } }\n";
    assert_eq!(
        function(range, "f"),
        [
            "scoreboard players set #f.i t.seam 0",
            "execute if score #f.i t.seam matches ..2 run function t:f.2",
        ]
    );
    assert_eq!(
        function(range, "f.2"),
        [
            "function t:f.1",
            "scoreboard players set #f.$continued t.seam 0",
            "scoreboard players add #f.i t.seam 1",
            "execute if score #f.i t.seam matches ..2 run function t:f.2",
        ]
    );
    assert_eq!(
        function(range, "f.1"),
        [
            "execute if score #f.i t.seam matches 1 run function t:f.0",
            "execute if score #f.$continued t.seam matches 1 run return 1",
            "scoreboard players operation #n t.seam += #f.i t.seam",
        ]
    );
    assert_eq!(
        function(range, "f.0"),
        ["scoreboard players set #f.$continued t.seam 1", "return 1"]
    );
    let while_loop = "score n: int\nfn g() { while n > 0 { n -= 1\n if n == 2 { break } } }\n";
    assert_eq!(
        function(while_loop, "g.0"),
        [
            "function t:g.2",
            "execute if score #g.$broke t.seam matches 1 run return run scoreboard players set #g.$broke t.seam 0",
            "execute if score #n t.seam matches 1.. run function t:g.0",
        ]
    );
    assert_eq!(
        function(while_loop, "g.2"),
        [
            "scoreboard players remove #n t.seam 1",
            "execute if score #n t.seam matches 2 run function t:g.1",
            "execute if score #g.$broke t.seam matches 1 run return 1",
        ]
    );
    // In a fork, each iteration starts with the flag cleared, and the fork
    // clears it when it is done, so that nothing stale leaks out.
    let fork = "fn h() { for b in @e[Boss] { if b.hp == 0 { continue }\n b.hit(1) } }\n";
    assert_eq!(
        function(fork, "h"),
        [
            "execute as @e[type=zombie,tag=t.Boss] run function t:h.1",
            "scoreboard players set #h.$continued t.seam 0",
        ]
    );
    assert_eq!(
        function(fork, "h.1"),
        [
            "scoreboard players set #h.$continued t.seam 0",
            "execute if score @s hp matches 0 run function t:h.0",
            "execute if score #h.$continued t.seam matches 1 run return 1",
            "scoreboard players set #boss.hit.dmg t.seam 1",
            "function t:boss/hit",
        ]
    );
}

#[test]
fn attach_adds_the_class_to_an_existing_entity() {
    let program = "entity Adventurer : Player {\n  score mana: int = 100\n}\nfn f() { for p in @a { attach Adventurer { mana = 5 } } }\nfn g() { for p in @a { attach Adventurer\n detach Adventurer } }\n";
    // The guarded call is one command, so the fork inlines it.
    assert_eq!(
        function(program, "f"),
        ["execute as @a if entity @s[type=player] unless entity @s[tag=t.Adventurer] run function t:f.0"]
    );
    assert_eq!(
        function(program, "f.0"),
        ["function t:adventurer/attach", "scoreboard players set @s mana 5"]
    );
    assert_eq!(
        function(program, "adventurer/attach"),
        [
            "tag @s add t.Adventurer",
            "execute unless score @s mana = @s mana run scoreboard players set @s mana 100",
        ]
    );
    assert_eq!(
        function(program, "g.0"),
        [
            "execute if entity @s[type=player] unless entity @s[tag=t.Adventurer] run function t:adventurer/attach",
            "tag @s remove t.Adventurer",
        ]
    );
}

#[test]
fn relations_narrow_with_a_class_filter() {
    assert_eq!(
        function("fn f() as Boss { if let p = this.attacker[Player] { kill @s } }\n", "f"),
        ["execute on attacker if entity @s[type=player] run kill @s"]
    );
    assert_eq!(
        function("fn f() as Boss { if let b = this.attacker[Boss] { b.hit(1) } }\n", "f"),
        [
            "scoreboard players set #boss.hit.dmg t.seam 1",
            "execute on attacker if entity @s[type=zombie,tag=t.Boss] run function t:boss/hit",
        ]
    );
}

#[test]
fn a_return_inside_an_if_let_body_leaves_the_function() {
    let body = "fn f() -> int as Boss { if let a = this.attacker { return 2 }\n return 1 }\n";
    assert_eq!(
        function(body, "f"),
        [
            "scoreboard players set #f.$returned t.seam 0",
            "execute on attacker run function t:f.0",
            "execute if score #f.$returned t.seam matches 1 run return run scoreboard players get #f.$ret t.seam",
            "return 1",
        ]
    );
    assert_eq!(
        function(body, "f.0"),
        [
            "scoreboard players set #f.$ret t.seam 2",
            "scoreboard players set #f.$returned t.seam 1",
            "return 1",
        ]
    );
}

#[test]
fn splices_fill_in_places_selectors_and_values() {
    // A constant is its text; a score variable, a field of `this` and a
    // global are their places; an expression is computed into a temporary.
    let body = "const K = 7\nscore g: int\nfn f(x: int) as Boss { scoreboard players set #a t.seam ${K}\n execute store result bossbar b value run scoreboard players get ${hp}\n scoreboard players operation #a t.seam += ${x}\n scoreboard players operation #a t.seam += ${g}\n execute store result bossbar b value run scoreboard players get ${hp * 100 / 500} }\n";
    assert_eq!(
        function(body, "f"),
        [
            "scoreboard players set #a t.seam 7",
            "execute store result bossbar b value run scoreboard players get @s hp",
            "scoreboard players operation #a t.seam += #f.x t.seam",
            "scoreboard players operation #a t.seam += #g t.seam",
            r##"execute store result score #f.$t0 t.seam run compute default integer {type:"minecraft:floor_div",left:{type:"minecraft:mul",inputs:[{type:"minecraft:score",target:"this",score:"hp"},100]},right:500}"##,
            "execute store result bossbar b value run scoreboard players get #f.$t0 t.seam",
        ]
    );
    // An entity splice is its selector: `this`, a bound name, a query.
    let entities = "fn f() as Boss at this { let q = @e[Boss, distance <= 4]\n tp ${this} ~ ~1 ~\n for b in q { tp ${b} ${q} } }\n";
    assert_eq!(
        function(entities, "f"),
        [
            "tp @s ~ ~1 ~",
            "execute as @e[type=zombie,tag=t.Boss,distance=..4] run tp @s @e[type=zombie,tag=t.Boss,distance=..4]",
        ]
    );
    // `result of` splices too.
    assert_eq!(
        function("fn f(x: int) { score y = result of scoreboard players get ${x} }\n", "f"),
        ["execute store result score #f.y t.seam run scoreboard players get #f.x t.seam"]
    );
}

#[test]
fn an_outer_executor_used_in_a_fork_is_captured_by_its_id() {
    // Before the fork: the executor gets an id if it has none, and the id
    // is copied into a register. Inside: every use of `me` is a fork over
    // the class filtered by the id.
    let body = "fn f() as Boss { let me = this\n for b in @e[Boss] { me.hp = b.hp\n me.hit(1)\n if me.enraged { me.hp += 2 } } }\n";
    assert_eq!(
        function(body, "f"),
        [
            "execute unless score @s t.id = @s t.id run function t:_rt/id",
            "scoreboard players operation #f.$cap0 t.seam = @s t.id",
            "execute as @e[type=zombie,tag=t.Boss] run function t:f.0",
        ]
    );
    // `b.hp` moves into a register first, since `@s` is `me` inside the
    // forked write; a compound assignment is one forked `add`.
    assert_eq!(
        function(body, "f.0"),
        [
            "scoreboard players operation #f.$t0 t.seam = @s hp",
            "execute as @e[type=zombie,tag=t.Boss] if score @s t.id = #f.$cap0 t.seam run scoreboard players operation @s hp = #f.$t0 t.seam",
            "scoreboard players set #boss.hit.dmg t.seam 1",
            "execute as @e[type=zombie,tag=t.Boss] if score @s t.id = #f.$cap0 t.seam run function t:boss/hit",
            "execute store success score #f.$t1 t.seam as @e[type=zombie,tag=t.Boss] if score @s t.id = #f.$cap0 t.seam if entity @s[tag=enraged]",
            "execute if score #f.$t1 t.seam matches 1 as @e[type=zombie,tag=t.Boss] if score @s t.id = #f.$cap0 t.seam run scoreboard players add @s hp 2",
        ]
    );
    assert_eq!(
        function(body, "_rt/id"),
        [
            "scoreboard players add #$id t.seam 1",
            "scoreboard players operation @s t.id = #$id t.seam",
        ]
    );
    assert!(
        function(body, "load").contains(&"scoreboard objectives add t.id dummy".to_owned())
    );
    // A captured entity as a command target: a scoped tag around the command.
    let target = "fn f() as Boss { let me = this\n for p in @a { tp ${p} ${me} } }\n";
    assert_eq!(
        function(target, "f.0"),
        [
            "execute as @e[type=zombie,tag=t.Boss] if score @s t.id = #f.$cap0 t.seam run tag @s add t.sel1",
            "tp @s @e[tag=t.sel1,limit=1]",
            "tag @e[tag=t.sel1] remove t.sel1",
        ]
    );
    // A player captured from a player fork: the class query is `@a`.
    let player = "fn f() { for p in @a { let me = this\n for b in @e[Boss] { tp ${b} ${me} } } }\n";
    // Sub-functions are numbered as they are created: the inner body first.
    assert_eq!(
        function(player, "f.1"),
        [
            "execute unless score @s t.id = @s t.id run function t:_rt/id",
            "scoreboard players operation #f.$cap0 t.seam = @s t.id",
            "execute as @e[type=zombie,tag=t.Boss] run function t:f.0",
        ]
    );
    assert_eq!(
        function(player, "f.0"),
        [
            "execute as @a if score @s t.id = #f.$cap0 t.seam run tag @s add t.sel1",
            "tp @s @e[tag=t.sel1,limit=1]",
            "tag @e[tag=t.sel1] remove t.sel1",
        ]
    );
}
