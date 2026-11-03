---
layout: home

hero:
  name: Seam
  text: A typed language for Minecraft data packs
  tagline: Designed around the execution model of mcfunction — explicit execution contexts, typed value locations, selector multiplicities, static command-chain budgets, and multi-tick coroutines for Java Edition 26.3.
  actions:
    - theme: brand
      text: 15-Minute Tutorial
      link: /tutorial
    - theme: alt
      text: Syntax & Built-ins
      link: /syntax
    - theme: alt
      text: Language Specification
      link: /spec
    - theme: alt
      text: Migrate a Data Pack
      link: /migration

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

## Installation and CLI

Each release on the [releases page](https://github.com/nusu-github/seam/releases)
provides prebuilt archives for Windows x64, Linux x64, and macOS (Apple Silicon
and Intel), alongside `seam-language-<version>.vsix` (syntax highlighting for
VS Code) and `seam-docs-<version>.zip` (offline HTML and Markdown documentation).

With Rust 1.88 or later installed, you can also install via `cargo`:

```sh
# Install prebuilt binary via cargo-binstall
cargo binstall --git https://github.com/nusu-github/seam seam-cli

# Or build from source
cargo install --git https://github.com/nusu-github/seam seam-cli
```

The `seam` CLI has three everyday commands:

| Command | Description |
|---|---|
| `seam check <file>` | Parses, type-checks, and lowers `<file>` (and any imported files) as a release build, printing diagnostics and verifying all `cost <= N` budgets. |
| `seam build <file> -o <dir>` | Writes the data pack to `<dir>` and prints function costs. `--debug` adds runtime checks for `requires`, `ensures`, `invariant`, `assume`, and arithmetic overflow or non-finite floats. `--merge <pack-dir>` (repeatable) merges a hand-written data pack alongside the generated files. `--chain-limit <N>` sets `gamerule max_command_sequence_length N` in `<ns>:_rt/chain_limit`, first in `#minecraft:load`. |
| `seam cost <file>` | Prints the symbolic worst-case `chain` cost of every function (`--tick` aggregates per-tick entry points and selector scans; `--debug` inspects the debug build). |

## Example programs

The [`examples/`](https://github.com/nusu-github/seam/tree/main/examples)
directory in the repository contains ten self-contained programs ordered by
complexity, all verified against a headless 26.3 server:

| Level | Program | What it demonstrates |
|---|---|---|
| 1 · Play | [`01_gaze.seam`](https://github.com/nusu-github/seam/blob/main/examples/01_gaze.seam) | Vanilla commands as statements; `at` and `anchored eyes` context checking |
| 2 · Time | [`02_rocket.seam`](https://github.com/nusu-github/seam/blob/main/examples/02_rocket.seam) | `async fn`, `await <time>`, and loops across ticks on any entity |
| 3 · World | [`03_slime_king.seam`](https://github.com/nusu-github/seam/blob/main/examples/03_slime_king.seam) | `if let` on `this.attacker`, `summon` constructors, and `result of` |
| 4 · Safety | [`04_shop.seam`](https://github.com/nusu-github/seam/blob/main/examples/04_shop.seam) | `requires`, `ensures`, `old()`, `result`, and `--debug` chat reports |
| 4 · Math | [`05_wisp.seam`](https://github.com/nusu-github/seam/blob/main/examples/05_wisp.seam) | `nbt` floats, `sin` and `cos` providers, `dyn`, `at` vs `at this`, and the price tag of an `nbt` field read every tick |
| 5 · Showcase | [`06_bullets.seam`](https://github.com/nusu-github/seam/blob/main/examples/06_bullets.seam) | `assume count(...)` and `cost <= N`: proving a tick budget at compile time |
| 5 · Showcase | [`07_mandelbrot.seam`](https://github.com/nusu-github/seam/blob/main/examples/07_mandelbrot.seam) | Spreading a heavy nested loop across ticks with a single `await` |
| 5 · Showcase | [`08_hanoi.seam`](https://github.com/nusu-github/seam/blob/main/examples/08_hanoi.seam) | Recursive functions with automatic NBT stack frame management |
| 5 · Showcase | [`09_raytrace.seam`](https://github.com/nusu-github/seam/blob/main/examples/09_raytrace.seam) | 32-bit float providers, recursive reflection, and `await` rendering a scene |
| 5 · Showcase | [`10_boids.seam`](https://github.com/nusu-github/seam/blob/main/examples/10_boids.seam) | Quadratic flock interactions, entity captures (`let me = this`), cost scaling, and the price tag of writing `Pos` every tick |

Builds of `03_slime_king`, `05_wisp` and `10_boids` print warnings on purpose:
they read or write NBT every tick, and the
[examples README](https://github.com/nusu-github/seam/tree/main/examples#warnings-three-examples-print-on-purpose)
says what each costs and how to avoid it.

## Where to go next

- **[15-Minute Tutorial](./tutorial.md)** — Build your first Seam programs step by step, from context errors to events, multi-tick coroutines, and debug contracts.
- **[Migrating a Data Pack](./migration.md)** — Adopt Seam incrementally alongside an existing `.mcfunction` data pack using `--merge`, `extern fn`, and `in "..."` bindings.
- **[Roadmap](./roadmap.md)** — Planned milestones toward `v1.0.0`; what each release contained is in the [changelog](https://github.com/nusu-github/seam/blob/main/CHANGELOG.md).
- **[Syntax, Built-ins & CLI Reference](./syntax.md)** — Quick-lookup tables for statements, operators, built-in functions, entity relations, selectors, events, CLI flags, and the EBNF grammar.
- **[Language Specification](./spec.md)** — Complete semantics of execution context rows, value locations, multiplicity tiers, contracts, coroutines, events, and cost accounting.
- **[Compiler Internals & Game Model](./internals.md)** — Five-stage compilation pipeline, the Java Edition 26.3 game model, runtime ABI, and benchmark cost weights.
