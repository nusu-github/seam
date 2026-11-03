# Roadmap

The milestones planned toward `v1.0.0`, as themes with the issues that track them. What each release contained is in the [changelog](https://github.com/nusu-github/seam/blob/main/CHANGELOG.md).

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
