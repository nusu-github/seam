---
layout: home

hero:
  name: Seam
  text: A typed language for Minecraft data packs
  tagline: The executor, position, storage and tick budget of every command, checked before the game runs. Java Edition 26.3.
  actions:
    - theme: brand
      text: Get Started
      link: /install
    - theme: alt
      text: 15-Minute Tutorial
      link: /tutorial
    - theme: alt
      text: Language
      link: /language/program
    - theme: alt
      text: Cheatsheet
      link: /language/cheatsheet

features:
  - title: Checked Execution Contexts
    details: Every function and block tracks its required executor (this), position (at), and dimension (in). Using ~ or ^ without a position—or after tp @s moved the executor—is caught before the game runs.
  - title: Vanilla Commands First-Class
    details: Write vanilla 26.3 commands directly as statements. Each line is checked against the embedded Brigadier command tree and registries, with ${expr} splices for scores, storage, selectors, and text components.
  - title: Static Command-Chain & Tick Budgets
    details: seam cost computes symbolic worst-case command counts per function and per tick (--tick). Pair assume count(@e[...]) <= k with cost <= N to turn tick-limit blowups into compile errors.
  - title: Events, Triggers & Coroutines
    details: React to player actions, criteria, /trigger, and score changes with on handlers, schedule periodic work with every <time>, and write multi-tick sequences with async fn and await.
  - title: Watched Debug, Zero-Cost Release
    details: requires, ensures, and invariant clauses—plus automatic watches for integer overflow, division by zero, and non-finite floats—report violations to chat in --debug builds and compile away in release.
  - title: Multi-File Modules & Pack Interop
    details: Split projects across files with import, bind external functions and objectives with extern fn and in "...", and merge existing data packs at build time with --merge.
---

## At a glance

A Seam program combines vanilla commands, typed functions, event handlers, and
entity classes in a single namespace:

```seam
namespace boss_fight

const BASE_DAMAGE = 5

entity Boss : minecraft:zombie {
    score hp: int = 500
    tag   enraged
    invariant hp >= 0

    fn hit(dmg: int) when hp > 0
        requires dmg > 0
        ensures  hp == old(hp) - dmg || hp == 0
    {
        hp = max(hp - dmg, 0)
        if hp < 100 && !enraged {
            enraged = true
            start phase2()
        }
        if let a = this.attacker at a {
            particle minecraft:angry_villager ~ ~2 ~ 0 0 0 0 5
        }
    }

    fn burst() at this {
        anchored eyes {
            particle minecraft:flame ^ ^ ^1 1 1 1 0 50
        }
    }

    async fn phase2() at this {
        tellraw @a "The boss is enraged"
        await 40t
        for i in 0..3 {
            burst()
            await 10t
        }
        await until hp == 0
        kill @s
    }
}

on Player.kill of Boss {
    tellraw @a "${this} defeated the boss!"
}

fn pulse() at
    assume count(@e[Boss, distance <= 10]) <= 8
    cost <= 160
{
    for b in @e[Boss, distance <= 10] { b.hit(BASE_DAMAGE) }
}
```

When you run `seam build`, the compiler checks every context requirement,
evaluates the symbolic command-chain cost against `cost <= 160`, and emits
readable `.mcfunction` and advancement files for Java Edition 26.3 (pack format
`121.0`):

```mcfunction
# boss_fight:pulse  { at }
scoreboard players set #boss.hit.dmg boss_fight.seam 5
execute as @e[type=zombie,tag=boss_fight.Boss,distance=..10,scores={hp=1..}] run function boss_fight:boss/hit

# boss_fight:boss/hit  { this: Boss }
execute unless score @s hp matches 1.. run return 0
execute store result score @s hp run compute default integer {type:"minecraft:max",inputs:[{type:"minecraft:sub",left:{type:"minecraft:score",target:"this",score:"hp"},right:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#boss.hit.dmg"},score:"boss_fight.seam"}},0]}
execute if score @s hp matches ..99 unless entity @s[tag=enraged] run function boss_fight:boss/hit.0
execute on attacker at @s run particle minecraft:angry_villager ~ ~2 ~ 0 0 0 0 5
```

## Where to go next

- **[Getting Started](./install.md)** — Install the compiler and the VS Code extension, build a first pack, load it into a world.
- **[15-Minute Tutorial](./tutorial.md)** — Build your first Seam programs step by step, from context errors to events, multi-tick coroutines, and debug contracts.
- **[Migrating a Data Pack](./migration.md)** — Adopt Seam incrementally alongside an existing `.mcfunction` data pack using `--merge`, `extern fn`, and `in "..."` bindings.
- **[Language](./language/program.md)** — Thirteen pages, each the forms and tables of one topic followed by its rules: programs and files, entities, values and locations, functions and context rows, statements, vanilla commands, selectors, coroutines, contracts and cost, events.
- **[Cheatsheet](./language/cheatsheet.md)**, **[Grammar](./language/grammar.md)** and **[Glossary](./glossary.md)** — One screen of forms, the EBNF, and the terms.
- **[Command-Line Reference](./cli.md)** — `seam check`, `seam build`, `seam cost`, their flags, the output directory, and how to read the cost tables.
- **[Security Considerations](./security.md)** — What the compiler checks and what it cannot: player input, other data packs, debug builds, cut chains, and what the world keeps.
- **[Compiler Internals & Game Model](./internals.md)** — Five-stage compilation pipeline, the Java Edition 26.3 game model, runtime ABI, and benchmark cost weights.
- **[Roadmap](./roadmap.md)** — Planned milestones toward `v1.0.0`; what each release contained is in the [changelog](https://github.com/nusu-github/seam/blob/main/CHANGELOG.md).
- **[Examples](https://github.com/nusu-github/seam/tree/main/examples#readme)** — Ten programs ordered by complexity, from a gaze particle effect to a ray tracer and a boids flock.
