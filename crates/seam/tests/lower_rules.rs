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
            "scoreboard players set #f.x seam 2",
            r##"execute store result score @s hp run compute default integer {type:"minecraft:mul",inputs:[{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#f.x"},score:"seam"},{type:"minecraft:score",target:"this",score:"hp"}]}"##,
        ]
    );
    assert_eq!(
        function("score g: int\nfn f() { g = g * 7 }\n", "f"),
        ["scoreboard players operation #g seam *= #c7 seam"]
    );
    assert_eq!(
        function("score g: int\nfn f() { g = g * 7 }\n", "load"),
        [
            "scoreboard objectives add co.boss.phase2.pc dummy",
            "scoreboard objectives add co.boss.phase2.wake dummy",
            "scoreboard objectives add hp dummy",
            "scoreboard objectives add seam dummy",
            "scoreboard players set #c7 seam 7",
            "execute unless score #g seam = #g seam run scoreboard players set #g seam 0",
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
            "scoreboard players set #f.t0 seam 0",
            "execute if score @s hp matches ..0 run scoreboard players set #f.t0 seam 1",
            "execute if score @s hp matches 10.. run scoreboard players set #f.t0 seam 1",
            "execute if score #f.t0 seam matches 1 run kill @s",
        ]
    );
    assert_eq!(
        function(
            "fn f() as Boss { if hp < 5 { hp = 5 } else { hp = 1 } }\n",
            "f"
        ),
        [
            "execute store success score #f.t0 seam if score @s hp matches ..4",
            "execute if score #f.t0 seam matches 1 run scoreboard players set @s hp 5",
            "execute if score #f.t0 seam matches 0 run scoreboard players set @s hp 1",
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
            "scoreboard players set #boss.hit.dmg seam 2",
            "execute as @e[type=zombie,tag=Boss,distance=..4] run function t:boss/hit"
        ]
    );
    assert_eq!(
        function(
            "fn f() { for b in @e[Boss] at b { b.hp = 1; kill @s } }\n",
            "f"
        ),
        ["execute as @e[type=zombie,tag=Boss] at @s run function t:f.0"]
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
            "scoreboard players set #f.t0 seam 0",
            "execute on attacker run function t:f.0",
            "execute if score #f.t0 seam matches 0 run scoreboard players set @s hp 0",
        ]
    );
    assert_eq!(
        function(
            "fn f() as Boss { if let a = this.attacker { kill @s } else { hp = 0 } }\n",
            "f.0"
        ),
        ["scoreboard players set #f.t0 seam 1", "kill @s"]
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
            "scoreboard players set #f.n seam 0",
            "scoreboard players set #f.i seam 0",
            "execute if score #f.i seam matches ..2 run function t:f.0",
        ]
    );
    assert_eq!(
        function(
            "fn f() { score n = 0\n for i in 0..3 { n = n + i } }\n",
            "f.0"
        ),
        [
            "scoreboard players operation #f.n seam += #f.i seam",
            "scoreboard players add #f.i seam 1",
            "execute if score #f.i seam matches ..2 run function t:f.0",
        ]
    );
    assert_eq!(
        function("fn f() { score n = 5\n while n > 0 { n = n - 1 } }\n", "f"),
        [
            "scoreboard players set #f.n seam 5",
            "execute if score #f.n seam matches 1.. run function t:f.0"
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
        ["tag @s add Boss", "scoreboard players set @s hp 100"]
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
        ["function t:elite/rage", "tag @s remove co.elite.rage"]
    );
    assert_eq!(
        function(body, "elite/rage"),
        [
            "tag @s add co.elite.rage",
            "scoreboard players set @s hp 1",
            "scoreboard players set @s co.elite.rage.pc 1",
            "execute store result score @s co.elite.rage.wake run time query gametime",
            "scoreboard players add @s co.elite.rage.wake 20",
            "schedule function t:elite/rage.wake 20t append",
        ]
    );
    assert_eq!(
        function(body, "elite/rage.wake"),
        [
            "execute store result score #now seam run time query gametime",
            "execute as @e[type=zombie,tag=Elite,tag=co.elite.rage] at @s if score @s co.elite.rage.wake <= #now seam run function t:elite/rage.resume"
        ]
    );
    assert_eq!(
        function(body, "elite/rage.resume"),
        [
            "execute if score @s co.elite.rage.pc matches 1 run return run function t:elite/rage.s1",
            "execute if score @s co.elite.rage.pc matches 2 run return run function t:elite/rage.s2",
        ]
    );
    assert_eq!(
        function(body, "elite/rage.s1"),
        [
            "scoreboard players set @s hp 2",
            "scoreboard players set @s co.elite.rage.pc 2",
            "execute store result score @s co.elite.rage.wake run time query gametime",
            "scoreboard players add @s co.elite.rage.wake 1",
            "schedule function t:elite/rage.poll 1t replace",
        ]
    );
    assert_eq!(
        function(body, "elite/rage.s2"),
        [
            "execute unless score @s hp matches 0 run return run function t:elite/rage.s2_wait",
            "kill @s",
            "tag @s remove co.elite.rage"
        ]
    );
    assert_eq!(
        function(body, "elite/rage.s2_wait"),
        [
            "execute store result score @s co.elite.rage.wake run time query gametime",
            "scoreboard players add @s co.elite.rage.wake 1",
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
            "execute store result score #f.t seam run time query gametime",
            "say 3"
        ]
    );
}

