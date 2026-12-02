# Seam

> [!IMPORTANT]
> **Project Status: Archived at `v0.3.0` (2026-12-02).**
> Seam is complete and no longer under active development. Read the full technical retrospective — **[Seam: Building a Verified Systems Compiler for Minecraft's Command VM — and Why I Stopped at v0.3](https://nusu-github.github.io/seam/)** — for the architecture, live 26.3 benchmarks, and the reasons development stopped here.

**[Post-Mortem Essay](https://nusu-github.github.io/seam/)** ·
**[Releases (`v0.3.0`)](https://github.com/nusu-github/seam/releases)** ·
**[Examples](examples/README.md)** ·
**[Benchmarks](bench/results.md)** ·
**[Decision Log (`D1`–`D50`)](docs/decisions.md)** ·
**[Changelog](CHANGELOG.md)**

---

Seam is a statically typed systems language and eight-crate Rust compiler that lowers directly to **Minecraft Java Edition 26.3** data packs (pack format `121.0`). Rather than hiding `mcfunction` behind a general-purpose scripting runtime, Seam models the command VM directly in its type system and cost checker:

- **Checked execution context rows:** Tracks the executor (`this` / `as`), execution position (`at` / `at this`), and dimension (`in`) across calls and vanilla `execute` prefixes, and warns when `~` or `^` follows a `tp @s` that made `at this` stale.
- **Explicit storage tiers & per-tick NBT bans:** Every scalar declares where it lives (`score`, `nbt`, `const`, or entity `tag`) and every macro splice is marked `dyn`. Call-graph reachability turns per-tick player NBT access (>500 µs with all 1,746 recipes unlocked) into a compile error.
- **Typed selector multiplicity & `when` hoisting:** Distinguishes single executors (`T`), optional targets (`T?`), and lazy queries (`Query<T>`), and hoists `when` call guards straight into callers' selectors.
- **First-class vanilla commands & 26.3 `/compute` lowering:** Validates vanilla 26.3 commands against the embedded 2,475-node Brigadier command tree and lowers arithmetic through inline 26.3 number providers and value-check predicates guided by live server benchmarks ([`bench/results.md`](bench/results.md)).
- **Symbolic chain-cost & tick budgets:** `seam cost` and `seam cost --tick` compute symbolic worst-case command counts against `max_command_sequence_length` alongside `scans per tick`, turning `cost <= N` regressions under `assume count(...) <= k` into compile errors.
- **Events, periodic tasks, coroutines & debug contracts:** Compiles `on` handlers (advancements, criteria/`/trigger`, `on change`), `every <time>`, `async fn`/`await`/`poll every`, and `sweep every`, with `requires`/`ensures`/`invariant` and arithmetic overflow/NaN watches active in `--debug` builds and zero-cost in release builds.
- **Multi-file modules & pack interop:** Supports `import "<path>"`, `extern fn`, physical `in "..."` bindings, and `--merge <pack-dir>`.

---

## At a glance

```rust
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

Compiled release output (`crates/seam/tests/snapshots/`):

```mcfunction
# gaze:tick  {}
execute as @a at @s anchored eyes run particle minecraft:flame ^ ^ ^5 0 0 0 0 10

# gaze:midas  { this: Entity, at: this }
execute anchored eyes run setblock ^ ^ ^5 minecraft:diamond_block
```

---

## Installation & CLI (`v0.3.0`)

Prebuilt archives for Windows x64, Linux x64, and macOS (Apple Silicon and Intel) plus the VS Code syntax extension (`seam-language-0.3.0.vsix`) are available on the [releases page](https://github.com/nusu-github/seam/releases). To build from source with Rust 1.88 or later:

```sh
cargo install --git https://github.com/nusu-github/seam --tag v0.3.0 seam-cli
```

| Command | Description |
|---|---|
| `seam check <file.seam>` | Parses, type-checks, lowers, and verifies all `cost <= N` clauses without writing files. |
| `seam build <file.seam> -o <dir>` | Emits the 26.3 data pack (`--debug`, `--merge <pack-dir>`, `--chain-limit <N>`). |
| `seam cost <file.seam>` | Prints symbolic worst-case chain costs per function (`--tick` for per-tick and per-event tables). |
| `seam example boss -o <dir>` | Emits the built-in boss-fight example pack. |

---

## Repository overview

| Path | Contents |
|---|---|
| [`crates/`](crates/) | Eight-crate compiler (`seam-base`, `seam-mc`, `seam-syntax`, `seam-check`, `seam-mir`, `seam-lower`, `seam`, `seam-cli`; 36.3k LOC, 84 golden snapshots) |
| [`examples/`](examples/README.md) | Eleven server-verified programs from `01_gaze.seam` to a 32-bit float ray tracer (`09_raytrace.seam`), boids (`10_boids.seam`), and a five-file tactical raid arena (`11_arena/`) |
| [`bench/`](bench/results.md) | Live Java Edition 26.3 microbenchmark pack and measured operation weights |
| [`tools/`](tools/) | Headless 26.3 server harness (`mcserver.py`), protocol-777 test client (`mcclient.py`), Brigadier tree generator (`gamedata.py`), probe programs, and 84 verification scenarios |
| [`docs/`](docs/) | Published [post-mortem blog](https://nusu-github.github.io/seam/) (`docs/index.md`) and full ADR archive ([`docs/decisions.md`](docs/decisions.md), `D1`–`D50`) |
| [`editors/vscode/`](editors/vscode/README.md) | TextMate syntax highlighting extension synced with the embedded 26.3 command tree |

See [`CONTRIBUTING.md`](CONTRIBUTING.md) for instructions on running tests, snapshots, and the headless 26.3 server verification scenarios locally.

---

## License

The compiler, tools, benchmarks, and documentation are released under the [BSD 2-Clause License](LICENSE). Any data pack generated by `seam build` (including its emitted `_rt/` and `_dbg/` helper functions) is yours without attribution requirements. Embedded Minecraft command and registry names are game data; see [NOTICE](NOTICE).
