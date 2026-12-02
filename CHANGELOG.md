# Changelog

All notable changes to Seam are listed here, newest first. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Every release targets
Minecraft Java Edition 26.3 (data pack format 121.0).

## [Unreleased]

Ships as 0.3.0: declarative event and periodic entry points, whole-tick cost
accounting, multi-file programs, and typed bindings to other data packs.

### Added

- Player action handlers `on Player.<event>` (`kill of T`, `killed by T`,
  `hurt by T`, `consume`, `place`, `use_on`, `inventory`, `dimension`,
  `sleep`, `tame`, `trade`) through hidden advancements, and
  `on Player.advancement <trigger>` with raw conditions for any other trigger
  ([#89](https://github.com/nusu-github/seam/issues/89)).
- Scanned handlers `on Player.death`, `.join`, `.leave`, `.stat <criterion>`
  and `on trigger <name>[(v: int)]` over scoreboard criteria and `/trigger`
  ([#90](https://github.com/nusu-github/seam/issues/90)).
- `on change <field>` inside an entity class, with `old(<field>)`
  ([#91](https://github.com/nusu-github/seam/issues/91)).
- Periodic entry points `every <time> { ... }` over a self-rescheduling
  `/schedule` ([#92](https://github.com/nusu-github/seam/issues/92)).
- Call guards `fn f() when <expr>` on methods and `as <Class>` functions; a
  fork's tests move into its selector
  ([#93](https://github.com/nusu-github/seam/issues/93)).
- `seam cost --tick`, the per-tick and per-event budget tables with
  `scans per tick`, and `seam build --chain-limit <N>`
  ([#94](https://github.com/nusu-github/seam/issues/94)).
- Several files per program with `import "<path>"`; an imported file may omit
  `namespace` ([#95](https://github.com/nusu-github/seam/issues/95)).
- `extern fn [#]ns:path() [-> int] [row] [cost <= N]` for functions of other
  packs, and physical names `score x: int in "<obj>"`,
  `in "<holder> <obj>"`, `tag t in "<tag>"`
  ([#35](https://github.com/nusu-github/seam/issues/35),
  [#85](https://github.com/nusu-github/seam/issues/85)).
- `const for`, `const if`, and `float` constants folded as the game's
  providers compute them, in expressions, splices and selector keys
  ([#18](https://github.com/nusu-github/seam/issues/18)).
- `sweep every <time> [grace <time>]` for the records of mobs that die
  outside `kill`, and `poll every <time>` on entity coroutines for wakes
  missed while unloaded ([#22](https://github.com/nusu-github/seam/issues/22),
  [#56](https://github.com/nusu-github/seam/issues/56)).
- Price tags on NBT in per-tick code: a player's NBT is an error, another
  entity's NBT and an `nbt` field are warnings
  ([#96](https://github.com/nusu-github/seam/issues/96)).
- Spatial selector keys `x`, `y`, `z`, `dx`, `dy`, `dz` as single constant
  values; a selector with all of `x`, `y`, `z` needs no `at`; `at this` on
  entity coroutines; trailing `//` comments after a command
  ([#79](https://github.com/nusu-github/seam/issues/79),
  [#80](https://github.com/nusu-github/seam/issues/80),
  [#84](https://github.com/nusu-github/seam/issues/84),
  [#88](https://github.com/nusu-github/seam/issues/88)).
- `cancel f` and `cancel b.f` without an argument list.
- A warning when one occurrence of an event handler passes the chain limit.
- `seam cost` names the declared bounds it counts: `(declared: <id>)`.
- A second test server (Fabric + Carpet) and a real protocol client for the
  facts that need players ([#87](https://github.com/nusu-github/seam/issues/87)).
- `examples/11_arena/`: a five-file wave and boss arena with no per-tick
  player scan or per-tick NBT access
  ([#97](https://github.com/nusu-github/seam/issues/97)).

### Changed

- The documentation: the syntax reference and the specification are one
  "Language" section of thirteen pages, each its forms and tables followed
  by numbered rules; a getting-started page, a command-line reference, this
  changelog and a contributing guide are new; the roadmap keeps the future
  only.
- Selector range keys: each of `distance`, `level`, `x_rotation`,
  `y_rotation` and a score is written once and intersected; a negative low
  end of `distance` or `level` reads as 0; both rotation ends are written and
  a reversed range is the arc across 180.
- The `ok:` line reports how many files the program spans.
- An `nbt` local or an NBT-passed parameter live across an `await` is an
  error.
- `exists(q)` stops at the first match (`limit=1`) where `q` has no `sort`;
  `count` and the sweep's liveness test are counted as run-less chains.
- CRLF line endings are read as LF, so a program's build id does not depend
  on them.

### Fixed

- A string constant spliced into a quoted SNBT string is escaped.
- A quoted string becomes a text component array only where a component is
  read; a string constant with a space is read as a component in component
  position.
- A `float` result is watched before the store that may change its inputs.
- `min`, `max` and `for` bounds at the ends of the 32-bit range are kept in
  range.
- `summon <Class>` in a file that imports the class's declaration from another
  file is read as a constructor.

## [0.2.0] - 2026-11-01

Command-tree validation, `enum` and `match`, text component splices,
incremental migration, VS Code highlighting, and the documentation site.

### Added

- Full parsing of every vanilla command line against the embedded 26.3
  command tree and code-defined registries: subcommand names with nearest
  suggestions, argument counts, bounds, ranges, time literals, selector keys
  and constraints, resource locations, registry ids, scoreboard operations,
  coordinate mixing; context rows inferred across `execute` modifiers;
  `function <ns>:<path>` resolved in the program's namespace
  ([#13](https://github.com/nusu-github/seam/issues/13),
  [#45](https://github.com/nusu-github/seam/issues/45)).
- `enum` types and exhaustiveness-checked `match` statements; debug-build
  entry checks that an `enum` field lies within its variants
  ([#17](https://github.com/nusu-github/seam/issues/17)).
- `${expr}` inside `minecraft:component` arguments lowers to native `score`,
  `storage` and `selector` components without a macro
  ([#16](https://github.com/nusu-github/seam/issues/16)).
- `return result of <command>` and `return success of <command>`
  ([#30](https://github.com/nusu-github/seam/issues/30)).
- A warning when `~`, `^`, `@p`, `distance` or an `at` call follows a move
  of `@s` under `at this` ([#20](https://github.com/nusu-github/seam/issues/20)).
- Non-finite `float` results and `int(f)` out of range are watched in
  `--debug` builds ([#40](https://github.com/nusu-github/seam/issues/40)).
- A whole-statement `kill` of the executor drops the entity's storage record
  first ([#22](https://github.com/nusu-github/seam/issues/22)).
- `+ ?` in `seam cost` for calls into other namespaces, `#tags` and
  unchecked lines that call or fork
  ([#47](https://github.com/nusu-github/seam/issues/47)); recursion frames
  cleared on `/reload` ([#46](https://github.com/nusu-github/seam/issues/46)).
- `seam build --merge <pack-dir>`: hand-written packs merged into the output
  with shared function tags combined and path collisions rejected
  ([#50](https://github.com/nusu-github/seam/issues/50)).
- VS Code extension `seam-language-<version>.vsix` with a grammar generated
  from the command tree ([#49](https://github.com/nusu-github/seam/issues/49)).
- The documentation site, the tutorial, the migration guide, the split of
  the design document into the specification and the internals, and the
  `llms.txt` / `llms-full.txt` bundles; `seam-docs-<version>.zip` attached to
  releases ([#51](https://github.com/nusu-github/seam/issues/51),
  [#65](https://github.com/nusu-github/seam/issues/65)).
- Diagnostics: suggestions on unknown root commands, a unit hint on a bare
  `await 40`, `fn` suggested for `function`
  ([#48](https://github.com/nusu-github/seam/issues/48)).

### Changed

- The `ok:` summary line is withheld when a `cost <= N` check fails.

## [0.1.2] - 2026-11-01

### Added

- Prebuilt `seam` binaries for Windows x64, Linux x64 and macOS (Apple
  silicon and Intel) with `sha256sums.txt`; `cargo binstall` support.

### Changed

- The minimum supported Rust version is 1.88, and CI checks it.
- `seam check` and `seam build` print `ok` only when lowering, `cost`
  clauses included, succeeded.

## [0.1.1] - 2026-11-01

### Changed

- The compiler is one crate per stage (`seam-base`, `seam-mc`,
  `seam-syntax`, `seam-check`, `seam-mir`, `seam-lower`, `seam`,
  `seam-cli`); diagnostics are drawn by `codespan-reporting`
  ([#42](https://github.com/nusu-github/seam/issues/42)).
- Golden snapshot tests pin the release and debug pack of every example and
  probe program.

### Fixed

- Constant arguments of a fork body were hoisted even when a later write could
  overwrite them; they are hoisted only when the body is one call
  ([#42](https://github.com/nusu-github/seam/issues/42)).
- A run-less `execute` chain (`execute store ... if ...` with no `run`) is
  counted by its modifiers ([#43](https://github.com/nusu-github/seam/issues/43)).

## [0.1.0] - 2026-11-01

The first release.

### Added

- The `seam` compiler: `seam check`, `seam build` (release and `--debug`),
  `seam cost`.
- Entity classes with `score`, `tag` and `nbt` fields; context rows (`this`,
  `at`, `in`) checked at every call; queries and relations with typed
  multiplicity; `float` arithmetic through the 26.3 number providers;
  coroutines (`async fn`, `await`, `start`, `cancel`); contracts
  (`requires`, `ensures`, `invariant`, `assume`) with watched arithmetic in
  debug builds; a symbolic chain cost per function and `cost <= N` budgets.
- Ten leveled examples under `examples/`, verified on a 26.3 dedicated
  server.
- BSD-2-Clause license with an output exception: a data pack written by
  `seam build` carries no notice requirement.

[Unreleased]: https://github.com/nusu-github/seam/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/nusu-github/seam/releases/tag/v0.2.0
[0.1.2]: https://github.com/nusu-github/seam/releases/tag/v0.1.2
[0.1.1]: https://github.com/nusu-github/seam/releases/tag/v0.1.1
[0.1.0]: https://github.com/nusu-github/seam/releases/tag/v0.1.0
