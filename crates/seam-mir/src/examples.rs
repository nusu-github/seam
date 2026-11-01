//! Hand-built MIR programs that stand in for the front end until the parser
//! exists. They double as golden tests of the back end.

use crate::mir::{Body, Command, Cond, Function, Modifier, Program};
use seam_base::ctx::{At, Classes, Row};

/// The worked example of `docs/internals.md` section 4, release build, plus a
/// `tick` that runs `pulse` from every player's position.
pub fn boss() -> Program {
    let mut classes = Classes::new();
    let entity = classes.add("Entity", None);
    let zombie = classes.add("Zombie", Some(entity));
    let boss = classes.add("Boss", Some(zombie));
    let mut program = Program::new("ns", classes);

    // fn hit(dmg: int) { hp = max(hp - dmg, 0); if hp < 100 { enraged = true } }
    // `max(hp - dmg, 0)` needs two scoreboard commands, so it is one compute
    // (design 6.1).
    let hit = program.add_function(Function {
        path: "boss/hit".to_owned(),
        row: Row::EMPTY.requiring_this(boss),
        commands: vec![
            Command::raw(concat!(
                "compute default integer {type:\"minecraft:max\",inputs:[{type:\"minecraft:sub\",",
                "left:{type:\"minecraft:score\",target:\"this\",score:\"hp\"},",
                "right:{type:\"minecraft:score\",target:{type:\"minecraft:fixed\",name:\"#boss.hit.dmg\"},score:\"ns.seam\"}},0]}"
            ))
            .with(Modifier::StoreResultScore {
                holder: "@s".to_owned(),
                objective: "hp".to_owned(),
            }),
            Command::raw("tag @s add enraged").with(Modifier::If(Cond::ScoreMatches {
                holder: "@s".to_owned(),
                objective: "hp".to_owned(),
                range: "..99".to_owned(),
            })),
        ],
    });

    // fn pulse() at { for b in @e[Boss, distance <= 10] { b.hit(5) } }
    let pulse = program.add_function(Function {
        path: "pulse".to_owned(),
        row: Row::EMPTY.requiring_at(At::Some),
        commands: vec![
            Command::raw("scoreboard players set #boss.hit.dmg ns.seam 5"),
            Command::new(Body::Call(hit)).with(Modifier::As(
                "@e[type=zombie,tag=ns.Boss,distance=..10]".to_owned(),
            )),
        ],
    });

    // tick { for p in @a at p { pulse() } }
    let tick = program.add_function(Function {
        path: "tick".to_owned(),
        row: Row::EMPTY,
        commands: vec![
            Command::new(Body::Call(pulse))
                .with(Modifier::As("@a".to_owned()))
                .with(Modifier::At("@s".to_owned())),
        ],
    });
    program.tick.push(tick);
    program
}
