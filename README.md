# Seam

**[Documentation](https://nusu-github.github.io/seam/)** ·
**[15-Minute Tutorial](https://nusu-github.github.io/seam/tutorial.html)** ·
**[Language](https://nusu-github.github.io/seam/language/program.html)** ·
**[Cheatsheet](https://nusu-github.github.io/seam/language/cheatsheet.html)** ·
**[Changelog](CHANGELOG.md)** ·
**[Releases](https://github.com/nusu-github/seam/releases)**

Seam is a statically typed language that compiles to **Minecraft Java Edition
26.3** data packs (pack format `121.0`). Rather than adapting a general-purpose
language to Minecraft, Seam is designed directly around the execution model of
`mcfunction`:

- **Checked execution contexts:** Every function and block tracks its required
  executor (`this` / `as`), execution position (`at` / `at this`), and dimension
  (`in`). Using `~` or `^` without a position—or after `tp @s` moved the
  executor—is caught at compile time.
- **Typed value locations:** Variables and fields explicitly declare where they
  live (`score`, `nbt`, `const`, or entity `tag`), making storage costs and
  cross-location moves visible in source.
- **Selector multiplicity:** Selectors and `execute on` relations are typed as
  single (`T`), optional (`T?`), or lazy queries (`Query<T>`).
- **First-class vanilla commands:** Vanilla 26.3 commands are written directly
  as statements, validated against the embedded Brigadier command tree and
  code-defined registries, and enhanced with `${expr}` splices for scores,
  storage, selectors, and JSON text components.
- **Static command-chain & tick budgets:** `seam cost` computes symbolic
  worst-case command counts per function and per tick (`--tick`) against
  `max_command_sequence_length`. Pairing `assume count(@e[...]) <= k` with
  `cost <= N` turns tick-limit blowups into compile errors.
- **Events, periodic tasks & coroutines:** `on Player.<event>`, `on trigger`,
  and `on change <field>` handlers, `every <time>` schedules, and `async fn` /
  `await` coroutines compile to advancement rewards, criteria scans, and
  game-time state machines that survive chunk unloads and `/reload`.
- **Watched debug builds:** `requires`, `ensures`, and `invariant` contracts—plus
  automatic runtime watches for 32-bit integer overflow, division by zero, and
  non-finite floats—report violations to in-game chat in `--debug` builds and
  compile away to zero commands in release builds.
- **Multi-file modules & pack interop:** Split projects across files with
  `import "<path>"`, bind external functions and objectives with `extern fn` and
  `in "..."`, and merge existing data packs with `--merge`.

---

## At a glance

```rust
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

Running `seam build` verifies all context requirements and static cost budgets,
then emits readable `.mcfunction` and advancement files:

```sh
# boss_fight:pulse  { at }
scoreboard players set #boss.hit.dmg boss_fight.seam 5
execute as @e[type=zombie,tag=boss_fight.Boss,distance=..10,scores={hp=1..}] run function boss_fight:boss/hit

# boss_fight:boss/hit  { this: Boss }
execute unless score @s hp matches 1.. run return 0
execute store result score @s hp run compute default integer {type:"minecraft:max",inputs:[{type:"minecraft:sub",left:{type:"minecraft:score",target:"this",score:"hp"},right:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#boss.hit.dmg"},score:"boss_fight.seam"}},0]}
execute if score @s hp matches ..99 unless entity @s[tag=enraged] run function boss_fight:boss/hit.0
execute on attacker at @s run particle minecraft:angry_villager ~ ~2 ~ 0 0 0 0 5
```

---

## Installation

Each release on the [releases page](https://github.com/nusu-github/seam/releases)
provides archives for Windows x64, Linux x64, and macOS (Apple Silicon and
Intel), along with `sha256sums.txt`. Unpack the archive and place `seam` on your
`PATH`. Windows may show a SmartScreen warning the first time you run it,
because the binary is not signed.

With Rust 1.88 or later installed, you can also install via Cargo:

```sh
# Install prebuilt binary via cargo-binstall
cargo binstall --git https://github.com/nusu-github/seam seam-cli

# Or build from source
cargo install --git https://github.com/nusu-github/seam seam-cli
```

Each release also includes `seam-language-<version>.vsix`, which provides
syntax highlighting for `.seam` files in VS Code
([`editors/vscode`](editors/vscode/README.md)):

```sh
code --install-extension seam-language-<version>.vsix
```

---

## CLI

| Command | Description |
|---|---|
| `seam check <file.seam>` | Parses, type-checks, and lowers `<file.seam>` (and any imported files), printing diagnostics and verifying all `cost <= N` budgets. |
| `seam build <file.seam> -o <dir>` | Writes the compiled data pack to `<dir>` and prints function costs. `--debug` adds the runtime contract and arithmetic checks; `--merge <pack-dir>` (repeatable) merges a hand-written data pack into the output; `--chain-limit <N>` sets `max_command_sequence_length` on load. |
| `seam cost <file.seam>` | Prints the symbolic worst-case chain cost of every function; `--tick` prints the per-tick and per-event tables. |

`seam build` owns `<dir>/data/<ns>/function/` and `<dir>/data/<ns>/advancement/on/`
and clears them before writing. Keep hand-written data pack files in a separate
directory and pass `--merge <pack-dir>`. The flags and the cost output are
described in the [Command-Line Reference](https://nusu-github.github.io/seam/cli.html).

---

## Documentation and examples

The full documentation is published at **[https://nusu-github.github.io/seam/](https://nusu-github.github.io/seam/)**
(and attached to each release as an offline HTML and LLM Markdown archive,
`seam-docs-<version>.zip`):

- **[Getting Started](docs/install.md):** Install the compiler, build a first
  pack, load it into a world.
- **[15-Minute Tutorial](docs/tutorial.md):** Self-contained hands-on guide from
  context errors to events, coroutines, and debug contracts.
- **[Migrating a Data Pack](docs/migration.md):** Incremental adoption using
  `--merge`, `extern fn`, `in "..."` bindings, and lifting `.mcfunction` files
  into Seam one function at a time.
- **[Language](docs/language/program.md):** Thirteen pages, each the forms and
  tables of one topic followed by its rules: programs and files, entities,
  values and locations, functions and context rows, statements, vanilla
  commands, selectors, coroutines, contracts and cost, events; plus a
  [cheatsheet](docs/language/cheatsheet.md) and the
  [grammar](docs/language/grammar.md).
- **[Command-Line Reference](docs/cli.md):** `seam check`, `seam build`,
  `seam cost`, their flags, the output directory, and how to read the cost
  tables.
- **[Security Considerations](docs/security.md):** What the compiler checks
  and what it cannot: player input, other data packs, debug builds, cut
  chains, and what the world keeps.
- **[Compiler Internals & Game Model](docs/internals.md):** Five-stage pipeline,
  the 26.3 game model, runtime ABI, and benchmark cost weights.
- **[Roadmap](docs/roadmap.md):** Planned milestones toward `v1.0.0`; the
  [changelog](CHANGELOG.md) says what each release contained.
- **[Examples (`examples/`)](examples/README.md):** Self-contained programs
  ordered from a 20-line gaze particle effect (`01_gaze.seam`) to a 32-bit float
  ray tracer (`09_raytrace.seam`) and boids simulation (`10_boids.seam`).

### Skip Seam when

Seam is one tool among several, and the wrong one in these cases:

- **Your pack is small and an editor's checks are enough.** Spyglass catches
  typos and malformed arguments in plain `.mcfunction`, with no build step.
- **You want ready-made helpers:** raycasts, schedulers, GUIs, a math library.
  Bookshelf is a library of those for vanilla data packs. Seam ships none, but
  a Seam pack can install next to Bookshelf and call it (see
  [Migrating a Data Pack](docs/migration.md)).
- **Your world runs a version before 26.3.** The compiler targets one release
  and relies on `/compute` and the number providers that arrived with it.
- **Your server can run mods.** A mod reaches anything in the game; a data
  pack, and so Seam, reaches only what commands reach.
- **Build-time generation is the main thing you need:** loops unrolled into
  commands, tables computed when the pack is built, many files from one
  template. bolt and mc-build are built for that; Seam generates what its
  constructs need and no more.
- **You want to step through commands as they run.** Sniffer and
  CommandCrafter debug a running pack; Seam's debug build reports contract
  violations to chat and stops there.

Seam is for the rest: packs with entity-heavy `tick` work, where the context of
each command, the chain cost of each function and the state on each entity are
worth checking before the game runs.

Questions and ideas are welcome in
[Discussions](https://github.com/nusu-github/seam/discussions); bugs go to
[Issues](https://github.com/nusu-github/seam/issues).

---

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) explains how to build and test the
compiler, run the headless test servers, and cut a release;
[AGENTS.md](AGENTS.md) holds the workflow and the documentation policy.

---

## License

The compiler, tools, benchmarks, and documentation are released under the
[BSD 2-Clause License](LICENSE). Any data pack generated by `seam build`
(including its emitted `_rt/` and `_dbg/` helper functions) is yours without
attribution requirements. Embedded Minecraft command and registry names are game
data; see [NOTICE](NOTICE).
