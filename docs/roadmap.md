# Roadmap

This document outlines Seam's release history, current development focus, and planned milestones toward `v1.0`.

## Released

### v0.1.0 — Core Language & Compiler

- **Execution context rows**: Compile-time tracking of required executor (`this` / `as`), execution position (`at` / `at this`), and dimension (`in`) across functions, blocks, and vanilla commands.
- **Value locations & providers**: Explicit storage locations (`score`, `nbt`, `const`, entity `tag`) lowered to scoreboard operations and 26.3 inline `compute` number providers (`int` and 32-bit IEEE 754 `float`).
- **Entities & selector multiplicity**: Entity classes (`entity Name : Parent`), `summon` / `attach` / `detach` lifecycles, and typed multiplicities (`T`, `T?`, `Query<T>`) for selectors and `execute on` relations.
- **Functions, recursion & macros**: Synchronous functions, recursive call graphs with automatic NBT stack frames, and `dyn` command macro generation.
- **Multi-tick coroutines**: `async fn`, `await <time>`, `await until <expr>`, `start`, `cancel`, and `alive` lowered to game-time state machines that survive `/reload` and chunk unloads.
- **Contracts & watched debug builds**: `requires`, `ensures`, `invariant`, `old()`, and `result` clauses, plus runtime watches for 32-bit integer overflow and division by zero in `--debug` builds.
- **Static command-chain budgets**: Symbolic worst-case command counting (`seam cost`) with `assume count(@e[...]) <= k` and `cost <= N` verification.

### v0.2.0 — Command Validation, Coexistence & Tooling

- **Embedded Brigadier & registry checking**: Static validation of vanilla 26.3 command lines against the embedded command tree and game registries, including context inference across `execute` modifiers.
- **Enumerations & pattern matching**: Integer-backed `enum` types and exhaustive `match` statements.
- **Command & text ergonomics**: Typed `${expr}` text-component splices (`score` and `storage` objects), `return result of <command>` (`return run` lowering), and `tp` position-invalidation warnings under `at this`.
- **Record lifecycle & float watches**: Automatic per-entity NBT record cleanup (`<class>/drop`) before `kill @s`, and non-finite `float` watches in `--debug` builds.
- **Incremental pack merging (`--merge`)**: Non-destructive coexistence with hand-written data packs, shared `#minecraft:tick` / `#minecraft:load` tag merging, and stale function cleanup.
- **Editor & documentation**: VS Code TextMate extension (`editors/vscode`), VitePress documentation site, and `llms.txt` / `llms-full.txt` bundles.

---

## In Progress

### v0.3.0 — Events, Periodic Tasks, Modules & Interop

`v0.3.0` adds declarative event and schedule entry points, whole-tick static cost aggregation, multi-file modules, and typed external data pack bindings.

| Area | Feature | Description |
|---|---|---|
| **Event handlers (`on`)** | Three-layer event model | Unified `on` syntax spanning advancement reward triggers (`on Player.kill of T`, `on Player.consume <item>`, etc., plus raw `on Player.advancement <trigger>`), scoreboard criteria and `/trigger` (`on Player.death`, `on Player.join`, `on Player.leave`, `on Player.stat <criterion>`, `on trigger <name>(v: int)`), and score change polling (`on change <field>`). |
| **Periodic tasks (`every`)** | Self-rescheduling entry points | Top-level `every <time> { ... }` blocks lowered to phase-staggered `/schedule` functions that survive `/reload` and command-chain truncation. |
| **Call guards (`when`)** | Guard clauses & fork hoisting | `fn f() when <expr>` guards on `this`'s `score` and `tag` fields, automatically hoisted into `@e[..., scores={...}, tag=...]` selector filters on single-call `for` forks (and `for b in q { if c { ... } }` loops). |
| **Tick cost (`seam cost --tick`)** | Whole-tick budget & `--chain-limit` | Aggregates per-tick command budgets across `tick`, `_ev/scan`, `on change`, `every`, coroutine `.wake` dispatchers, and `_rt/sweep`, reporting selector `scans per tick` and checking against `--chain-limit <N>`. |
| **Modules (`import`)** | Multi-file projects | `import "<path>"` for splitting a pack across multiple `.seam` files, with optional `namespace` omission in imported library modules. |
| **External bindings** | `extern fn` & `in "..."` | Typed signatures for external functions and function tags (`extern fn #mylib:hooks() cost <= 18`) and physical scoreboard/tag bindings (`score hp: int in "boss_hp"`, `score x: int in "$in mylib.io"`, `tag t in "custom_tag"`). |
| **Compile-time evaluation** | `const for` & `const if` | Unrolled compile-time loops (`const for i in 0..N`), conditional compilation (`const if`), and compile-time `float` constant folding (`sin`, `cos`, `sqrt`, `pow`, etc.) inside expressions, splices, and spatial selector keys (`x`, `y`, `z`, `dx`, `dy`, `dz`). |
| **Record & coroutine lifecycle** | `sweep every` & `poll every` | Opt-in mark-and-sweep garbage collection (`sweep every <time> [grace <time>]`) for NBT records of mobs that die outside `kill`, and `poll every <time>` on entity `async fn` declarations to recover wake-ups missed while chunks were unloaded. |
| **Diagnostics** | Per-tick NBT cost checks | Compile-time errors when reading player entity NBT in per-tick execution paths, and warnings when accessing per-entity `nbt` storage records or mob NBT every tick. |

