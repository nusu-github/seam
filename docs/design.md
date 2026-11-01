# Seam: language design

> Status: draft 0.2, 2026-10-31. The language is named Seam (decision D10).
> This document describes the language as designed so far. The reasons and the
> alternatives that were rejected are in [decisions.md](decisions.md).
> D16, D17 and D18 were decided on 2026-10-31; the README lists what the
> compiler does not lower yet. D19 proposes the optimization work that
> follows version 1: measurements, macro fusion, a region IR; D20 records
> the proposals of a fifth review as issues [#16](https://github.com/nusu-github/seam/issues/16) to [#30](https://github.com/nusu-github/seam/issues/30);
> D21 records the difficulties the thesis forces, with a stance on each,
> and files four alternatives as issues [#32](https://github.com/nusu-github/seam/issues/32), [#33](https://github.com/nusu-github/seam/issues/33), [#34](https://github.com/nusu-github/seam/issues/34) and [#35](https://github.com/nusu-github/seam/issues/35).
> D22 (2026-11-01) fixes the scope of v0.2.0 from a survey of the other
> data pack tools and ships binaries with every release. D23 and D24
> (2026-11-01) make the row scan read an `execute` prefix and parse command
> arguments against the embedded tree.

## 1. Purpose

A language that compiles to Minecraft Java Edition data packs: mcfunction files
plus the JSON registries around them. Its reason to exist is not to bring a
general-purpose language into Minecraft; wasmcraft2 already does that. It is to
capture, in the type system, the parts of mcfunction's execution model that
every data pack author handles by hand and gets wrong:

- the execution context (`@s`, position, dimension) that `execute` establishes
  and that functions silently depend on;
- where a value lives (scoreboard, NBT storage, compile time) and what each
  location costs;
- how many entities a selector yields (zero, one, many);
- what the code costs in commands per tick, and how it is split across ticks.

Thesis: the world side is objects (entities and the execution context), the
computation side is expressions, and the seam between them is explicit in the
source.

Non-goals: versions before Java Edition 26.3, Bedrock Edition, compiling
existing general-purpose languages.

## 2. Target platform

Java Edition 26.3 and later only (decision D1). 26.3, released 2026-09-15, added
arithmetic number providers and the `/compute` command. That changes the
arithmetic model enough that earlier versions would need a second backend.

### 2.1 mcfunction as an instruction set

| mcfunction | Consequence for the language |
|---|---|
| Registers are unbounded (fake player x objective). There is no register allocation; the currency is command count and tick time. | The cost model counts commands and estimates time. `cost` contracts. |
| There is no indirect addressing. Dynamic indices and function values exist only through macro functions (`$(x)`), which re-parse on a cache miss. | `dyn` marks every macro the program asks for; a macro the storage layout needs (an entity's `nbt` field) is marked by its declaration (3.4). A dynamic index with a static bound may lower to a dispatch tree instead. |
| The execution context (`@s`, position, rotation, dimension) is an implicit register set that `execute` writes for one command. A called function cannot change its caller's context. | Every named function declares a context requirement row. |
| Scoreboard arithmetic is 32-bit two's complement with floor division and wraps on overflow. Number providers (26.3) evaluate int and float expression trees in one command and cancel on int overflow. | `int` is i32 with floor division; overflow is a contract violation. `float` lives in NBT and is computed with providers. |
| Loops are recursive function calls bounded by the `max_command_sequence_length` game rule. `return` is early exit. `execute as` forks are bounded by `max_command_forks`. | `max_command_sequence_length` is the `chain` metric of the cost model (3.9); `max_command_forks` is not counted yet. |
| Failure does not stop a function. A failing command (unset score read, division by zero, empty selector) is skipped and the function continues. Success and result of any command are observable with `execute store`. | Contracts turn observable failures into diagnostics in debug builds. |
| `schedule` runs a function later with no context. | Multi-tick code is a state machine that re-establishes its own context on wake-up. |

### 2.2 Facts the design relies on

Checked against the Minecraft Wiki and the 26.3 command tree (`misode/mcmeta`,
branch `26.3-summary`) on 2026-10-31 unless marked *(verify)*; the *(verify)*
items are collected in section 7.

- `/compute <default | block <pos> | entity <target>> (float <provider> [<scale>] | integer <provider>)`.
  The provider is an inline definition or a registry ID. A float result is
  multiplied by `scale` and floored. The command fails if the provider cannot
  be evaluated in the given context.
- `/data modify <target> <path> (set|append|insert|merge|prepend) compute (default | block <pos> | entity <target>) (float | integer) <provider>`
  writes int tags or float tags. The float providers compute in 32-bit
  floats, node by node, and write `TAG_Float` (verified on a 26.3 server,
  2026-11-01, `tools/scenarios/facts-width.txt`: `16777216 + 1`, and a
  `16777217.0d` or `16777217` tag read by a `storage` leaf, give
  `1.6777216E7f`; `0.1 + 0.2` gives `0.3f`; `3e38 * 10 / 10` gives `0.0f`).
  A result that is not finite (an overflow, a division by zero, `sqrt` of
  a negative) propagates through the tree as the IEEE infinity or NaN
  (`min(3e38 * 10, 1.0)` is `1.0`), and `data modify ... compute float`
  then writes `0.0f` and succeeds. `/compute ... float` on the same
  provider fails with `invalid value (Infinity)`, so an `execute store`
  around it stores 0; `from_float` of it fails the same way; and
  `float_value_check` compares it as `0.0` (#40). `/compute ... float <p> 0`
  fails on such a result too and succeeds on every finite one, however
  large (`-3.4E38` is "rounded to 0"), so it tells the two apart in one
  command (verified 2026-11-01, `tools/scenarios/facts-nonfinite.txt`;
  the debug watch of 3.4 rests on it). A bare number where a provider is
  expected is read as a registry id, not as a constant. The context and the
  mode are mandatory and there is no scale argument.
- Predicates compare numbers with `int_value_check` and `float_value_check`:
  fields `value` and `test`, each an inline value or a provider; `test` is a
  range with `min` and `max`, or a single value. The older `value_check` was
  removed in 26.3 Pre-Release 1. `execute if predicate` takes a predicate ID or
  an inline definition. Providers work in `test`, as the single value and
  as `min` and `max` (verified on a 26.3 server, 2026-10-31). Since Snapshot 4 a predicate names its kind with
  `"type"`, no longer `"condition"`, a bare array is no longer an `all_of`,
  and one malformed predicate or provider file keeps the whole pack from
  loading (MC-310325).
- The command limits are the game rules `max_command_sequence_length`
  (commands per chain) and `max_command_forks` (forks per command), both
  defaulting to 65536.
- The 26.3 release uses data pack format 121.0, written as `min_format` and
  `max_format` in `pack.mcmeta`; the array form `[121, 0]` loads (verified
  on a 26.3 server, 2026-10-31).
- `/reload` reloads the provider registries, which are among the
  reloadable registries (reported by a review); reopening the world is not
  needed.
- The 26.3 command tree describes every vanilla command and the parser of
  each argument. The compiler embeds it, with the registries it checks ids
  against, as written by the data generator of the game's own server jar
  (`java -DbundlerMainClass=net.minecraft.data.Main -jar server.jar
  --reports`; `tools/gamedata.py` runs it and writes
  `crates/seam-mc/data/<version>/`; the tree is structurally identical to
  `commands/data.json` of `misode/mcmeta`, verified on 2026-11-01). The
  compiler parses every vanilla command line against the tree and checks
  the argument kinds 3.11 lists (D24), and resolves a `function` argument
  in the program's namespace to the program's function (D25).
  Brigadier cannot record a redirect to the root, so `execute run` and
  `return run` appear as literals with neither children nor a redirect.
  The code-defined registries in the data are `attribute`, `block`,
  `entity_type`, `item`, `mob_effect`, `particle_type` and
  `point_of_interest_type`; the data-driven ones (enchantments, damage
  types, biomes, ...) are not in the generator's report and are never
  checked. A weekly workflow compares the embedded version with Mojang's
  manifest and fails when a newer release exists (D1).
- Provider registries: `context_int_provider` and `context_float_provider`.
  Operations in both: `add`, `mul`, `sub`, `div`, `mod`, `pow`, `min`, `max`,
  `avg`, `abs`, `negate`. Int only: `floor_div`, `floor_mod`, `from_float`.
  Float only: `ceil`, `floor`, `round`, `truncate`, `sin`, `cos`, `sqrt`,
  `length`, `from_int`. Leaves: `constant`, `uniform`, `binomial`, `score`
  (target is a fixed name or UUID, or a context entity: `this`, `attacker`,
  `direct_attacker`, `attacking_player`, `target_entity`,
  `interacting_entity`), `storage`, `enchantment_level`,
  `environment_attribute`, `conditional`, `number_dispatcher`,
  `weighted_list`. Int `div`, `mod` and `avg` round toward zero; `floor_div`
  and `floor_mod` toward negative infinity. An int result outside 32 bits
  cancels the calculation. `score` and `binomial` exist only in the int
  registry and `enchantment_level` only in the float one (26.3 registry
  dump), so a float expression reads a score through `from_int`. Verified
  on a 26.3 server: a `score` leaf whose score is unset yields its
  `fallback`, 0 by default, and `fallback` takes a provider, so a `div` by
  zero there fails the command (`invalid value (/ by zero)`); an int
  overflow fails the command the same way; `execute store` writes 0 when
  the `compute` fails; a provider written inline as SNBT works in
  `/compute` and `execute if predicate`; `target: "this"` reads the
  executor's score. That float `mod` truncates toward zero (Pre-Release 3)
  is still the review's report.
- Scoreboard `/=` and `%=` are floor-based, `Math.floorDiv` and `floorMod`
  since 18w32a; `*=` wraps.
- `data get ... <scale>` multiplies, then rounds down.
- Macro functions keep the 8 most recent argument sets per function
  (`MacroFunction.MAX_CACHE_ENTRIES`). A call re-parses only on a cache miss.
- 21w37a (1.18) removed the length limits of objective names, score holder
  names and team names, so generated names may carry a full function path
  (a review reports 32,767 as the current limit).
- `schedule function` runs the function from the server's command source: no
  `@s`, the world spawn as position, the overworld as dimension.
- Since 1.20.3 a function that executes no `return` has no result, and an
  `execute store result ... run function` around it stores nothing. Every
  path of a function with a return type must therefore end in `return`,
  and a wrapper that forwards a result ends in `return run`. Verified on a
  26.3 server: `execute store success score` around such a function leaves
  the score untouched, and a function abandoned with
  `return run function <report>`, where the report ends in `return fail`,
  reports `returned 0` and stores success 0.
- A dedicated server with no player online keeps no chunk loaded, not even
  the spawn chunks: entities summoned there are stored but invisible to
  selectors, and nothing ticks, until `forceload add` or a player arrives.
  The runtime (3.10) assumes loaded chunks, as every data pack does.
- Game rules have snake_case names in 26.3, with `minecraft:` aliases:
  `advance_time`, `advance_weather`, `spawn_mobs`, `spawn_monsters`,
  `send_command_feedback`, `max_command_sequence_length`,
  `max_command_forks`.
- Selector ranges are closed intervals: `distance=..10` includes 10. There is
  no strict inequality in selectors.
- A selector with `distance`, `dx`/`dy`/`dz` or `x`/`y`/`z` matches only
  entities in the execution dimension. `@n`, `sort`, `limit` and the
  rotation keys do not restrict it, and across dimensions `@n` and
  `sort=nearest` compare raw coordinates: an entity at the same
  coordinates in the Nether is nearer than one 100 blocks away in the
  Overworld. `execute at` moves the dimension to the entity's; `execute
  as` does not (verified on a 26.3 server, 2026-11-01,
  `tools/scenarios/facts-dimension.txt`; `@p` was not measured, the test
  server has no player).
- Verified on a 26.3 server (`tools/scenarios/chain-limit.txt`,
  `chain-limit-2.txt`): `max_command_sequence_length` counts, per command
  line, one for every `execute` modifier (once, however many contexts the
  line forks into, and a failing `if` still counts) and one for the
  command after `run` per context it runs in; a `function` call counts
  one plus the callee's lines, an empty function included; `return run
  <command>` counts as the command alone and, over a forking command,
  runs one context only; a `return <value>` counts nothing; an
  `if function` is a call per context, one plus the callee's lines, and
  counts nothing per line (`facts-parse.txt`, 2026-11-01); the top-level
  call counts too. A fork that exceeds `max_command_forks` fails
  entirely: no context runs.
  `execute store result` over a forking command keeps the last context's
  result (1..5 stored 5), and `store success` stores 1. Score holder
  names and NBT path keys accept `$`; objective names and tags do not
  (`[0-9A-Za-z_.+-]`); dots are accepted in both.
- A storage whose tags are all removed is not written to
  `world/data/<ns>/command_storage.dat`, while a storage with a tag left
  is (verified on a 26.3 server, 2026-11-01, `tools/scenarios/mages.txt`
  and the file after the save): a record emptied by `<class>/drop` (3.4)
  costs nothing on disk.
- The execution position is a value, not a reference to the executor:
  `tp @s ~ ~5 ~` inside a function moves the entity and leaves the
  position where `execute at` took it, so a `~` on the next line measures
  from the old place, and only another `execute at @s` reads the new one
  (verified on a 26.3 server, 2026-11-01, `tools/scenarios/moved.txt`;
  the warning of 3.2, D28, rests on it).

## 3. Core model

### 3.1 Two sides and the seam

World side: entities, tags, the execution context, selectors. Values here are
contexts, not data. They cannot be put in a variable without paying for it
(3.3).

Computation side: `int`, `float`, `bool`, compile-time constants, expression
trees. Values here have a location (3.4).

The seam: `execute store result score ... run compute ...`,
`data modify ... compute ...`, `execute if predicate ...`, the `result of`
and `success of` forms that carry a vanilla command's result into a score,
and the constructs that enter a context (`for`, `if let`, `at this`,
`positioned`, `in`, `anchored`, `summon`, `attach`).
Every crossing is visible in the source. A world-side value becomes data only
through an explicit construct, and a datum reaches the world only through a
store. Declarations follow the sides: a world-side name is bound with `let`
(`let b = this.attacker`, `let q = @e[Boss]`), and a datum declares its
location with `score`, `nbt` or `const`; there is no untyped `let x = 5`.

### 3.2 Context rows

Every named function declares a requirement row with three slots.

| Slot | Values | A requirement arises from | Provided by |
|---|---|---|---|
| `this` | `none`, or an entity class `T` | `this`, field access, method calls | `for b in <query>`, `if let b = <relation>`, `summon` and `attach` blocks, `entity` blocks (implicit) |
| `at` | `none`, `some`, `this` | `~` and `^` coordinates, `@p`, `@n`, selectors with `distance`, `dx`/`dy`/`dz`, `sort=nearest` or `sort=furthest`, and the vanilla commands of 3.11 | `at this`, `positioned`, `for b in q at b`, `if let b = r at b`, `summon` blocks |
| `in` | a dimension, or `any` | calling a function that requires a dimension | `in` blocks |

Rules:

- Rows are requirements only. A function never changes its caller's context,
  because `execute` modifiers scope to one command. Blocks are the only
  providers; a vanilla `execute` prefix provides context to the rest of
  its own line (3.11), never to the statements after it.
- `anchored eyes { }` changes the anchor of `^` coordinates and nothing in
  the row.
- A call type-checks when the caller's current row contains the callee's row:
  `this` by subtyping (`Elite <: Boss <: Entity`), `at` by
  `this >= some >= none`, `in` by equality, where a known dimension also
  satisfies `any`.
- `at: this` means the position is the executor's own, as after
  `execute at @s`, taken when the block was entered: a command that moves
  the executor afterwards (`tp @s`) does not move the execution position,
  and the row does not pretend it does (verified, 2.2). The checker warns
  when a statement after such a move uses the position (D28, #20): under
  `at: this`, a vanilla line that moves the executor (`tp` or `teleport`
  with `@s` or with no target, `ride @s mount`, `spreadplayers` on `@s`,
  under its own `execute` prefix too unless `as` made `@s` another
  entity) marks the position stale for the rest of the block and of the
  enclosing blocks of the same executor, through `if`, `while`, `for`
  over a range, `match`, `anchored`, `in`, `at this` and `positioned`
  (a move inside those reaches the statements after them), not past
  `for b in q`, `if let` or `summon`, whose executor is another entity.
  The first statement that then needs the position, a `~`/`^`, `@p`,
  `@n` or a distance selector, a `summon`, a relative `positioned`, a
  call of a function declared `at`, or a `function` line whose callee
  declares `at`, gets `warning: `@s` was moved by `tp`, so the position
  is no longer the executor's`, with the move and the use labelled and
  the help `wrap the statements after the `tp` in `at this { ... }``,
  once per move. `at this { }`, `positioned`, `for b in q at b`,
  `if let b = r at b`, `summon { }` and the continuation after an
  `await` take their position afresh, so nothing before them is stale
  inside; a line whose own prefix provides the position (`execute at @s
  run ...`) is not stale either. To act at the old position on purpose,
  pin it: `positioned ~ ~ ~ { tp @s ~ ~5 ~  particle ~ ~ ~ }` has
  `at: some`, a position that is not the executor's. A target that may
  include the executor without naming it (`tp @e[...]`) is not read: a
  selector's membership is not known statically. `execute as` does not move the
  position, so inside `for b in @e[Boss] { ... }` the row is
  `{ this: Boss, at: some }` when the outer row had any position: still a
  position, but no longer the executor's. A method that uses `~` relative
  to its own entity declares `at this` and can only be called from
  `for b in q at b`, `if let b = r at b` or an `at this` block. This
  catches the "wrong entity's position" bug that string-level `execute`
  embedding cannot.
- How each construct changes the row (the checker's `enter_*` rules):

  | Construct | `this` | `at` | `in` |
  |---|---|---|---|
  | `for b in q { }`, `if let b = r { }` | `b` | `this` weakens to `some`; `some` and `none` stay | unchanged |
  | `for b in q at b { }`, `if let b = r at b { }` | `b` | `this` | kept when `q` is a selector with `distance`, `dx`/`dy`/`dz` or `x`/`y`/`z`; otherwise forgotten: `execute at` moves to the entity's dimension |
  | `at this { }` | unchanged | `this` | forgotten, unless `at` already was `this` |
  | `positioned x y z { }` | unchanged | `some` | unchanged |
  | `in d { }` | unchanged | unchanged | `d` |
  | `summon T { }` | `T` | `this` | unchanged |
  | `attach T { }` | `T` | unchanged | unchanged |
  | after `await` | the owner | `this` | forgotten |
  | after `if`/`else` | unchanged | the weaker branch | kept only when both branches agree |

  `execute at` also sets the rotation, so `at: this` carries the executor's
  rotation and `^` coordinates measure from it; `positioned` keeps the
  rotation of the context it is in. The row does not track rotation
  separately: `^` after `positioned` uses whatever rotation the context
  had, as in mcfunction. A selector with `distance`, `dx`/`dy`/`dz` or
  `x`/`y`/`z` matches only entities in the execution dimension (2.2), so
  `for b in q at b` and `if let b = q at b` keep a known `in` when `q` is
  such a selector; a relation, a spliced query and an unbounded selector
  forget it.
- Rows are explicit on every named function (D5). Inside an
  `entity T { ... }` block `this: T` is implicit. Free functions default to
  `{ this: none, at: none, in: any }`. `tick` and `load` are fixed at that
  default. Blocks are inferred.
- Errors are local (D5): at a call they point at the call and name the
  callee's declared row; inside a function they name the construct that
  raised the requirement:

```
error: `pulse` requires a position, but `tick` has none
  note: `pulse` declares `at` in its signature
  help: give it one: `for p in @a at p { pulse() }`, `at this { ... }` or `positioned ... { ... }`
```

### 3.3 Entities, classes and multiplicity

A class is an entity type filter plus a set of tags. `entity Boss : minecraft:zombie`
means `type=zombie` plus the tag `Boss`. The compiler is the only writer of
class tags, so `@e[Boss]` is sugar for `@e[type=zombie,tag=ns.Boss]` and the type
is trusted. The game itself converts some mob types (a zombie under water
becomes a drowned), after which the `type` filter no longer matches; a
class over several vanilla types through an entity type tag is [#33](https://github.com/nusu-github/seam/issues/33).

An entity appears in a program at exactly three costs (D2; handles are
deferred), plus the capture of D18 (below), which scans the class once per
use:

| Tier | Form | Compiles to | Type |
|---|---|---|---|
| 0 | the executor `@s` | nothing | `Boss`, exactly one; usable only as a context. `@s[Boss, hp < 100]` is `Boss?`: the filter can reject the executor |
| 1 | a relation: `this.attacker`, `this.owner`, `this.vehicle`, ... | one `execute on <relation>` modifier | `Entity?`, zero or one; `Query<Entity>` for `passengers` |
| 1 | a query: `@e[Boss, distance <= 10]` | the selector, re-evaluated at each use | `Query<Boss>`, a lazy query, zero or more |

The relations are the `execute on` relations of the game, with the
multiplicity the game gives them; the related entity has no class until a
binding narrows it:

| Relation | Type |
|---|---|
| `attacker`, `controller`, `leasher`, `origin`, `owner`, `target`, `vehicle` | `Entity?` |
| `passengers` | `Query<Entity>` |

A relation's entity is narrowed by a class filter on the relation,
`if let p = this.attacker[Player] { ... }`, which keeps the relation's
multiplicity and lowers to one `if entity @s[type=player]` (or
`@s[type=zombie,tag=<ns>.Boss]`) modifier after the `on` (D18); a filtered
`@s` inside the binding does the same, `@s[Player]` being `Player?`
because the filter can reject the executor.

- `T` is not a value. Only `this` has this type. It cannot be stored.
- Binding is entering a context. `if let b = this.attacker { ... }` compiles
  to `execute on attacker run function <body>`; `for b in @e[...] { ... }` to
  `execute as @e[...] run function <body>`. In the body the executor is the
  bound entity: `this` always names the current executor, and `b` is another
  name for it. The enclosing executor has no name inside the body unless it
  was bound before the fork with `let me = this`; such a name used inside a
  fork is the capture below, which pays an id before the fork and a scan
  of the class at each use.
- `if let b = rel { then } else { otherwise }` lowers through a flag:
  `scoreboard players set #<function>.$t<n> <ns>.seam 0`, then
  `execute on attacker run function <then>` whose first command sets
  the flag to 1, then `execute if score #<function>.$t<n> <ns>.seam matches 0
  run <else>` (a function when the `else` has more than one command).
  The relation or selector is evaluated once, and nothing the `then` branch
  does can trigger the `else` branch. Without `else` the flag is omitted.
- `if let b = @e[Boss, limit = 1] { ... }` does the same for a selector
  that matches at most one entity (`limit = 1`, `@p`, `@n`), through
  `execute as`.
- `summon Boss { ... }` is the constructor (D10). It lowers to
  `execute summon zombie run function <body>`, whose first command is
  `function <class>/new`: the tags of the class and of every ancestor (so
  that an `Elite : Boss` answers `@e[Boss]`), the default of every `score`
  field, and the id and record when the class has `nbt` fields. The block
  follows (without a block the summon calls `<class>/new` directly) and runs
  as the new entity with row `{ this: Boss, at: this }`. The statement
  requires `at`. A debug build checks the invariants of the class chain
  right after the constructor, reporting only: a default that violates an
  invariant is the program's mistake, and this check is what "invariants
  hold from birth" rests on. An entity tagged by hand is outside the
  language's guarantees.
- `attach T { ... }` (D18) brings an existing entity in:
  `execute if entity @s[type=<vanilla>] unless entity @s[tag=<ns>.T] run
  <body>`, where the body calls `<class>/attach` (the tags of the class
  chain, then `execute unless score @s f = @s f run scoreboard players set
  @s f <default>` for each score field) and runs the block as the new `T`
  at the unchanged position; a debug build checks the invariants after it,
  as after a constructor. It does nothing to an entity that is one
  already, so a `tick` can attach every player. `detach T` removes the
  tags of `T` and of its subclasses, and keeps the scores and the `nbt`
  record, which a later `attach` finds again; a `kill` of the executor
  drops the record first (3.4, D30). The checker rejects an `attach` whose
  executor's class has another vanilla type, since it could never apply.
- A query is lazy. `let q = @e[Boss]` names the selector and each use
  re-evaluates it. A snapshot is made explicitly by tagging.
- A name bound with `let me = this` (or a fork's own variable) and used
  inside a body that runs as another entity is a capture (D18). Right
  before the body, the executor gets an id if it has none,
  `execute unless score @s <ns>.id = @s <ns>.id run function <ns>:_rt/id`
  (the next value of the counter `#$id`), and the id is copied into a
  register, `scoreboard players operation #<function>.$cap<n> <ns>.seam =
  @s <ns>.id`. Inside the body, every use of the name is a fork over the
  captured entity's class filtered by the id:
  `execute as @e[type=zombie,tag=<ns>.Boss] if score @s <ns>.id =
  #<function>.$cap<n> <ns>.seam run ...` (`@a` for a player, `@e` for an
  `Entity`). A method call runs under those modifiers; a field is read
  into a temporary through them (`execute store result score ... run
  scoreboard players get @s f`) and written through them, with the value
  computed first as this entity, since `@s` is the captured one inside; a
  tag field is tested with `store success`. As a command target, `${me}`
  is a scoped tag around the one command: the fork tags the entity
  `<ns>.sel<n>`, the command names `@e[tag=<ns>.sel<n>,limit=1]`, and the
  tag is removed right after. The register is saved like any other across
  recursive calls, nothing is left on the entity, and the cost is one scan
  of the class per use, reported as such. A scoped tag was the first plan
  and was dropped: it breaks under recursion, where the same site tags a
  second entity before the first is released, and needs a cleanup on
  every exit path.
- An empty selector is the null pointer of mcfunction: `execute as @e[...]`
  with no match runs nothing, silently. The `?` and `Query<>` types make the case
  visible and force a binding construct.
- Fields: `score` (per-entity i32, works on players) and `tag` (per-entity
  bool). A `score` field may declare a default (`score hp: int = 500`);
  without one it starts at 0. `nbt` fields on entities live in storage
  keyed by the entity's id (3.4, 6.7): writing entity NBT re-serializes the
  entity and is impossible on players.
- Lifetime belongs to the game. Entities die, despawn and unload outside the
  program; there are no destructors. A fork body may run for an entity that an
  earlier iteration killed. `requires alive` lowers to one
  `execute if entity @s` modifier. Parts whose lifetime follows an
  owner's are [#26](https://github.com/nusu-github/seam/issues/26).

### 3.4 Values and locations

Computation-side types: `int` (i32), `float`, `bool`, compile-time constants,
and strings (limited, see 3.6). Every variable declares where it lives.

| Location | Holds | Compare and branch | Arithmetic |
|---|---|---|---|
| `score` | `int`, `bool` | `execute if score`, the cheapest | scoreboard operations, or a provider reading `score` |
| `nbt` (storage) | `int`, `float`, `bool`, structured data | predicates only | providers via `data modify ... compute` |
| `const` | anything known at compile time | folded | folded |

- Moves between locations are explicit: every variable declares its location
  (`score x = ...`, `nbt f = ...`), so an assignment between two variables is
  a visible move. The compiler never chooses a location, so the generated
  commands read like the source.
- An `enum` is an `int` whose values are its variants (D27,
  [#17](https://github.com/nusu-github/seam/issues/17)):
  `enum Phase { Idle, Charge = 5, Laser }` gives `Idle` 0, `Charge` 5,
  `Laser` 6, each value distinct. It lives wherever an `int` does, and a
  place of it without an initializer starts at the first variant. Its
  operations are assignment, `==` and `!=` with a variant or a value of
  the same enum, `match`, the selector comparison (`phase == Idle` is
  `scores={phase=0}`) and `int(e)`; no arithmetic, no ordering, no
  conversion from an `int` (a value another pack writes is checked by a
  debug build, 3.7). A variant is written `Phase.Idle`; the bare name is
  for `match` arms and selector comparisons, where the enum is known.
  `match` on an enum or an `int` lowers to one
  `execute if score <value> matches <range> run <body>` per contiguous
  run of an arm's values, the body inlined when it is one command and a
  sub-function otherwise, as an `if` body is, and `_` to the `unless`
  chain over the listed ranges; the arms are disjoint, so the order
  carries no meaning, an enum `match` without `_` is exhaustive, and the
  chain cost is static (one per arm's range plus the bodies). The value
  is read once: when an arm could change it (an assignment, a call, a
  command), it is copied to a temporary first. A `match` on a constant
  keeps only the arm it selects, in place. A dispatch tree over the
  arms (6.1, `index_tree`) is not built in this version; the choice
  comes after the benchmark of
  [#1](https://github.com/nusu-github/seam/issues/1). `await` inside an
  arm is not supported in this version: the coroutine cutter is extended
  with the region IR ([#3](https://github.com/nusu-github/seam/issues/3)).
- Where `nbt` lives (D16, D18): a global at `g.<name>` and a local at
  `f.<function>.<name>` of the storage `<ns>:seam`, with the `float`
  temporaries at `f.<function>.$f<n>`; a field of an entity at `<name>` of
  the entity's own record, the storage `<ns>:seam/e/<id>`, keyed by the
  entity's id score (objective `<ns>.id`, drawn from the counter `#$id`;
  a constructor gives it, `attach` and a capture give it when it is
  missing). Mobs cannot carry custom NBT (only markers have a `data`
  compound) and players' NBT is read-only, so storage is the only place
  for a field; an entity write also costs sixteen scoreboard operations
  against one for storage (6.1), and `data modify` copies the compound of
  the storage id it writes, so each record is a storage of its own.
  Globals and locals have static paths: one command per access. A
  record's storage id has the entity's id in it, so every statement that
  reads or writes an entity's `nbt` field becomes one macro function
  `<function>.m<n>`, whose lines name the record as
  `<ns>:seam/e/$(id0)`: the statement gives the executor an id if it has
  none (`execute unless score @s <ns>.id = @s <ns>.id run function
  <ns>:_rt/id`), writes the id into the macro's compound
  (`execute store result storage <ns>:seam/args <function>.m<n>.id0 int 1
  run scoreboard players get @s <ns>.id`), and calls the macro `with
  storage <ns>:seam/args <function>.m<n>`; a captured entity's record is
  named by its register, `$(cap<n>)`, so that one statement names two
  entities (`b.mana = me.mana`). About six operations with a cached
  argument set, eighteen without (6.1). A constructor writes the defaults
  of the `nbt` fields through such a macro (`<class>/new.m0`), `attach`
  writes the ones that are unset (`<class>/attach.m0`). The cost is per
  statement, not per field, `seam cost` shows it, and the use site needs
  no `dyn`: the declaration `nbt name: type` on an entity is the visible
  choice. A debug build does not check that an `nbt` field is set.
  A record lives as long as the program does not kill its entity (D30,
  #22): a `kill` of the executor as a whole statement (`kill`, `kill @s`,
  `kill ${this}`, `kill ${b}` where `b` is the executor, inside a fork or
  at the end of a coroutine) first calls `<class>/drop`, which removes
  the `nbt` fields of the class and its ancestors through the macro
  `<class>/drop.m0` (`$data remove storage <ns>:seam/e/$(id0) <field>`
  per field; an entity without an id has no record and skips it), so
  that the record is gone before the entity is. A `kill` under an
  `execute` prefix, of a filtered `@s[...]`, or of a query
  (`kill @e[Boss]`) drops nothing: write `for b in @e[Boss] { kill @s }`
  to drop each record. A player's record is never dropped, since a
  player's death is not its end; `detach` keeps the record too (D21), so
  that `attach` finds the state again. The records of deaths the program
  does not see (a mob killed by a player, a discarded entity) stay until
  the runtime sweep of v0.3.0 (#22), whose facts are not measured yet
  (section 7).
- `float` is a 32-bit float and can only live in `nbt`. Its arithmetic is
  a float provider (verified on 26.3, `tools/scenarios/facts-float.txt`):
  an assignment is one `data modify storage <id> <path> set compute
  default float <provider>`, with `storage` leaves for `nbt` values (an
  `int` tag reads as a float too) and `from_int` leaves for scores, a
  literal as a copy (`set value 1.5f`) and a variable as a copy (`set
  from`); a comparison is one `float_value_check` predicate with provider
  bounds, `>=` as `min`, `<=` as `max`, `==` as the value, and the strict
  forms and `!=` as the negation, since the ranges are closed; a `float`
  expression used as a value goes through a temporary at
  `f.<function>.$f<n>`; `float(i)` is `from_int`, `int(f)` is `from_float`,
  which truncates toward zero; the built-ins map one to one onto `sqrt`,
  `sin`, `cos`, `pow` (`base`, `exponent`), `floor`, `ceil`, `round`
  (half up), `truncate`, `avg`, `min`, `max`, `abs`. A `float` holds
  integers exactly only up to 2^24 (16,777,216; 2.2): `float(s)` of a
  larger score rounds to the nearest representable value, and the spacing
  grows with the magnitude, so a score that counts without bound, such as
  the game time, is reduced first, `float(t % 1200)`. A debug build
  watches float results as it watches int arithmetic (D29, #40): a result
  that is not finite lands as `0.0f` and the store succeeds (2.2), so
  after each `data modify ... set compute float` of an expression that
  computes, the same provider, which has no side effects, is evaluated
  once more by `execute store success score <fn>.$ok run compute default
  float <p> 0`, which fails on such a result and succeeds on every finite
  one (the scale 0 keeps the rounded value inside the int range), and a
  0 flag calls `_dbg/<fn>.arith[.<n>]`, which prints "`<expr>` is not a
  finite number; 0.0 was stored"; `int(f)` carries the `store success`
  on its own `compute`, since `from_float` fails for a value that is not
  finite or outside 32 bits, and its report says "`int(<expr>)` has no
  int value (not finite, or outside 32 bits); the result is 0"; a float
  comparison whose side computes evaluates that side into a temporary
  first, where it is watched, since the predicate would compare the
  result as `0.0` without a trace. A copy, a literal, `float(i)` and a
  predicate over stored values add nothing. A release build is unchanged:
  one command per assignment, the predicate inline. Fixed-point is a library
  type over `int` ([#27](https://github.com/nusu-github/seam/issues/27)) for values that must be compared cheaply
  or looped on; storing a float expression as fixed-point is one command:
  `execute store result score ... run compute default float <p> 100`.
- `string` values live in `nbt` or `const`. Without `dyn`: assignment of a
  literal (`set value "..."`, escaped as SNBT), a copy (`set from`),
  `len(s)` (the result of `data get` on a string), equality and inequality
  with a literal (`execute if data storage <id> {<path>:"..."}`), and
  display through a text component: `tellraw @a "Hello ${s}"` lowers
  to a `storage` component on the variable's path with `interpret`
  set, which shows the text plainly (3.11, D26); a `float` lowers to a
  `storage` component too, which the game displays as SNBT writes the
  tag, `1.5f` (measured, `tools/scenarios/text.txt`), so
  `${int(f * 100.0)}` is the fixed-point way to show a float plainly.
  Splicing the text itself into a command is `dyn ${s}` (3.6). Two
  strings cannot be compared, and there is no concatenation in this
  version (D18): a macro inserts a value verbatim, so a quote in it would
  break the line.
- `int` semantics (D3): division and modulo are floor-based, matching
  scoreboard `/=` and `%=` and the providers' `floor_div` and `floor_mod`.
  Overflow is a contract violation, and so is division by zero. A debug
  build runs every arithmetic operation, a single `+= 1` included, inside
  one `compute` under `execute store success score #<function>.$ok ns.seam`,
  and when the `compute` fails it runs `_dbg/<function>.arith`, which
  prints the expression; the result stored is 0 and the function goes
  on. A comparison with arithmetic evaluates its sides the same way
  before comparing the scores, because a leaf that fails inside a
  predicate reads as false, which would skip a branch silently. A leaf
  without a provider (a call, a command result) is evaluated into a
  temporary first, so that the operations around it are still watched.
  Release builds use scoreboard operations and predicates and leave the
  result of a violation unspecified: a wrap, a 0, or a false condition.
  `wrapping_add`, `wrapping_mul` and friends give two's-complement wrap
  and lower to scoreboard operations in both builds.

### 3.5 Functions, calls and forks

- Arguments pass through fixed registers named after the callee
  (`#boss.hit.dmg ns.seam`), so that a nested call into another function cannot
  clobber them (D4). A call that stays inside a strongly connected component
  of the call graph could, so the caller saves itself around it on an
  NBT-list stack (`<namespace>:seam/stack frames`, index `[-1]`): it pushes a
  frame, stores its parameters, its locals in scope and the temporaries used
  so far (except the register that receives the result), makes the call,
  restores them and pops. The callee never touches the stack, so every exit
  path of the callee, early `return` included, leaves it balanced; that
  matters because `data modify` re-scans the whole storage on each write
  (MC-258195). Macro parameters only where `dyn` needs literals; recursion
  through `dyn` calls is forbidden because it hides edges from the call
  graph. Async recursion is forbidden (3.8). A recursion that the game
  cuts short at `max_command_sequence_length` never reaches the pops after
  its calls: its frames stay on the stack and the result of the aborted
  call is stale (measured on a 26.3 server, `tools/scenarios/frames-reload.txt`).
  Later calls still work, since each pushes and pops its own frame, and
  `load` clears the list (3.10). `/reload` from inside a recursive call is
  undefined: that `load` would clear frames the running chain still needs.
- Arguments are evaluated left to right. When any argument contains a
  call, every argument is evaluated into a temporary of the caller first
  and then moved into the callee's registers, so that `f(1, f(2, 3))`
  does not clobber the outer call's first argument. The same holds when a
  function calls itself with arguments that read its own parameters
  (`hanoi(n - 1, a, c, b)`): writing one register before another
  argument reads it would lose the value (`tools/scenarios/selfcall.txt`).
- The constant arguments of a fork body that is one call and nothing else
  are hoisted out of the fork. Any other body keeps its sets: a later call
  could overwrite an argument between iterations, and a set of a local or a
  global must not run when the fork matches nothing
  (`tools/scenarios/hoist.txt`).
- Return values use `return <int>`; callers read them with
  `execute store result score ... run function ...`. `return result of
  <command>` at the top of a function is the game's own `return run
  <command>`, one line with the command's cost (D33, #30); `return
  success of <command>`, a `function` command (whose missing `return`
  would leave the result unset where `result of` presets 0) and a return
  inside a block store the result in a register first, as `return expr`
  does.
- What crosses a function boundary (D18): `int` and `bool` parameters
  and results through the registers above; `float` and `string`
  parameters and results through storage at static paths,
  `<ns>:seam f.<callee>.<param>` and `<ns>:seam f.<callee>.$ret`. An
  argument is one `data modify ... set value`, `set from` or `set
  compute`; a `float` or string result is written to the result place
  and the function ends with `return 1`, and the caller copies or reads
  the place after the call instead of storing a result. Recursion frames
  save these places with the registers (`frames[-1]."f.<fn>.<name>"`,
  `set from` both ways), and `old()` of a `float` or string is a snapshot
  at `f.<function>.$old.<name>`. Entities never cross (D2).
- `return` inside `for b in q { ... }` and `summon` bodies is an error:
  they run as another entity, and a fork cannot stop its other
  iterations. The bound body of an `if let` runs for one entity, so a
  `return` there is allowed (D18) and propagates like one inside a block,
  below. Inside `while`, an integer `for` and context blocks, whose
  bodies are separate functions, `return` sets a flag that the enclosing
  function checks afterwards: one command per such block. The game itself
  is inconsistent here: `execute as @e run return 1` ends the whole
  function at the first entity, while a `return` inside a body function
  only leaves that body, so the rule also keeps the inlining choice of 3.5
  from changing behaviour.
- A fork body of one command is inlined into the `execute` chain; longer
  bodies become a function. Aggregation over a query is therefore one command:
  `execute as @e[Boss] run scoreboard players operation #sum ns.seam += @s hp`.
  The compiler never relies on how `execute store result` combines a forking
  command's results; aggregation is always an explicit `+=` in the body.
- Conditions: `&&` chains `if` modifiers for free. `||` in positive position
  costs a temporary or a second command; in negative position (contract
  checks) it is one command by De Morgan: `execute unless A unless B run ...`.

- `continue` (D17) skips the rest of the current iteration of the
  innermost loop, the fork `for b in q` included; `break` (D18) leaves the
  innermost range or `while` loop, and cannot stop a fork, whose other
  iterations run regardless. Both lower like a `return` inside a block:
  the statement sets its flag, `#<function>.$continued` or
  `#<function>.$broke`, and returns from its function; every block
  between it and the loop body checks the flag after the call and returns
  too; the loop body of a range or `while` loop moves into its own
  function when it contains either, so that the loop function goes on
  after it, clears the continue flag, and consumes the break flag with
  `execute if score ... matches 1 run return run scoreboard players set
  ... 0`. A fork body starts by clearing the continue flag, and the fork
  clears it once more when it is done, so that nothing stale leaks into an
  enclosing loop. A `return` propagates through a loop function as
  through any block. Neither is allowed in a loop that awaits: such a loop
  is split into continuations. A `return` inside the bound body of an
  `if let` is allowed since D18 (one entity runs it) and propagates the
  same way; a flag set inside such a body is never hoisted out of it.

### 3.6 Dynamic features (`dyn`)

Everything the program asks for that lowers to a macro function is marked
`dyn` at the use site, so the cost is visible (a macro the layout itself
needs, as for an entity's `nbt` field, is marked by the declaration
instead; 3.4):

- `dyn ${expr}` in a vanilla command: the value itself, not its place,
  goes into the text, so that a score can name a storage path, an
  objective or a tag, and a string can appear in text;
- later: dynamic indices into storage lists, dynamic selector arguments,
  function values.

String length (the result of `data get` on a string) is not `dyn`, and
string concatenation is not in this version (3.4). A dynamic index into a
list with a static bound may lower to a dispatch tree of `execute if score`
instead of a macro; the cost model chooses ([#23](https://github.com/nusu-github/seam/issues/23) for arrays of
scores, [#17](https://github.com/nusu-github/seam/issues/17) for `match`).

Macro cost is a cache-miss cost: 8 argument sets are cached per function. A
loop over distinct indices misses on every iteration; a `dyn` call repeated
with the same arguments is cheap after the first. Measured (6.1): about six
scoreboard operations for a hit, eighteen for a miss.

Lowering (D16, D18). A statement with a `dyn` splice becomes a macro
function `<function>.m<n>` whose text carries `$(a<i>)` for the `i`-th
splice. The call site writes the values into that macro's own compound,
`<ns>:seam/args <function>.m<n>` (`execute store result storage ... int 1
run scoreboard players get` for a score, `data modify ... set from storage`
for an `nbt` value, `set value` for a constant), then runs
`function <ns>:<function>.m<n> with storage <ns>:seam/args <function>.m<n>`.
One compound per macro keeps the cache keyed on that macro's own
arguments. The same statement-level machinery carries the ids of the
entities whose `nbt` fields a statement touches (3.4), without `dyn` at
the use site; a statement may do both. Dynamic indices wait for lists,
function values for a later version
([#11](https://github.com/nusu-github/seam/issues/11)).

### 3.7 Contracts

`requires`, `ensures`, `invariant`, `assume`, `old()`, `result` and
`requires alive`. All checks exist in debug builds only
(`seam build --debug`); release builds emit none of them. A checked
profile that keeps the abandon of `requires` and entry invariants in every
build, and strips only the reports, is [#34](https://github.com/nusu-github/seam/issues/34).

- A failed command is observed for free. The checked command is wrapped as
  `execute store success score #ok ns.seam run <command>`, still one command; the
  report is one more.
- Reading an unset score is a contract violation. The compiler sets every
  field and global it owns, so an unset score comes from an entity that
  `summon <Class>` did not make. A debug build checks on entry to every
  method that each score field of the class chain is set,
  `execute unless score @s f = @s f run return run function _dbg/<class>.unset`,
  and the report names the class and shows the fields. An enum field is
  checked against the hull of its variants as well,
  `execute unless score @s phase matches <min>..<max> run return run function _dbg/<class>.enum`
  (an enum whose values are not contiguous is checked against the hull
  only), and a report that prints an enum value prints its number, then
  one line per variant that matches, naming it (D27). The providers carry
  no `fallback`: a leaf that fails inside a predicate turns the predicate
  false, which would report the wrong clause or skip a branch silently
  (D17).
- A function with contracts becomes a wrapper around its body, which moves
  to `<function>.body`, so that a `return` in the body still reaches the
  checks placed after it. The wrapper runs, in this order: the `requires`
  clauses, the invariants of the class and its ancestors, the `assume`
  clauses, the `old()` snapshots into `#<function>.$old.<name> ns.seam`, the
  body, the `ensures` clauses, the invariants again. A function with entry
  checks only keeps its body in place.
- Each check is `execute unless <clause> run function <report>`, with the
  clause refuted directly: `a || b` becomes `unless a unless b`, a
  comparison flips, anything else is stored and tested for 0. On entry
  (`requires`, invariants) the check is `return run function <report>`,
  so the call is abandoned; after the body (`ensures`, invariants) and for
  `assume` the report only runs.
- What a failed check does, by clause and by kind of function:

  | Clause | Sync function | Async function, at `start` | Async function, at a resume |
  |---|---|---|---|
  | unset score field | abandons the call | abandons the start | not checked |
  | `requires` | abandons the call | abandons the start | not checked |
  | invariants on entry | abandons the call | abandons the start | reports |
  | `assume` | reports, on entry and right before each fork over the bounded query | the same | the same |
  | `ensures`, invariants on exit | reports | not checked | not checked |
  | arithmetic failure (3.4) | reports, stores 0 | reports, stores 0 | reports, stores 0 |
  | invariants after a constructor | reports | reports | reports |
- Report functions live under `_dbg/`: `_dbg/<function>.<clause>` and
  `_dbg/<class>.invariant`, with `.<n>` when there are several clauses of
  that kind. A report prints the clause and the values it mentions with
  `tellraw @a`, recomputing calls such as `count(...)`, and ends with
  `return fail`, so that an abandoned call fails at its call site too: a
  function without a `return` has no result.
- A return value survives the checks: the wrapper runs
  `execute store result score #<function>.$ret ns.seam run function <body>`,
  `result` in `ensures` reads that register, and the wrapper ends with
  `return run scoreboard players get #<function>.$ret ns.seam`.
- `invariant` is checked at method entry and exit, and at the start and at
  every resume of an async method (3.8), where a violation is only
  reported, because abandoning a resume would leave the coroutine scheduled
  for nothing. The end of a coroutine is not checked; after a constructor
  the invariants are checked and only reported (D18, table above).
  An invariant check after the body is guarded by `if score @s f = @s f`
  for each field it reads: a living entity keeps its scores through its
  death animation, so `kill` on a mob is checked normally, while a marker
  is discarded at once and its scores vanish although `@s` still resolves,
  so a method that discards `this` skips the check instead of
  misreporting.
- Cost contracts: the clause `cost <= N` is verified against the symbolic
  chain cost (3.9) of the release lowering, with every selector cardinality
  bounded by an `assume count(<query>) <= k` of the same function. A
  selector without a bound, a loop, or a total above `N` is an error. Debug
  builds are not checked: their wrappers are not what the budget is for.
  Selector cardinalities and unbounded loops appear as variables; the
  clause `assume count(@e[Boss]) <= 8` binds them and is itself checked in
  debug builds by counting,
  `execute store result score #<function>.$t0 ns.seam if entity @e[tag=ns.Boss]`,
  then a range test, on entry and again right before each `for` over the
  same query, because a body that summons breaks a count taken at entry.
  A vanilla command that calls a `function` or forks through `execute`
  has an unknown cost, and a `cost` clause over one is an error (3.11);
  declaring the row and cost of a function of another pack is [#35](https://github.com/nusu-github/seam/issues/35).
- Context contracts that are decidable from rows are type errors; the rest
  become runtime checks.

### 3.8 Multi-tick control flow (flat async)

`async fn` with `await <time>` and `await until <cond>` (D6). An async
function is a state machine whose state lives in per-entity scores. A global
async function (`this: none`) keeps its state in fake players and is a
singleton.

Rules forced by `schedule` dropping the context and by the absence of handles:

- After an `await` the row is reset to `{ this: T, at: this }`, or
  `{ this: none, at: none }` for global coroutines. Only functions whose row
  is `{ this: T }` or `{ this: none }` can be async. Nothing from the caller's
  context survives an await.
- `await` may appear only where `this` is the coroutine's owner: inside `if`,
  `while` and integer-range `for`, but not inside `for b in <query>` bodies.
  To wait per entity, `start b.phase2()`. It may not appear inside
  `at this`, `positioned`, `in` or `anchored` blocks either: their context
  does not survive the wait.
- Sync code starts an async function with `start` (fire and forget). Async
  code calls async functions with `await f()`; the callee is inlined into the
  caller's automaton, with its locals namespaced under the caller
  (`ns.co.<caller>.<callee>.<name>` per entity, `#<caller>.<callee>.<name>`
  in registers), so that a callee also started on its own does not share
  them. The arguments are evaluated in the caller's scope into those
  places; the callee's body is cut like any block, with the statements
  after the call as its continuation, which a `return` in the callee runs;
  the callee sees only its parameters and the globals. The callee must be
  async and run as the coroutine's owner (`await f()` or `await this.f()`,
  never `await b.f()`: to wait on another entity, `start b.f()`), and
  `await f()` obeys the position rules of `await`. In a debug build the
  callee's `requires` is checked at the inline point, reporting as
  `_dbg/<caller>.<callee>.requires`; its invariants are the owner's, which
  every resume checks. A `cost` clause of the callee bounds the callee
  started on its own, not the inlined copies, which the caller's clause
  bounds. Async recursion (an `await` chain that comes back to its start)
  is a compile error, since the callee would be inlined into itself.
- Only `score` locals survive an await; each gets an objective
  `ns.co.<fn>.<name>`. A `nbt` local that is live across an await is a compile
  error.
- Contracts: `requires` at start, `invariant` at every resume, no `ensures`
  and no `old()`.
- One instance per entity per coroutine. Starting it again is a contract
  violation in debug builds and a restart in release builds.
  `cancel b.phase2()` removes the tag and the program counter.
- Death cancels silently.
- Each resume is a new command chain, so `cost` applies per segment, and
  `await 1t` is the way to split work across ticks. One wake function
  resumes every instance that is due in the tick, though, so the chain of
  a wake is the dispatcher plus the segment of each instance resumed:
  `cost` on an async function bounds one instance's segment, the wake as
  a whole is bounded only through an `assume count` on the class, and
  `seam cost` prints both the segment and the wake.
- When only one branch of an `if` awaits, the rows of the branches are
  met after it (3.2): `if hp < 100 { await 1t }` followed by `burst()` is
  rejected unless the function already had `at this`.
- Unloading and reloading (D18). An instance whose entity is
  not loaded at its wake tick is not resumed then; it resumes, late, at
  the next wake or poll of the same coroutine, which another instance or
  the next `start` causes, and never if none comes. A player who logs out
  is unloaded the same way; a player's death keeps scores and tags, so a
  player's coroutine survives a respawn. `load` writes a build id into
  `<ns>:seam $build`, a hash of the program; when it differs from the
  stored one the program has changed, and `<ns>:_rt/rebuild` cancels every
  instance (`tag @e[tag=<ns>.co.<function>] remove ...`, or the flag of a
  global coroutine), because the saved program counters would point into
  the new automaton at random. The `wake`
  stamps are the game time, an int that wraps after about 3.4 years of
  play; nothing guards it.

A global coroutine (`this: none`, D16) is a singleton: its state is the
registers `#<function>.$pc`, `#<function>.$wake` and the flag
`#<function>.$running`, which `start` sets and the end of the body or
`cancel` clears; its wake and poll functions test the flag and the time
without forking (`execute if score #<function>.$running <ns>.seam matches
1 if score #<function>.$wake <ns>.seam <= #$now <ns>.seam run function
<ns>:<function>.resume`); `start` while it runs restarts it. Its locals
stay in registers, and a loop bound that outlives an await is
`#<function>.$bound.<name>`.

Generated shape. `ns.co.boss.phase2.pc` and `ns.co.boss.phase2.wake` are objectives. The
clock is the game time: an instance that starts to wait stamps its `wake`
with `time query gametime` plus the delay, and the scheduled wake and poll
functions read the game time into `#$now` before they compare, so that both
sides see the same clock whichever phase of the tick started the wait (a
wait started from the tick function, as a player's `pulse` does, is one
tick ahead of a `#$now` kept by `tick`, and never woke). Timed wake-ups use
`append`; polling uses `1t replace` so that one poll per tick serves every
instance. Both scheduled functions carry the same `wake <= #$now` guard, and
a polling instance sets its `wake` to the next tick, so that no second scan
of the current tick resumes it twice.

```
# ns:boss/phase2         { this: Boss }   start
tag @s add enraged
scoreboard players set @s ns.co.boss.phase2.pc 1
execute store result score @s ns.co.boss.phase2.wake run time query gametime
scoreboard players add @s ns.co.boss.phase2.wake 40
tag @s add ns.co.boss.phase2
schedule function ns:boss/phase2.wake 40t append

# ns:boss/phase2.wake    scheduled, empty row
execute store result score #$now ns.seam run time query gametime
execute as @e[type=zombie,tag=ns.Boss,tag=ns.co.boss.phase2] at @s if score @s ns.co.boss.phase2.wake <= #$now ns.seam run function ns:boss/phase2.resume

# ns:boss/phase2.poll    scheduled, empty row, same body as wake
execute store result score #$now ns.seam run time query gametime
execute as @e[type=zombie,tag=ns.Boss,tag=ns.co.boss.phase2] at @s if score @s ns.co.boss.phase2.wake <= #$now ns.seam run function ns:boss/phase2.resume

# ns:boss/phase2.resume  { this: Boss, at: this }
execute if score @s ns.co.boss.phase2.pc matches 1 run return run function ns:boss/phase2.s1
execute if score @s ns.co.boss.phase2.pc matches 2 run return run function ns:boss/phase2.s2

# ns:boss/phase2.s1
function ns:boss/summon_minions
scoreboard players set @s ns.co.boss.phase2.pc 2
execute store result score @s ns.co.boss.phase2.wake run time query gametime
scoreboard players add @s ns.co.boss.phase2.wake 1
schedule function ns:boss/phase2.poll 1t replace

# ns:boss/phase2.s2      await until hp < 100
execute unless score @s hp matches ..99 run return run function ns:boss/phase2.s2_wait
tag @s remove ns.co.boss.phase2
function ns:boss/die

# ns:boss/phase2.s2_wait
execute store result score @s ns.co.boss.phase2.wake run time query gametime
scoreboard players add @s ns.co.boss.phase2.wake 1
schedule function ns:boss/phase2.poll 1t replace
```

An `await` inside `if`, `while` or an integer-range `for` cuts the body at
the statement that contains it: what follows that statement in its block
becomes a continuation function (`<function>.k<n>`) that ends by calling
the continuation of the enclosing block, up to the end of the function,
which removes the tag. The resume target of such an await is the
continuation of the statements after it, so a loop that awaits at the end
of its body resumes straight into the loop head. Locals used after an
await, or anywhere in a loop that awaits, are per-entity scores in
`ns.co.<function>.<name>`, and the parameters among them are copied there at
the start; the rest stay in registers.

Known cost: when M timed wake-ups fall on the same tick, the scan runs M
times. Acceptable at typical instance counts; it is part of the cost model.

### 3.9 Cost model

Two metrics.

- `chain`: the operations the game counts against
  `max_command_sequence_length` for one call of a function, worst case,
  as measured on 26.3 (2.2): one per `execute` modifier of a command
  line, once however many contexts the line forks into and whether or
  not a condition holds; one per context the command after `run` runs
  in; one for a `function` call plus the callee's operations; and one for
  the call that starts the chain. `execute if a if b run X` is three, not
  one: conditions are cheap, not free. The number of lines a function has
  is a different quantity and is not what the rule limits. Forks are
  counted separately against `max_command_forks`, which fails the whole
  forking command when exceeded.
- `time`: a weighted estimate. Weights per command kind come from the
  benchmark data pack (6.1). Known shapes: `/compute` is one command whose
  work grows with the provider tree; `execute if predicate` builds a loot
  context; a macro call costs a parse on a cache miss; `execute as @e[...]`
  scans entities; entity NBT writes re-serialize the entity. A macro call
  is expected to cost `6.2 (1 - p) + 17.9 p` scoreboard operations at a
  miss rate `p`, so it beats a 16-way dispatch tree (8.2) only below a
  miss rate of about 17%: what matters is how often an argument set
  repeats, not how many sets there are, and `seam cost` is to print both
  the hit and the miss figure.

Costs are symbolic: `cost(pulse) = 3 + 5*n` with
`n = |@e[Boss, distance <= 10]|` for the worked example of section 5.
Variables are selector cardinalities and loop bounds; `assume` clauses
bind them. A fork is any modifier that runs the rest of the line once per
entity: `as`, `at`, `positioned as`, `rotated as`, `facing entity`, and
`on passengers`, whose variable is written `|on passengers|`; a selector
that matches at most one entity (`@s`, `@p`, `@n`, `@r`, `limit=1`) forks
nothing and adds no variable. A vanilla `execute` line is taken apart the
same way (3.11), so its forks are counted, its `function` of this program
is followed, and an `if function` or `unless function` of this program
is a call per context the modifiers before it produce, one plus the
callee's lines, counting nothing per line; a `return` counts nothing
(both measured, 2.2). What the compiler cannot
count is a `function` of another pack, whose lines it does not see, and
an unchecked line (syntax 6.2) that calls or forks: the line itself
counts as one, the total of every function that reaches it is printed
with `+ ?` (`6 + ?`), and a `cost` clause over such a function is an
error (3.7). Async segments are costed separately (3.8). The compiler
prints the cost of every entry point together with the lowering it chose.

### 3.10 Compiler-owned runtime

- `load`: creates every objective the pack uses, initializes constants
  (`#$c5 ns.seam = 5` for multiplication and division by constants), clears
  the recursion frames of a program with a recursive cycle
  (`data remove storage <ns>:seam/stack frames`, 3.5), sets every
  global without an initializer to 0 or `false` when it is unset, so that
  no score is ever read unset and the state survives `/reload`. A global
  with an initializer is set on every load. `load` is one entry of
  `#minecraft:load`, and the game runs that tag's functions in the data
  pack order, which is the world's: a pack listed before this one (a
  library that initialises through Lantern Load, such as Bookshelf) has
  loaded when `load` runs, a pack listed after it has not (measured in
  both orders, `tools/scenarios/bookshelf.txt`), so `load` must not call
  a function of another pack; `tick` and the program's functions may.
- `tick` carries only the user's `tick` blocks.
- `#$now` is the game time, read with
  `execute store result score #$now ns.seam run time query gametime` by the
  scheduled wake and poll functions of 3.8 right before they compare it
  with an instance's `wake`; neither `load` nor `tick` touches it.
- Naming (D18): every compiler-owned name is scoped to the pack and
  separated from the user's. Score holder names and NBT path keys accept
  `$`, objective names and tags do not (2.2), so the scoping takes two
  forms. The objective of registers and globals is `<ns>.seam`; the
  coroutine objectives are `<ns>.co.<function>.pc`, `.wake` and
  `.<local>`, the id objective `<ns>.id`, the class tags `<ns>.<Class>`,
  the coroutine tags `<ns>.co.<function>`, the storages `<ns>:seam`
  (globals and locals in NBT), `<ns>:seam/args` (macro arguments),
  `<ns>:seam/stack` (the recursion frames, list `frames`) and
  `<ns>:seam/e/<id>` (one entity record each). A dot cannot appear in an
  identifier, so none of these collides with a user's field objective or
  tag, and two packs never share a compiler-owned name. Inside the
  objective, compiler-owned holders carry a `$` segment: `#$now`,
  `#$c<value>` (the constants of `*=` and `/=`), `#$id` (the id counter),
  `#<function>.$t<n>` (temporaries), `#<function>.$ret` (a result stored
  by a `return` inside a block or by a debug wrapper's body),
  `#<function>.$returned` (the flag such a `return` raises, 3.5),
  `#<function>.$ok` (the success of a watched `compute`, 3.4),
  `#<function>.$old.<name>` (the `old()` snapshots), `#<function>.$cap<n>`
  (captures, 3.3); user names stay `#<name>` for globals and
  `#<function>.<name>` for parameters and locals. Field objectives stay
  the bare field name: they are the user's names, shared with scoreboards
  and other packs on purpose, and theirs to keep unique. Score holder
  names have no length limit (2.2).

### 3.11 Vanilla commands in source

A statement that starts with a vanilla command name is a vanilla command
(syntax 6.1). The compiler reads it against the embedded command tree
(2.2): the words of the line are matched to the tree's literals and
consumed by the shape of each argument's parser (one word for most, two
for a rotation or a column, three for a position, the rest of the line
for a message), so that an unknown subcommand, a missing or an extra
argument is an error, with the nearest subcommand suggested. The content
of these kinds is checked too: numbers and their bounds, ranges, times,
selectors (their keys, `limit`, `sort`, `gamemode`, the ranges, and
whether a `single` or `players` argument gets one entity or players),
resource locations, the `minecraft:` ids of the code-defined registries
(an item, a block, an entity type, a mob effect, a particle, an
attribute, a point of interest type), objective names, scoreboard
operations, coordinates (`^` not mixed with `~` or absolute values).
Everything else is consumed by shape and not read: text components,
NBT, paths, item components and block states, loot tables, dimensions,
teams, the data-driven registries. A `${...}` splice stands in as a
placeholder shaped like what it lowers to (a selector, a `holder
objective` pair, a `storage id path` triple, a constant's text, one
unread word for `dyn`), so that the arity and the multiplicity are
checked and the splice's own content is not (the other words of a
partly spliced argument are read as written, so `^ ^ ^${D}` needs a
position), and a diagnostic names the
splice as written (D24). Other namespaces, `#tags` and undeclared names
pass, so that a library pack's objectives and functions can be named.
From the parsed arguments it also infers a row requirement, by their
kind (D25): a selector argument that names `@s` means `this`; a relative
or local coordinate, a `@p` or `@n`, and the distance-based selector
arguments (`distance`, `dx`, `dy`, `dz`, `sort=nearest`,
`sort=furthest`) mean `at`; and so do the commands that act on the
executor or at its position when the argument that names their target or
position is left out, which the tree only marks optional: `kill`,
`clear`, `gamemode <mode>`, `tp <destination>`, `effect clear`,
`team join <team>`, `trigger`, `spectate` and `transfer` need `this`, and
`summon <type>`, `particle <effect>`, `setworldspawn`, `spawnpoint`,
`locate` and `place` need `at` (the compiler keeps that table, keyed by
the absent argument's name, because what an omitted argument defaults to
is the game's meaning, not the tree's). An `execute` line is taken apart
into its subcommands, and the walk keeps what the prefix has provided so
far: `as` provides the executor, `at` and `positioned` a position, `on`
the executor of the relation, `summon` the new entity; an argument raises
a requirement on the row only when nothing before it has provided what
it needs, so `execute as @e run kill @s` needs nothing and
`execute as @e[distance=..5] run say hi` still needs a position for its
own selector. The arguments of `if`, `unless`, `store`, `facing` and
`rotated` are read and provide nothing; `align`, `summon` and
`positioned over` use the position and need it; the command after `run`
is walked the same way, nested `execute` included. Quoted text is read
where the game reads it: a message (`say`, `me`, `tellraw`'s is a
component, not a message) resolves its selectors wherever they stand, so
`say "@s"` needs the executor and `say ~hi` nothing; a text component
or an NBT argument resolves only the strings of its `selector`, `name`
(of a `score`), `entity` and `block` keys, so `tellraw @a "~ @s"` needs
nothing and `tellraw @a {"selector":"@s"}` needs the executor; other
quoted text is text. The diagnostic points at the word that raised the
requirement (D23). The same walk records whether the line moves the
executor (`tp`, `teleport`, `ride @s mount`, `spreadplayers`, with `@s`
or no target, when the prefix has not made `@s` another entity), which
the warning of 3.2 reads (D28). Names the program declares need no translation: a
field's objective and a `tag` field's tag are the bare names (3.10), so
`scoreboard players set @s hp 0` and `tag @s add enraged` name them as
written, and a name the program does not declare passes through.

The output directory belongs to the compiler (D31, #50): `seam build`
clears `data/<ns>/function/` before it writes, warning of the files of
an earlier build that it does not write again, so that a renamed
function leaves no callable old name; a hand-written pack is kept in its
own directory and given as `--merge <pack-dir>`, whose files are copied
into the output byte for byte next to the generated ones (its
`pack.mcmeta` is ignored; a tag file at a generated path merges its
`values`; any other path the compiler writes is an error).

A `function` argument in the program's own namespace names a function of
this program (D25): it must be one the program declares, since the
compiler owns `data/<ns>/function/` (D22) and the generated names
(`boss/new`, `f.1`, `g.x`) are not for calling, so an unknown path is an
error with the nearest declared path suggested; a method is named
`<class>/<method>` with the class in lower case, as the pack names it.
The callee's row must be provided where it runs: by the function's own
row or by the line's `execute` prefix, so `function ns:boss/hit` from a
function without an executor is an error (`Boss.hit` is declared
`as Boss`) and `execute as @e[tag=ns.Boss] run function ns:boss/hit` is
not; the class of a raw selector is not checked (vanilla is outside the
type guarantees), while a splice provides what its type says.
`schedule function` and `debug function` run the function apart from the
line, as the server, so they provide nothing whatever the prefix or the
row. Another namespace and a `#tag` name another pack's function, which
passes unread. The lowering resolves the same name to the function: the
line becomes a call the cost model follows and the call graph sees (a
recursion through it gets its frames, 3.5), and an `execute` line
becomes a command whose subcommands are modifiers, so that its forks are
counted (3.9); the line is emitted as written. The `${...}` splices are
described below.

What a checked command guarantees: that it parses against the tree of
26.3 with the kinds listed above checked, that the row requirement read
from its arguments, less what its own prefix provides, is counted, that
a function of this program it names exists and gets its row, and that
its cost is counted as the game counts it (3.9), forks included. It does
not keep the language's other guarantees: a command may add or remove a
class tag, reset a field the program owns, or run a function of the
program as the wrong class through `execute as`; those are outside the
type guarantees. A `cost` clause over a function that reaches a
`function` of another pack, or an unchecked line that calls or forks, is
an error, because the compiler cannot count what it does not see.
`result of function ...` sets its target to 0 before the call, because a
function that returns nothing leaves the store untouched (2.2).
`result of` over a forking `execute` yields one context's result, the
last on 26.3, which the game does not promise; `success of` yields 1 when
any context succeeded.

Unchecked commands (syntax 6.2) are inline assembly: one line between
backticks or a block between triple backticks, emitted as written, one
command of cost per line, no row requirement, no resolution. They exist for
what the parser cannot read yet.

Splices (D17, D18). `${...}` in a vanilla command holds an expression,
parsed with the program and checked with it. What it becomes:

| Splice | Text | Commands around |
|---|---|---|
| a constant, `${BASE_DAMAGE}` | its value | none |
| a `score` variable, `${x}`, `${hp}`, `${g}` | its place, `#f.x <ns>.seam`, `@s hp`, `#g <ns>.seam` | none |
| an expression, `${hp * 100 / max_hp}` | the place of a temporary | the evaluation, before |
| `${this}`, a bound name, a query | its selector | none |
| a captured entity, `${me}` | `@e[tag=<ns>.sel<n>,limit=1]` | the tagging fork before, the removal after (3.3) |

So `execute store result bossbar b value run scoreboard players get
${hp * 100 / max_hp}` reaches the world without a macro, and
`tp ${b} ${me}` names two entities. A relation has no selector and cannot
be spliced: bind it with `if let` first. An `nbt` variable splices
`storage <id> <path>` (3.4). `dyn ${x}` splices the *value* through a
macro instead (3.6).

In a text component argument (one the tree types `minecraft:component`:
`tellraw`, `title`, `bossbar ... name`, `team modify ... displayName`,
`scoreboard objectives ... displayname`, ...) a splice displays its value
instead (D26, [#16](https://github.com/nusu-github/seam/issues/16)). A
double-quoted string with a splice that has a run-time value or an
entity becomes a component array, `"HP: ${hp} / ${MAX_HP}"` into
`["HP: ",{"score":{"name":"@s","objective":"hp"}}," / 500"]`; a splice
in component position, `["",{"text":"HP: ","color":"red"},${hp}]`,
becomes the component object, which is how a style is written. The
component by type: a `score` place or a computed value (a temporary)
gives `score`; an `nbt` variable gives `storage` on its path (a `string`
with `interpret` set, so that it shows without its quotes; a `float`
shows as `1.5f`, 3.4), an `nbt` field of an entity `storage` on
`<ns>:seam/e/$(id0)` with the statement
a macro line as in 3.4; `this`, a bound name, a query or a capture gives
`selector`, the capture with its tagging fork before and the removal
after; a constant folds into the text next to it, or is a `text`
component in component position; `dyn ${x}` stays the macro's `$(a0)`,
as text or in a `text` component. The text between the splices is
decoded as a JSON string and written back by serde_json, so the escapes
survive; a splice inside a single-quoted (SNBT) string is an error asking
for double quotes. A string whose splices are all constants or `dyn`
stays a string. The row requirement follows the splices, as everywhere.
Elsewhere, a place inside quoted text (`say "HP: ${hp}"`) would land as
`@s hp` for the player to read, so the checker rejects a run-time value
spliced inside quotes of any other argument unless it is `dyn`; a
constant folds to its text and an entity to its selector, which a string
takes.

## 4. Compilation pipeline (sketch)

1. Parse to an AST. A vanilla command statement is recognised by its
   first word and kept as text with its `${...}` splices parsed; the
   checker reads the text against the command tree (3.11).
2. The checker (`check`): names, context rows, types, locations,
   multiplicities, contracts and the async rules. Every error in this
   document is reported here. It produces, for the lowering, the symbol
   tables (each declaration with its index in the module), the type of
   every expression, the target of every call (a built-in or a declared
   function) and the value of every expression that folds to a constant;
   the lowering resolves nothing a second time.
3. The lowering (`lower`): from the checked program to the MIR, a command
   graph whose nodes are commands with an explicit `execute` prefix (the
   context) and whose edges are sequencing. Function boundaries are decided
   here: forks with multi-command bodies, async segments, constructors, the
   contract wrappers of debug builds (3.7), and the recursion stacks (3.5). Arithmetic is lowered into
   its destination (`hp = max(hp - dmg, 0)` is one `compute` into `@s hp`),
   conditions fold into `execute if` chains, and the constant argument sets
   of a fork body that is one call are hoisted, so that the body stays one
   command (3.5). A vanilla command line is parsed again after its splices
   and takes the same shape: the subcommands of its `execute` are the
   command's modifiers, a `function` of this program is a call, a nested
   `execute` after `run` is a command of its own, and the rest is text
   (3.11); the line renders back as written.
4. Lowering selection, by the weights of 6.1: an integer expression whose
   scoreboard lowering takes two or more commands becomes one inline
   `compute`; a comparison with arithmetic on either side becomes one
   inline `int_value_check` predicate; a single scoreboard command stays
   one. Providers are written inline as SNBT, never as registry files: the
   id costs more and a file per expression would clutter the pack. A debug
   build checks on method entry that every score field is set, and runs
   every arithmetic operation in a watched `compute` (3.4, 3.7). Dispatch
   trees versus macros come with `dyn`.
5. Emit: `data/<ns>/function/**/*.mcfunction`,
   `data/minecraft/tags/function/{tick,load}.json`, and `pack.mcmeta`
   pinned to data pack format 121.0, the 26.3 release. Providers and
   predicates are inline (step 4), so no registry files are written;
   advancement files wait for events
   ([#7](https://github.com/nusu-github/seam/issues/7)).

## 5. Worked example

Source, in the syntax of [syntax.md](syntax.md).

```
entity Boss : minecraft:zombie {
    score hp: int
    tag   enraged
    invariant hp >= 0

    fn hit(dmg: int)
        requires dmg > 0
        ensures  hp == old(hp) - dmg || hp == 0
    {
        hp = max(hp - dmg, 0)
        if hp < 100 { enraged = true }
    }
}

fn pulse() at {
    for b in @e[Boss, distance <= 10] { b.hit(5) }
}
```

Release build. The argument is loop-invariant and hoisted, and
`max(hp - dmg, 0)` is one `compute`: its scoreboard lowering, `hp -= dmg`
then a clamp to 0, is two commands, and the benchmark (6.1) prices an
inline provider at 1.6 of them.

```
# ns:pulse           { at }
scoreboard players set #boss.hit.dmg ns.seam 5
execute as @e[type=zombie,tag=ns.Boss,distance=..10] run function ns:boss/hit

# ns:boss/hit        { this: Boss }
execute store result score @s hp run compute default integer {type:"minecraft:max",inputs:[{type:"minecraft:sub",left:{type:"minecraft:score",target:"this",score:"hp"},right:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#boss.hit.dmg"},score:"ns.seam"}},0]}
execute if score @s hp matches ..99 run tag @s add enraged
```

`cost(pulse) = 3 + 5*n` (3.9): the call of `pulse`, the `set`, the `as`,
and per boss the call of `hit`, its `store` and `compute`, its `if` and
`tag`. A single operation, `hp = hp - dmg`, would stay
`scoreboard players operation @s hp -= #boss.hit.dmg ns.seam`.

`tick` runs `pulse` from every player's position, so a boss within reach
of two players is hit twice per tick: the loop is over players, and the
cost is `|@a|` times the pulse. "Every boss near any player, once" is the
other way round, a loop over bosses with a test for a player nearby:

```
for b in @e[Boss] at b {
    if exists(@a[distance <= 10]) { b.hit(5) }
}
```

It costs `|@e[Boss]|` tests instead, and hits each boss at most once. The
two say different things and the compiler takes each as written.

Debug build (`seam build --debug`). The body moves to `boss/hit.body`,
with its `compute` watched for overflow and division by zero (3.4); the
public function becomes the wrapper, and each check calls a report
function under `_dbg/`. The `ensures` clause's `old(hp) - dmg` is
evaluated into a temporary the same way before the comparison, because a
leaf that fails inside a predicate would read as false.

```
# ns:boss/hit        { this: Boss }
execute unless score #boss.hit.dmg ns.seam matches 1.. run return run function ns:_dbg/boss.hit.requires
execute unless score @s hp matches 0.. run return run function ns:_dbg/boss.invariant
scoreboard players operation #boss.hit.$old.hp ns.seam = @s hp
function ns:boss/hit.body
execute store success score #boss.hit.$ok ns.seam store result score #boss.hit.$t0 ns.seam run compute default integer {type:"minecraft:sub",left:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#boss.hit.$old.hp"},score:"ns.seam"},right:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#boss.hit.dmg"},score:"ns.seam"}}
execute if score #boss.hit.$ok ns.seam matches 0 run function ns:_dbg/boss.hit.arith.1
execute unless score @s hp = #boss.hit.$t0 ns.seam unless score @s hp matches 0 run function ns:_dbg/boss.hit.ensures
execute if score @s hp = @s hp unless score @s hp matches 0.. run function ns:_dbg/boss.invariant

# ns:boss/hit.body   { this: Boss }
execute store success score #boss.hit.$ok ns.seam store result score @s hp run compute default integer {type:"minecraft:max",inputs:[{type:"minecraft:sub",left:{type:"minecraft:score",target:"this",score:"hp"},right:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#boss.hit.dmg"},score:"ns.seam"}},0]}
execute if score #boss.hit.$ok ns.seam matches 0 run function ns:_dbg/boss.hit.arith
execute if score @s hp matches ..99 run tag @s add enraged

# ns:_dbg/boss.hit.arith
tellraw @a ["",{"color":"red","text":"[seam] "},{"text":"boss/hit.body: max(hp - dmg, 0) overflowed or divided by zero; the result is 0"}]

# ns:_dbg/boss.hit.requires
tellraw @a ["",{"color":"red","text":"[seam] "},{"text":"boss/hit: requires dmg > 0 failed"},{"text":": dmg = "},{"score":{"name":"#boss.hit.dmg","objective":"ns.seam"}}]
return fail
```

The other report functions have the same shape: `boss.invariant` prints
`Boss: invariant hp >= 0 failed: hp = ...` and is shared by every method of
`Boss`; `boss.hit.ensures` prints its clause with `hp`, `old(hp)` and `dmg`;
`boss.hit.arith.1` names `old(hp) - dmg`. The wrapper runs the unset-field
check and the `old()` snapshot before the body call, as 3.7 lists.

Calling `pulse()` directly from `tick` produces the error shown in 3.2.

## 6. Open questions

Entries 1 to 10 are ordered by how much each constrains the
implementation; the numbers are kept, since the other documents and the
code cite them. Entries from 11 on are the proposals of D20, grouped by
theme, and entries from 20 on the alternatives of D21. The questions
still open are tracked as GitHub issues, which hold their full description
and their progress; the entries here say what was decided or point at the
issue.

1. **Benchmark data pack.** Measured on 2026-10-31 on a 26.3 dedicated
   server (`bench/results.md`). In scoreboard operations: an inline
   `compute` costs 1.6 for the provider sizes the benchmark used (a few
   nodes; larger trees were not measured, and 3.9 says the work grows
   with the tree: [#15](https://github.com/nusu-github/seam/issues/15);
   the shapes of the next phase, macro bodies and record sizes included,
   are [#1](https://github.com/nusu-github/seam/issues/1)), a provider by
   registry id 2.4, an inline `int_value_check` predicate 2.3 against 4.5
   for the same condition through temporaries, a macro call 6.2 with a
   cached argument set and 17.9 on a miss, a 16-way dispatch tree 8.2, a
   storage write 0.9, an entity NBT write 16.3, a fork 0.7 per matched
   entity and 0.05 per scanned one. Hence: an integer expression that
   needs two or more scoreboard commands lowers to one inline `compute`,
   a condition that needs a temporary lowers to an inline predicate,
   a macro beats a 16-way dispatch tree below a miss rate of about 17%
   (3.9), and entity fields live
   in scores or in storage keyed by an id, never in entity NBT. The
   absolute numbers are one machine's;
   the ratios are what the compiler uses.
2. **Modules and name mangling.** Several packs share one scoreboard. Rules
   for namespaces, objective names and score holder names; the names have no
   length limit, but the scoreboard is shared by every pack. The compiler's
   own names can also collide with the user's: a global named `now` or
   `c5`, a local named `t0` or `ret`, a function named `load` or `tick`.
   Decided in D18, after the server measured where `$` is accepted:
   objectives and tags scoped by `<ns>.`, holders by a `$` segment (3.10).
3. **Events.** Player actions arrive through advancement triggers; entity
   events are polled. Open: [#7](https://github.com/nusu-github/seam/issues/7).
4. **Strings and the `dyn` surface.** Decided in D16 and D18 and
   implemented (3.4, 3.6): literals, copies, `len`, equality with a literal
   and display are plain; `dyn ${s}` splices the text; concatenation is
   not in the first version
   ([#10](https://github.com/nusu-github/seam/issues/10)).
5. **Syntax.** Decided on 2026-10-31 (D7); see [syntax.md](syntax.md). The
   name is Seam (D10). Several files and `import` are a later version
   ([#9](https://github.com/nusu-github/seam/issues/9)).
6. **Tests.** `/test` and test instances (1.21.5 and later) could host a
   `test` block. Not in v1: [#12](https://github.com/nusu-github/seam/issues/12).
7. **`nbt` fields on entities.** Decided in D16 and D18 and implemented
   (3.4): allowed, in storage keyed by the entity's id score, one macro per
   statement, one storage id per record (`<ns>:seam/e/<id>`), so that a
   write copies that record only. Lists with dynamic indices and function
   values are a later version
   ([#11](https://github.com/nusu-github/seam/issues/11)).
8. **Handles (`ref T`).** Deferred from v1 (D2):
   [#8](https://github.com/nusu-github/seam/issues/8).
9. **Command argument parsers.** Decided in D24 and D25 and implemented
   (3.11): the arguments are read against the embedded tree by shape
   and, for the listed kinds, by content; a `function` of the program is
   resolved, and an `execute` is taken apart for its row and its cost.
   Left for later (D25; #13 closed on 2026-11-01): the content of NBT,
   item components and block states, and the executor class of a raw
   `execute as <selector>`; a text component displays its splices (D26).
10. **Resolved by D10.** Constructors with field defaults, `result of` and
    `success of`, `if let ... at`, `result` in `ensures`, and `anchored`
    blocks are in the syntax.
11. **Text in commands.** Decided in D26 and implemented (3.11): a
    splice in a text component argument displays its value as a
    component, without a macro; elsewhere a place inside quoted text is
    rejected. Formatting syntax is not planned; concatenation is
    [#10](https://github.com/nusu-github/seam/issues/10).
12. **Enumerations, `match` and arrays of scores.** `enum` and `match`
    over a score are decided in D27 and implemented (3.4), as a
    `matches` chain; the dispatch tree waits for the benchmark of
    [#1](https://github.com/nusu-github/seam/issues/1). Fixed-length
    `score` arrays indexed by a dispatch tree are
    [#23](https://github.com/nusu-github/seam/issues/23).
13. **Compile-time evaluation.** `const for`, `const if` and the folding
    of float arithmetic and the float built-ins on `const` values are
    [#18](https://github.com/nusu-github/seam/issues/18).
14. **Space.** A `raycast` statement with a static cost bound is
    [#19](https://github.com/nusu-github/seam/issues/19); `vec3` and `rot` over `nbt`, with the `length` provider,
    are [#24](https://github.com/nusu-github/seam/issues/24).
15. **Items.** `item` declarations over data components, holding tests
    and item events are [#25](https://github.com/nusu-github/seam/issues/25).
16. **Parts and records.** Child entities whose lifetime follows an owner
    are [#26](https://github.com/nusu-github/seam/issues/26). A `kill` of the executor drops its record (3.4, D30,
    settled 2026-11-01); the sweep of the records of deaths the program
    does not see is [#22](https://github.com/nusu-github/seam/issues/22), for v0.3.0.
17. **Library.** Fixed-point, random providers and interpolation as a
    standard library are [#27](https://github.com/nusu-github/seam/issues/27).
18. **Checker refinements.** The warning for a `~` after `tp` has moved
    the executor under `at: this` is in (3.2, D28, settled 2026-11-01);
    a `tp @e[...]` that may include the executor is not read. The
    dimension is kept across `at b` when the query is bounded (3.2,
    settled 2026-11-01).
19. **Tools.** An in-game inspector for debug builds is [#28](https://github.com/nusu-github/seam/issues/28), a
    language server [#29](https://github.com/nusu-github/seam/issues/29), and the migration path from an existing
    data pack [#30](https://github.com/nusu-github/seam/issues/30).
20. **Schema migration.** Entities made by one build survive into the
    next with their tags, scores and records; a layout hash next to the
    build id, a generated `_rt/migrate`, and `seam build --from` are
    [#32](https://github.com/nusu-github/seam/issues/32).
21. **Classes over several vanilla types.** Vanilla conversions change a
    mob's `type` and so its class; an entity type tag in the class filter
    is [#33](https://github.com/nusu-github/seam/issues/33).
22. **A checked profile.** Debug and release differ in control flow, not
    only in diagnostics; keeping the one-command abandon of `requires` and
    entry invariants in every build is [#34](https://github.com/nusu-github/seam/issues/34).
23. **Foreign functions.** `function ns:other` has no row and no cost; an
    `extern fn` declaration is [#35](https://github.com/nusu-github/seam/issues/35).

## 7. Assumptions to verify in-game

- The arity of the `length` float provider, and whether a list of
  `TAG_Float` written into `Pos` or `Motion` is read as the doubles the
  game stores there ([#24](https://github.com/nusu-github/seam/issues/24)).
- Whether `execute store success ... on vehicle` writes 0 when the
  executor has no vehicle, which the orphan check of parts would rely on
  ([#26](https://github.com/nusu-github/seam/issues/26)).
- What survives a vanilla type conversion (a zombie that becomes a
  drowned): the entity's `Tags`, its scores, its UUID
  ([#33](https://github.com/nusu-github/seam/issues/33)).
- Whether the scoreboard drops a mob's scores when it is killed or
  discarded and keeps them when its chunk unloads, which a sweep could
  use to tell a dead entity from an unloaded one
  ([#22](https://github.com/nusu-github/seam/issues/22), D21).

Settled: how `execute store result` combines the results of a forking
command (2.2: the last context's result), and the relative cost of every
lowering (6.1, `bench/results.md`); on 2026-11-01, the width of the float
providers and what a result that is not finite becomes (2.2,
`tools/scenarios/facts-width.txt`), which selector arguments keep a
query in the execution dimension (2.2 and 3.2,
`tools/scenarios/facts-dimension.txt`), that a recursion cut short by
the chain limit leaves its frames on the stack until `load` clears them
(3.5, `tools/scenarios/frames-reload.txt`), and that the functions of
`#minecraft:load` run in the data pack order, so that a Seam `load` sees
a library pack initialised only when that pack is listed first (3.10,
`tools/scenarios/bookshelf.txt`, with Bookshelf v4.2.1, which also showed
a Seam method calling `#bs.raycast:run` with macro arguments and a
`bs.schedule` callback running as the scheduling entity at the position
it had when it scheduled); the same day, that `tp @s` inside a function
does not move its execution position, so a `~` after it measures from
where the executor was when `execute at` ran, while `execute at @s` after
the move takes the new position (3.2, `tools/scenarios/moved.txt`); that
`/compute float <p> 0` fails on a result that is not finite and succeeds
on every finite one, which the float watch of debug builds rests on
(2.2 and 3.4, `tools/scenarios/facts-nonfinite.txt`, and
`tools/scenarios/overflow.txt` for the generated code); that a storage
whose tags are all removed is not saved, so an emptied record costs
nothing on disk (3.4, D30, `tools/scenarios/mages.txt`, read back from
`world/data/<ns>/command_storage.dat`); and,
for the command parser
(`tools/scenarios/facts-parse.txt`), that an absolute block coordinate
with a fraction is rejected ("Invalid integer") while `~1.5` and `^1.5`
are read, that a selector that may match several entities in a
single-entity slot fails as "Incorrect argument for command" and
non-players in a players slot as "Only players may be affected by this
command", and the chain cost of `return` and of `if function` (2.2).

An external review on 2026-10-31 settled the other items that used to be
listed here from the game's sources: the `schedule` context, the floor
semantics of `/=` and `%=`, the end of the 40-character limit, the JSON of
`int_value_check`, fake player names as `fixed` score targets, how a failed
`execute if` counts, the SNBT form of an inline provider, and `/reload` of
the provider registries. Section 2.2 records them as reported.

The same day the compiled example ran on a 26.3 dedicated server
(`tools/mcserver.py`, scenarios in `tools/scenarios/`): the output of
`seam build` for `examples/boss.seam`, release and debug, as of the commit
that records this paragraph. Both builds load without errors; `load` and
`tick` run; forks with hoisted arguments, the inline `compute` and
predicate lowering (D14), the contract wrapper (abandoning on `requires`
and on the entry invariant, the `old()` snapshot, `assume` with its
report, the unset-field check), the watched arithmetic of debug builds
(`tools/programs/overflow.seam`: an overflow and a division by zero store
0, raise the flag and take no branch) and the coroutine (the
`schedule`-driven wake after 40 ticks, polling until the condition,
`kill`) behave as designed. The benchmark ran the same day
(`bench/results.md`), and the chain accounting of 3.9 was measured with
`tools/scenarios/chain-limit.txt` and `chain-limit-2.txt`. The probe
programs of `tools/programs/` verified the rest in-game, each with a
scenario of the same name: `loops` (`continue`, `break`, `attach`,
relation filters, a `return` in an `if let` body), `captures` (captured
executors, splices), `floats` (`nbt` globals and locals, float providers,
strings), `mages` (`nbt` fields of entities and their records), `dyns`
(`dyn` splices), `abi` (`float` and string parameters and results,
recursion with a `float` parameter, `old()` of a `float`), `global` (a
global coroutine, and the build id that cancels the instances of a
changed program on `/reload`) and `awaits` (`await f()`: an inlined
callee that loops and returns, its locals apart from those of the same
callee started on its own, and a global coroutine awaiting a global one);
`facts-float.txt` measured the float providers themselves; `facts-width.txt`
and `facts-dimension.txt` (2026-11-01) pinned their width and the selector
arguments that keep a query in the execution dimension.

## References

- Number provider: <https://minecraft.wiki/w/Number_provider>
- Commands/compute: <https://minecraft.wiki/w/Commands/compute>
- Commands/data: <https://minecraft.wiki/w/Commands/data>
- Predicate: <https://minecraft.wiki/w/Predicate>
- 26.3 command tree: <https://raw.githubusercontent.com/misode/mcmeta/26.3-summary/commands/data.json>
- Minecraft 26.3 Pre-Release 1 notes: <https://www.minecraft.net/article/minecraft-26-3-pre-release-1>
- Tutorial: Optimizing a data pack (macro cache): <https://wiki.ronlab.site/content/minecraftwiki_en_all_maxi_2025-11/Tutorial%3AOptimizing_a_data_pack>
- `MacroFunction` mappings: <https://mappings.dev/25w10a/net/minecraft/commands/functions/MacroFunction.html>
- 21w37a, "Removed length limits for scoreboards, score holders and team names": <https://minecraft.wiki/w/Java_Edition_21w37a>
- Related work: wasmcraft2 <https://github.com/SuperTails/wasmcraft2>,
  Debris <https://github.com/Inky-developer/debris>,
  JMC <https://pypi.org/project/jmcfunction>,
  Bolt <https://github.com/mcbeet/bolt>
- Further related work, reported by an external review on 2026-10-31 and
  not verified here: Kore (`Ayfri/Kore`, a Kotlin DSL said to target the 26.3
  providers), CommandCrafter (`Papierkorb2292/CommandCrafter`, said to lower
  a `command_crafter:term` to providers), MCPPC (`jbarber-phys/MCPPC`, whose
  name `MCPP` collides with this project's working name, as does the C
  preprocessor `seam`), CBScript (`SethBling/cbscript`), ObjD
  (`Stevertus/objD`), mc-build (`mc-build/mcb`), Shulkerscript, and the
  Spyglass `vanilla-mcdoc` schemas.