#[test]
fn debug_builds_wrap_contracts() {
    let elite = "entity Elite : Boss {\n  invariant hp >= 0\n  fn hurt(dmg: int) -> int requires dmg > 0 ensures hp == old(hp) - dmg || hp == 0 {\n    hp = max(hp - dmg, 0)\n    return hp\n  }\n}\n";
    let body = [
        r##"execute store result score @s hp run compute default integer {type:"minecraft:max",inputs:[{type:"minecraft:sub",left:{type:"minecraft:score",target:"this",score:"hp"},right:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#elite.hurt.dmg"},score:"seam"}},0]}"##,
        "return run scoreboard players get @s hp",
    ];
    let body_debug = [
        r##"execute store result score @s hp run compute default integer {type:"minecraft:max",inputs:[{type:"minecraft:sub",left:{type:"minecraft:score",target:"this",score:"hp",fallback:{type:"minecraft:div",left:1,right:0}},right:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#elite.hurt.dmg"},score:"seam",fallback:{type:"minecraft:div",left:1,right:0}}},0]}"##,
        "return run scoreboard players get @s hp",
    ];
    // A release build has no wrapper.
    assert_eq!(function(elite, "elite/hurt"), body);
    assert_eq!(
        debug(elite, "elite/hurt"),
        [
            "execute unless score #elite.hurt.dmg seam matches 1.. run return run function t:_dbg/elite.hurt.requires",
            "execute unless score @s hp matches 0.. run return run function t:_dbg/elite.invariant",
            "scoreboard players operation #elite.hurt.old.hp seam = @s hp",
            "execute store result score #elite.hurt.ret seam run function t:elite/hurt.body",
            r##"execute unless predicate {type:"minecraft:int_value_check",value:{type:"minecraft:score",target:"this",score:"hp",fallback:{type:"minecraft:div",left:1,right:0}},test:{type:"minecraft:sub",left:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#elite.hurt.old.hp"},score:"seam",fallback:{type:"minecraft:div",left:1,right:0}},right:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#elite.hurt.dmg"},score:"seam",fallback:{type:"minecraft:div",left:1,right:0}}}} unless score @s hp matches 0 run function t:_dbg/elite.hurt.ensures"##,
            "execute unless score @s hp matches 0.. run function t:_dbg/elite.invariant",
            "return run scoreboard players get #elite.hurt.ret seam",
        ]
    );
    assert_eq!(debug(elite, "elite/hurt.body"), body_debug);
    assert_eq!(
        debug(elite, "_dbg/elite.hurt.requires"),
        [
            r##"tellraw @a ["",{"color":"red","text":"[seam] "},{"text":"elite/hurt: requires dmg > 0 failed"},{"text":": dmg = "},{"score":{"name":"#elite.hurt.dmg","objective":"seam"}}]"##,
            "return fail",
        ]
    );
    assert_eq!(
        debug(elite, "_dbg/elite.hurt.ensures"),
        [
            r##"tellraw @a ["",{"color":"red","text":"[seam] "},{"text":"elite/hurt: ensures hp == old(hp) - dmg || hp == 0 failed"},{"text":": hp = "},{"score":{"name":"@s","objective":"hp"}},{"text":", old(hp) = "},{"score":{"name":"#elite.hurt.old.hp","objective":"seam"}},{"text":", dmg = "},{"score":{"name":"#elite.hurt.dmg","objective":"seam"}}]"##,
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
            "execute store result score #f.t0 seam if entity @e[type=zombie,tag=Boss]",
            "execute unless score #f.t0 seam matches ..8 run function t:_dbg/f.assume",
            "say hi",
        ]
    );
    assert_eq!(
        debug(source, "_dbg/f.assume"),
        [
            "execute store result score #_dbg.f.assume.t0 seam if entity @e[type=zombie,tag=Boss]",
            r##"tellraw @a ["",{"color":"red","text":"[seam] "},{"text":"f: assume count(@e[Boss]) <= 8 failed"},{"text":": count(@e[Boss]) = "},{"score":{"name":"#_dbg.f.assume.t0","objective":"seam"}}]"##,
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
            "execute unless score #elite.rage.n seam matches 1.. run return run function t:_dbg/elite.rage.requires",
            "execute unless score @s hp matches 0.. run return run function t:_dbg/elite.invariant",
            "tag @s add co.elite.rage",
            "scoreboard players operation @s hp = #elite.rage.n seam",
            "scoreboard players set @s co.elite.rage.pc 1",
            "execute store result score @s co.elite.rage.wake run time query gametime",
            "scoreboard players add @s co.elite.rage.wake 20",
            "schedule function t:elite/rage.wake 20t append",
        ]
    );
    assert_eq!(
        debug(source, "elite/rage.s1"),
        [
            "execute unless score @s hp matches 0.. run function t:_dbg/elite.invariant",
            "scoreboard players set @s hp 2",
            "tag @s remove co.elite.rage",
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
            .any(|m| m.contains("costs up to 10 commands per chain, more than its budget of 9")),
        "{errors:?}"
    );
    let unassumed = "fn f() at cost <= 30 { for b in @e[Boss, distance <= 4] { b.hit(2) } }\n";
    let errors = lowering_errors(unassumed);
    assert!(
        errors
            .iter()
            .any(|m| m.contains("nothing bounds |@e[type=zombie,tag=Boss,distance=..4]|")),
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
    let players = "fn h() assume count(@a) <= 4 && 8 >= count(@e[Boss]) cost <= 40 { for p in @a { for b in @e[Boss] { b.hit(1) } } }\n";
    assert_eq!(lowering_errors(players), Vec::<String>::new());
}

#[test]
fn returns_inside_blocks_raise_a_flag_the_callers_check() {
    let early = "fn f(x: int) -> int { if x > 0 { return 1 }\n return 0 }\n";
    assert_eq!(
        function(early, "f"),
        [
            "scoreboard players set #f.returned seam 0",
            "execute if score #f.x seam matches 1.. run function t:f.0",
            "execute if score #f.returned seam matches 1 run return run scoreboard players get #f.ret seam",
            "return 0",
        ]
    );
    assert_eq!(
        function(early, "f.0"),
        [
            "scoreboard players set #f.ret seam 1",
            "scoreboard players set #f.returned seam 1",
            "return 1",
        ]
    );
    let search = "fn g() -> int { for i in 0..10 { if i == 3 { return i } }\n return -1 }\n";
    assert_eq!(
        function(search, "g"),
        [
            "scoreboard players set #g.returned seam 0",
            "scoreboard players set #g.i seam 0",
            "execute if score #g.i seam matches ..9 run function t:g.1",
            "execute if score #g.returned seam matches 1 run return run scoreboard players get #g.ret seam",
            "return -1",
        ]
    );
    assert_eq!(
        function(search, "g.1"),
        [
            "execute if score #g.i seam matches 3 run function t:g.0",
            "execute if score #g.returned seam matches 1 run return run scoreboard players get #g.ret seam",
            "scoreboard players add #g.i seam 1",
            "execute if score #g.i seam matches ..9 run function t:g.1",
        ]
    );
    assert_eq!(
        function(search, "g.0"),
        [
            "scoreboard players operation #g.ret seam = #g.i seam",
            "scoreboard players set #g.returned seam 1",
            "return 1",
        ]
    );
    let unit = "fn h(x: int) as Boss { at this { if x > 0 { return } }\n say after }\n";
    assert_eq!(
        function(unit, "h"),
        [
            "scoreboard players set #h.returned seam 0",
            "execute at @s run function t:h.1",
            "execute if score #h.returned seam matches 1 run return 1",
            "say after",
        ]
    );
    assert_eq!(
        function(unit, "h.1"),
        [
            "execute if score #h.x seam matches 1.. run function t:h.0",
            "execute if score #h.returned seam matches 1 run return 1",
        ]
    );
    assert_eq!(
        function(unit, "h.0"),
        ["scoreboard players set #h.returned seam 1", "return 1"]
    );
}

#[test]
fn a_return_in_a_coroutine_ends_the_instance() {
    let body = "entity Elite : Boss {\n  async fn rage() {\n    hp = 1\n    await 20t\n    if hp == 0 { return }\n    hp = 2\n  }\n}\n";
    assert_eq!(
        function(body, "elite/rage.s1"),
        [
            "scoreboard players set #elite.rage.returned seam 0",
            "execute if score @s hp matches 0 run function t:elite/rage.s1.0",
            "execute if score #elite.rage.returned seam matches 1 run return 1",
            "scoreboard players set @s hp 2",
            "tag @s remove co.elite.rage",
        ]
    );
    assert_eq!(
        function(body, "elite/rage.s1.0"),
        [
            "tag @s remove co.elite.rage",
            "scoreboard players set #elite.rage.returned seam 1",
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
            "tag @s add co.elite.rage",
            "scoreboard players set @s hp 1",
            "execute store success score #elite.rage.t0 seam if entity @s[tag=enraged]",
            "execute if score #elite.rage.t0 seam matches 1 run function t:elite/rage.0",
            "execute if score #elite.rage.t0 seam matches 0 run function t:elite/rage.k1",
        ]
    );
    assert_eq!(
        function(body, "elite/rage.0"),
        [
            "scoreboard players set @s co.elite.rage.pc 1",
            "execute store result score @s co.elite.rage.wake run time query gametime",
            "scoreboard players add @s co.elite.rage.wake 10",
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
            "tag @s remove co.elite.rage"
        ]
    );
    assert_eq!(
        function(body, "elite/rage.resume"),
        ["execute if score @s co.elite.rage.pc matches 1 run return run function t:elite/rage.s1"]
    );
}

#[test]
fn a_loop_that_awaits_resumes_into_its_head() {
    let pace = "entity Elite : Boss {\n  async fn pace() {\n    while hp > 0 {\n      hp = hp - 1\n      await 1t\n    }\n  }\n}\n";
    assert_eq!(
        function(pace, "elite/pace"),
        ["tag @s add co.elite.pace", "function t:elite/pace.0"]
    );
    assert_eq!(
        function(pace, "elite/pace.0"),
        [
            "execute store success score #elite.pace.t0 seam if score @s hp matches 1..",
            "execute if score #elite.pace.t0 seam matches 1 run function t:elite/pace.0.0",
            "execute if score #elite.pace.t0 seam matches 0 run tag @s remove co.elite.pace",
        ]
    );
    assert_eq!(
        function(pace, "elite/pace.0.0"),
        [
            "scoreboard players remove @s hp 1",
            "scoreboard players set @s co.elite.pace.pc 1",
            "execute store result score @s co.elite.pace.wake run time query gametime",
            "scoreboard players add @s co.elite.pace.wake 1",
            "schedule function t:elite/pace.wake 1t append",
        ]
    );
    assert_eq!(
        function(pace, "elite/pace.resume"),
        ["execute if score @s co.elite.pace.pc matches 1 run return run function t:elite/pace.0"]
    );
    let count = "entity Elite : Boss {\n  async fn count(n: int) {\n    for i in 0..n { await 5t }\n    hp = 9\n  }\n}\n";
    assert_eq!(
        function(count, "elite/count"),
        [
            "tag @s add co.elite.count",
            "scoreboard players operation @s co.elite.count.n = #elite.count.n seam",
            "scoreboard players set @s co.elite.count.i 0",
            "scoreboard players operation @s co.elite.count.i.bound = @s co.elite.count.n",
            "function t:elite/count.0",
        ]
    );
    assert_eq!(
        function(count, "elite/count.0"),
        [
            "execute if score @s co.elite.count.i < @s co.elite.count.i.bound run function t:elite/count.0.1",
            "execute unless score @s co.elite.count.i < @s co.elite.count.i.bound run function t:elite/count.k1",
        ]
    );
    assert_eq!(
        function(count, "elite/count.0.0"),
        [
            "scoreboard players add @s co.elite.count.i 1",
            "function t:elite/count.0"
        ]
    );
    assert_eq!(
        function(count, "elite/count.0.1"),
        [
            "scoreboard players set @s co.elite.count.pc 1",
            "execute store result score @s co.elite.count.wake run time query gametime",
            "scoreboard players add @s co.elite.count.wake 5",
            "schedule function t:elite/count.wake 5t append",
        ]
    );
    assert_eq!(
        function(count, "elite/count.resume"),
        [
            "execute if score @s co.elite.count.pc matches 1 run return run function t:elite/count.0.0"
        ]
    );
    assert_eq!(
        function(count, "load"),
        [
            "scoreboard objectives add co.boss.phase2.pc dummy",
            "scoreboard objectives add co.boss.phase2.wake dummy",
            "scoreboard objectives add co.elite.count.i dummy",
            "scoreboard objectives add co.elite.count.i.bound dummy",
            "scoreboard objectives add co.elite.count.n dummy",
            "scoreboard objectives add co.elite.count.pc dummy",
            "scoreboard objectives add co.elite.count.wake dummy",
            "scoreboard objectives add hp dummy",
            "scoreboard objectives add seam dummy",
        ]
    );
}

#[test]
fn recursive_calls_save_the_callers_registers_on_the_nbt_stack() {
    let fact = "fn fact(n: int) -> int { if n <= 1 { return 1 }\n return n * fact(n - 1) }\n";
    assert_eq!(
        function(fact, "fact"),
        [
            "scoreboard players set #fact.returned seam 0",
            "execute if score #fact.n seam matches ..1 run function t:fact.0",
            "execute if score #fact.returned seam matches 1 run return run scoreboard players get #fact.ret seam",
            "scoreboard players operation #fact.t0 seam = #fact.n seam",
            "data modify storage t:seam stack append value {}",
            r##"execute store result storage t:seam stack[-1]."#fact.n" int 1 run scoreboard players get #fact.n seam"##,
            r##"execute store result storage t:seam stack[-1]."#fact.t0" int 1 run scoreboard players get #fact.t0 seam"##,
            "scoreboard players remove #fact.n seam 1",
            "execute store result score #fact.t1 seam run function t:fact",
            r##"execute store result score #fact.n seam run data get storage t:seam stack[-1]."#fact.n""##,
            r##"execute store result score #fact.t0 seam run data get storage t:seam stack[-1]."#fact.t0""##,
            "data remove storage t:seam stack[-1]",
            "scoreboard players set #fact.returned seam 0",
            "scoreboard players operation #fact.t0 seam *= #fact.t1 seam",
            "return run scoreboard players get #fact.t0 seam",
        ]
    );
    // Mutual recursion frames both directions; a call out of the cycle does not.
    let pair = "fn even(n: int) -> bool { if n == 0 { return true }\n return odd(n - 1) }\nfn odd(n: int) -> bool { if n == 0 { return false }\n return even(n - 1) }\nfn f() -> bool { return even(4) }\n";
    assert!(
        function(pair, "even")
            .contains(&"data modify storage t:seam stack append value {}".to_owned())
    );
    assert!(
        function(pair, "odd")
            .contains(&"data modify storage t:seam stack append value {}".to_owned())
    );
    assert_eq!(
        function(pair, "f"),
        [
            "scoreboard players set #even.n seam 4",
            "execute store result score #f.t0 seam run function t:even",
            "return run scoreboard players get #f.t0 seam",
        ]
    );
}
