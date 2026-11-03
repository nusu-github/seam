# Language Specification

This document specifies the semantics of the Seam language: what each construct
means, what the type and context checker requires, and how the static cost model
counts commands.

- For surface syntax, built-in function tables, and the EBNF grammar, see
  [Syntax & Built-ins Reference](syntax.md); for the commands and flags, see
  [Command-Line Reference](cli.md).
- For the Java Edition 26.3 game model, lowering rules, and runtime ABI, see
  [Compiler Internals & Game Model](internals.md).

## 1. Overview

Seam is a statically typed systems language that compiles to **Minecraft Java
Edition 26.3** data packs (pack format `121.0`). Rather than hiding `mcfunction`
behind a general-purpose runtime, Seam represents the execution model of
Minecraft data packs directly in its type system:

- **Execution contexts:** the implicit `@s` executor (`this`), execution
  position (`at`), and dimension (`in`) that `execute` establishes and that
  functions depend on ([3.2](#_3-2-context-rows));
- **Entity classes and selector multiplicity:** how many entities a selector or
  relation yields (`T`, `T?`, or `Query<T>`) and which fields and methods belong
  to each class ([3.3](#_3-3-entities-classes-and-multiplicity));
- **Value locations:** where each datum lives (`score`, `nbt`, `const`, or
  entity `tag`), its physical scoreboard or tag name (`in "..."`), and what
  each location costs ([3.4](#_3-4-values-and-locations));
- **Multi-tick control flow:** how `async fn` coroutines suspend and resume
  across ticks via `await` ([3.8](#_3-8-multi-tick-control-flow-flat-async));
- **Static command-chain budgets:** worst-case command counts per function
  (`cost <= N`) and per tick (`seam cost --tick`) verified against
  `max_command_sequence_length` ([3.9](#_3-9-cost-model));
- **Typed entry points and events:** the paths by which the game invokes the
  program (`tick`, `load`, `every`, coroutine wake-ups, and `on` event
  handlers), each with a fixed context row and static cost accounting
  ([3.10](#_3-10-entry-points-and-pack-boundaries), [3.12](#_3-12-events)).

The compiler generates only the executable resources that wire a program into
the game's execution model: `.mcfunction` files under `data/<ns>/function/`,
hidden advancements for player action handlers under
`data/<ns>/advancement/on/`, the `tick` and `load` function tags, and
`pack.mcmeta`. Static data-driven assets (loot tables, predicates, item
modifiers, dialogs, enchantments, recipes, and structures) are authored as
standard JSON files and combined into the output pack via `seam build --merge`.

---

## 2. Target platform

Seam targets **Minecraft Java Edition 26.3** (data pack format `121.0`). Java
Edition 26.3 provides arithmetic number providers (`context_int_provider`,
`context_float_provider`), the `/compute` command, and `int_value_check` /
`float_value_check` predicates, which define the compiler's arithmetic and
comparison model.

### 2.1 mcfunction as an instruction set

| mcfunction property | Consequence for Seam |
|---|---|
| Registers are unbounded (fake player × objective). There is no register allocation; the currency is command count and tick time. | The cost model counts commands (`chain`) and estimates execution time (`time`). Functions may declare static `cost <= N` budgets ([3.9](#_3-9-cost-model)). |
| There is no indirect addressing. Dynamic indices and function values exist only through macro functions (`$(x)`), which re-parse on a cache miss. | `dyn` marks every macro splice requested at a use site ([3.6](#_3-6-dynamic-features-dyn)); a macro required by storage layout (an entity's `nbt` field) is opted into at its field declaration ([3.4](#_3-4-values-and-locations)). |
| The execution context (`@s`, position, rotation, dimension) is an implicit register set that `execute` modifies for a single command. A called function cannot change its caller's context. | Every named function declares an explicit context requirement row ([3.2](#_3-2-context-rows)). |
| Scoreboard arithmetic is 32-bit two's complement with floor division and wraps on overflow. Number providers (26.3) evaluate `int` and `float` expression trees in one command and cancel on `int` overflow. | `int` is `i32` with floor division; overflow is a contract violation. `float` lives in NBT storage and is computed with float providers ([3.4](#_3-4-values-and-locations)). |
| Loops are recursive function calls bounded by the `max_command_sequence_length` game rule. `return` is early exit. `execute as` forks are bounded by `max_command_forks`. | `max_command_sequence_length` is the `chain` metric of the static cost model ([3.9](#_3-9-cost-model)). |
| Command failure does not stop a function. A failing command (unset score read, division by zero, empty selector) is skipped and execution continues. Success and result are observable via `execute store`. | Contracts and watched arithmetic turn silent failures into chat diagnostics in `--debug` builds ([3.7](#_3-7-contracts)). |
| `schedule` runs a function on a future tick from the server command source with no entity context. | Multi-tick code (`async fn`) compiles to a state machine that re-establishes its own entity context on wake-up ([3.8](#_3-8-multi-tick-control-flow-flat-async)). |

The 26.3 mechanics and server measurements that the compiler relies on are
documented in [Compiler Internals & Game Model](internals.md#_2-java-edition-26-3-game-model).

---

## 3. Core model

### 3.1 Entities and values

Seam separates world-side entity contexts from computation-side data values:

- **Entity contexts (`let`):** entities, selectors, and relations represent
  execution targets rather than scalar data. They are bound with `let`
  (`let b = this.attacker`, `let q = @e[Boss]`, `let me = this`) or entered via
  `for` and `if let` blocks ([3.3](#_3-3-entities-classes-and-multiplicity)).
- **Data values (`score`, `nbt`, `const`):** scalar values (`int`, `float`,
  `bool`, `string`, `enum`) always declare their storage location explicitly
  ([3.4](#_3-4-values-and-locations)). There is no location-untyped `let x = 5`.
- **Crossing between commands and expressions:**
  - *Expressions → Commands:* command splices (`${expr}`, `dyn ${expr}`),
    branch conditions (`if`, `while`, `match`, `when`), and `await`.
  - *Commands → Expressions:* `result of <command>`, `success of <command>`,
    `count(<query>)`, `exists(<query>)`, and reading entity fields.

### 3.2 Context rows

Every named function declares a context requirement row with three slots:

| Slot | Possible states | Requirement arises from | Provided by |
|---|---|---|---|
| `this` (`as`) | `none`, or an entity class `T` | `this`, field access, method calls, `@s`, targetless entity commands | `for b in <query>`, `if let b = <relation>`, `summon` and `attach` blocks, `entity` blocks (implicit), `on` handlers |
| `at` | `none`, `some`, `this` | `~` and `^` coordinates, `@p`, `@n`, selectors with `distance`, `dx`/`dy`/`dz` (unless `x`, `y`, and `z` are all present), `sort=nearest` or `sort=furthest`, `summon`, and position-dependent vanilla commands ([3.11](#_3-11-vanilla-commands-in-source)) | `at this`, `positioned`, `for b in q at b`, `if let b = r at b`, `summon` blocks, `on` handlers |
| `in` | a dimension ID, or `any` | calling a function that requires a specific dimension | `in <dimension>` blocks |

#### Context checking rules

- **Rows are requirements only.** A function never changes its caller's
  context, because `execute` modifiers in Minecraft scope to a single command.
  Blocks are the only context providers across statements; a vanilla `execute`
  prefix provides context only to the rest of its own line ([3.11](#_3-11-vanilla-commands-in-source)),
  never to subsequent statements.
- **`anchored eyes { }` and `anchored feet { }`** change the anchor from which
  `^` local coordinates measure and leave the context row unchanged.
- **Call compatibility.** A function or method call type-checks when the
  caller's current row satisfies the callee's declared row:
  - `this` by class subtyping (`Elite <: Boss <: Entity`);
  - `at` by the ordering `this >= some >= none`;
  - `in` by equality, where any known dimension satisfies `any`.
- **`at: this` vs `at: some`.** `at: this` means the execution position is the
  current executor's own position and rotation, captured when the block was
  entered (as after `execute at @s`). Because `execute as` changes the executor
  without moving the execution position, entering `for b in @e[Boss] { ... }`
  (without `at b`) weakens an outer `at: this` to `at: some`: a valid position
  still exists, but it is no longer the current executor's. A method that uses
  `~` or `^` relative to its own entity declares `at this` and can only be
  called when `at` is `this`.
- **Spatial selectors with fixed origin (`x`, `y`, `z`).**
  When a selector specifies all three coordinate keys `x`, `y`, and `z` (for
  example `@a[x = 0, y = 64, z = 0, dx = 32, dy = 16, dz = 32]` or
  `@e[Boss, x = 0, y = 80, z = 0, distance <= 24]`), it measures from that
  explicit origin rather than the execution position `~ ~ ~`, and therefore does
  not require `at`. The selector still matches entities in the current
  execution dimension (`in`). `tick`, `load`, `every` and `schedule`d bodies
  run from the server's command source, in the dimension of the world spawn:
  the Overworld, unless `/setworldspawn` was run in another dimension. A box
  or a sphere in another dimension is therefore written inside
  `in <dimension> { ... }`:
  `in minecraft:the_nether { for p in @a[x = 0, y = 64, z = 0, dx = 32, dy = 16, dz = 32] { ... } }`.
  Without the block it compiles and matches only entities at those
  coordinates in the spawn's dimension.
- **Stale position warning after moving `@s`.**
  In Minecraft, moving the executor (`tp @s ~ ~5 ~`) does not update the current
  execution position; subsequent `~` coordinates in the same context still
  measure from where `execute at` was entered. Under `at: this`, a vanilla
  command that moves the executor (`tp` or `teleport` with `@s` or no target,
  `ride @s mount`, `spreadplayers` on `@s`, unless an `execute as` prefix made
  `@s` another entity) marks the position stale for the rest of the block and
  enclosing blocks of the same executor. The first subsequent statement that
  uses the position emits a warning:
  ```text
  warning: `@s` was moved by `tp`, so the position is no longer the executor's
  help: wrap the statements after the `tp` in `at this { ... }`
  ```
  Entering `at this { }`, `positioned`, `for b in q at b`, `if let b = r at b`,
  `summon { }`, or resuming after an `await` takes a fresh position and clears
  staleness. To act at the old position intentionally, pin it with
  `positioned ~ ~ ~ { tp @s ~ ~5 ~; particle ... ~ ~ ~ }`, which has
  `at: some`.
- **Context transitions.** Each construct updates the current row as follows:

  | Construct | `this` | `at` | `in` |
  |---|---|---|---|
  | `for b in q { }`, `if let b = r { }` | `b` | `this` weakens to `some`; `some` and `none` stay | unchanged |
  | `for b in q at b { }`, `if let b = r at b { }` | `b` | `this` | kept when `q` is a selector with `distance`, `dx`/`dy`/`dz`, or `x`/`y`/`z`; otherwise reset to `any` |
  | `at this { }` | unchanged | `this` | reset to `any`, unless `at` was already `this` |
  | `positioned x y z { }` | unchanged | `some` | unchanged |
  | `in d { }` | unchanged | unchanged | `d` |
  | `summon T { }` | `T` | `this` | unchanged |
  | `attach T { }` | `T` | unchanged | unchanged |
  | after `await` | the coroutine's owner | `this` (`none` if global) | `any` |
  | after `if`/`else` or `match` | unchanged | the weaker branch | kept only when all branches agree |

  Because a selector with `distance`, `dx`/`dy`/`dz`, or `x`/`y`/`z` only
  matches entities in the current execution dimension, `at b` over such a
  selector preserves a known `in` dimension; an unbounded selector, a relation,
  or a spliced query resets `in` to `any`.
- **Defaults.** Context rows are explicit on every named function. Inside an
  `entity T { ... }` block, `this: T` is implicit. Free functions default to
  `{ this: none, at: none, in: any }`. `tick`, `load`, and `every <time>` are
  fixed at `{ this: none, at: none, in: any }`; event handlers (`on <Class>.<event>`,
  `on trigger`, and `on change <field>`) are fixed at
  `{ this: <Class>, at: this, in: any }` ([3.12](#_3-12-events)). Block rows
  are inferred.
- **Local diagnostics.** Context row errors point directly at the call site
  (naming the callee's declared row) or at the construct inside a function body
  that raised an unprovided requirement:
  ```text
  error: `pulse` requires a position, but `tick` has none
    note: `pulse` declares `at` in its signature
    help: give it one: `for p in @a at p { pulse() }`, `at this { ... }` or `positioned ... { ... }`
  ```

### 3.3 Entities, classes and multiplicity

An entity class is an optional vanilla entity type filter plus a set of tags.
`entity Boss : minecraft:zombie` represents `type=zombie` together with the
class tag `<ns>.Boss`. Because the compiler owns the class tags, `@e[Boss]`
expands to `@e[type=zombie,tag=<ns>.Boss]` and the entity type is trusted. A
class may inherit from another class (`entity Elite : Boss`), carrying the tags
of its entire ancestor chain so that `@e[Boss]` matches `Elite` instances as
well. `Entity` and `Player` are built-in root classes.

An entity appears in a program at three multiplicity tiers, plus outer-executor
captures:

| Tier | Form | Type | Meaning |
|---|---|---|---|
| **Single (`this`)** | `this` (or `@s`) | `T` | Exactly one entity: the current executor. Usable directly as a context; cannot be stored in a data variable. |
| **Optional (`T?`)** | `this.attacker`, `this.owner`, `@s[Boss, hp < 100]`, `@p`, `@e[Boss, limit = 1]` | `T?` | Zero or one entity. Must be bound with `if let` before use. |
| **Query (`Query<T>`)** | `@e[Boss, distance <= 10]`, `this.passengers` | `Query<T>` | Zero or more entities (lazy selector or relation). Bound with `for` or queried with `count()` / `exists()`. |
| **Capture** | `let me = this` used inside an inner entity binding | `T` | The outer executor accessed from inside a fork over another entity; costs one scan of `T` per use. |

Relations correspond to Minecraft's `execute on` relations:

| Relation | Type |
|---|---|
| `attacker`, `controller`, `leasher`, `origin`, `owner`, `target`, `vehicle` | `Entity?` |
| `passengers` | `Query<Entity>` |

#### Entity rules

- **Narrowing.** A relation's entity has type `Entity?` (or `Query<Entity>`)
  until narrowed by a class filter: `this.attacker[Player]` has type `Player?`.
  A filtered `@s` inside a binding does the same: `@s[Player]` has type
  `Player?` because the filter may reject the current executor.
- **Binding is entering a context.** In `if let b = this.attacker { ... }` and
  `for b in @e[Boss] { ... }`, the executor inside the body is the bound
  entity: `this` names the new executor, and `b` is an alias for it. In
  `if let b = expr { then } else { otherwise }`, the relation or single-entity
  selector is evaluated once; nothing the `then` branch does can cause the
  `else` branch to run.
- **Captures.**
  To refer to the outer executor from inside a `for` or `if let` body that runs
  as another entity, bind it before the fork (`let me = this`, or use an
  enclosing fork's variable) and reference `me` inside. Reading or writing
  `me.field`, calling `me.method()`, or splicing `${me}` into a vanilla command
  identifies the captured entity by a unique per-entity ID score and scans its
  class once per use. (If an inner loop only needs to read a scalar field of the
  outer entity, copying it to a local variable before the loop—e.g.
  `score my_atk = this.atk`—avoids the per-iteration selector scan.)
- **Constructors (`summon`).** `summon Boss { ... }` requires `at` and summons
  an entity of `Boss`'s vanilla type at the current position, applies the tags
  of `Boss` and its ancestors, initializes all `score` and `nbt` fields to their
  declared defaults (as well as any `on change` shadow scores), and runs the
  block as the new entity with row `{ this: Boss, at: this }`. A class without a
  vanilla entity type in its ancestry cannot be summoned. In `--debug` builds,
  class invariants are checked immediately after the constructor block.
- **Dynamic attachment (`attach` and `detach`).**
  `attach T { ... }` requires an executor whose static class is compatible with
  `T`'s vanilla type. If the executor is of that vanilla type and does not yet
  have `T`'s class tag, `attach` adds the tags of `T` and its ancestors,
  initializes any unset `score` and `nbt` fields to their defaults, synchronizes
  any `on change` shadow scores, and runs the optional block as `T` at the
  unchanged position (checking invariants afterwards in `--debug` builds). If
  the entity is already a `T`, `attach` does nothing, so `for p in @a { attach Adventurer }`
  safely attaches new players. `detach T` removes the class tags of `T` and its
  subclasses while keeping the entity's scores and `nbt` record intact so a
  subsequent `attach` finds the previous state.
- **Lazy queries.** `let q = @e[Boss]` binds a name to the selector; every use
  of `q` re-evaluates the selector against the world.
- **Fields and physical storage bindings (`in "..."`).** An entity class may
  declare:
  - `score name[: type] [in "<objective>"] [= default]` — per-entity `int`,
    `bool`, or `enum` stored in a scoreboard objective on `@s` (defaults to `0`,
    `false`, or the first enum variant). The objective name defaults to `<name>`,
    or uses `<objective>` when `in "<objective>"` is specified (for example to
    bind an objective shared with another data pack or to give two classes
    separate objectives for the same field name).
  - `tag name [in "<tag_name>"]` — per-entity `bool` stored as an entity tag on
    `@s` (starts `false`). Uses `<name>` by default, or `<tag_name>` when
    `in "<tag_name>"` is specified.
  - `nbt name: type [= default]` — per-entity `int`, `float`, `bool`, `string`,
    or `enum` stored in the entity's NBT storage record ([3.4](#_3-4-values-and-locations)).
    An `nbt` field has no physical name to bind; `in` after one is an error.

  A bound name is what every command the compiler writes for the field uses:
  reads and writes, selector arguments (`@e[Boss, hp < 5, enraged]`), `when`
  guards, text component splices, the defaults of `summon` and `attach`, the
  objectives `load` creates, and the shadow of `on change`
  ([3.12](#_3-12-events)). Diagnostics keep the field's name. The name must
  be one the game takes (letters, digits, `_`, `.`, `+`, `-`), must not be in
  the compiler's space (`<ns>.seam`, `<ns>.id`, or any other name starting
  with `<ns>.`, [3.10](#_3-10-entry-points-and-pack-boundaries)), and two
  fields of one class and its ancestors cannot share an objective or a tag.
  Fields of unrelated classes may. A subclass that redeclares an inherited
  field must give it the same kind, type and physical name: an instance of the
  subclass is an instance of its parent, whose methods, selectors and handlers
  use the same field.
- **Entity lifetime, `kill` record drop, and `sweep every`.**
  Entities die, despawn, and unload in the game outside the program's control;
  there are no general destructors, and a `for` loop body may run on an entity
  killed by an earlier iteration (`requires alive` checks that `@s` still
  exists).
  - **Eager drop on `kill`:** When the program kills the current executor with a
    whole-statement `kill`, `kill @s`, `kill ${this}`, or `kill ${b}` (where `b`
    is the executor) and the class has `nbt` fields and is not a player class
    (one whose vanilla type, own or inherited, is `minecraft:player`),
    the compiler drops the entity's `<ns>:seam/e/<id>` storage record before
    executing `kill`. A `kill` under an `execute` prefix, a filtered
    `kill @s[...]`, or a bulk `kill @e[Boss]` does not drop records; write
    `for b in @e[Boss] { kill @s }` to drop each record. A player's record is
    never dropped. With `sweep every`, the drop removes every `nbt` field the
    sweep knows (an entity attached to a second class keeps that class's
    fields in the same record), its index mark and the id's entry in the
    sweep's index.
  - **Periodic record sweep (`sweep every <time> [grace <time>]`):** Without it,
    nothing deletes the record of a non-player entity that dies outside a
    program `kill` (killed by a player or a vanilla `kill @e[...]`, by another
    pack, or despawned), and `seam build` prints one note naming the classes
    with `nbt` fields whose instances cannot be players. A program declares at
    most one; the period is `1t` to `2147483647t`, the grace `1t` to
    `2147483646t`. With it:
    - A write to the record of a class whose instance cannot be a player (its
      vanilla type, own or inherited, is known and is not `minecraft:player`)
      indexes the record: the record's key `$ix` says its id is in the index
      `<ns>:seam ids` (entries `{id: n}`), and when it is missing the write
      appends the id and sets it, in one command per statement that writes the
      record. The constructor, `attach` and every method or binding that writes
      a field index this way, so a record written again after the sweep
      deleted it, or started by a method that gave the entity its id, is in the
      index again. A player's record is never indexed, nor that of a class
      under `Player`, of the type `minecraft:player`, or with no vanilla type
      (`Entity`). Records last written by a build without `sweep every` are
      not in the index until their next write; a build that drops
      `sweep every` leaves the index unused. Ids are never reused.
    - Every `<time>`, `_rt/sweep` looks up the next 32 ids of the index by their
      `<ns>.id` score. A found entity clears the id's stamp. A missing one is
      stamped with the game time if it has no stamp, and once the stamp is `grace`
      ticks old, the record (with `$ix`) and the entry are deleted. A visited
      entry moves to the back of the index through `<ns>:seam $sweep`; a run cut
      short by the chain limit between the moves leaves it there, and the next
      run puts it back unless its id is in the index, so no entry is lost or
      doubled. A cut inside a drop, after `$ix` is removed and before the
      entry is, can let a write append a second entry for the id; both stay
      until the entity is missing for the grace, each costing a lookup per
      visit.
    - **Capacity:** a run visits at most 32 ids, so each id is visited once
      every ⌈n/32⌉ periods for `n` indexed ids, and at most 32 records are
      deleted per period. Mobs that die outside `kill` faster than that grow the
      index. A shorter period raises the capacity.
    - **Cost:** the lookup has `limit=1`, which stops at the first match; a
      missing id has no match, so each miss walks every loaded entity (a full
      scan with `scores=`, about 240 µs at 5,305 loaded entities). A run with 32
      missing ids pays 32 scans in one tick. `seam cost --tick` counts the
      32 lookups of a run as world scans.
    - **Grace (default three periods, at most `2147483646t`):** `time query gametime`
      is the game time modulo 2147483647, so a stamp is at most 2147483646
      ticks old; a stamp from before the wrap is aged across it. A mob whose chunk stays unloaded
      longer than the grace is indistinguishable from a dead one. Its record
      is deleted, and when the chunk loads again its `nbt` fields are missing
      from storage, with no default written back: the entity keeps its id
      and tags but has lost its state. The grace is a lower bound: an entity is
      seen again only when a run visits its id while it is loaded. With
      `sweep every 1d` the default grace is three in-game days, one hour of
      server time. Choose a grace longer than any chunk that holds such mobs
      stays unloaded, for example `sweep every 10s grace 7d`.

### 3.4 Values and locations

Every computation-side variable or field declares where it lives:

| Location | Holds | Comparison & branching | Arithmetic |
|---|---|---|---|
| `score` | `int`, `bool`, `enum` | `execute if score` (cheapest) | Scoreboard operations or inline integer providers |
| `nbt` (storage) | `int`, `float`, `bool`, `string`, `enum` | Value-check predicates (`execute if data` for strings) | Inline number providers via `data modify ... compute` |
| `const` | `int`, `float`, `bool`, `string`, `enum` | Folded at compile time | Folded at compile time |

#### Value semantics

- **Explicit moves and physical score bindings.** Because every variable
  declares its location (`score x = ...`, `nbt f = ...`), assigning between a
  `score` place and an `nbt` place is an explicit, visible move. A global
  `score` declaration may also bind a specific scoreboard holder and objective
  with `score name: type in "<holder> <objective>"` (or `in "<objective>"`,
  which uses holder `#<name>` in `<objective>`), allowing direct register-level
  interoperability with external data packs ([3.11](#_3-11-vanilla-commands-in-source)).
  The holder is one score holder (not a selector and not `*`) without `"` or
  `\` (the game takes any holder without a space, but the compiler writes the
  holder unescaped into the SNBT of a `compute` provider), the objective
  follows the rules of a bound field (3.3), and two globals cannot bind the
  same holder and objective. `load` initializes a bound global as any other
  (only when unset, without an initializer).
- **`int`.**
  32-bit signed two's-complement integer (`-2147483648` to `2147483647`).
  Division `/` and modulo `%` are floor-based (rounding toward `−∞`,
  matching scoreboard `/=` and `%=` and the `floor_div` / `floor_mod`
  providers). Integer overflow and division by zero are contract violations:
  - In debug builds (`seam build --debug`), every arithmetic operation is
    watched; an overflow or division by zero reports the expression to chat,
    stores `0`, and continues.
  - In release builds, the result of a violation is unspecified (two's
    complement wrap on scoreboard paths, `0` or skipped store on provider
    paths).
  - `wrapping_add(a, b)`, `wrapping_sub(a, b)`, and `wrapping_mul(a, b)`
    perform two's-complement wrapping arithmetic in both debug and release
    builds.
- **`enum` and `match`.**
  `enum Phase { Idle, Charge = 5, Laser }` declares an enumeration backed by
  `int`, assigning each variant a distinct integer (`Idle = 0`, `Charge = 5`,
  `Laser = 6`). An uninitialized enum variable or field starts at its first
  variant.
  - Allowed operations: assignment, `==` and `!=` with a variant or value of
    the same enum, `match`, selector comparison (`phase == Idle`), and
    explicit conversion `int(e)`. Arithmetic, ordering (`<`, `<=`, `>`, `>=`),
    and implicit conversion from `int` are errors.
  - Outside `match` patterns and selector comparisons, variants are written
    qualified (`Phase.Idle`).
  - `match expr { pat => { ... } }` matches an enum or `int` expression against
    disjoint arms. Patterns may be enum variants (`Idle` or `Phase.Idle`),
    integer literals (`5`, `-1`), half-open integer ranges (`0..10`), comma-separated
    combinations of these, or `_`. Arms must be disjoint (overlapping patterns
    are a compile error), so arm order carries no meaning. A `match` over an
    enum without `_` must be exhaustive; a `match` over an `int` without `_`
    does nothing if no arm matches. The scrutinee is evaluated once. `await`
    is not permitted inside a `match` arm.
- **`float`.**
  32-bit IEEE 754 floating-point number; lives only in `nbt` or `const`.
  - Built-in functions: `sqrt`, `sin`, `cos`, `pow(base, exp)`, `floor`,
    `ceil`, `round`, `truncate`, `avg`, `min`, `max`, `abs`. Each is the
    26.3 number provider of its name, read off the server jar: `sin` and
    `cos` read the game's table of 65536 sines of one turn (`Mth.sin`),
    indexed by `x * 10430.378` truncated to a `long`: within 1e-4 of the
    exact sine (not within an ulp) while `|x|` is below about 8.8e14, and
    unrelated to it beyond, where the index saturates; `round` is
    half up, toward `+∞` (`-2.5` gives `-2`, `2.5` gives `3`); `round` and
    `ceil` saturate at the `int` range; `pow(0.0, 0.0)` is not finite.
  - `/` and `%` on `float` are the `f32` operations; `%` truncates, so the
    result has the sign of the dividend (`-7.5 % 2.0` is `-1.5`), unlike the
    floor `%` of `int`.
  - Conversions: `float(i)` converts an `int` to `float` (exact up to
    `2²⁴ = 16,777,216`; larger integers round to the nearest representable
    32-bit float, so unbounded counters such as game time should be reduced
    first, e.g. `float(t % 1200)`). `int(f)` converts a `float` to `int` by
    truncating toward zero.
  - In `--debug` builds, every computed `float` expression and `int(f)`
    conversion is watched: a result that is not finite (overflow to
    `±∞`, division by zero, `sqrt` of a negative number) or an `int(f)`
    outside 32-bit `int` range reports the expression to chat and stores `0.0`
    (or `0`).
- **`string`.**
  Lives in `nbt` or `const`.
  - Supported operations without `dyn`: string literals, variable copies,
    `len(s)` (character length), `==` and `!=` against a string literal, and
    display inside a text component argument (`tellraw @a "Hello ${s}"`).
  - Splicing a string's raw characters into command syntax requires
    `dyn ${s}` ([3.6](#_3-6-dynamic-features-dyn)). Comparing two runtime string
    variables and string concatenation are not supported.
- **Compile-time evaluation (`const`, `const for`, `const if`).**
  - A `const` initializer, global or local, may read `const` declarations from
    any file of the program, in any order; a constant that reads itself through
    others is an error. A global constant and a field of any class may not
    share a name, so that a bare name means one thing in every position. It folds `int` arithmetic (32-bit, floor `/` and `%`),
    `float` arithmetic in `f32` (each operand and each result rounded to
    `f32`), comparisons, `==` and `!=` of strings, `&&`, `||`, `!`, the
    conversions `float(i)` and `int(f)`, and the built-ins above, to the value
    the game's providers compute at run time. On a 26.3 server
    (`tools/scenarios/consts.txt`) the folded `sin`, `cos`, `sqrt` and `pow` at
    16 points of a turn, `sin` and `cos` at 16 more off the table's grid,
    `round` of `-2.5`, `2.5` and `0.5`, and `-7.5 % 2.0` equal the providers'
    results after scaling by 10⁶ and truncating to a score.
  - An overflow, a division by zero, a `float` that is not finite (a literal
    beyond the `f32` range included) and an `int(f)` outside the `int` range
    are compile errors in a constant: there is no debug watch to report them
    at run time.
  - The same folding applies to every constant position: `const` initializers,
    `const for` bounds, `const if` conditions, `${...}` splices of constants,
    selector arguments and field defaults. An expression elsewhere, such as
    `score x = int(2.5 * 2.0)`, is computed at run time unless it is
    arithmetic on `int` constants. Inside a copy of a `const for` body, any
    expression of constants folds, and one that has no value in the copy is
    an error of the copy, whatever position it stands in.
  - `const for i in start..end { ... }` takes constant `int` bounds and
    unrolls its body once for each `i` in `start..end`, each copy inline,
    where `i` is a `const int` that folds in expressions, local `const`
    declarations, selector arguments (`@a[x = X0 + i * 16]`, `limit = i`) and `${...}`
    splices. A `float` splice prints the shortest digits that read back as the
    same `f32`, never with an exponent, which the command parser refuses. A
    `function` id cannot hold `i` (`function ns:f${i}`): the callee of each
    copy has to be known when the body is checked. At most 4,096 copies of a
    body, counting the copies the loops around it make, as they are made: `const
    for i in 0..91 { const for j in 0..i { } }` makes 4,095. The copies count
    as written in the chain cost (3.9), so `cost <= N` sees them.
  - The body of a `const for` is type-checked once, with `i` a constant whose
    value is not known: a diagnostic in it is reported once. An error that
    depends on `i`, such as a division by zero in one copy or a vanilla line
    that one copy's constants make invalid (in a statement, `result of` or
    `success of`), is reported when that copy is lowered, once, with a note
    naming the copy (`in the copy where i = 3`); the rest of that copy is not
    lowered.
  - `await` is not allowed in a `const for` or a `const if`. `break` and
    `continue` whose innermost loop is a `const for` are errors: there is no
    loop at run time to leave. `return` is allowed.
  - `const if <expr> { ... } else if <expr> { ... } else { ... }` takes constant
    `bool` conditions; `const` covers the whole chain. When the condition folds
    where the statement stands, only the selected branch is type-checked and
    lowered, so the other may name what does not exist. When it reads the
    variable of an enclosing `const for`, both branches are type-checked, and
    each copy lowers the branch its value selects. A `const if` whose selected
    branch returns counts as a path that ends in `return`.
- **Entity `nbt` fields and per-tick NBT diagnostics.**
  Global and local `nbt` variables live at static storage paths and cost one
  command per access. An `nbt` field declared on an entity class lives in an
  individual storage record keyed by the entity's runtime ID score, so every
  statement that reads or writes an entity's `nbt` field compiles to a
  statement-level macro call.
  Reading or writing NBT costs far more than a score, and the chain cost of
  3.9 does not show it: the game serializes a whole player for every access
  (9 µs, plus 0.3 µs per unlocked recipe; over 500 µs with every recipe
  unlocked), any other entity in about 3 µs, and an `nbt` field goes through
  a macro on the entity's record (about 2 µs per entity, 6 µs above 8
  entities, since a macro function caches only its 8 most recent argument
  sets; [internals 5](internals.md#_5-lowering-cost-weights)); a score is
  0.3 µs. The checker
  puts a price tag on these where they run every tick:
  - **Per-tick code** is a `tick` block, an `every` block of a period under
    `20t`, the condition of an `await until` (which the coroutine's `.poll`
    tests every tick while an instance waits), an `on change` handler and an
    `on Player.stat` handler (which can fire on consecutive ticks), and every
    function they call, directly, through `await f()`, or through a `function`
    line of a vanilla command (`schedule function` included). A `start f()`
    runs the coroutine's first segment in the caller's chain, so that segment
    is per-tick code when the `start` is: every statement the coroutine can
    reach without waiting, since the lowering leaves the chain only where a
    wait runs (3.8). A statement ends it when no path through it reaches the
    next statement without a wait: an `await` of a time or a condition, a
    `return`, an `if` with an `else` or a `match` with a `_` arm each of whose
    branches waits or returns (a `match` without `_` may be given a value no
    arm takes), a
    `for` over constant bounds that runs at least once or a `while true`
    without `break` whose body always waits, and an `await f()` of a
    coroutine that waits on every path (its `return` continues the caller in
    the same chain). A loop that may run no time, or an `if` without an
    `else`, does not end it. An
    `await f()`, and a `function` line naming a coroutine, run `f`'s first
    segment the same way. The later segments run in chains of their own. An
    action handler on a trigger the game tests on every
    tick of a player (`minecraft:tick`, `location`, `using_item`,
    `enter_block`, `slide_down_block`, `levitation`, `ride_entity_in_lava`)
    is per-tick code too, since it revokes itself and fires again on the next
    matching tick. The other action handlers, `death`, `join`, `leave`,
    `on trigger` and `load` run once per occurrence and have no price tags.
  - **An access of NBT** is a selector with `nbt = ...` (of the language or
    of a vanilla line), the entity target of `data get|merge|modify|remove
    entity`, of `data modify ... from entity`, of `execute if|unless data
    entity`, of `execute store result|success entity` and of `function <id>
    with entity` (whose macro arguments are the entity's NBT), and a read or
    write of an `nbt` field. A selector keeps its price when a `${...}` splice
    stands inside its `nbt=` value, and a constant spliced into a selector is
    read as written. The selectors of a message (`say @a[nbt=...]`, at every
    `@`) and of a text component argument (`{"selector": "@a[nbt=...]"}`) are
    read too, and so are those of NBT loaded into a block or an entity (a
    sign's `messages`, a text display's `text`, which the game resolves when
    it loads them); NBT kept in storage or passed to a macro function is not
    resolved and is not read. Any selector component in loaded NBT is read,
    including one under a key the game does not resolve, such as an entity's
    `CustomName`. Whose NBT it
    is comes from the selector (`@a`, `@p`,
    `@r` or `type=player` are players; another `type` or class is not), from
    the executor's class for `@s`, and from the `execute as` selector that
    `@s` stands for after one; the entity of an `execute summon` is never a
    player.
  - **A player's NBT in per-tick code is a compile error**, with the help to
    keep the value in a `score` or `tag` field or to test items with `execute
    if items`. Reached only from an `every` of `20t` or more, which runs at
    most once a second, it is a warning instead.
  - **Another entity's NBT and an `nbt` field in per-tick code are warnings**,
    and so are they where an `every` of `20t` or more reaches them, with the
    note ``this runs periodically: `every 1s` → ...``.
    An entity that may be a player (`@e` with no `type`, the root `Entity`
    class, the executor after `execute on`) gets the warning, with a note that
    a player would cost more. A name bound by `for p in @e[type = player]` is
    of the root `Entity` class, so its NBT gets this warning and not the
    error. The accesses of one `nbt` field in
    one function make one warning.
  - Each diagnostic names how the access comes to run every tick, as in
    ``this runs every tick: `tick` → `update` → `Bird.fly` ``. An unchecked
    line ([syntax 6.2](syntax.md#_6-2-unchecked-commands)) is not read, so it
    has no price tag. Not detected: later coroutine segments that run every
    tick because their loop awaits `1t`, a function that reschedules itself
    every tick with `schedule function`, NBT that a text component reads
    through its `nbt` key, and a selector in a single-quoted SNBT string of a
    text component
    (`{"nbt": ..., "entity": ...}`). A `let` of a selector with `nbt = ...` is
    priced where it is written, whether or not the query is used.
  - An `nbt` field cannot be tested in a selector (`@e[Mage, mana > 1]` is an
    error): it lives in the entity's record, not in a score.

### 3.5 Functions, calls and forks

- **Evaluation order.** Function arguments are evaluated left to right. Nested
  calls (`f(1, g(2))`) and self-recursive calls (`hanoi(n - 1, a, c, b)`)
  preserve caller arguments without clobbering.
- **Recursion.**
  Synchronous functions may be directly or mutually recursive; callers inside a
  recursive cycle save and restore their live state on an NBT stack. Recursion
  through `dyn` calls and recursion among `async` functions are compile errors.
  A recursion that the game cuts short at `max_command_sequence_length` never
  reaches the pops after its calls: its frames stay on `<ns>:seam/stack frames`
  and the result of the aborted call is stale, until the next `load` clears
  the frames (`tools/scenarios/frames-reload.txt`: `fact(100)` under a limit
  of 200 leaves frames, `/reload` removes them). Later calls still work, since
  each pushes and pops its own frame. `/reload`, or anything else that runs
  `load`, from inside a recursive call is undefined: that `load` clears frames
  the running chain still needs.
- **Parameters and return values.**
  Functions may take parameters and return a value of type `int`, `bool`,
  `enum`, `float`, or `string`. Entities cannot be passed as parameters or
  returned (use context rows instead).
  - `return expr` returns the value of `expr`.
  - `return result of <command>` and `return success of <command>` return the
    integer result or boolean success (`1` or `0`) of a vanilla command. At the
    top level of a function body, `return result of <command>` compiles to a
    single `return run <command>` line.
- **`when` guards.**
  A synchronous method or `as <Class>` free function may declare a guard
  `when <expr>` between its return type and its context row:
  ```seam
  entity Grunt : minecraft:zombie {
      score hp: int = 20
      tag   stunned

      fn attack() when hp > 0 && !stunned at this cost <= 12 { ... }
  }
  fn rally() when hp <= 5 as Grunt { ... }
  ```
  - `<expr>` is what an entity selector can test of `this`, joined by `&&`: a
    `score` field (`hp`, or `this.hp`) compared with a constant by `==`, `<`,
    `<=`, `>` or `>=`, a `bool` score field, a `tag` field, and `!` on a `tag`
    field. Tests of one field intersect (`hp > 0 && hp <= 100`). A score that
    was never set fails every test, as in a selector, so `!` on a score test,
    `!=`, `||`, `nbt` fields, parameters, globals and calls are errors: write
    those as an `if` in the body. A guard that no entity can pass is an error.
  - When the guard fails, the body does not run and the call yields `0`
    (`false` for `bool`, the first variant for an enum). A function that
    returns `float` or `string` cannot have one, and neither can an `async fn`.
    Unlike `requires` ([3.7](#_3-7-contracts)), which reports a violation in
    `--debug` builds, `when` is part of the program in every build.
  - The function's first line tests the guard (`execute unless ... run return 0`),
    so a `function` command of another pack meets it too. A call whose result
    is not used also tests it at the call, so that a failing entity does not
    enter the function.
- **Fork guards.**
  `execute` applies each subcommand to every entity it has before the next, so a
  fork whose body is one command tests every selected entity against that
  command's conditions before the body runs for any of them. The compiler moves
  the tests a selector can write (`scores=`, `tag=`, `tag=!` of the forked
  entity) from such a command into the fork's selector, where an entity that
  fails them costs no chain at all: a `for b in q { b.f(...) }` over a `when`
  function with constant arguments, a `for b in q { if <cond> { ... } }`
  without `else` (the side of an `&&` a selector can write moves, the rest
  stays), and `attach`:
  ```text
  execute as @e[type=zombie,tag=ns.Grunt,tag=!stunned,scores={hp=1..}] run function ns:grunt/attack
  ```
  A selector with `limit` or `sort` keeps the tests outside, since it picks
  among the entities that pass them. Because the tests come first, a body
  that changes the tested field of another selected entity does not change
  whether that entity runs; a fork body of two statements tests each entity
  just before its turn.
- **Control flow across blocks and forks.**
  - `return` is a compile error inside `for b in q { ... }` and `summon`
    bodies, which run for multiple entities or a newly created entity. Inside
    an `if let` body (which runs for at most one entity), `while`, integer
    `for`, `match`, and context blocks, `return` exits the enclosing function.
  - `continue` skips the rest of the current iteration of the innermost loop,
    including `for b in q` entity forks.
  - `break` exits the innermost `while` or integer-range `for` loop. `break` is
    a compile error inside a `for b in q` fork, because one entity's iteration
    cannot stop the remaining entities in the selector.
  - Neither `break` nor `continue` may appear in a loop whose body contains
    `await`.

### 3.6 Dynamic features (`dyn`)

Every construct requested at a use site that requires a Minecraft macro
function (`$command $(arg)`) must be marked with `dyn`:

- **`dyn ${expr}` in a vanilla command:** splices the runtime value's text
  directly into the command line before the game parses it, allowing a score,
  `nbt` value, or `string` to name a resource location, objective, storage
  path, tag, coordinate offset, or raw message text. An entity cannot be used in
  a `dyn` splice.
- **Cache model:** Minecraft caches the 8 most recent argument sets per macro
  function (`MacroFunction.MAX_CACHE_ENTRIES`). Calling a `dyn` command
  repeatedly with the same arguments hits the cache; iterating over more than
  8 distinct values in a loop re-parses the command on every iteration.

### 3.7 Contracts

Contracts declare preconditions, postconditions, class invariants, and cost
bounds:

- `requires expr` — function precondition; `requires alive` checks that the
  executor `@s` exists (`execute if entity @s`).
- `ensures expr` — synchronous function postcondition; may refer to `result`
  (the return value) and `old(e)` (the value of `e` on function entry).
- `invariant expr` — class invariant declared inside `entity T { ... }`.
- `assume count(<query>) <= k` — bounds the cardinality of a selector for the
  static cost checker and checks that bound at runtime in `--debug` builds.
  It bounds every selector that narrows `<query>` as well: `<query>` with more
  `tag=` arguments, or with score tests inside its own, as a fork guard makes
  it ([3.5](#_3-5-functions-calls-and-forks)).
- `cost <= N` — static upper bound on the function's worst-case `chain` cost.

Runtime contract checks are emitted in debug builds (`seam build --debug`) and
stripped completely in release builds. In addition to explicit clauses, debug
builds verify on method entry that every `score` field of the class hierarchy
is set and that every `enum` field lies within the min..max hull of its
variants.

When a runtime check fails in a debug build, it prints a diagnostic to chat
(`tellraw @a`) with the failed clause and the current values of the expressions
it mentions:

| Check | Synchronous function | `async fn` at `start` | `async fn` at resume |
|---|---|---|---|
| Unset `score` field or out-of-range `enum` field | Abandons call (`return fail`) | Abandons `start` | Not checked |
| `requires` | Abandons call (`return fail`) | Abandons `start` | Not checked |
| `invariant` on entry | Abandons call (`return fail`) | Abandons `start` | Reports only |
| `assume` | Reports on entry and before each `for` over the query or a selector that narrows it | Same | Same |
| `ensures` and `invariant` on exit | Reports | Not allowed / not checked | Not checked |
| Arithmetic overflow, `/ 0`, or non-finite `float` ([3.4](#_3-4-values-and-locations)) | Reports, stores `0` / `0.0` | Reports, stores `0` / `0.0` | Reports, stores `0` / `0.0` |
| `invariant` after `summon` or `attach` | Reports | Reports | Reports |

`cost <= N` is verified statically at compile time (in both `seam check` and
`seam build`) against the symbolic `chain` cost of the release build ([3.9](#_3-9-cost-model)),
substituting `k` for every selector count bounded by an `assume count(q) <= k`
clause on the same function. Any remaining unbounded selector, `while` loop, or
unknown external call (`+ ?`), or a total exceeding `N`, is a compile error.

### 3.8 Multi-tick control flow (flat async)

`async fn` functions may suspend execution across ticks using `await <time>`,
`await until <expr>`, and `await <call>()`:

- **Signature and context reset.** Only functions whose declared executor is an
  entity class `T` (an entity coroutine) or `none` (a global coroutine) may be
  `async`. An entity coroutine may optionally declare `at this`
  (`async fn phase2() at this`), in which case both its initial segment before
  the first `await` and every resumed segment run with
  `{ this: T, at: this, in: any }` (and `start` or direct calls establish
  `at @s` automatically). Without `at this` on the signature, the initial
  segment enters with `{ this: T, at: none, in: any }` and each resume after an
  `await` resets the row to `{ this: T, at: this, in: any }`. A global coroutine
  always runs with `{ this: none, at: none, in: any }`. When only one branch of
  an `if` awaits, the row after the `if` is the meet of the two branches
  ([3.2](#_3-2-context-rows)).
- **Where `await` may appear.** `await` may appear at the top level of an
  `async fn` body and inside `if`/`else`, `while`, and integer-range `for`
  blocks where `this` is the coroutine's owner. It is a compile error inside
  `for b in q`, `if let`, `match`, `summon`, `attach`, `at this`, `positioned`,
  `in`, or `anchored` blocks.
- **Starting, awaiting, and cancelling.**
  - `start f(args)` or `start b.f(args)` launches an async function as a
    background coroutine and returns immediately.
  - `cancel f` or `cancel b.f` stops a running instance immediately. An owner
    has at most one instance of a coroutine, so its name is enough; `cancel f()`
    is accepted, and arguments in it are not used, which is a warning.
  - `await f(args)` or `await this.f(args)` (inside an `async fn`) runs another
    async function owned by the same entity (or global) and resumes the caller
    when it finishes. The callee is inlined into the caller's state machine;
    awaiting a coroutine on a different entity (`await b.f()`) or recursive
    `await` chains are compile errors.
- **Locals across `await`.** Only `score` locals and `score`-backed parameters
  (`int`, `bool`, `enum`) may be live across an `await`. An `nbt` local variable
  or an NBT-passed parameter (`float`, `string`) whose value is defined before
  an `await` and read after it (including across a loop back-edge) is a compile
  error because those locations live in shared storage rather than per-entity
  scores. An `nbt` local that is both declared and consumed between two `await`
  points without crossing an `await` is allowed.
- **Single instance per owner.** At most one instance of a given coroutine may
  run per entity (or globally for a global coroutine) at a time. Calling
  `start` while an instance is already running is a contract violation in
  `--debug` builds and restarts the coroutine from the beginning in release
  builds.
- **Stackless model.** A coroutine has no stack: it is a stackless state
  machine in the style of Protothreads (Dunkels et al., 2006). Its program
  counter, wake time and live locals are scores of the owner
  (`<ns>.co.<fn>.pc`, `.wake`, `.<local>`), and each resume dispatches on the
  program counter
  ([Compiler Internals & Game Model](internals.md#_3-7-coroutine-state-machines)).
  The rules above follow from this. A value is live across an `await` only in
  a per-owner score, since an `nbt` location is shared storage. `await f()`
  inlines `f` into the caller's state machine, as `PT_SPAWN` runs a child
  protothread inside its parent, so a recursive `await` chain has no finite
  expansion, and a coroutine of another entity keeps its program counter on
  that entity. One program counter per owner holds one instance. A stackful
  coroutine with frames on an NBT stack was rejected (D6): a frame outlives
  its entity as an entity record does, and every resume would search storage
  for the owner's frame.
- **Entity death, unloading, `poll every`, and `/reload`.**
  - If an entity dies or is discarded while waiting, its coroutine is cancelled
    silently. (A player's scores and tags survive death, so a player coroutine
    continues across respawn.)
  - If an entity's chunk is unloaded (or a player logs out) when its scheduled
    wake tick arrives, it is skipped by the selector scan, and it resumes, late,
    at the next wake or poll of the same coroutine, which another instance or a
    `start` causes, and never if none comes.
  - **`poll every <time>`** on an entity coroutine (`async fn patrol() at this poll every 5s`;
    it may stand anywhere among the clauses after the row)
    adds a periodic function `<fn>.every`, started from `load` like an `every`
    block, that calls the wake dispatcher every `<time>` while
    `#<fn>.$active >= 1`. An instance whose wake passed while it was unloaded
    then resumes within `<time>` of being loaded again; one waiting on
    `await until` likewise. The pending wakes of the other instances are not
    touched: `schedule ... replace` on `.wake` would drop every time pending
    for the function, not one. `poll every` is an error on a function that is
    not `async`, on a global coroutine (it runs without an entity, so it never
    misses a wake), and on a coroutine that never awaits. It applies to the
    instances `start` makes: `await f()` inlines `f` into the caller's
    instance, which only the caller's own `poll every` polls, and an `await`
    of a `poll every` coroutine from one without it is a warning.
  - **`#<fn>.$active`** counts the running instances, by generation: a program
    change (below) starts a new generation with the count at 0, and an
    instance is counted in the generation its `start` ran in. `start` adds one
    unless the entity already runs the coroutine in this generation, so a
    restart is not counted twice, and the restart of an instance from before
    the change, which the change could not cancel because the entity was
    unloaded or offline, is counted. The end of an instance counted in this
    generation removes one: completion, `return`, `cancel`, and a program
    `kill` (as in the record drop of [3.3](#_3-3-entities-classes-and-multiplicity))
    of an entity that may run it, that is whose class has the owner's vanilla
    type or none (an entity of another class attached to the owner's is
    counted out). An instance whose owner may be a player (a class under
    `Player`, of the type `minecraft:player`, or `Entity`) is never ended by a
    `kill`: a player's scores and tags survive death. The count can only be
    too high, which is accepted: an owner that dies outside a program `kill`
    (a player's attack, a vanilla `kill @e[...]`, another pack, a despawn), a
    `kill` of an instance whose owner may be a player, a `detach` while it
    runs, and a player who never returns keep it above 0. That costs one wake
    call, `#$now` and a scan of the class, per period. Counting again with
    `@e` would miss exactly the unloaded instances `poll every` is for, and a
    count too low would stop the poll.
  - On `/reload`, `load` compares a hash of the compiled program against the
    stored build ID; if the program changed, all running coroutine instances of
    the old build are cancelled so stale program counters cannot jump into a
    new state machine.
- **Cost of async functions.** Because each wake-up starts a new command chain,
  `cost <= N` on an `async fn` bounds the worst-case chain cost of a single
  segment between `await` points for one instance. `seam cost` reports both the
  per-instance segment cost and the wake dispatcher cost across all active
  instances.

### 3.9 Cost model

The compiler tracks two cost metrics:

- **`chain`:** The exact worst-case number of operations the game counts
  against `max_command_sequence_length` for one call of a function:
  - `1` for the top-level `function` call that starts the chain;
  - `1` for every `execute` modifier on a line (counted once regardless of how
    many entities the prefix forks into, and counted even when an `if`/`unless`
    condition fails);
  - `1` for the command after `run`, per context it executes in;
  - for a `function` call (or `execute if/unless function` of this program),
    `1` plus the callee's chain cost, per context;
  - `0` for `return <value>`, and the inner command's cost alone for top-level
    `return result of <command>` (`return run`);
  - for an action event handler ([3.12](#_3-12-events)), `1` for the
    `advancement revoke` that opens its reward function, plus its body: the
    chain of one occurrence of the event, which `cost <= N` on the handler
    bounds.
- **`time`:** A weighted relative cost derived from server benchmarks
  ([Compiler Internals & Game Model](internals.md#_5-lowering-cost-weights))
  that the compiler uses to choose between scoreboard operations and inline
  providers/predicates.

Neither metric is a time: a chain counts commands, and one command may cost
0.3 µs (a score) or 500 µs (a player's NBT). `seam cost` prints no time
column; the commands whose time the chain hides are the ones with a price tag
in per-tick code ([3.4](#_3-4-values-and-locations)).

Chain costs are symbolic in selector cardinalities and loop bounds, e.g.
`cost ns:pulse = 3 + 5*|@e[type=zombie,tag=ns.Boss,distance=..10]|`. Any
modifier that can match multiple entities (`as`, `at`, `positioned as`,
`rotated as`, `facing entity`, and `on passengers`) multiplies the cost of the
rest of its line by that selector's cardinality variable; selectors limited to
at most one entity (`@s`, `@p`, `@n`, `@r`, or `limit = 1`) do not fork and add
no variable. A fork whose tests moved into its selector ([3.5](#_3-5-functions-calls-and-forks))
is counted over the narrowed selector, whose variable counts only the entities
that pass: `cost ns:f = 2 + 4*|@e[type=zombie,tag=ns.Grunt,tag=!stunned,scores={hp=1..}]|`.

A vanilla `function` line that calls another namespace or a `#tag`, an
unchecked command block that calls or forks, and a call of an `extern fn`
declared without `cost <= N` have an unknown chain cost, printed as `+ ?`
(e.g. `6 + ?`). A call `ns:path()` of an `extern fn ... cost <= N`
([3.11](#_3-11-vanilla-commands-in-source)) counts `1 + N`, a bound its author
asserts and the compiler does not measure, and the cost names the function:
`cost ex:run_double = 6 (declared: xl:double)`. A function whose cost contains
`?` cannot declare a `cost <= N` clause; when an `extern fn` call is the reason,
the error names the call and asks for `cost <= N` on the declaration.

#### Per-tick cost summary (`seam cost --tick`) and `--chain-limit`

- **`seam cost --tick <file.seam>`** groups entry points into two tables:
  - **`per tick`:** sums the symbolic chain costs of all entry points that run on
    a tick schedule: the criteria/trigger scanner `_ev/scan`, the `on change` lines,
    user `tick` blocks, every coroutine `.wake` and `.poll` as if due on this tick,
    and the periodic entries (`every <time>` blocks, `_rt/sweep`, the `.every` of a
    `poll every` coroutine), amortized as `(1 + body) / period`. It reports
    `scans per tick`: the selector evaluations that walk every loaded entity (`@e`
    and `@n`, except with `type=player`, which walks the player list, `limit=1` on
    `@e` in no `sort` order, a bound `distance`, or a box). A scan is not a chain cost, and it costs
    about 0.03 µs per loaded entity. With `assume` clauses, a row substitutes their
    largest bound for each selector they name. The 32 lookups of a `_rt/sweep` run
    are counted as scans, since a missing id is one ([3.3](#_3-3-entities-classes-and-multiplicity)).
    A row that recurses is `unbounded`,
    and the totals then say `+ unbounded`: what they print is a lower bound.
  - **`per event`:** lists the chain of one occurrence of each handler. An action
    handler is paid only there; a scanned handler's or `on change` handler's cost
    is already in its row of `per tick`, multiplied by the selector that fires it.
    A handler whose one occurrence, with `assume` bounds substituted, is above the
    chain limit is a warning; an `unbounded` one gets a note.
- **`seam build --chain-limit <N>`** emits `gamerule max_command_sequence_length <N>`
  in `<ns>:_rt/chain_limit`, first in `#minecraft:load`: a chain reads the limit when
  it starts and each function of the tag is a chain, so `<ns>:load` runs under it too.
  `seam cost --tick --chain-limit <N>` compares against it (default `65536`). A higher limit is paid in time, 0.2 to 0.5 µs per
  command. `cost <= M` and `seam cost` are unchanged. Another pack that sets the rule
  wins by order, and Seam does not see it.
- **Check-first, commit-last lowering order.**
  When a command chain exceeds `max_command_sequence_length`, Minecraft stops the
  chain immediately without rolling back earlier writes. To minimize partial
  state updates on a truncated chain, the compiler emits generated guard checks
  (the `when` guard, then the `--debug` entry checks) at the start of a function
  before any user statements, and generated state commits last: coroutine
  program-counter and wake updates at the end of each segment, a `<class>/drop`
  right before the `kill` it belongs to. A
  scanned event settles its score before its handlers run instead (the reset, the
  generation and `leave`, the `on change` shadow), so that a body that kills the
  player or is cut short does not run again on the next tick. An action handler
  revokes its advancement first and then runs the user's statements in order;
  it has no generated commit to move. User statement order is never rearranged.

### 3.10 Entry points and pack boundaries

- **Files and `import`.** A program consists of a root file (passed to
  `seam check`, `seam build`, or `seam cost`) and any files it includes via
  `import "<path>"`. The path is resolved relative to the importing file, with
  the `.seam` extension optional. `import` declarations appear at the top of a
  file, immediately after `namespace` (if present). Imports are transitive, each
  file is loaded once, and import cycles are allowed because name resolution
  runs after all files are parsed.
  A data pack has a single namespace: the root file must declare `namespace <ns>`,
  while an imported file may omit `namespace` to inherit the root file's
  namespace (or declare the same namespace; a different namespace is an error).
  This allows library modules (such as spatial zone helpers or external pack
  wrappers) to be imported across projects without modification. All top-level
  declarations share a single pack-wide namespace without `pub`/private
  visibility modifiers.
- **Entry points and tick execution order.**
  Multiple files may declare `load { ... }`, `tick { ... }`, `every <time> { ... }`,
  and `on` handlers; `load` and `tick` blocks are concatenated in depth-first
  import order (imported files before the importing file). That order follows
  the import graph and changes when an `import` line moves or a file gains an
  import, so a program should not depend on it: a block that needs another
  file's state initialized calls that file's initializer (one `load` calls
  `init_zone()` declared in the library) instead of relying on the library's
  `load` running first. Within a single server tick, generated code executes
  in the following order:

  | Order | Entry / Phase | Invoked by |
  |---|---|---|
  | 1 | Player action handlers (`on <PlayerClass>.<action>`) | Synchronously by the game when the player action occurs |
  | 2 | Criteria and trigger scan (`<ns>:_ev/scan`: `leave`, `join`, `death`, `stat`, `trigger`) | Start of `<ns>:tick` |
  | 3 | Field change scans (`on change <field>`) | `<ns>:tick`, immediately after `_ev/scan` |
  | 4 | User `tick { ... }` blocks | Remainder of `<ns>:tick` |
  | 5 | Scheduled tasks (`every <time>`, coroutine `.wake` / `.poll` / `.every`, `_rt/sweep`) | Server `/schedule` queue, after `#minecraft:tick` completes |

  Because `_ev/scan` and `on change` run at the start of `<ns>:tick` before user
  `tick` blocks, a score modified inside a user `tick` block triggers its
  `on change` handler on the following tick, whereas a score modified inside a
  synchronous player action handler before `<ns>:tick` is observed in the same
  tick.
- **Load order.** Minecraft runs `#minecraft:load` entries in data pack order.
  `load` sees another pack initialized only if that pack is ordered before the
  Seam pack in the world; therefore, `load` should not call functions of other
  packs (`tick`, `every`, and regular functions may). The server sets the
  order of a fresh install: a pack it finds in the world's `datapacks` folder
  for the first time is enabled and appended after the packs already enabled,
  and several new packs are appended in ascending order of their
  `file/<name>`. level.dat then keeps each enabled pack's position, so
  restarts and packs added later do not move it (measured with
  `tools/scenarios/bookshelf.txt`, which prints `datapack list` and records
  which `load` ran first). On a fresh world a pack therefore
  loads before the Seam pack when its file name sorts first; on an existing
  world only `datapack enable ... before|after ...` moves it (the three steps
  under **Stable public names**).
- **Stable public names.**
  - Free function `fn f()` → `<ns>:f`
  - Method `fn hit()` on `entity Boss` → `<ns>:boss/hit` (class name in
    lowercase)
  - Entry points → `<ns>:tick` and `<ns>:load`
  - Class tag for `entity Boss` → `<ns>.Boss`
  - Entity `score` and `tag` fields → the bare field name (`hp`, `enraged`), or
    the explicit name given by `in "<name>"`, so vanilla commands and external
    packs share them directly. A bound name is the public name: `load` creates
    a bound objective with `scoreboard objectives add <obj> dummy`, which
    changes nothing when another pack created it first. When the Seam pack
    loads first, the other pack's own `scoreboard objectives add` fails: the
    objective stays `dummy`, saved with the world, whatever criterion the
    other pack gives it (a criterion cannot be changed afterwards). An
    objective the other pack counts with a criterion (`deathCount`, a
    statistic) therefore needs that pack ordered before the Seam pack. A pack
    in the world's `datapacks` folder is enabled when the server finds it, and
    `datapack enable ... before ...` refuses an enabled pack ("is already
    enabled"), so the order is changed in three steps:
    `/datapack disable "file/<pack>"`, then, in a world where Seam already
    created the objective, `/scoreboard objectives remove <obj>`, then
    `/datapack enable "file/<pack>" before "file/<seam pack>"`, which reloads
    with the owner's `load` first (`tools/scenarios/extern.txt`). The removal
    goes between the two: `disable` reloads too, and Seam's `load` would
    create the objective again.
  - Global `score` with `in "<holder> <obj>"` → `<holder>` in `<obj>`; with
    `in "<obj>"` → `#<name>` in `<obj>`.
  - Event handlers (`<ns>:on/<event>_<n>`, `<ns>:on/trigger_<name>`), periodic functions
    (`<ns>:every/<n>`), and all other compiler-generated functions (`.body`,
    `.k<n>`, `.m<n>`, `.arm<n>`, `.every`, `.end`, `_ev/`, `_rt/`, `_dbg/`), objectives
    (`<ns>.seam`, `<ns>.id`, `<ns>.co.*`, `<ns>.ev.*`, `<ns>.t.*`,
    `<ns>.prev.<objective>`, the shadow of a watched field's objective), and
    `$`-prefixed score holders in `<ns>.seam` belong to the compiler and
    may change between builds ([Compiler Internals & Game Model](internals.md#_3-1-naming-and-runtime-layout)).
- **Output directory and `--merge`.**
  `seam build <root.seam> -o <out>` owns `<out>/data/<ns>/function/` and
  `<out>/data/<ns>/advancement/on/` and clears both directories before writing,
  warning if any files from a previous build were removed.
  Hand-written data pack files (predicates, loot tables, structures, dialogs,
  enchantments, item modifiers, or hand-written functions) are kept in a
  separate directory and merged at build time with `--merge <pack-dir>`
  (repeatable): tag JSON files (`data/*/tags/**/*.json`) have their `values`
  arrays merged, `pack.mcmeta` in merged directories is ignored with a warning,
  and any other path collision is an error checked before modifying `<out>`.

### 3.11 Vanilla commands in source

A statement whose first token is a vanilla command name (and is not followed by
an assignment operator or `(`, `.`, `[`) is a vanilla command
([Syntax Reference 6.1](syntax.md#_6-1-vanilla-commands)).

- **Command tree validation.** Every vanilla command line is parsed against the
  embedded Java Edition 26.3 command tree:
  - Unknown subcommands, missing arguments, and extra arguments are compile
    errors (with nearest-subcommand suggestions).
  - Checked argument contents: integer and float bounds, ranges, time literals,
    selectors (keys, `limit`, `sort`, `gamemode`, ranges, single-value point/box
    keys `x`/`y`/`z`/`dx`/`dy`/`dz`, and single-entity vs player-only
    constraints), resource locations, code-defined `minecraft:` registries
    (`attribute`, `block`, `entity_type`, `item`, `mob_effect`, `particle_type`,
    `point_of_interest_type`), objective names, scoreboard operations, and
    coordinates (`^` cannot be mixed with `~` or absolute coordinates).
  - Consumed by shape only: text components, NBT compounds and paths, item
    components, block states, loot tables, dimensions, teams, and data-driven
    registries (enchantments, biomes, damage types, etc.), as well as IDs in
    non-`minecraft` namespaces and `#tags`.
  - **Trailing comments:** A `//` preceded by whitespace and located outside
    quotes (`"..."`, `'...'`) and brackets (`[...]`, `{...}`) ends the command
    and starts a comment.
- **Context row inference.** The compiler walks the parsed command and its
  `execute` subcommands from left to right:
  - `@s` requires `this`.
  - Relative (`~`) or local (`^`) coordinates, `@p`, `@n`, and distance-based
    selector keys (`distance`, `dx`, `dy`, `dz` when any of `x`, `y`, `z` is
    omitted, `sort=nearest`, `sort=furthest`) require `at`.
  - Commands whose target or position argument is optional in the command tree
    require `this` or `at` when that argument is omitted:
    - Omitted target requires `this`: `kill`, `clear`, `gamemode <mode>`,
      `tp <destination>`, `effect clear`, `team join <team>`, `trigger`,
      `spectate`, `transfer`.
    - Omitted position requires `at`: `summon <type>`, `particle <effect>`,
      `setworldspawn`, `spawnpoint`, `locate`, `place`.
  - An `execute` prefix provides context to the subcommands and `run` command
    that follow it on the same line: `as` provides `this`, `at` and
    `positioned` provide `at`, `on` provides `this` from the relation, and
    `summon` provides `this` (while requiring `at` itself); `align` and
    `positioned over` require `at`.
  - Quoted text is scanned only where the game resolves selectors: message
    arguments (`say`, `me`) scan for `@s`, `@p`, `@n`; JSON text components and
    NBT scan only the string values of `selector`, `score.name`, `entity`, and
    `block` keys.
- **Function resolution and `extern fn` declarations.**
  - A `function <ns>:<path>` argument (including inside `execute if/unless function`
    or `execute run function`) in the program's own namespace must name a
    declared function or method (`<ns>:<class>/<method>`), and its required
    context row must be satisfied at that point by the enclosing function's row
    plus the line's `execute` prefix. (`schedule function` and `debug function`
    run from the server with an empty context, so they cannot target a function
    with a non-empty row.)
  - **External functions (`extern fn`):** Functions and function tags belonging
    to other data packs (a library pack, or a `--merge` pack) may be declared
    at the top level, with the row and the cost their author asserts:
    ```seam
    extern fn #mylib:hooks() cost <= 18
    extern fn old_pack:boss/death_effects() as Boss at this cost <= 12
    extern fn other:compute() -> int cost <= 5
    ```
    - The id is written without spaces, `namespace:path` in lower case, its
      namespace another than the program's (a function of the program is a
      `fn`); a `#` before it names a function tag. Each id is declared once.
      An `extern fn` takes no parameters and has no body and no clause besides
      its row and `cost <= N`: a plain mcfunction reads no Seam parameter
      registers, and values cross through globals bound with
      `in "<holder> <objective>"` ([3.4](#_3-4-values-and-locations)).
    - A declared function or tag is called as a Seam function is,
      `#mylib:hooks()` or `old_pack:boss/death_effects()`, as a statement or,
      with `-> int`, as a value (`score r = other:compute() + 1`). The call is
      checked against the declared row (`as`, `at`, `at this`, `in`) by the
      rules of [3.2](#_3-2-context-rows), and the error points at the
      declaration as well as the call. It lowers to `function <id>`; a value
      is stored in a register of the calling function zeroed first, because a
      function that does not `return` leaves the store untouched:
      `scoreboard players set <r> 0`, then
      `execute store result score <r> run function <id>`. `<r>` is the
      destination itself when that is a `score` local held in the function's
      registers (`#<fn>.<local>`) or a temporary, names no other pack reads;
      when it is a field, a global (bound or not) or a coroutine local kept on
      the instance across an `await`, `<r>` is a temporary and the destination
      is written after the call (`scoreboard players operation <dest> = <r>`,
      one command more). `<dest> = result of <command>` whose command calls a
      `function` follows the same rule. So the other pack's function reads the
      destination's value from before the assignment, as the right side of any
      assignment does: in an expression, a field or global that the
      destination names is not written before a call on the right, of an
      `extern fn` or of a function of the program, which may reach one or
      read the destination itself: `acc = 1 + ns:f()`,
      `acc = ns:f() * ns:f()` and `acc = 1 + f()` compute into temporaries
      first.
    - An `extern fn` is never `async`: `start`, `cancel` and `await` of one are
      errors, and a `schedule` inside the other pack's function is invisible to
      the coroutines of [3.8](#_3-8-multi-tick-control-flow-flat-async).
    - With `cost <= N` the call counts `1 + N` toward the chain, marked
      `(declared: <id>)` in `seam cost` ([3.9](#_3-9-cost-model)); without it
      the call's cost is unknown (`+ ?`) and no function that reaches it can
      carry `cost <= M`. The bound is asserted like a C prototype: no build,
      `--debug` included, measures it, and a wrong bound is a wrong budget at
      run time.
    - A vanilla `function <id>` line keeps its meaning whether or not `<id>` is
      declared: it passes through unchecked, with an unknown cost. When the
      statement is `function <id>` alone and `<id>` is a declared `extern fn`,
      the compiler warns, points at the declaration, and suggests `<id>()`,
      which runs the same command and adds the row check and the declared
      cost. No other line warns: under an `execute` prefix, as a condition
      (`execute if function`), in `result of`, with macro arguments (`{...}`,
      `with ...`) or detached (`schedule function`), `<id>()` would mean
      something else. Entry points that take macro arguments (Bookshelf's
      `#bs.raycast:run {with:{...}}`) are still called with the vanilla line.
    - An id is read up to `(` as one run of characters without spaces; a `/`
      or `..` before its `:` is an operator, so `a/ns:f()` divides and
      `0..ns:f()` is a range. A `-` is not: `a-ns:f()` reads the id
      `a-ns:f`, so a subtraction is written with spaces, `a - ns:f()`.
- **Splices (`${...}`).**
  An expression spliced into a command argument stands in for the grammatical
  shape of what it lowers to:

  | Splice | Substituted syntax |
  |---|---|
  | Constant `${BASE_DAMAGE}` | Its literal text |
  | `score` variable or field `${x}`, `${hp}` | Its `<holder> <objective>` pair |
  | Computed expression `${hp * 100 / max_hp}` | Temporary `<holder> <objective>` pair (evaluated before the command) |
  | `nbt` variable `${v}` | `storage <id> <path>` triple |
  | Entity `${this}`, bound name `${b}`, query `${q}` | Its selector (`@s`, `@e[...]`) |
  | Captured entity `${me}` | Scoped selector `@e[tag=<ns>.sel<n>,limit=1]` (tagged before, untagged after) |
  | `dyn ${expr}` | Macro placeholder `$(a<i>)` ([3.6](#_3-6-dynamic-features-dyn)) |

- **Text component splices.**
  In any argument whose command-tree parser is `minecraft:component` (`tellraw`,
  `title`, `bossbar ... name`, `team modify ... displayName`,
  `scoreboard objectives ... displayname`, etc.), a `${expr}` splice inside a
  double-quoted string or JSON array displays its runtime value as a text
  component without using a macro:
  - `"HP: ${hp} / ${MAX_HP}"` compiles to
    `["HP: ",{"score":{"name":"@s","objective":"hp"}}," / 500"]`.
  - A `score` place or computed integer expression becomes a `{"score": ...}`
    component; an `nbt` variable or field becomes a `{"storage": ...}`
    component (`string` with `"interpret": true` so quotes are omitted; `float`
    displays as SNBT `1.5f`); an entity or query becomes a `{"selector": ...}`
    component; a constant folds into the surrounding text.
  - Only a string that stands where a component is read becomes an array: the
    argument itself, an element of a component array, of `extra` or of `with`,
    a `separator`, or a `hover_event`'s `value`. A field that takes a plain
    string (`text`, `color`, a `click_event`'s `command`, a `score`'s `name`)
    takes a constant or an entity's selector as text; a run-time value there is
    a compile error, since 26.3 reads the field with a string codec.
  - Inside quoted strings of non-component arguments (such as `say "HP: ${hp}"`),
    splicing a runtime `score` or `nbt` place is a compile error unless marked
    `dyn ${hp}`, because the game would print the literal holder name `@s hp`.
- **Unchecked commands ([Syntax Reference 6.2](syntax.md#_6-2-unchecked-commands)).**
  Single-line backticks (`` `...` ``) and triple-backtick blocks (` ``` ... ``` `)
  are inline assembly: emitted verbatim with no command-tree parsing, row
  inference, or splice expansion. Each line counts `1` toward `chain` cost
  unless it calls `function` or forks via `execute`, which marks the chain cost
  unknown (`+ ?`; see [3.9](#_3-9-cost-model)).
- **Boundary of guarantees.** A checked vanilla command is guaranteed to parse
  against the 26.3 command tree, satisfy its inferred context row, resolve
  same-namespace function calls, and count accurately toward `chain` cost. It
  is not prevented from mutating class tags (`tag @s remove ...`), resetting
  compiler-managed scores, or invoking a method under an unchecked raw
  `execute as <selector>`.

### 3.12 Events

Seam provides uniform event and periodic entry points across three execution
mechanisms, plus scheduled periodic tasks (`every <time>`). All `on` handlers
run with a fixed context row `{ this: <Class>, at: this, in: any }`, accept an
optional `at this` annotation and `cost <= N` budget clause, and forbid `await`
(to start a multi-tick sequence from a handler, call `start f()`). Their cost
category (`per event` vs `per tick`) is reported by `seam cost --tick`
([3.9](#_3-9-cost-model)).

```seam
// 1. Player action event (advancement reward; paid only when the action occurs)
on Player.kill of Grunt at this {
    kills += 1
    particle minecraft:happy_villager ~ ~1 ~ 0.5 0.5 0.5 0 10
}

// 2. Criteria & /trigger events (scanned once per tick over @a)
on Player.join at this {
    attach Hero
}

on trigger shop(choice: int) at this {
    if choice == 1 { buy_potion() }
}

// 3. Entity score field change handler (scanned once per tick against shadow score)
entity Grunt : minecraft:zombie {
    score hp: int = 20
    on change hp at this {
        if hp <= 5 && old(hp) > 5 { enrage() }
    }
}

// 4. Periodic entry point (self-rescheduling /schedule function)
every 1s {
    update_timer()
}
```

#### 1. Player action handlers (`on <PlayerClass>.<event>`)

Action handlers are declared at the top level on `Player` or any class derived
from `Player` (`entity Hero : Player`). Each handler compiles to a hidden
advancement under `data/<ns>/advancement/on/<event>_<n>.json` whose reward
function `<ns>:on/<event>_<n>` immediately revokes the advancement
(`advancement revoke @s only <ns>:on/<event>_<n>`) and runs the handler body.
Nothing runs on ticks when the action does not occur; the chain cost is
`1 + body` per occurrence. The reward is a chain of its own: when
`max_command_sequence_length` cuts it short, the game action that fired it (the
kill, the hit, the item use) is already done and stays done, and the handler's
writes up to the cut stay. The revoke, which comes first, keeps the next
occurrence firing.

| Event | Advancement trigger | Filter | Other entity in body |
|---|---|---|---|
| `kill of T` | `minecraft:player_killed_entity` | Victim class `T` | Not reachable (`this.target` is empty on players) |
| `killed by T` | `minecraft:entity_killed_player` | Killer class `T` | `if let a = this.attacker` |
| `hurt by T` | `minecraft:entity_hurt_player` | Attacker class `T` | `if let a = this.attacker` |
| `consume <item>` | `minecraft:consume_item` | Item ID or `#tag` | — |
| `place <block>` | `minecraft:placed_block` | Block ID or `#tag` | — |
| `use_on <block>` | `minecraft:item_used_on_block` | Block ID or `#tag` | — |
| `inventory` | `minecraft:inventory_changed` | None | — |
| `dimension <dim>` | `minecraft:changed_dimension` | Destination dimension ID | — |
| `sleep` | `minecraft:slept_in_bed` | None | — |
| `tame` | `minecraft:tame_animal` | None | — |
| `trade` | `minecraft:villager_trade` | None | — |

- **Class filters:** `of T`, `by T`, and a derived player class (`on Hero.kill of Grunt`)
  compile to `minecraft:entity_properties` loot conditions matching `entity_type`
  and `entity_tags.all_of: ["<ns>.<Class>"]` in the advancement JSON, so
  non-matching entities never invoke the reward function and no entity NBT is
  read.
- **Generic advancement escape hatch:**
  ``on <PlayerClass>.advancement <trigger> [`<conditions_json>`] { ... }``
  accepts any advancement trigger resource location and an optional raw JSON
  `conditions` object in backticks (validated for JSON syntax and emitted
  verbatim). Note that triggers evaluated by the game on a timer
  (`minecraft:tick`, `minecraft:location`) or continuously while held
  (`minecraft:using_item`, `minecraft:enter_block`) run their reward function on
  every matching tick.
- **Multiple handlers:** Each handler generates its own advancement. When
  multiple handlers match the same player action, their relative execution order
  is unspecified.

#### 2. Scoreboard criteria and `/trigger` handlers

Criteria and trigger handlers are declared at the top level and scanned once per
tick over `@a` in `<ns>:_ev/scan` at the start of `<ns>:tick`:

| Handler | Underlying criterion | Behavior |
|---|---|---|
| `on <PlayerClass>.death { ... }` | `deathCount` | Runs on the first tick after the player has respawned, at the respawn position, and resets the score to `0`. |
| `on <PlayerClass>.join { ... }` | World epoch `#$epoch` + `minecraft.custom:minecraft.leave_game` | Runs on initial join, after reconnecting from a disconnect or a kick or a timeout, and after reopening a singleplayer world or restarting the server. |
| `on <PlayerClass>.leave { ... }` | Same (deferred) | Runs on the tick the player returns, immediately before any `join` handlers for that player. Does not run on a player's first join. |
| `on <PlayerClass>.stat <criterion> { ... }` | `<criterion>` (e.g. `minecraft.custom:minecraft.jump`) | Runs when `<criterion>` is `≥ 1` and resets the score to `0`. |
| `on trigger <name>[(v: int)] { ... }` | `trigger` (`<ns>.t.<name>`) | Enables `<ns>.t.<name>` for `@a` each tick. Runs when a player's `/trigger <ns>.t.<name> [set\|add <v>]` leaves a positive value, or with `v` declared any value but `0`; binds `v`, and returns the score to `0`. |

- **Handlers wait for the respawn:** The game writes `deathCount` when the player
  dies, and `@a` keeps selecting a player on the death screen, where a `tp` or an
  `effect` would be lost with the body. The scan selects `@e[type=player,...]`,
  which skips a dead player and walks the player list as `@a` does, not the
  world's entities. So every handler of this table runs for a live player: a
  stat, a `/trigger` or a return that happened while dead stays in its score
  until the respawn, and a player who never clicks Respawn runs none of them.
- **`stat` criteria are checked:** A criterion the game does not know would make
  the whole of `<ns>:load` fail to load, so it is an error: its shape, the stat
  type, and the name against the registries of the release (another namespace's
  stat passes). Criteria a command cannot reset (`health`, `food`, `air`, `armor`,
  `xp`, `level`) and those nothing counts (`dummy`, `trigger`) are refused.
- **Several handlers on one score:** `<ns>:_ev/scan` has one line per score. A
  single handler on `Player` resets the score itself; any other shape goes
  through `<ns>:_ev/death` or `<ns>:_ev/stat_<n>`, which resets the score for every player and calls
  the handlers in declaration order, each behind its class tag, so a death before
  a player became a `Hero` does not fire `on Hero.death`.
- **A trigger's value:** `0` is the score at rest (`scoreboard players enable`
  makes an unset score `0`), so `/trigger <ns>.t.<name> set 0` is indistinguishable
  from nothing and runs no handler: count choices from `1`. Without a parameter a
  negative value runs nothing and stays until the player sets a positive one, which
  harms only that player's own button. A trigger has one handler; a second
  `on trigger` of the same name is an error. Any player may type `/trigger`: treat
  the value as input.
- **`join` and deferred `leave` detection:** Because stopping a server or
  closing a singleplayer world while players are online does not increment
  `leave_game`, `<ns>:load` increments a world-load epoch `#$epoch` in
  `<ns>.seam` whenever `@a` is empty at load time. A player whose stored
  `<ns>.ev.epoch` differs from `#$epoch` or whose `leave_game` score is `≥ 1`
  has re-entered the world; `_ev/back` updates `<ns>.ev.epoch` and `<ns>.ev.leave`,
  then runs any `leave` handlers (except on first join when `<ns>.ev.epoch` was
  unset), then any `join` handlers. A `leave` handler cannot run while
  the player is gone: it runs at the return position, and the time of leaving is
  unknown. In single player, closing and reopening the world runs `leave` then
  `join` on the first tick. To act the moment someone leaves, count `@a` in an
  `every 1s` block.

#### 3. Field change handlers (`on change <field>`)

Inside an `entity <Class>` declaration, `on change <field> [at this] [cost <= N] { ... }`
watches a `score` field of `<Class>` (or an ancestor class) across tick
boundaries:

- **Shadow comparison:** `<ns>:load` creates a shadow objective
  `<ns>.prev.<field>`. In `<ns>:tick` (after `_ev/scan`), the compiler runs
  `execute as @e[...,tag=<ns>.<Class>,scores={<field>=-2147483648..}] unless score @s <field> = @s <ns>.prev.<field> at @s run function ...`
  once per field and watched class. An instance that fired copies the shadow's
  value into a register, for `old(<field>)`, and `@s <field>` into the shadow, and
  then runs the handlers, so a handler that kills the player or is cut short by the
  chain limit does not fire again. Every instance of the class is scanned on every
  tick: two writes in one tick are one change, and a write undone in the tick is
  none. Handlers on one field run in declaration order, a class's and its
  subclass's alike, and all see the same `old(<field>)`.
  For a field bound with `in "<obj>"` ([3.3](#_3-3-entities-classes-and-multiplicity)),
  `<field>` in these names is `<obj>`: the scan, the shadow `<ns>.prev.<obj>`
  and the old value belong to the objective, so a write to it by another pack
  or a vanilla command is a change, and two classes whose fields share a name
  but not an objective are scanned apart.
- **`old(<field>)` and edge detection:** Inside an `on change <field>` body,
  `old(<field>)` (or `old(this.<field>)`) reads the register
  `#$old.<obj> <ns>.seam` (`<obj>` the field's objective) that the instance
  copied from its shadow before
  the shadow took the new value, allowing
  rising-edge (`if x > old(x)`), falling-edge (`if hp < old(hp)`), and threshold
  (`if hp <= 5 && old(hp) > 5`) checks without manual shadow variables. It reads
  no other field, and not inside `for` or `if let`, where the name means another
  entity's field. A write to `<field>` in the body, on this instance or another, is
  a change on the next tick, so `on change hp { hp = hp + 1 }` fires every tick.
- **Initialization:** `summon` initializes `@s <ns>.prev.<field>` to `@s <field>`
  after its block, so a new instance and the block's writes are not changes.
  `attach` does so only if the shadow is unset: an instance already watched for the
  field through another class keeps a change it has not reported. An instance whose
  field is unset does not fire, and the field stays unset; one whose field is set
  and whose shadow is not, such as an instance from before the handler existed,
  fires once.

#### 4. Periodic entry points (`every <time>`)

A top-level `every <time> { ... }` block runs periodically with context row
`{ this: none, at: none, in: any }` (the same row as `tick`):

- **Self-rescheduling lowering:** Each `every` block compiles to `<ns>:every/<n>`,
  whose first command is `schedule function <ns>:every/<n> <time> replace`
  followed by the block body. Placing `schedule` first ensures the periodic loop
  continues even if the body is cut short by `max_command_sequence_length`.
- **Phase staggering:** To avoid firing the blocks of one period on the same tick,
  `<ns>:load` starts the `k`-th block of each period (`k = 0, 1, ...`) with a delay
  of `1 + (k mod period_ticks)` ticks using `replace`, before the user's `load`
  blocks, which may return early. Blocks of coprime periods (`5t` and `7t`) still
  coincide once per product of the periods. A block removed from the program needs
  nothing: its pending `schedule` finds no function and does nothing.
- **Other periodic entries:** `_rt/sweep` of `sweep every` ([3.3](#_3-3-entities-classes-and-multiplicity))
  and the `<fn>.every` of a `poll every` coroutine ([3.8](#_3-8-multi-tick-control-flow-flat-async))
  are lowered the same way, reschedule first and staggered start. They are numbered
  after the blocks, the sweep first and then the coroutines in source order, so
  declaring one moves no block's phase.
- **Every `load` restarts the period:** `replace` keeps a `/reload` from doubling a
  block, and also drops what remained of its period. So a block fires within its
  phase of every `/reload` and server start, the latter with no player online, and a
  period longer than the time between restarts never completes. This is the same as
  a self-rescheduling function written by hand. A body that must keep a long period
  across restarts reads the game time and compares it with a score it stored.
- **Row and order:** The row is `tick`'s, and `await` is an error; `start f()`
  starts a coroutine. Scheduled functions run after `#minecraft:tick` in the same
  server tick (spec 3.10). The `cost` of a block is one firing, `1 + body`.
- **Per-tick NBT:** A block of a period under `20t` is per-tick code for the
  price tags of NBT ([3.4](#_3-4-values-and-locations)); one of `20t` or more
  turns the error on a player's NBT into a warning and keeps the other
  warnings, marked "periodically".
