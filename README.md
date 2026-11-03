# Seam

**[Documentation](https://nusu-github.github.io/seam/)** ·
**[15-Minute Tutorial](https://nusu-github.github.io/seam/tutorial.html)** ·
**[Syntax & Built-ins](https://nusu-github.github.io/seam/syntax.html)** ·
**[Language Specification](https://nusu-github.github.io/seam/spec.html)** ·
**[Roadmap](https://nusu-github.github.io/seam/roadmap.html)** ·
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

## Installation and editor support

### Prebuilt binaries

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

### VS Code extension

Each release includes `seam-language-<version>.vsix`, which provides TextMate
syntax highlighting for `.seam` files ([`editors/vscode`](editors/vscode/README.md)):

```sh
code --install-extension seam-language-<version>.vsix
```

---

## CLI usage

| Command | Description |
|---|---|
| `seam check <file.seam>` | Parses, type-checks, and lowers `<file.seam>` (and any imported files) as a release build, printing diagnostics and verifying all `cost <= N` budgets. |
| `seam build <file.seam> -o <dir>` | Writes the compiled data pack to `<dir>` and prints function costs.<br>• `--debug`: Emits runtime checks for `requires`, `ensures`, `invariant`, `assume`, and watched arithmetic.<br>• `--merge <pack-dir>` (repeatable): Merges a hand-written data pack directory into `<dir>`, combining shared function tag JSON files.<br>• `--chain-limit <N>`: Adds `<ns>:_rt/chain_limit`, holding `gamerule max_command_sequence_length <N>`, first in `#minecraft:load`, so the chains that start after it (`<ns>:load` among them) run under the new limit. |
| `seam cost <file.seam>` | Prints the symbolic worst-case `chain` cost of every function (`--tick` aggregates per-tick entry points and selector scans; `--debug` inspects the debug build). |

### Reading `seam cost`

Each line is the worst-case number of commands the game counts against
`max_command_sequence_length` when the function runs, as measured on a 26.3
server:

```text
cost demo:legacy = 2 + ?
cost demo:tick = 5 + |@a| + ?
cost demo:load = 2
```

- **`|@a|`** is the number of entities the selector matches at run time,
  forks of a vanilla `execute as @a ...` included.
- **`+ ?`** marks a cost the compiler cannot count: here `legacy` runs
  `function other:legacy`, a function of another pack whose lines it does not
  see, so the cost of every caller is open as well. A `cost <= N` clause over
  such a function is an error.

The [syntax reference](docs/syntax.md#reading-seam-cost-and-seam-cost---tick-output)
explains the per-tick table of `seam cost --tick`.

> [!WARNING]
> **Note on output directories:** `seam build` owns `<dir>/data/<ns>/function/` and `<dir>/data/<ns>/advancement/on/`, clearing them before writing so renamed functions or handlers leave no stale files behind. Keep hand-written data pack files in a separate directory and pass `--merge <pack-dir>`.

---

## Documentation and examples

The full documentation is published at **[https://nusu-github.github.io/seam/](https://nusu-github.github.io/seam/)**
(and attached to each release as an offline HTML and LLM Markdown archive,
`seam-docs-<version>.zip`):

- **[15-Minute Tutorial](docs/tutorial.md):** Self-contained hands-on guide from
  context errors to events, coroutines, and debug contracts.
- **[Migrating a Data Pack](docs/migration.md):** Incremental adoption using
  `--merge`, `extern fn`, `in "..."` bindings, and lifting `.mcfunction` files
  into Seam one function at a time.
- **[Roadmap](docs/roadmap.md):** Release history (`v0.1.0`, `v0.2.0`), current
  `v0.3.0` scope, and planned milestones toward `v1.0.0`.
- **[Syntax, Built-ins & CLI Reference](docs/syntax.md):** Quick-lookup tables
  for statements, operators, built-in functions, entity relations, selectors,
  events, CLI options, and the EBNF grammar.
- **[Language Specification](docs/spec.md):** Normative rules for context rows,
  value locations, multiplicity tiers, contracts, coroutines, events, and cost
  accounting.
- **[Compiler Internals & Game Model](docs/internals.md):** Five-stage pipeline,
  measured 26.3 server facts, runtime ABI, and benchmark cost weights.
- **[Examples (`examples/`)](examples/README.md):** Self-contained programs
  ordered from a 20-line gaze particle effect (`01_gaze.seam`) to a 32-bit float
  ray tracer (`09_raytrace.seam`) and boids simulation (`10_boids.seam`).

### Skip Seam when

Seam is one tool among several, and the wrong one in these cases:

- **Your pack is small and an editor's checks are enough.** Spyglass catches
  typos and malformed arguments in plain `.mcfunction`, with no build step.
- **You want ready-made helpers:** raycasts, schedulers, GUIs, a math library.
  Bookshelf is a library of those for vanilla data packs. Seam ships none, but
  a Seam pack can install next to Bookshelf and call it
  ([`tools/programs/bookshelf.seam`](tools/programs/bookshelf.seam)).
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

## Working on the compiler

The compiler is a Cargo workspace of eight crates ordered by dependency:

| Crate | Responsibility | Depends on |
|---|---|---|
| [`crates/seam-base`](crates/seam-base) | Source spans (`source`), diagnostics (`diag`), execution context rows (`ctx`), value locations and multiplicities (`types`) | `codespan-reporting` |
| [`crates/seam-mc`](crates/seam-mc) | Java Edition 26.3 representations: SNBT literals, score/storage paths, inline number providers and predicates, selector keys, embedded Brigadier command tree and registries, command-line parser, and context scanner | `serde_json` |
| [`crates/seam-syntax`](crates/seam-syntax) | Lexer, AST, and recursive-descent parser for [docs/syntax.md](docs/syntax.md) | `seam-base`, `seam-mc`, `logos` |
| [`crates/seam-check`](crates/seam-check) | Name resolution, context row checking, type/location/multiplicity checking, contract validation, and async rules | `seam-base`, `seam-mc`, `seam-syntax`, `petgraph` |
| [`crates/seam-mir`](crates/seam-mir) | Mid-level command graph (`mir`), symbolic chain cost calculator (`cost`), data pack emitter (`emit`), and worked-example test oracle (`examples`) | `seam-base`, `seam-mc`, `serde_json` |
| [`crates/seam-lower`](crates/seam-lower) | Lowering from checked AST to MIR: debug contract wrappers (`contract`), coroutine state machines (`coroutine`), and provider/predicate selection (`provider`) | all of the above |
| [`crates/seam`](crates/seam) | Public compiler facade re-exporting all pipeline stages and end-to-end snapshot tests | all of the above |
| [`crates/seam-cli`](crates/seam-cli) | The `seam` CLI binary (`check`, `build`, `cost`, `example`) | `seam`, `clap`, `serde_json` |

### Running tests and building docs locally

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm --prefix docs run build
```

Golden snapshot tests in `crates/seam/tests/` use [insta](https://insta.rs) to
pin the compiled release and debug output of every lowering rule and example
program.

### Server verification (`tools/mcserver.py` and `bench/`)

The compiler's 26.3 game model and generated packs are verified against a
headless 26.3 dedicated server using [`tools/mcserver.py`](tools/mcserver.py)
and the automated test scenarios in `tools/scenarios/*.txt` (requires Java 25
and acceptance of the Minecraft EULA):

```sh
python tools/mcserver.py setup server
python tools/mcserver.py setup-carpet server-carpet   # Fabric + Carpet for player-action scenarios
cargo run -p seam-cli -- build examples/boss.seam -o target/seam-boss-debug --debug
python tools/mcserver.py run server tools/scenarios/boss-debug.txt --pack target/seam-boss-debug --report server/reports/boss-debug
```

Facts that need players (advancement rewards, criteria objectives, logins) are
measured on a second server with the Fabric loader and the Carpet mod, whose
fake players stand in for a client; the shipped pack stays vanilla. Most
`facts-events-*`, `facts-leave-*` and `facts-opt-*` scenarios run there, on
packs generated by `tools/gen_*.py`; each scenario's header names its server and pack:

```sh
python tools/mcserver.py setup-carpet server-carpet
python tools/gen_events_pack.py
python tools/mcserver.py run server-carpet tools/scenarios/facts-events-1.txt --pack tools/packs/seam-test-events --report server/reports/facts-events-1
```

A fake player disconnects when it dies, so what happens between a death and the
respawn, a kick or a timeout needs a client. [`tools/mcclient.py`](tools/mcclient.py)
speaks just enough of the protocol to stay connected as a player on the vanilla
server, driven from a scenario by `!client <name> join`, `respawn`, `cmd <command>`,
`mute` and `quit` (`tools/scenarios/events2.txt`, `facts-events-11.txt`).

Which scenario verifies which fact, what a fake player cannot do, and the
pitfalls of measuring on these servers are listed in
[Compiler Internals & Game Model, section 6](docs/internals.md#6-server-verification).

[`bench/`](bench/README.md) contains the benchmark data pack used to measure the
relative execution weights of scoreboard operations, inline providers,
predicates, storage writes, macros, and selector forks on a 26.3 server.

---

## License

The compiler, tools, benchmarks, and documentation are released under the
[BSD 2-Clause License](LICENSE). Any data pack generated by `seam build`
(including its emitted `_rt/` and `_dbg/` helper functions) is yours without
attribution requirements. Embedded Minecraft command and registry names are game
data; see [NOTICE](NOTICE).
