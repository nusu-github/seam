---
layout: doc
title: "Seam: Building a Verified Systems Compiler for Minecraft's Command VM — and Why I Stopped at v0.3"
description: "An engineering retrospective on Seam v0.3.0: ambient execution-context rows, empirical 26.3 JVM cost calibration, symbolic chain-limit proofs, and why the project ends here."
aside: true
---

# Seam: Building a Verified Systems Compiler for Minecraft's Command VM — and Why I Stopped at v0.3

<div class="article-meta">
  <span class="article-badge">Archived at v0.3.0</span>
  <span>2026-12-02</span>
  <span>·</span>
  <span>Target: Minecraft Java Edition 26.3 (pack format 121.0)</span>
  <span>·</span>
  <a href="https://github.com/nusu-github/seam">GitHub</a>
  <span>·</span>
  <a href="https://github.com/nusu-github/seam/releases">Releases</a>
</div>

Over an intense compiler sprint targeting Minecraft Java Edition 26.3, I built **Seam**: a statically typed systems language and eight-crate Rust compiler that lowers directly to vanilla `.mcfunction` data packs. Seam tracks Minecraft's implicit execution context (`@s`, position, rotation, dimension) in its type system, types every variable by its physical storage tier (`score`, `nbt`, `const`, `tag`), rejects catastrophic per-tick player-NBT stalls at compile time, verifies symbolic worst-case command-chain budgets against `max_command_sequence_length`, and lowers arithmetic through 26.3's `/compute` number providers using weights measured on a live dedicated server.

Then I paused before `v0.4.0`, audited both the compiler and the 2026 Minecraft ecosystem from first principles, and decided to **ship `v0.3.0` as the final release and archive the project**.

<div class="article-stats">
  <div class="article-stat">
    <strong>36,288</strong>
    <span>lines of Rust across 8 crates</span>
  </div>
  <div class="article-stat">
    <strong>2,475</strong>
    <span>embedded Brigadier tree nodes</span>
  </div>
  <div class="article-stat">
    <strong>84</strong>
    <span>golden compiler snapshots</span>
  </div>
  <div class="article-stat">
    <strong>84</strong>
    <span>live-server verified scenarios</span>
  </div>
</div>

This post is the complete technical retrospective: what makes `mcfunction` an unusually instructive compiler target, the four static-analysis and lowering ideas in Seam that genuinely worked, the internal and external realities that made continuing to `v1.0.0` irrational, and which compiler ideas transfer cleanly outside Minecraft.

---

## 1. Why `mcfunction` Is a Fascinatingly Weird Target ISA

Most languages targeting Minecraft data packs treat `mcfunction` as a slightly awkward scripting target and bolt a general-purpose syntax on top of it. When you look at `mcfunction` as an instruction set, however, it looks nothing like a flat Von Neumann machine—and much closer to an **eBPF kernel hook crossed with a 20 Hz compute shader**:

- **Implicit ambient registers.** Every command inherits an execution context—the executor entity (`@s`), an execution position and rotation, an anchor (`feet` or `eyes`), and a dimension—modified lexically by `execute` prefixes. A called function can never mutate its caller's context, and calling a relative-coordinate command (`~`, `^`) without an established position does not error; it quietly executes at world spawn.
- **No linear memory and no indirect addressing.** Registers are unbounded `(score_holder, objective)` pairs. Dynamic indexing exists only through macro functions (`$(key)`), which re-parse the command string whenever an argument tuple misses the game's 8-entry cache.
- **Orders-of-magnitude storage cliffs.** Reading a scoreboard integer takes ~0.39 µs. Reading a player's entity NBT (`@a[nbt=...]`) serializes the entire player—including every unlocked recipe—taking over 500 µs once all 1,746 vanilla recipes are unlocked.
- **SIMT-style entity forks.** `execute as @e[...]` fans a single line out over every matched entity, bounded by `max_command_forks`.
- **Silent failures and non-atomic truncation.** Dividing by zero, reading an unset score, or overflowing a 32-bit integer inside a provider does not throw an exception—the command silently fails or writes `0` and execution continues. When a command chain hits `max_command_sequence_length` (default `65,536`), the server drops the rest of the chain immediately and keeps every partial state write made before the cutoff.

