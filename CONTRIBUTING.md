# Contributing to Seam

This file is for anyone who changes the compiler, the tools or the
documentation. The rules of the road (workflow, commit style, what each
documentation page may say) are in [AGENTS.md](AGENTS.md); this file is the
how-to: building, testing, the test servers, measuring, and releasing.

## Building and checking

Rust 1.88 or later (the workspace's `rust-version`), Node.js for the
documentation site, Java 25 for the test servers. Run before every commit:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm --prefix docs run build
```

Never push a failing state, and never chain `git commit` or `git push` after
a test or a server run in one shell line unless the chain is gated on the
exit code.

## The workspace

Eight crates in dependency order:

| Crate | Responsibility | Depends on |
|---|---|---|
| [`crates/seam-base`](crates/seam-base) | Source spans (`source`), diagnostics (`diag`), execution context rows (`ctx`), value locations and multiplicities (`types`) | `codespan-reporting` |
| [`crates/seam-mc`](crates/seam-mc) | Java Edition 26.3 representations: SNBT literals, score/storage paths, inline number providers and predicates, selector keys, embedded Brigadier command tree and registries, command-line parser, and context scanner | `serde_json` |
| [`crates/seam-syntax`](crates/seam-syntax) | Lexer, AST, and recursive-descent parser for the [grammar](docs/language/grammar.md) | `seam-base`, `seam-mc`, `logos` |
| [`crates/seam-check`](crates/seam-check) | Name resolution, context row checking, type/location/multiplicity checking, contract validation, and async rules | `seam-base`, `seam-mc`, `seam-syntax`, `petgraph` |
| [`crates/seam-mir`](crates/seam-mir) | Mid-level command graph (`mir`), symbolic chain cost calculator (`cost`), data pack emitter (`emit`), and worked-example test oracle (`examples`) | `seam-base`, `seam-mc`, `serde_json` |
| [`crates/seam-lower`](crates/seam-lower) | Lowering from checked AST to MIR: debug contract wrappers (`contract`), coroutine state machines (`coroutine`), and provider/predicate selection (`provider`) | all of the above |
| [`crates/seam`](crates/seam) | Public compiler facade re-exporting all pipeline stages and end-to-end snapshot tests | all of the above |
| [`crates/seam-cli`](crates/seam-cli) | The `seam` CLI binary (`check`, `build`, `cost`, `example`) | `seam`, `clap`, `serde_json` |

The stages are described in [Compiler Internals & Game Model](docs/internals.md).

## Tests

- Unit tests live next to the code. The lowering rules in
  `crates/seam/tests/lower_rules.rs` carry their expected commands as inline
  [insta](https://insta.rs) snapshots.
- `crates/seam/tests/examples.rs` pins the release and debug pack of every
  program in `examples/` and `tools/programs/`, and the tick report of every
  probe program; `crates/seam-syntax/tests/parse_boss.rs` pins the parse of
  `examples/boss.seam`.
- A changed snapshot writes a `.snap.new` file next to the old one. Read the
  difference line by line, then move the new file over the old one (or
  `cargo insta review` if it is installed) and say in the commit why the
  output changed. A build id or a span offset changes whenever a source
  file's bytes move; the emitted commands should not.
- CI (`.github/workflows/ci.yml`) also runs `seam check` over every example
  and probe program and over the program at `<dir>/main.seam` of each
  multi-file probe, and builds the documentation site on pull requests.
- Probe and example `.seam` files are LF. The compiler reads CRLF as LF, but
  a file written in text mode by a Python script on Windows is CRLF, and
  editors may convert.

## The documentation site

`docs/` is a VitePress site. `npm --prefix docs run dev` serves it,
`run build` builds it with dead-link checking, `run build:offline` produces
the archive attached to releases (offline HTML plus `llms.txt` and
`llms-full.txt`). `docs/decisions.md` is the decision log and is excluded
from the site.

What each page may contain, which words to use, and how snippets and printed
output are written are [AGENTS.md](AGENTS.md) sections 5 to 7. Two checks are
planned: compiling every snippet and comparing printed output with the
compiler ([#288](https://github.com/nusu-github/seam/issues/288)), and a lint
for maintainer provenance on user-facing pages
([#289](https://github.com/nusu-github/seam/issues/289)).

## Game data

`crates/seam-mc/data/<version>/` holds the command tree and the code-defined
registries, generated from the official server jar by `tools/gamedata.py`
(`java -DbundlerMainClass=net.minecraft.data.Main -jar server.jar --reports`).
`python tools/gamedata.py grammar` regenerates the command-name pattern of the
VS Code grammar from the same data, and the `gamedata-drift` workflow checks
that both are in step with the jar.

## Server verification

The compiler's 26.3 model and lowering output are verified against two headless
26.3 dedicated servers driven by [`tools/mcserver.py`](tools/mcserver.py)
(Java 25 and the Minecraft EULA): a vanilla server, and
[the Carpet server](#the-carpet-test-server) for facts that need players,
with [the real client](#the-real-client) for what a fake player cannot do.
The probe programs are in `tools/programs/*.seam`, the probe packs in
`tools/packs/*` (hand-written, or generated by `tools/gen_*.py`), and the
automated scenarios in `tools/scenarios/*.txt`; each scenario's header names
its server, its pack and whether it needs `--fresh-world`. A run fails on a
failed `!expect` and on a console error or warning outside the driver's
baseline (a function that does not load, say).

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

| Scenario / Program | Verified behavior |
|---|---|
| `boss-release.txt`, `boss-debug.txt`, `boss-player.txt`, `boss-reload.txt` | Full worked example (`examples/boss.seam`): argument hoisting, inline `compute` and predicates, contract wrappers (`requires`, entry/exit `invariant`, `old()`, `assume`, unset-field check), coroutine `schedule` wake/poll and `kill` |
| `chain-limit.txt`, `chain-limit-2.txt` | Exact `max_command_sequence_length` and `max_command_forks` accounting rules ([internals section 2](docs/internals.md#2-java-edition-263-game-model)) |
| `chain-limit-flag.txt` | `seam build --chain-limit` (#94, D43): `_rt/chain_limit` first in `#minecraft:load` raises the limit for the `load` after it, which the default cuts short |
| `facts-parse.txt` | Coordinate fraction rejection on block positions vs `~1.5`/`^1.5`, single-entity and player-only selector errors, chain cost of `return` and `if function` |
| `facts-compute.txt`, `facts-predicate.txt`, `facts-float.txt` | Inline integer/float providers, unset score fallback, overflow/div-by-zero cancellation, inline value-check predicates |
| `facts-width.txt`, `facts-nonfinite.txt`, `overflow.txt` | 32-bit float evaluation width, IEEE `Infinity`/`NaN` propagation, scale-0 `/compute default float <p> 0` non-finite detection, debug watched arithmetic |
| `facts-dimension.txt` | Selector dimension filtering (`distance`, `dx`/`dy`/`dz`, `x`/`y`/`z` stay in execution dimension; `@n` and `sort=nearest` cross dimensions; `execute at` vs `execute as`) |
| `facts-removed.txt` | Whether `@s` still matches an entity its own function removed: a marker (discarded at once) and a zombie (a death animation) |
| `moved.txt` | `tp @s` leaves execution position unchanged until a new `execute at @s` |
| `frames-reload.txt`, `selfcall.txt`, `fact.txt` | NBT recursion stack behavior when cut short by chain limit, `/reload` stack cleanup, self-recursive parameter staging |
| `hoist.txt` | Constant argument hoisting criteria on forks |
| `loops.txt` | `continue`, `break`, `attach`, relation class filters, `return` inside `if let` |
| `captures.txt` | Captured outer executors (`let me = this`), field reads/writes, method calls, and `${me}` command targets |
| `floats.txt`, `text.txt` | `nbt` globals/locals, float providers, string operations, text component splices (`score`, `storage`, `selector`) |
| `mages.txt` | Entity `nbt` records (`<ns>:seam/e/<id>`), `<class>/drop` on `kill @s`, and omission of emptied storages from `command_storage.dat` |
| `dyns.txt` | `dyn ${expr}` macro generation and argument caching |
| `abi.txt` | `float` and `string` parameters/returns, recursion with `float` parameters, `old()` of `float` |
| `enums.txt` | `enum` declarations, `match` lowering, and debug enum-hull entry checks |
| `global.txt`, `awaits.txt` | Global coroutines (`this: none`), `/reload` build-id cancellation (`_rt/rebuild`), and inlined `await f()` coroutines |
| `bookshelf.txt` | `#minecraft:load` ordering, the order in which the server enables new packs, and interop with Bookshelf v4.2.1 (`#bs.raycast:run` and `bs.schedule`) |
| `zone.txt` | Spatial selector keys as single numbers with folded constants (`x=116`, `dx=7`); a box or ball that gives `x`, `y`, `z` is counted from `tick` without a position; the per-entity fork over a box |
| `ranges.txt` | Selector range keys (D45): the forms vanilla refuses or reads otherwise, and the ones the compiler writes, against markers at known rotations and distances |
| `events.txt` (Carpet) | Layer-1 presets (#89) fired by a fake player's actions rather than by `advancement grant`; each reward revokes its advancement, so a second action fires again |
| `events2.txt`, `events2-restart.txt`, `events2-restart-2.txt` (vanilla, real client) | Scanned events (#90, D40): `/trigger` through handlers, a death that fires only after the respawn, `join` and `leave` over each way of leaving and over a server stop with the player online, `stat` on a score a command bumps |
| `changes.txt` | `on change` (#91, D41): one firing per change, the same old value for two handlers and a subclass's, a summon is not a change, a player class waits for the respawn, the cost of 100 instances |
| `every.txt` | `every` (#92, D42): exact periods with the tick frozen and stepped, the phases of three blocks of one period, no doubling after `/reload`, a body cut short that keeps its period |
| `when.txt` | `when` guards and fork guard hoisting (#93, D44): the hoisted fork finishes under a limit of 100 where the same fork with its test in the body is cut short |
| `extern.txt` (with `tools/packs/seam-extlib`) | `extern fn` and `in "..."` (#35, #85, D47): bound registers, a function tag, a returned value and the zeroed result, the other pack's objective and tag through Seam's constructor, guard, selector and `on change` |
| `consts.txt` | `const for`, `const if` and folded `float` built-ins (#18, D48) against the game's providers at run time |
| `sweep.txt` (vanilla, real client) | `sweep every` and `poll every` (#22, #56, D49): a record deleted after the grace and not before, an unloaded mob's record kept, a `poll every` coroutine resumed after a wake it missed while unloaded, `$active` counted down, a player's instance kept across a `kill` |
| `arena.txt` (Carpet) | Five-file tactical arena showcase (`examples/11_arena/`, #97): `import`, all three event layers (`on Hero.kill`, `on Hero.advancement`, `on Player.join`, `on trigger`, `on change hp`, `on change aegis`), `every 4t` Pylon soaking, `every 1s` HUD clock, `when` guards, `const for` geometry, `cancel cataclysm` into `stagger_window`, and a 200-tick profile sprint |
| `facts-events-1..8.txt` (Carpet, `seam-test-events`) | The paths by which the game calls code: an advancement reward runs as `{ this: Player, at: this, in: the player's dimension }` in a chain of its own (`1 + lines`), any number of times per tick once revoked; `entity_hurt_player` and `entity_killed_player` reach the other party through `on attacker`, `player_hurt_entity` and `player_killed_entity` do not; a `tick` trigger with a `player` predicate costs nothing measurable to evaluate; `location` fires every 20 ticks; `using_item` and `enter_block` fire every tick while they hold; criteria objectives update synchronously and are read by a scan; `/trigger` needs `enable` each time; enchantment `run_function` effects (`tick`, `location_changed`, `post_attack`, `hit_block`) work; a dialog action reaches code only through `/trigger`; a dead mob is not selectable and loses its scores about 20 ticks later, an unloaded one keeps them, a converted one is a new entity with new UUID and no scores |
| `facts-events-9.txt` (Carpet, `seam-test-events2` from `tools/gen_events2_pack.py`) | Which spellings of the layer-1 advancement conditions (class filter, victim filter, block and dimension conditions) parse on 26.3 and which fire; the firing order of two advancements on one action |
| `facts-events-10.txt` (Carpet, no pack) | `scoreboard players enable` sets an unset score to 0, so a resting trigger matches `scores={o=-2147483648..}`; `/trigger` ignores a score after `reset`; `time_since_death` around a death |
| `facts-events-11.txt` (vanilla, real client, no pack) | Between a death and the respawn `@a` matches the player, `@e[type=player]` does not, and `health` is 0; `/trigger` from a non-operator; `leave_game` counts a disconnect, a kick and a timeout |
| `facts-leave-1..5.txt` (Carpet; `-4`, `-5` with `seam-test-epoch`) | `leave_game` is not awarded when the server stops with the player online (the single-player quit path); `load` at a server start sees no players while a `/reload` with players online sees them, which the generation counter of the join and leave handlers relies on |
| `facts-opt-1..11.txt` (Carpet, `seam-test-opt` and `seam-test-opt2`) | Chain and time of lowering variants ([internals section 5](docs/internals.md#5-lowering-cost-weights)): one chain unit 0.2 to 0.5 µs; a macro cache miss about 6 µs; a selector scan proportional to the entity count of the world (27 ns per entity, 150 µs at 5,305), with `limit=1` and `x,y,z,distance` the only forms that are not; a player's NBT test 9 µs plus 0.3 µs per unlocked recipe; `if items` about 1 µs; a self-rescheduling `schedule` cheaper than a counter in `tick`; record load/save at `7 + 2S` chain against `2 + 3S` for one macro per statement |
| `bench-profile.txt`, `bench-sprint.txt` | The two procedures of the `bench/` data pack behind the weights of [internals section 5](docs/internals.md#5-lowering-cost-weights) ([Benchmarks](#benchmarks)) |

Every example in `examples/01_gaze.seam` through `examples/10_boids.seam` also
has a corresponding server scenario in `tools/scenarios/ex-*.txt`:

```sh
cargo run -p seam-cli -- build examples/08_hanoi.seam -o target/seam-ex-hanoi
python tools/mcserver.py run server tools/scenarios/ex-hanoi.txt --pack target/seam-ex-hanoi --report server/reports/ex-hanoi
```

For `09_raytrace.seam`, the rendered block canvas is compared pixel by pixel
with a 32-bit IEEE 754 float reference after its scenario has run:

```sh
python tools/read_blocks.py server/world 0 100 0 191 227 0 | python tools/raytrace_reference.py target/raytrace
```

### The Carpet test server

Facts about players (advancement rewards, criteria objectives, `leave_game`,
`/trigger`, the cost of reading a player's NBT) cannot be measured on a vanilla
dedicated server, which has no players without a client. The second server,
`server-carpet/` (ignored by git), is the 26.3 dedicated server under the
Fabric loader with the [Carpet](https://modrinth.com/mod/carpet) mod, whose
`/player <name> spawn ...` creates fake players on the server side.
`python tools/mcserver.py setup-carpet server-carpet` builds it: the Fabric
server launcher from `meta.fabricmc.net` (loader and installer versions are
constants in the script) as `server.jar`, Carpet for 26.3 from Modrinth into
`mods/` with its SHA-512 checked, the EULA, and `server.properties` from the
vanilla server's template on port 25598 with room for twelve players. The
launcher fetches the vanilla server jar on its first start, so the first `run`
takes longer. `run` drives either directory the same way, and
`run --fresh-world` deletes `world/` first, which the facts about a player's
first join and a world's first load need (a bot's advancement progress and
scores persist in the world between runs).

The pack that `seam build` writes is unchanged by this: the server only
observes vanilla behaviour, and the target of D1 (vanilla Java Edition 26.3)
stands.

What a fake player cannot do:

- It logs in two to four seconds after `spawn` (`!wait 5`, then `list`), with
  an empty inventory and an empty recipe book. `give` does not fill the
  selected slot; `item replace entity <bot> hotbar.0` plus `player <bot>
  hotbar 1` does, and placing and eating then work.
- `kill <bot>` disconnects it rather than killing it (`deathCount` does not
  move); `damage <bot> 100 minecraft:mob_attack by <mob>` is a real death,
  after which the bot disconnects, so it never sees the death screen or
  respawns. Those, a kick and a timeout need the client of
  [the real client](#the-real-client).
- The `walk_one_cm` and `mined` statistics do not increase.
- `player_interacted_with_entity`, `any_block_use` and dialog button clicks do
  not fire. These need a real client that interacts, which `mcclient.py` does
  not do yet (#176, #177).

### The real client

`tools/mcclient.py` speaks just enough of protocol 777 (26.3, offline mode)
to stay connected to the vanilla test server as a player: it logs in, passes
the configuration phase, answers keep-alives and teleports, and sends
commands and respawn requests. It reads nothing of the world and does not
move. A scenario drives it with `!client <name> join`, `quit`, `respawn`
(Respawn on the death screen), `cmd <command>` (an unsigned `/<command>`),
`mute` (stop answering keep-alives, so the server times the client out after
30 seconds) and `state` (the client's view: dead or alive, the last health
the server sent, the kick reason, for `!expect`). The packet ids come from
the server's data generator (`reports/packets.json`). `events2*.txt`,
`facts-events-11.txt` and `sweep.txt` use it.

### Pitfalls of measuring

1. **A syntax error in a macro line fails silently.** The function stops at
   expansion with nothing on the console; a variant whose chain count comes
   out lower than the sum of its parts has a broken macro (the first record
   save measurement of 2026-11-02 did).
2. **`tick sprint` averages whatever runs during it, and the first runs are
   slow.** A sprint cut short by the next command reports the average of a
   different workload; `mcserver.py run` therefore waits for "Sprint
   completed" before the next step, but it does not see a sprint that a
   function started. The JIT warms up during the first one or two sprints,
   so run the same condition twice and take the second run.
3. **`advancement grant <player> everything` unlocks 1,746 recipes.** The
   player's NBT grows to 138 KB and every NBT test on that player costs over
   500 µs instead of 9 µs. `recipe take <player> *` empties the recipe book
   again.
4. **Scenario steps are wall-clock time apart.** Each command waits for 0.4 s
   of quiet output, so consecutive commands land at least 8 ticks apart. A
   `schedule`, `every` or `await` shorter than that can run before the next
   line arrives, and the report shows a plausible wrong value (the Bookshelf
   schedule check read `cb_at_entity` 1 with a 5-tick delay). A scenario that
   counts ticks starts with `tick freeze` and advances with `tick step <n>`
   followed by a `!wait` longer than n / 20 s (`every.txt`, `sweep.txt`).
5. **Carpet sometimes lower-cases a bot's name.** `B31` becomes the score
   holder `b31`; check with `scoreboard players list` before reading a score
   by name.
6. **A player cannot be hurt for about 3 s after a join or a respawn**
   (`spawnInvulnerableTime`). Put `!wait 4` before damaging a bot or a
   client.
7. **State survives between runs of one world.** Objectives and their scores,
   storage, and the order of enabled packs in level.dat outlive a server
   restart: the Bookshelf scenario's first load-order detector read a constant
   left by the previous run and always gave the same answer. Reset the scores a scenario reads at its start, or use
   `--fresh-world`.
8. **An empty server stops ticking.** 26.3 pauses a server with no player
   online after `pause-when-empty-seconds` (60 by default), which stops
   `schedule`, `every`, coroutines and sprints in a long scenario without a
   player. `setup` and `setup-carpet` write `pause-when-empty-seconds=-1`;
   a server set up before that needs the line in `server.properties`.

## Benchmarks

[`bench/`](bench/README.md) is the data pack that measures the relative
execution weights of scoreboard operations, inline providers, predicates,
storage writes, macros and selector forks on a 26.3 server. Its results fill
the weight table of [internals section 5](docs/internals.md#5-lowering-cost-weights),
which the compiler uses to choose a lowering.

## Releases

A tag `v*` runs `.github/workflows/release.yml`: it builds `seam` for
Windows x64, Linux x64, macOS Apple silicon and macOS Intel, packages the VS
Code extension and the documentation archive, and attaches the archives,
`sha256sums.txt`, `seam-language-<version>.vsix` and
`seam-docs-<version>.zip` to the release of the tag. A manual run builds the
same files as workflow artifacts and attaches nothing: a dry run before
tagging.

Before tagging: bump the workspace version in `Cargo.toml`, `docs/package.json`
and `editors/vscode/package.json`; rename the `Unreleased` section of
[CHANGELOG.md](CHANGELOG.md) to the version and date; run the four checks; run
the scenarios that the release's changes touch.
