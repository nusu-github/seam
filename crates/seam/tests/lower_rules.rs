//! Shapes the lowering must produce, one construct each.

use seam::check::check;
use seam::diag;
use seam::emit::emit;
use seam::lower::lower;
use seam::source::SourceFile;
use seam::syntax::parser::parse;

const HEADER: &str = "namespace t\nentity Boss : minecraft:zombie {\n  score hp: int = 100\n  tag enraged\n  fn hit(dmg: int) { hp = hp - dmg }\n  async fn phase2() { await 1t }\n}\n";

/// The commands of function `path` after lowering `HEADER` plus `body`.
fn function(body: &str, path: &str) -> Vec<String> {
    let source = format!("{HEADER}{body}");
    let file = SourceFile::new("t.seam", source);
    let module = parse(&file).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let checked = check(&module).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let program =
        lower(&module, &checked).unwrap_or_else(|d| panic!("{}", diag::render(&file, &d)));
    let pack = emit(&program);
    let key = format!("data/t/function/{path}.mcfunction");
    let text = pack
        .files
        .get(&key)
        .unwrap_or_else(|| panic!("no {key} in {:?}", pack.files.keys().collect::<Vec<_>>()));
    text.lines().skip(1).map(str::to_owned).collect()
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
            "scoreboard players remove @s hp 3",
            "execute if score @s hp matches ..-1 run scoreboard players set @s hp 0"
        ]
    );
    assert_eq!(
        function("fn f() as Boss { score x = 2; hp = x * hp }\n", "f"),
        [
            "scoreboard players set #f.x seam 2",
            "scoreboard players operation #f.t0 seam = #f.x seam",
            "scoreboard players operation #f.t0 seam *= @s hp",
            "scoreboard players operation @s hp = #f.t0 seam",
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
            "scoreboard players set #now seam 0",
            "scoreboard players set #g seam 0",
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
            "scoreboard players operation @s co.elite.rage.wake = #now seam",
            "scoreboard players add @s co.elite.rage.wake 20",
            "schedule function t:elite/rage.wake 20t append",
        ]
    );
    assert_eq!(
        function(body, "elite/rage.wake"),
        [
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
            "scoreboard players operation @s co.elite.rage.wake = #now seam",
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
        function(body, "tick"),
        ["scoreboard players add #now seam 1"]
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
