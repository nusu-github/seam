# Seam

Seam is a language that compiles to Minecraft Java Edition data packs. It is
designed around the execution model of mcfunction rather than around an
existing language: context requirement rows, value locations, selector
multiplicity, a command cost model, and multi-tick control flow. The name is
the thesis: the seam between the world side and the computation side is
explicit in the source.

Status: version 1 of the design is implemented and verified on a 26.3
dedicated server; the language is still changing (0.x). Target: Java
Edition 26.3 and later.

- [docs/design.md](docs/design.md): the language as designed so far.
- [docs/syntax.md](docs/syntax.md): the surface syntax, with a grammar.
- [docs/decisions.md](docs/decisions.md): the decision log, with alternatives.
- [Issues](https://github.com/nusu-github/seam/issues): the work after
  version 1, the features deferred from it, the proposals of the reviews
  (D19 to D21) and the facts still to verify on the server; the documents
  point at them.
- [bench/](bench/README.md): a data pack that measures the cost of each
  lowering, to fill the compiler's weight table; `bench/results.md` holds
  the measurements of 2026-10-31.
- [tools/](tools/mcserver.py): the server driver, its scenarios
  (`tools/scenarios/`), the probe packs (`tools/packs/`) and the probe
  programs (`tools/programs/`) that verified the facts of design 2.2.
- [examples/](examples/README.md): ten programs by level, from a flame on
  your gaze to a ray tracer;
  [examples/boss.seam](examples/boss.seam): the complete example of the
  syntax document.

## Compiler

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
command graph that the emitter writes as a data pack. `seam build` compiles a
file (`--debug` adds the contract checks of design 3.7), `seam cost` prints
the chain cost of every function (`--debug` for the debug build), and
`seam check` runs the checker and the release lowering, so that it also
verifies the `cost <= n` clauses. `await` inside forks and context blocks
is rejected by design (3.8). The
chain cost counts what the game counts against
`max_command_sequence_length`, as measured on the server (design 3.9).

```
cargo test --workspace
cargo run -p seam-cli -- build examples/boss.seam -o target/boss-pack
cargo run -p seam-cli -- build examples/boss.seam -o target/boss-debug --debug
cargo run -p seam-cli -- cost examples/boss.seam
cargo run -p seam-cli -- check examples/boss.seam
```

## Running it

`tools/mcserver.py` drives a headless 26.3 dedicated server for the examples
and, later, the benchmark. `setup` downloads the server jar named by Mojang's
version manifest (SHA-1 verified) and accepts the Minecraft EULA on your
behalf, so run it only if you agree to the EULA. Java 25 is required; the
driver takes it from `JAVA_HOME`, or from the Adoptium path on the
development machine, or from `PATH`.

```
python tools/mcserver.py setup server
cargo run -p seam-cli -- build examples/boss.seam -o target/seam-boss-debug --debug
python tools/mcserver.py run server tools/scenarios/boss-debug.txt --pack target/seam-boss-debug --report server/reports/boss-debug
```

A scenario is a list of console commands with `!wait <seconds>` and
`!expect <text>` lines; the report lists every command with its output and
marks each expectation PASS or FAIL. `server/` is ignored by git. The
scenarios in `tools/scenarios/` passed on 2026-10-31 (`facts-width.txt` and
`facts-dimension.txt` on 2026-11-01); `boss-player.txt`
needs `tools/packs/seam-test-tick` installed as well (a tick function that
pulses the boss every tick, as a player standing next to it does). The driver stops the
server at the end; the debug reports go to `tellraw @a`, so only a player
who joins the server at `localhost:25599` during a run sees them.

`build` writes the data pack and prints the chain cost of each function,
for instance `boss_fight:pulse = 3 + 17*|@e[type=zombie,tag=boss_fight.Boss,distance=..10]|`.
`example boss` writes the hand-built program of design section 5, which the
lowering of the same source reproduces exactly.

Golden tests use [insta](https://insta.rs). The expected commands of
`crates/seam/tests/lower_rules.rs` are inline snapshots next to the source
that produces them, and `crates/seam/tests/examples.rs` pins the release and
debug pack of every program in `examples/` and `tools/programs/`. After an
intended change to the generated output, review the diffs with
`cargo insta review` (or accept them all with `cargo insta test --accept`);
`cargo install cargo-insta` provides the command.

## License

The compiler, its tools, the benchmark and the documentation are under the
BSD 2-Clause License ([LICENSE](LICENSE)). A data pack that `seam build`
writes is yours: the runtime functions the compiler puts into it (`_rt/`,
`_dbg/`, the coroutine state machines) carry no notice requirement, as the
license file says. The command names embedded in the compiler are Minecraft
game data and are not covered; see [NOTICE](NOTICE).
