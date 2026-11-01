# Seam

Seam is a language that compiles to Minecraft Java Edition data packs. It is
designed around the execution model of mcfunction rather than around an
existing language: every function declares which execution context it needs
(an executor, a position, a dimension), values are typed by where they live
(a scoreboard, NBT storage, an entity), selectors carry their multiplicity,
every function has a command cost the compiler reports, and a function can
run across several ticks. The name refers to the boundary between the game
world and the computation, which the source makes explicit.

Status: version 1 of the design is implemented and verified on a 26.3
dedicated server; the language is still changing (0.x). Target: Java
Edition 26.3. The pack that `seam build` writes is pinned to the pack
format of the 26.3 release, and the compiler moves to a newer release only
after its scenarios have passed there (D1 in `docs/decisions.md`).

The sections below are written for three kinds of reader: someone who
makes data packs and wants to [write a program](#writing-a-program) in
Seam, someone who wants to [work on the compiler](#working-on-the-compiler),
and someone who wants to know which facts about the game the compiler
relies on and [how they were verified](#verifying-against-the-game).

## Writing a program

### Installing

Each release on the
[releases page](https://github.com/nusu-github/seam/releases) carries an
archive per platform (Windows x64, Linux x64, macOS on Apple silicon and on
Intel) with the `seam` binary, and a `sha256sums.txt` to check it against.
Unpack the archive and put `seam` on your `PATH`. Windows may show a
SmartScreen warning the first time, because the binary is not signed. With
Rust installed (1.88 or later), `cargo binstall --git
https://github.com/nusu-github/seam seam-cli` fetches the same archive,
`cargo install --path crates/seam-cli` builds the binary from a checkout,
and `cargo run -p seam-cli --` runs it from the checkout without
installing.

The same release carries `seam-language-<version>.vsix`, a VS Code
extension with syntax highlighting for `.seam` files
([editors/vscode](editors/vscode/README.md)): in VS Code, Extensions, the
`...` menu, "Install from VSIX...", or `code --install-extension
seam-language-<version>.vsix`. It is a grammar only; the diagnostics come
from `seam check`.

### A first program

A Seam program is a file of vanilla commands, functions and entity classes.
Vanilla commands are written as they are. For each one, the compiler works
out what it needs from the execution context and refuses to build a
function that does not provide it. This is `examples/01_gaze.seam`, less
its comments:

```
namespace gaze

const DISTANCE = 5

tick {
    for p in @a at p {
        anchored eyes {
            particle minecraft:flame ^ ^ ^${DISTANCE} 0 0 0 0 10
        }
    }
}

fn midas() as Entity at this {
    anchored eyes {
        setblock ^ ^ ^${DISTANCE} minecraft:diamond_block
    }
}
```

`^` needs a position, so if `at p` is deleted the build fails, where a
hand-written `execute as @a run particle ...` would run at the world spawn
without a word.

What this check is, precisely: the compiler reads a vanilla command
against the game's own command tree (embedded from the server jar's data
generator), so an unknown subcommand, a missing or extra argument, a
number out of its bounds, a misspelled item, block, entity type, effect or
particle id, an unknown selector key or a selector that may match several
entities where one is wanted is an error with a suggestion. It also reads
the arguments for what needs a context: `~` and `^` coordinates, `@s`,
`@p` and `@n`, distance-based selector keys, and the commands that act on
the executor or at its position when their target is left out, such as
`kill` or `particle`; an `execute` prefix provides to the rest of its
line what it establishes. A `function` argument in the program's own
namespace must name a function the program declares, and that function's
context must be provided where it runs. Text components, NBT, item
components and the ids of data-driven registries (enchantments, biomes,
...) are read for their shape only, and ids in other namespaces always
pass ([#13](https://github.com/nusu-github/seam/issues/13) lists what is
checked and what is not yet).

Build the example into a world:

```
seam build examples/01_gaze.seam -o <world>/datapacks/gaze
```

The compiler writes the pack and prints the chain cost of every function.
This is the number of commands the game counts against its
`max_command_sequence_length` limit when the function runs, as measured on
a server; `|@a|` stands for the number of players the selector matches,
forks of a vanilla `execute` included, and `+ ?` marks a cost the
compiler cannot count: a `function` of another pack, whose lines it does
not see (a `cost <= n` clause over such a function is an error).

```
cost gaze:midas = 3
cost gaze:tick = 4 + |@a|
cost gaze:load = 2
```

The generated functions read like the source. `gaze:midas` is one line,
`execute anchored eyes run setblock ^ ^ ^5 minecraft:diamond_block`, under a
comment that states its context. Then `/reload` in the world and
`/function gaze:midas` while looking at a block.

The `seam` binary has three commands for everyday use.

| Command | What it does |
|---|---|
| `seam check <file>` | parses, checks and lowers the file as a release build and prints the diagnostics; this also verifies every `cost <= n` clause in the file |
| `seam build <file> -o <dir>` | writes the data pack and prints the costs; `--debug` adds run-time checks of the `requires`, `ensures` and `invariant` clauses, whose reports go to chat; `--merge <pack-dir>` (repeatable) copies a hand-written pack laid out as `data/...` into the output next to the generated files, merging the `values` of a tag file both write and refusing any other shared path. The output directory belongs to the compiler: `data/<ns>/function/` is cleared before each build, with a warning naming the files of an earlier build that are not written again, so keep hand-written files in a `--merge` directory |
| `seam cost <file>` | prints the chain cost of every function; `--debug` for the debug build |

Where to read next:

- [examples/](examples/README.md): ten programs by level, from a flame on
  your gaze to a ray tracer, each with what to try in its header comment.
  [examples/boss.seam](examples/boss.seam) is the complete example of the
  syntax document.
- [docs/tutorial.md](docs/tutorial.md): fifteen minutes through the
  examples, from a vanilla line and its row error to a debug build's
  report, for someone who writes mcfunction.
- [docs/migration.md](docs/migration.md): how to bring an existing data
  pack over, one function at a time, and how the two call each other.
- [docs/syntax.md](docs/syntax.md): the surface syntax, with a grammar. The
  reference when you write.
- [docs/spec.md](docs/spec.md): what each construct means, what the checker
  requires, and what a construct costs. The reference when you want to know
  why a program is rejected or what a construct does.
- [docs/internals.md](docs/internals.md): how the compiler lowers Seam to
  Java Edition 26.3 commands, the game facts it rests on, and the benchmark
  weights.
- [Issues](https://github.com/nusu-github/seam/issues): the features
  deferred from version 1 and the known limitations.

### Skip Seam when

Seam is one tool among several, and the wrong one in these cases:

- Your pack is small and an editor's checks are enough. Spyglass catches
  the typos and the malformed arguments in plain `.mcfunction`, with no
  build step.
- You want ready-made helpers and interfaces: raycasts, schedulers, GUIs,
  a math library. Bookshelf is a library of those for vanilla data packs;
  Seam ships none and can call into it.
- Your world runs a version before 26.3. The compiler targets one release
  and relies on `/compute` and the number providers that arrived with it.
- Your server can run mods. A mod reaches anything in the game; a data
  pack, and so Seam, reaches what commands reach.
- Build-time generation is the main thing you need: loops unrolled into
  commands, tables computed when the pack is built, many files from one
  template. bolt and mc-build are built for that; Seam generates what its
  constructs need and no more.
- You want to step through commands as they run. Sniffer and
  CommandCrafter debug a running pack; Seam's debug build reports contract
  violations to chat and stops there.

What Seam is for is the rest: a pack with entity-heavy `tick` work where
the context of each command, the chain cost of each function and the
state on each entity are worth checking before the game runs.

## Working on the compiler

The compiler is a Cargo workspace of several crates. They are ordered by
dependency: each crate in the table depends only on crates above it, and
Cargo enforces that order. The split follows the pipeline (parse, check,
lower, emit), with one exception: `seam-mir` holds the command graph that
the lowering produces together with its cost model, its rendering as
mcfunction text and the pack writer, so it sits above `seam-lower`, which
produces it. The libraries read nothing from disk. The one place a library
writes is the pack writer, `Datapack::write_to`, which the CLI calls after
building the pack in memory; a language server could reuse everything up
to that point.

| Crate | Contents | Depends on |
|---|---|---|
| `crates/seam-base` | `source` (files, spans), `diag` (diagnostics and their rendering), `ctx` (execution context requirements and the check at each call), `types` (value locations, multiplicities) | `codespan-reporting` |
| `crates/seam-mc` | the text forms of Minecraft Java Edition 26.3, independent of the language: SNBT literals, score and storage paths, number providers and value-check predicates as trees rendered inline, score ranges, the selector keys, the vanilla command names, the embedded command tree and registries, the parse of a command line against them, and the scan that finds what a command line needs from its context | `serde_json` |
| `crates/seam-syntax` | tokens, the AST, the parser of `docs/syntax.md` | `seam-base`, `seam-mc`, `logos` |
| `crates/seam-check` | the checker: names, context requirements, types, multiplicities, contracts, the async rules; its result records the target of every call and the value of every constant for the lowering | `seam-base`, `seam-mc`, `seam-syntax`, `petgraph` |
| `crates/seam-mir` | `mir` (the command graph), `cost` (chain cost, symbolic in selector cardinalities), `emit` (the data pack and its writer), `examples` (the hand-built program of `docs/internals.md`'s worked example, used as a test oracle) | `seam-base`, `seam-mc`, `serde_json` |
| `crates/seam-lower` | the checked program to the command graph; `contract` adds the checks of a debug build, `coroutine` the state machines, `provider` the `compute` and predicate forms | all of the above |
| `crates/seam` | the facade: every stage re-exported under its pipeline stage name (`seam::syntax`, `seam::check`, `seam::lower`, `seam::emit`, ...), and the end-to-end tests | all of the above |
| `crates/seam-cli` | the `seam` binary: `check`, `build` (with `--merge`), `cost`, `example` | `seam`, `clap`, `serde_json` |

The pipeline runs end to end: the parser builds the AST, the checker
verifies names, context requirements, types, multiplicities, contracts and
the async rules, and the lowering turns the checked program into the
command graph that the emitter writes as a data pack. Section 1 of
[docs/internals.md](docs/internals.md) sketches the same pipeline.

The specification ([docs/spec.md](docs/spec.md)) and internals document
([docs/internals.md](docs/internals.md)) define the compiler's rules, and
the code cites them by section number wherever it implements a rule. A
change to what the compiler accepts or emits changes `docs/spec.md`,
`docs/internals.md` or `docs/syntax.md` in the same pull request, and a
decision taken against alternatives gets an entry in
[docs/decisions.md](docs/decisions.md). The open work is tracked in the
[issues](https://github.com/nusu-github/seam/issues): the features deferred
from version 1, the proposals from the design reviews, the optimization
plan, and the facts still to verify on the server.

Two things exist for testing rather than for use. The hand-built program in
`seam-mir`'s `examples` module is the worked example of
[docs/internals.md](docs/internals.md) written out command by command; a
test checks that the lowering of `examples/boss.seam` reproduces it
exactly, and `seam example boss` writes it as a pack for inspection. The
golden tests use [insta](https://insta.rs): the expected commands of
`crates/seam/tests/lower_rules.rs` are inline snapshots next to the source
that produces them, and `crates/seam/tests/examples.rs` pins the release and
debug pack of every program in `examples/` and `tools/programs/`. After an
intended change to the generated output, review the diffs with
`cargo insta review` (or accept them all with `cargo insta test --accept`);
`cargo install cargo-insta` provides the command. A refactor that must not
change the output leaves every snapshot untouched.

CI runs `cargo fmt --all --check`, `cargo clippy --workspace --all-targets
-- -D warnings`, `cargo test --workspace`, `seam check` over every
program in `examples/` and `tools/programs/`, and `cargo check` on the
minimum supported Rust version, 1.88. Changes under `docs/` also build and
deploy the VitePress documentation site (with Shiki highlighting from
`editors/vscode/syntaxes/seam.tmLanguage.json` and generated `llms.txt` /
`llms-full.txt` bundles) to GitHub Pages. A tag `v*` runs the release
workflow, which builds the binary for the four platforms of the Install
section, packages the VS Code extension and offline HTML/LLM documentation
archive (`seam-docs-<tag>.zip`), and attaches them and their checksums to
the tag's release, created as a draft when it does not exist yet. Locally:

```
cargo test --workspace
cargo run -p seam-cli -- check examples/boss.seam
npm --prefix docs run dev
```

## Verifying against the game

The compiler embeds a model of Java Edition 26.3: what each `execute`
modifier costs, how wide a float provider computes, which selector keys
keep a query in its dimension, and so on. Section 2 of
[docs/internals.md](docs/internals.md) lists these facts, and section 6
says which of them have been run on a server. Three things in this
repository exist to check them.

[tools/mcserver.py](tools/mcserver.py) drives a headless 26.3 dedicated
server. `setup` downloads the server jar named by Mojang's version manifest
(SHA-1 verified) and accepts the Minecraft EULA on your behalf, so run it
only if you agree to the EULA. Java 25 is required, taken from `JAVA_HOME`
or from `PATH`. `server/` is ignored by git.

```
python tools/mcserver.py setup server
cargo run -p seam-cli -- build examples/boss.seam -o target/seam-boss-debug --debug
python tools/mcserver.py run server tools/scenarios/boss-debug.txt --pack target/seam-boss-debug --report server/reports/boss-debug
```

A scenario (`tools/scenarios/`) is a list of console commands with
`!wait <seconds>` and `!expect <text>` lines; the report lists every
command with its output and marks each expectation PASS or FAIL. The
scenarios run without a player, so they check behaviour through scores,
tags and selectors, not through chat: `boss-debug.txt`, for instance,
checks that a call violating its `requires` clause leaves `hp` unchanged
and that `store success` on the call reads 0. The chat report that a debug
build also prints for such a violation goes to `tellraw @a`, which only a
player receives; join the server at `localhost:25599` during a run to see
it. The scenarios passed on 2026-10-31 (`facts-width.txt`,
`facts-dimension.txt`, `hoist.txt`, `frames-reload.txt`, `bookshelf.txt`,
`facts-parse.txt`, `text.txt`, `enums.txt`, `moved.txt`, `facts-nonfinite.txt`, `overflow.txt` and `mages.txt` on 2026-11-01;
`enums.txt` and `overflow.txt` run on a debug build, `seam build --debug
tools/programs/enums.seam -o target/seam-enums`). `boss-player.txt`
needs `tools/packs/seam-test-tick` installed as well, a tick function that
pulses the boss every tick as a player standing next to it would;
`chain-limit.txt`, `chain-limit-2.txt` and `facts-parse.txt` need
`tools/packs/seam-test-chain`, whose functions are the probes they count;
`moved.txt` and `facts-removed.txt` need `tools/packs/seam-test-facts`;
and `bookshelf.txt` needs the Bookshelf suite (v4.2.1 for 26.3) as a
second `--pack`, as its header says. The driver stops the server at the
end.

[tools/programs/](tools/programs/) holds the probe programs that verified
the facts of section 2, and [tools/packs/](tools/packs/) the hand-written
probe packs that have no Seam source.

[bench/](bench/README.md) is a data pack that measures the cost of each
lowering alternative the compiler can choose between, to fill the weight
table it chooses by (section 5 of [docs/internals.md](docs/internals.md));
`bench/results.md` holds the measurements of 2026-10-31.

## License

The compiler, its tools, the benchmark and the documentation are under the
BSD 2-Clause License ([LICENSE](LICENSE)). A data pack that `seam build`
writes is yours: the runtime functions the compiler puts into it (`_rt/`,
`_dbg/`, the coroutine state machines) carry no notice requirement, as the
license file says. The command names embedded in the compiler are Minecraft
game data and are not covered; see [NOTICE](NOTICE).
