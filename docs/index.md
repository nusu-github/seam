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
      text: Language Specification
      link: /spec
    - theme: alt
      text: Surface Syntax
      link: /syntax
    - theme: alt
      text: Migrate a Data Pack
      link: /migration

features:
  - title: Checked Execution Contexts
    details: Every function and block tracks its required executor (this), position (at), and dimension (in). Using ~ or ^ without a position—or after tp @s moved the executor—is caught before the game runs.
  - title: Vanilla Commands First-Class
    details: Write vanilla 26.3 commands directly as statements. Each line is checked against the embedded Brigadier command tree and registries, with ${expr} splices for scores, storage, selectors, and text components.
  - title: Static Command-Chain Budgets
    details: seam cost computes symbolic worst-case command counts against max_command_sequence_length. Pair assume count(@e[...]) <= k with cost <= N to turn tick-limit blowups into compile errors.
  - title: Multi-Tick Coroutines
    details: Write multi-tick sequences top to bottom with async fn, await 40t, and await until hp == 0. The compiler lowers them into game-time state machines that survive chunk unloads and cancel cleanly on /reload.
  - title: Watched Debug, Zero-Cost Release
    details: requires, ensures, and invariant clauses—plus automatic watches for integer overflow, division by zero, and non-finite floats—report violations to chat in --debug builds and compile away in release.
  - title: Incremental Adoption (--merge)
    details: Keep your existing data pack untouched and merge a Seam program alongside it at build time. Call across the boundary by stable function names and lift functions into Seam one at a time.
---

## At a glance

A Seam program is a file of vanilla commands, functions, and entity classes.
The world side is objects (entities and the execution context), the computation
side is expressions (`score`, `nbt`, `const`), and the seam between them is
explicit in the source:

```seam
namespace boss_fight

const BASE_DAMAGE = 5

entity Boss : minecraft:zombie {
    score hp: int = 500
    tag   enraged
    invariant hp >= 0

    fn hit(dmg: int)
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

    async fn phase2() {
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

fn pulse() at
    assume count(@e[Boss, distance <= 10]) <= 8
    cost <= 150
{
    for b in @e[Boss, distance <= 10] { b.hit(BASE_DAMAGE) }
}
```

When you run `seam build`, the compiler checks every context requirement,
evaluates the symbolic command-chain cost against `cost <= 150`, and emits
readable `.mcfunction` files for Java Edition 26.3 (pack format `121.0`):

```mcfunction
# boss_fight:pulse  { at }
scoreboard players set #boss.hit.dmg boss_fight.seam 5
execute as @e[type=zombie,tag=boss_fight.Boss,distance=..10] run function boss_fight:boss/hit

# boss_fight:boss/hit  { this: Boss }
execute store result score @s hp run compute default integer {type:"minecraft:max",inputs:[{type:"minecraft:sub",left:{type:"minecraft:score",target:"this",score:"hp"},right:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#boss.hit.dmg"},score:"boss_fight.seam"}},0]}
execute if score @s hp matches ..99 unless entity @s[tag=enraged] run function boss_fight:boss/hit.1
execute on attacker at @s run particle minecraft:angry_villager ~ ~2 ~ 0 0 0 0 5
```

## Installing and CLI

Each release on the [releases page](https://github.com/nusu-github/seam/releases)
provides prebuilt archives for Windows x64, Linux x64, and macOS (Apple Silicon
and Intel), alongside `seam-language-<version>.vsix` (syntax highlighting for
VS Code) and `seam-docs-<version>.zip` (offline HTML and LLM Markdown bundle).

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
| `seam check <file>` | Parses, type-checks, and lowers the file as a release build, printing diagnostics and verifying all `cost <= N` budgets. |
| `seam build <file> -o <dir>` | Writes the data pack to `<dir>` and prints function costs. `--debug` adds runtime checks for `requires`, `ensures`, `invariant`, `assume`, and arithmetic overflow/non-finite floats. `--merge <pack-dir>` (repeatable) merges a hand-written data pack alongside the generated files. |
| `seam cost <file>` | Prints the symbolic worst-case `chain` cost of every function (`--debug` for the debug build). |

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
| 4 · Math | [`05_wisp.seam`](https://github.com/nusu-github/seam/blob/main/examples/05_wisp.seam) | `nbt` floats, `sin` and `cos` providers, `dyn`, and `at` vs `at this` |
| 5 · Showcase | [`06_bullets.seam`](https://github.com/nusu-github/seam/blob/main/examples/06_bullets.seam) | `assume count(...)` and `cost <= N`: proving a tick budget at compile time |
| 5 · Showcase | [`07_mandelbrot.seam`](https://github.com/nusu-github/seam/blob/main/examples/07_mandelbrot.seam) | Spreading a heavy nested loop across ticks with a single `await` |
| 5 · Showcase | [`08_hanoi.seam`](https://github.com/nusu-github/seam/blob/main/examples/08_hanoi.seam) | Recursive functions with automatic NBT stack frame management |
| 5 · Showcase | [`09_raytrace.seam`](https://github.com/nusu-github/seam/blob/main/examples/09_raytrace.seam) | 32-bit float providers, recursive reflection, and `await` rendering a scene |
| 5 · Showcase | [`10_boids.seam`](https://github.com/nusu-github/seam/blob/main/examples/10_boids.seam) | Quadratic flock interactions, entity captures (`let me = this`), and cost scaling |

## Skip Seam when

Seam is built for a specific niche—entity-heavy data packs where execution
contexts, per-entity state, and tick command budgets are worth checking statically.
Another tool is a better fit when:

- **Your pack is small and editor checks are enough.** Spyglass catches typos
  and malformed arguments in plain `.mcfunction` with no build step.
- **You want ready-made gameplay helpers.** Bookshelf provides raycasts, math,
  and schedules for vanilla packs; Seam ships no standard library of helpers
  (though it can call into Bookshelf via `--merge`).
- **Your world runs a version before Java Edition 26.3.** Seam relies on
  `/compute` and the 26.3 number provider registries.
- **Your server can run mods.** A mod reaches the entire game engine; a data
  pack only reaches what commands expose.
- **Compile-time code generation is your primary goal.** Tools like `bolt` and
  `mc-build` specialize in unrolling templates into many files.
- **You want an interactive step debugger.** Sniffer and CommandCrafter step
  through running commands; Seam's `--debug` mode reports contract violations
  to chat.

## Documentation for LLMs

This documentation site generates standardized Markdown endpoints for AI coding
assistants (Cursor, Claude Code, Antigravity, custom RAG pipelines):

- [`llms.txt`](./llms.txt) — Concise index of all documentation pages and raw
  `.md` files following the [llmstxt.org](https://llmstxt.org/) standard.
- [`llms-full.txt`](./llms-full.txt) — Complete specification, syntax reference,
  tutorial, migration guide, and compiler internals concatenated into a single
  Markdown file for one-shot context ingestion.