Seam was designed around one hypothesis: **instead of hiding this machine behind a runtime, put its exact physics into the type system and cost checker.**

---

## 2. Four Compiler Ideas That Actually Worked

Everything shown below is implemented in `v0.3.0`, pinned by golden snapshots in `crates/seam/tests/snapshots/`, and verified on headless 26.3 servers (vanilla dedicated server, Fabric + Carpet for fake players, and a minimal protocol-777 Python client for death, respawn, kicks, and timeouts).

### 2.1 Ambient Execution-Context Rows and Stale-Position Tracking

Every function and block in Seam carries a **context requirement row** with three slots:

- `this`: `none`, or an entity class `T` (checked by class subtyping, e.g., `Elite <: Boss <: Entity`).
- `at`: `none < some < this` (distinguishing *any* position from *the executor's own* position).
- `in`: `any`, or a specific dimension ID.

Vanilla 26.3 commands are first-class statements parsed against the 2,475-node Brigadier command tree extracted directly from Mojang's `server.jar --reports`. The checker walks every vanilla command and `execute` prefix left to right to infer what row the line needs.

Consider `examples/01_gaze.seam`:

```seam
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

It compiles directly to two one-line functions (verbatim from `01_gaze.seam.snap`):

```mcfunction
# gaze:tick  {}
execute as @a at @s anchored eyes run particle minecraft:flame ^ ^ ^5 0 0 0 0 10

# gaze:midas  { this: Entity, at: this }
execute anchored eyes run setblock ^ ^ ^5 minecraft:diamond_block
```

Delete `at p` from `for p in @a at p` and compilation fails immediately: `^` coordinates require `at`, and `tick` has `{ this: none, at: none, in: any }`.

It goes one step deeper. In Minecraft, `execute at @s` snapshots the entity's coordinates when the block is entered; running `tp @s ~ ~5 ~` moves the entity without moving the execution position. Under `at this`, Seam tracks commands that move `@s` (`tp`, `teleport`, `ride @s mount`, `spreadplayers`) and marks the position **stale**, warning on the first subsequent position-dependent statement until the author either re-anchors with `at this { ... }` or explicitly pins the old location with `positioned ~ ~ ~ { ... }` (`tools/programs/moved.seam`):

```seam
entity Probe : minecraft:marker {
    fn jump() at this {
        positioned ~ ~ ~ {
            tp @s ~ ~5 ~
            setblock ~ ~-1 ~ minecraft:stone
        }
        at this {
            setblock ~ ~-1 ~ minecraft:glass
        }
    }
}
```

Together with **selector multiplicity**—distinguishing single executors (`T`), optional targets (`T?` from relations like `this.attacker`, `@p`, or `limit = 1`), and lazy queries (`Query<T>`)—this eliminated the single most common class of silent `mcfunction` bugs before a server ever booted.

### 2.2 Explicit Storage Tiers and Empirical 26.3 Cost Calibration

In Seam there is no location-untyped `let x = 5`. Every scalar declares where it lives: `score` (scoreboard), `nbt` (command storage), `const` (compile-time folded), or `tag` (entity tag). Macro splices require an explicit `dyn ${expr}` marker at the use site.

Before writing the lowering pass, I built a microbenchmark pack (`bench/`) and measured every lowering primitive on a vanilla 26.3 dedicated server (Temurin JDK 25.0.4.1, flat world, `/tick sprint 200`, mean of two post-warmup sprints), plus player-side timings on a Carpet test server:

| Operation (Java Edition 26.3) | Measured time | Relative to 1 scoreboard op | Compiler rule |
|---|---:|---:|---|
| `scoreboard players set` | 0.24 µs | 0.6× | Keep single-op integer updates on scoreboards |
| `scoreboard players operation` | 0.39 µs | 1.0× | Baseline unit |
| `data modify storage` (one int) | 0.36 µs | 0.9× | Keep `nbt` globals/locals in command storage |
| Inline `/compute` (7-node int provider) | 0.63 µs | 1.6× | Lower any `≥ 2`-op integer tree to one inline `/compute` |
| Same provider by registry ID | 0.93 µs | 2.4× | Always emit providers inline as SNBT, never registry JSON |
| Inline `int_value_check` predicate (3-node) | 0.88 µs | 2.3× | Use for arithmetic comparisons (vs. 1.75 µs / 4.5× via temps) |
| Macro call (cached among 8 entries) | 2.43 µs | 6.2× | Cheap when argument sets repeat |
| Macro call (cache miss, re-parse) | 6.98 µs | 17.9× | Warn on per-tick entity `nbt` field access (`>8` entities thrash cache) |
| `data modify entity` (mob NBT write) | 6.34 µs | 16.3× | Never back entity fields with entity NBT; warn in per-tick code |
| Selector scan (5,305 loaded entities)\* | 150 µs | ~385× | Report `scans per tick` in `seam cost --tick` |
| Player NBT check (`@a[nbt=...]`, 1,746 recipes)\* | >500 µs | >1,300× | **Compile error** anywhere reachable from per-tick code |

*\*Last two rows measured on the Fabric + Carpet test server (`facts-opt`, 2026-11-02); ratios in this table are normalized against the `0.39 µs` vanilla scoreboard baseline above.*

Three concrete wins fell straight out of measuring first instead of guessing:

1. **Inline SNBT beats registry IDs.** Emitting 26.3 number providers inline inside `/compute` was both faster (0.63 µs vs. 0.93 µs) and avoided littering the pack with one JSON file per expression.
2. **Call-graph per-tick NBT price tags.** Because `advancement grant @s everything` balloons a player's NBT to 138 KB (pushing `@a[nbt=...]` from 9 µs to over 500 µs, vs. under 1 µs for `execute if items`), Seam traces reachability from `tick`, `every < 20t`, `on change`, `await until`, and per-tick advancement triggers. Any player NBT check reachable from per-tick code is a **hard compile error** with the full call chain; mob NBT and entity `nbt` record macros emit warnings.
3. **Bit-exact `Mth.sin` constant folding.** Minecraft's `sin` and `cos` float providers do not call `Math.sin`; they index a 65,536-entry sine table (`x * 10430.378` truncated to `long`, saturating around `|x| ≈ 8.8e14`). Seam's compile-time evaluator replicates that exact table so `const` folding matches runtime providers bit for bit.

### 2.3 Symbolic Chain-Cost Algebra and `when` Selector Hoisting

Because `max_command_sequence_length` silently truncates execution with no rollback, Seam tracks the exact worst-case chain cost of every function symbolically in terms of selector cardinalities (`|<selector>|`).

First, **predicate pushdown via `when` guards** (`tools/programs/when.seam`):

```seam
entity Mark : minecraft:marker {
    score f: int
    score hits: int
    tag off

    fn body() when f == 1 && !off {
        hits += 1
        ran += 1
    }
}

fn hoisted() {
    for m in @e[Mark] {
        m.body()
    }
}
```

The compiler enforces the guard at the callee's entry *and* hoists the selector-expressible predicates straight into the caller's fork (`when.seam.snap`):

```mcfunction
# wh:hoisted  {}
execute as @e[type=marker,tag=wh.Mark,tag=!off,scores={f=1}] run function wh:mark/body

# wh:mark/body  { this: Mark }
execute unless entity @s[tag=!off,scores={f=1}] run return 0
scoreboard players add @s hits 1
scoreboard players add #ran wh.seam 1
```

On 100 entities where 10 match, hoisting drops the chain cost from **241 to 41**—entities failing the guard never enter the function at all.

Second, **symbolic tick budgets** (`examples/10_boids.seam`). Each `Bird` scans neighbours within 6 blocks and 1.5 blocks, creating quadratic cost growth. Pairing `assume count(...) <= 48` with `cost <= 889` turns a one-command regression into a compile error:

```seam
fn steer() at this
    assume count(@e[Bird, distance <= 6]) <= 48
    assume count(@e[Bird, distance <= 1.5]) <= 48
    cost <= 889
{
    ...
    vx += (sum_x / seen - px) / COHESION + (avg_x / seen - vx) / ALIGNMENT + push_x / SEPARATION
    ...
}
```

Seam lowers that entire steering formula into one inline `/compute` command plus one scoreboard `+=`, and `seam cost --tick examples/10_boids.seam` prints the exact whole-tick polynomial (verbatim from the tick snapshot):

```text
per tick
  tick            5 + 10*|@e[type=block_display,tag=boids.Bird,distance=..1.5]|*|@e[type=block_display,tag=boids.Bird]| + 8*|@e[type=block_display,tag=boids.Bird,distance=..6]|*|@e[type=block_display,tag=boids.Bird]| + 65*|@e[type=block_display,tag=boids.Bird]|
  total           5 + 10*|@e[type=block_display,tag=boids.Bird,distance=..1.5]|*|@e[type=block_display,tag=boids.Bird]| + 8*|@e[type=block_display,tag=boids.Bird,distance=..6]|*|@e[type=block_display,tag=boids.Bird]| + 65*|@e[type=block_display,tag=boids.Bird]|
  scans per tick  2
  with `assume`   5 + 929*|@e[type=block_display,tag=boids.Bird]|
  chain limit     65536 (the default)
```

That formula predicts the exact breaking point of the flock: at `FLOCK = 48`, worst-case cost is **44,597** commands (`5 + 929 × 48`); at `64` packed birds it reaches **77,893** (`5 + (10×64 + 8×64 + 65) × 64`), exceeding `65,536` so the server cuts off `fly` and the flock freezes mid-air.

### 2.4 Zero-Cost Release Contracts and Live-Verified Runtime Machinery

Design-by-Contract clauses (`requires`, `ensures`, `invariant`, `old()`, `result`) and automatic watches for 32-bit integer overflow, division by zero, and non-finite `float` results (detected in one command via `/compute default float <p> 0`) compile away completely in release builds.

In `lower_boss`, a method with `requires dmg > 0`, `ensures hp == old(hp) - dmg || hp == 0`, and `invariant hp >= 0` lowers to two lines in release:

```mcfunction
# ns:boss/hit  { this: Boss }
execute store result score @s hp run compute default integer {type:"minecraft:max",inputs:[{type:"minecraft:sub",left:{type:"minecraft:score",target:"this",score:"hp"},right:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#boss.hit.dmg"},score:"ns.seam"}},0]}
execute if score @s hp matches ..99 run tag @s add enraged
```

With `--debug`, the compiler moves the implementation to `boss/hit.body` and generates the full entry, postcondition, invariant, unset-score, and arithmetic-overflow wrapper automatically:

```mcfunction
# ns:boss/hit  { this: Boss }
execute unless score @s hp = @s hp run return run function ns:_dbg/boss.unset
execute unless score #boss.hit.dmg ns.seam matches 1.. run return run function ns:_dbg/boss.hit.requires
execute unless score @s hp matches 0.. run return run function ns:_dbg/boss.invariant
scoreboard players operation #boss.hit.$old.hp ns.seam = @s hp
function ns:boss/hit.body
execute store success score #boss.hit.$ok ns.seam store result score #boss.hit.$t0 ns.seam run compute default integer {type:"minecraft:sub",left:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#boss.hit.$old.hp"},score:"ns.seam"},right:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#boss.hit.dmg"},score:"ns.seam"}}
execute if score #boss.hit.$ok ns.seam matches 0 run function ns:_dbg/boss.hit.arith.1
execute unless score @s hp = #boss.hit.$t0 ns.seam unless score @s hp matches 0 run function ns:_dbg/boss.hit.ensures
execute if score @s hp = @s hp unless score @s hp matches 0.. run function ns:_dbg/boss.invariant
```

On top of that, `v0.3.0` shipped stackless game-time coroutines (`async fn` / `await` / `cancel` / `poll every`), three tiers of `on` event handlers (advancement rewards, scanned criteria/`/trigger`, and `on change` shadow-objective diffing), recursive NBT stack frames (enough to run a recursive 32-bit float ray tracer in `examples/09_raytrace.seam`), and `sweep every`—a crash-safe incremental collector for orphaned entity storage records. Everything was brought together in `examples/11_arena/`, a five-file tactical boss arena compiling with zero per-tick player scans and zero per-tick NBT accesses.

---

## 3. Where the Vision Collided With Reality

The compiler worked. Every example compiled, every snapshot passed, and all 84 server scenarios ran green. Yet while preparing `v0.4.0`, I stopped—because two contradictions had become impossible to ignore.

### 3.1 The Internal Contradiction: "Thin as C" vs. Managed Runtime and Map Frameworks

Early in development, decision `D35` framed Seam as *"instructions as thin as C, checks as hard as Rust or SPARK."* In practice, the project was pulling in opposite directions:

- **The roadmap kept a map-making destination after rejecting map-making syntax.** An early survey of the top 50 Modrinth 26.3 packs found that 22 had zero `.mcfunction` files and only 7 had heavy periodic entity fan-out. In response, the roadmap added "ship a complete distribution world and reusable zone/dialog/item framework modules" (`v0.4.0` and `v0.8.0`). `D35` correctly cut `item`/`dialog`/`region` syntax, **but left the framework and game-world milestones untouched**—while pushing the actual optimizing compiler backend (region IR, liveness analysis, macro fusion, static interval proofs) out to `v0.6.0`.
- **The runtime was already heavier than "C", while codegen wasn't yet C-thin.** `sweep every` emits a 32-step unrolled collector with a write barrier (`$ix`) and crash-healing queue rotation (`_rt/sweep.heal`). Coroutines emit build-hash invalidation (`_rt/rebuild`) and generation counters. Meanwhile, without the deferred region IR, `05_wisp.seam` still emits five separate macros to touch a single `nbt` field (plus a sixth for `dyn` `tp`), `09_raytrace.seam` spills 22 locals across a recursive call regardless of liveness, and `requires`/`ensures`/`invariant` are runtime debug checks rather than static proofs.
- **Chain length ≠ real TPS.** Even exact chain-cost budgets count every command as `1`, whereas real tick time varies by three orders of magnitude across operations (and `assume` clauses are erased in release builds).

Fixing all of that cleanly was technically achievable—probably another 3 to 6 months of enjoyable compiler work. The real question was whether the *target* justified spending those months.

### 3.2 The External 2026 Reality: A Four-Way Structural Vise

When I evaluated `mcfunction` on Java Edition in 2026 without sunk-cost bias, four structural facts converged:

1. **Java Edition 26.1 removed code obfuscation.** Server-side **Fabric + Polymer** mods and **Paper** plugins already serve 100% vanilla clients with zero client-side installs—while offering full Java/Kotlin, real hash maps and events, 100–1,000× CPU speed, real debuggers, and no 65,536-command ceiling. Removing obfuscation eliminated the mapping friction that historically made Java modding intimidating.
2. **Modrinth's giant data packs are declarative JSON, not heavy `mcfunction`.** The 10M–25M+ download data packs (*Terralith*, *Incendium*, *Nullscape*, *Dungeons & Taverns*) are worldgen, structures, loot tables, predicates, and advancements. Mojang keeps moving high-level mechanics into JSON registries (dialogs, data-driven trades, item components), shrinking the share of packs that need complex imperative command code.
3. **Bedrock Edition already has an official TypeScript Script API (`@minecraft/server`).** The one strong distribution niche where `.jar` mods are forbidden is Realms and official sandboxed scripting—and Mojang's answer for that niche is Bedrock's first-party JavaScript/TypeScript runtime, not turning Java `mcfunction` into a general-purpose VM.
4. **Mojang's quarterly `26.x` release cadence turns a single-author `mcfunction` compiler into a perpetual treadmill.** Between `26.1`, `26.2`, and `26.3`, pack formats jumped from `101` to `107.1` to `121.0`, splitting number providers, renaming game rules, and tightening JSON schemas every three months. Maintaining a compiler tightly coupled to one command tree and its empirical quirks against quarterly breaking drops is high fixed cost for a shrinking niche.

The **adoption-cost paradox** sealed the verdict: historically, `mcfunction` succeeded *because* its barrier to entry was dropping three text files into a `.zip`. Once a compiled `mcfunction` language requires learning an effect-row type system, explicit storage tiers, symbolic cost clauses, and a CLI `--merge` workflow—while remaining bound to `mcfunction`'s ceiling—any engineer comfortable with that rigor is almost always better off writing an unobfuscated Paper plugin, a Fabric + Polymer mod, or a Bedrock TypeScript script.

I also tested two pivot ideas—stripping Seam down to a zero-lock-in linter for raw `.mcfunction`, or pitching Seam as a strict verification target for LLM-generated Java data packs. Neither survived honest scrutiny: raw `.mcfunction` lacks the type annotations that make Seam's checker precise, and LLMs already have billions of tokens of training data in Java, Kotlin, and TypeScript versus zero in a brand-new DSL.

Stopping at `v0.3.0` is not abandoning a half-baked prototype. The compiler already exists, compiles real non-trivial programs, and proved every core technical idea on live servers. Continuing toward `v1.0.0` would mostly trade months of engineering time for maintenance debt on a target VM being squeezed from all four sides.

---

## 4. What Transfers: Four Patterns for Exotic-VM Compilers

Even though Seam itself stops at `v0.3.0`, building a real compiler for a hostile, non-Von-Neumann VM produced four design patterns that generalize far beyond Minecraft:

1. **Ambient execution-context effect rows with flow-sensitive invalidation.** Tracking implicit mutable host state (`this`, `at`, `in`) in function signatures—and invalidating derived capabilities after specific side effects (`tp @s` making `at this` stale)—maps directly to interrupt/IRQ contexts in kernel code, thread/stage capabilities in ECS game engines, and uniform vs. divergent control flow in GPU shaders.
2. **Explicit heterogeneous storage tiers plus call-graph latency-cliff bans.** Making storage location syntactically mandatory (`score` vs. `nbt` vs. `const` vs. `dyn`) and turning call-graph reachability from hot roots into hard compile errors catches performance bugs that profilers only reveal in production. The exact same pattern catches `alloc`/blocking calls in real-time audio or IRQ loops, cold `SLOAD`/`SSTORE` traps on smart-contract VMs, and N+1 queries inside hot ticks.
3. **Symbolic worst-case resource bounds paired with `assume`.** Expressing cost as a symbolic polynomial over runtime cardinalities (`cost <= N` + `assume count(q) <= k`) bridges the gap between completely unbounded dynamic programs and overly rigid static-only subsets—especially on VMs with hard non-atomic cutoffs like eBPF instruction limits, Solana compute units, EVM gas limits, or hard real-time cyclic executives.
4. **Empirical target-VM calibration baked into compiler development.** Driving a real target runtime from day one with automated conformance scenarios and microbenchmarks (`bench/` + `tools/mcserver.py`) caught half a dozen subtle host semantics (inline SNBT beating registry IDs, the 8-entry macro LRU cliff, `Mth.sin` saturation, `/compute ... float <p> 0` as a one-command finiteness check) that reading documentation alone would have gotten wrong.

The strategic lesson is just as sharp as the technical ones: **only build a strict, verified compiler for a constrained VM when the constraint is load-bearing and permanent**—consensus VMs, kernel sandboxes, hard real-time loops, or GPU hardware—where no native `.jar` escape hatch sits right next door.

---

## 5. Exploring the `v0.3.0` Artifact

The repository remains open under the BSD 2-Clause License (with an output exception placing no notice requirement on compiled data packs) as a complete, self-contained reference compiler for Minecraft Java Edition 26.3:

- **Prebuilt binaries & VS Code syntax extension:** [GitHub Releases (`v0.3.0`)](https://github.com/nusu-github/seam/releases)
- **Compiler source (8 Rust crates):** [`crates/`](https://github.com/nusu-github/seam/tree/main/crates) (`seam-base`, `seam-mc`, `seam-syntax`, `seam-check`, `seam-mir`, `seam-lower`, `seam`, `seam-cli`)
- **Eleven server-verified examples:** [`examples/`](https://github.com/nusu-github/seam/tree/main/examples) — from the 20-line gaze effect (`01_gaze.seam`) to a recursive 32-bit float ray tracer (`09_raytrace.seam`), boids (`10_boids.seam`), and the five-file tactical raid arena (`11_arena/`)
- **Live 26.3 microbenchmarks:** [`bench/results.md`](https://github.com/nusu-github/seam/blob/main/bench/results.md)
- **Complete architectural decision log (`D1`–`D50`):** [`docs/decisions.md`](https://github.com/nusu-github/seam/blob/main/docs/decisions.md)
- **Full release history:** [`CHANGELOG.md`](https://github.com/nusu-github/seam/blob/main/CHANGELOG.md)