---

## Planned Milestones

### v0.4.0 — Entity Identity, Union Classes, Schema Migration & Framework Dogfood

- **Entity IDs & explicit lookup**: Reading an entity's runtime identity (`e.id`) as an `int` and resolving an entity by ID via `@e[Class, id == expr]` (`Class?`), keeping selector scans and missing-entity handling explicit in types and `seam cost`.
- **Owned sub-entities**: Lifecycle-bound child entities (hitboxes, displays, interaction entities) and mob disappearance handlers (`on death`).
- **Multi-type entity classes**: Classes spanning multiple vanilla entity types (`entity Enemy : minecraft:zombie | minecraft:skeleton`) backed by generated `#<ns>:class.<Name>` entity type tags.
- **Persistent world migration (`seam build --from`)**: Layout hashing and generated `_rt/migrate` functions so in-place world upgrades preserve state when fields are renamed or retyped.
- **Ergonomics**: Positional `summon Class ~ ~1 ~` syntax, contextual `enum` variant inference in comparisons and assignments, and `for x in q { ... } else { ... }` empty-query branches.
- **Random providers**: `rand` and `chance` as intrinsics over the game's random number providers, with `fixed`, `lerp`, and `clamp` written as Seam modules ([#101](https://github.com/nusu-github/seam/issues/101)).
- **Framework modules (dogfood)**: Zones, dialogs over `/trigger`, items over advancement triggers, and Bookshelf wrappers written as ordinary Seam modules plus `--merge` JSON, with no compiler change, and one minigame built on them; the first proof that these are frameworks, not syntax (D35, [#100](https://github.com/nusu-github/seam/issues/100)).

### v0.5.0 — Language Server, Testing & Inspection

- **Language Server (`seam-lsp`)**: Editor diagnostics, inline context rows and symbolic `chain` costs, command-tree completions, and lowered `.mcfunction` preview.
- **Declarative tests (`seam test`)**: In-language test blocks lowered to Minecraft's `/test` framework and headless server scenarios.
- **Runtime inspector & footprint report**: In-game `_dbg/inspect` state viewer, static resource footprint summaries (objectives, tags, storage paths, forceloads), `seam pack` archive bundling, and an opt-in `--checked` build profile that retains contract guards in release builds.

### v0.6.0 — Backend Optimization Passes

- **Execute & macro fusion**: Combining adjacent `execute` prefixes, hoisting loop-invariant reads of captured outer entity fields, and sharing record macro `id` stores across consecutive statements.
- **Control-flow & `match` lowering**: Binary-search dispatch trees for dense `match` statements, `return run` branch tail-calls, inline compound predicates, and tail-recursion loop lowering.
- **Region IR & register allocation**: Forward substitution and liveness-based temporary score reuse across basic blocks.

### v0.7.0 — Multi-Version Targets & Conformance

- **Target version matrix (`--target <version>`)**: Generating command trees, registries, and pack formats from versioned game data reports to support upcoming Java Edition releases cleanly.
- **Strict namespace checks (`--strict-names`)**: Optional enforcement that every cross-namespace command call, objective, and tag is backed by an explicit `extern` declaration.
- **Conformance suite**: Automated scenario matrix mapping every game-model invariant in [Compiler Internals & Game Model](internals.md) to a repeatable server test.

### v0.8.0 — Production Dogfooding & Framework Modules

- **Production framework modules**: The v0.4.0 framework modules (spatial regions, dialog triggers, custom item state machines), hardened and published with the map that stands on them, still written in pure Seam on top of `import`, `on`, `trigger`, and `in "..."`.
- **Full-scale game map**: Shipping a complete adventure/minigame map written entirely in Seam to validate language ergonomics before freezing the specification.

### v1.0.0 — Specification Freeze & Stability

- **Language & ABI stability**: Freezing the surface syntax, context row rules, and public resource naming ABI (`<ns>:<fn>`, `<ns>.<Class>`) under Semantic Versioning.
- **Long-term deprecation & game-version policy**: Documented upgrade guarantees across compiler releases and Minecraft Java Edition updates.
