# Seam

Seam is a language that compiles to Minecraft Java Edition data packs. It is
designed around the execution model of mcfunction rather than around an
existing language: context requirement rows, value locations, selector
multiplicity, a command cost model, and multi-tick control flow. The name is
the thesis: the seam between the world side and the computation side is
explicit in the source.

Status: version 1 of the design is implemented and verified on a 26.3
dedicated server; the language is still changing (0.x). Target: Java
Edition 26.3 and later. There is no binary release yet: the compiler is
built from this repository with Cargo (Rust 1.85 or later).

This README has three readers, one section each:

- [Writing a program](#writing-a-program): you make data packs and want to
  write one in Seam.
- [Working on the compiler](#working-on-the-compiler): you change the
  compiler, its tests or its documents.
- [Verifying against the game](#verifying-against-the-game): you want to
  know which facts about 26.3 the compiler relies on, and how they were
  checked.

## Writing a program

A Seam program is a file of vanilla commands, functions and entity classes.
The compiler reads every vanilla command, works out what position, executor
and dimension it needs, and refuses to build a function that does not
provide them. This is `examples/01_gaze.seam`, less its comments:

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

`^` needs a position, so delete `at p` and the build fails, where a
hand-written `execute as @a run particle ...` would quietly burn at the
world spawn. The check covers the command's root name and what its
arguments need from the context; the arguments themselves are not yet
parsed against the command tree
([#13](https://github.com/nusu-github/seam/issues/13)), so a typo in
them reaches the game. Build it:

```
cargo run -p seam-cli -- build examples/01_gaze.seam -o <world>/datapacks/gaze
```

The compiler writes the pack and prints the chain cost of every function,
which is what the game counts against `max_command_sequence_length`:

```
cost gaze:midas = 3
cost gaze:tick = 4 + |@a|
cost gaze:load = 2
```

The generated functions read like the source. `gaze:midas` is one line,
`execute anchored eyes run setblock ^ ^ ^5 minecraft:diamond_block`, under a
comment that states its context row. Then `/reload` in the world and
`/function gaze:midas` while looking at a block.

The `seam` binary has four commands. `cargo install --path crates/seam-cli`
puts it on your path; `cargo run -p seam-cli --` runs it from the checkout.

| Command | What it does |
|---|---|
| `seam check <file>` | parses, checks and lowers the file as a release build; prints the diagnostics; verifies every `cost <= n` clause |
| `seam build <file> -o <dir>` | writes the data pack and prints the costs; `--debug` adds the run-time contract checks of design 3.7, whose reports go to chat |
| `seam cost <file>` | prints the chain cost of every function; `--debug` for the debug build |
| `seam example boss` | writes the hand-built program of design section 5, which the lowering of `examples/boss.seam` reproduces exactly |

Where to read next:

- [examples/](examples/README.md): ten programs by level, from a flame on
  your gaze to a ray tracer, each with what to try in its header comment.
  [examples/boss.seam](examples/boss.seam) is the complete example of the
  syntax document.
- [docs/syntax.md](docs/syntax.md): the surface syntax, with a grammar. The
  reference when you write.
- [docs/design.md](docs/design.md): what each construct means, why it is
  lowered the way it is, and which facts about the game it rests on. The
  reference when you want to know why a program is rejected or what a
  construct costs.
- [Issues](https://github.com/nusu-github/seam/issues): the features
  deferred from version 1 and the known limitations.

## Working on the compiler

A Cargo workspace, one crate per stage of the pipeline, so that each crate
depends only on the stages before it and a change stays inside the crate
it concerns. None of the libraries does I/O except the data pack writer, so
a language server can reuse all of them; the binary is a thin front end.

| Crate | Contents | Depends on |
|---|---|---|
| `crates/seam-base` | `source` (files, spans), `diag` (diagnostics and their rendering), `ctx` (context rows and the call check of design 3.2), `types` (locations, multiplicities) | nothing |
| `crates/seam-mc` | Minecraft Java Edition 26.3 as text, with nothing of the language: SNBT literals, scores and storage paths, number providers and value-check predicates as trees rendered inline, score ranges, the selector keys, the vanilla command names and what a command line needs from its context | nothing |
| `crates/seam-syntax` | tokens, the AST, the parser of `docs/syntax.md` | `seam-base`, `seam-mc`, `logos` |
| `crates/seam-check` | the checker: names, rows, types, multiplicities, contracts, the async rules; its result records the target of every call and the value of every constant for the lowering | `seam-base`, `seam-mc`, `seam-syntax` |
| `crates/seam-mir` | `mir` (the command graph), `cost` (chain cost, symbolic in selector cardinalities), `emit` (the data pack), `examples` (hand-built programs) | `seam-base`, `seam-mc`, `serde_json` |
| `crates/seam-lower` | the checked program to the command graph; `contract` adds the checks of a debug build, `coroutine` the state machines, `provider` the `compute` and predicate forms | all of the above |
| `crates/seam` | the facade: every stage re-exported under its design-document name (`seam::syntax`, `seam::check`, `seam::lower`, `seam::emit`, ...), and the end-to-end tests | all of the above |
| `crates/seam-cli` | the `seam` binary: `check`, `build`, `cost`, `example` | `seam`, `clap` |

The pipeline runs end to end: the parser builds the AST of `docs/syntax.md`,
the checker verifies names, context rows, types, multiplicities, contracts
and the async rules, and the lowering turns the checked program into the
command graph that the emitter writes as a data pack. Design section 4
sketches the same pipeline from the language's side, and the code cites
the design document by section number wherever it implements a rule.

The documents are part of the compiler: a change to what the compiler
accepts or emits changes `docs/design.md` or `docs/syntax.md` in the same
pull request, and a decision with alternatives gets an entry in
[docs/decisions.md](docs/decisions.md). The open work is tracked in the
[issues](https://github.com/nusu-github/seam/issues): the features deferred
from version 1, the proposals of the reviews (D19 to D21), the optimization
plan, and the facts still to verify on the server.

CI runs `cargo fmt --all --check`, `cargo clippy --workspace --all-targets
-- -D warnings`, `cargo test --workspace`, and `seam check` over every
program in `examples/` and `tools/programs/`. Locally:

```
cargo test --workspace
cargo run -p seam-cli -- check examples/boss.seam
```

Golden tests use [insta](https://insta.rs). The expected commands of
`crates/seam/tests/lower_rules.rs` are inline snapshots next to the source
that produces them, and `crates/seam/tests/examples.rs` pins the release and
debug pack of every program in `examples/` and `tools/programs/`. After an
intended change to the generated output, review the diffs with
`cargo insta review` (or accept them all with `cargo insta test --accept`);
`cargo install cargo-insta` provides the command. A refactor that must not
change the output leaves every snapshot untouched.

## Verifying against the game

The compiler embeds a model of Java Edition 26.3: what each `execute`
modifier costs, how wide a float provider computes, which selector keys
keep a query in its dimension. Design section 2.2 lists these facts and
section 7 says which of them ran on a server. Three things in this
repository exist to check them.

[tools/mcserver.py](tools/mcserver.py) drives a headless 26.3 dedicated
server. `setup` downloads the server jar named by Mojang's version manifest
(SHA-1 verified) and accepts the Minecraft EULA on your behalf, so run it
only if you agree to the EULA. Java 25 is required; the driver takes it
from `JAVA_HOME`, or from the Adoptium path on the development machine, or
from `PATH`. `server/` is ignored by git.

```
python tools/mcserver.py setup server
cargo run -p seam-cli -- build examples/boss.seam -o target/seam-boss-debug --debug
python tools/mcserver.py run server tools/scenarios/boss-debug.txt --pack target/seam-boss-debug --report server/reports/boss-debug
```

A scenario (`tools/scenarios/`) is a list of console commands with
`!wait <seconds>` and `!expect <text>` lines; the report lists every
command with its output and marks each expectation PASS or FAIL. The
scenarios passed on 2026-10-31 (`facts-width.txt`, `facts-dimension.txt`
and `hoist.txt` on 2026-11-01). `boss-player.txt` needs `tools/packs/seam-test-tick`
installed as well (a tick function that pulses the boss every tick, as a
player standing next to it does). The driver stops the server at the end;
the debug reports go to `tellraw @a`, so only a player who joins the server
at `localhost:25599` during a run sees them.

[tools/programs/](tools/programs/) holds the probe programs that verified
the facts of design 2.2, and [tools/packs/](tools/packs/) the hand-written
probe packs that have no Seam source.

[bench/](bench/README.md) is a data pack that measures the cost of each
lowering alternative of design 6.1, to fill the weight table the compiler
chooses by; `bench/results.md` holds the measurements of 2026-10-31.

## License

The compiler, its tools, the benchmark and the documentation are under the
BSD 2-Clause License ([LICENSE](LICENSE)). A data pack that `seam build`
writes is yours: the runtime functions the compiler puts into it (`_rt/`,
`_dbg/`, the coroutine state machines) carry no notice requirement, as the
license file says. The command names embedded in the compiler are Minecraft
game data and are not covered; see [NOTICE](NOTICE).
