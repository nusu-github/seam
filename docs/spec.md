# Language specification

> Status: v0.2, 2026-11-01. This document specifies the semantics of the Seam
> language: what each construct means, what the checker requires, and how the
> cost model counts commands. The surface spelling and grammar are in
> [syntax.md](syntax.md); the 26.3 game model, lowering rules, and runtime ABI
> are in [internals.md](internals.md); the reasons behind design choices and
> the alternatives that were rejected are in [decisions.md](decisions.md).

## 1. Purpose

Seam is a language that compiles to Minecraft Java Edition data packs:
`.mcfunction` files plus the JSON tags and metadata around them. Its purpose is
not to bring a general-purpose language into Minecraft, but to capture in the
type system the parts of mcfunction's execution model that data pack authors
otherwise track by hand:

- the execution context (`@s`, position, dimension) that `execute` establishes
  and that functions silently depend on;
- where a value lives (scoreboard, NBT storage, compile time) and what each
  location costs;
- how many entities a selector yields (zero, one, many);
- what a function costs in commands per tick, and how work is split across
  ticks.

Thesis: the world side is objects (entities and the execution context), the
computation side is expressions, and the seam between them is explicit in the
source.

Non-goals: versions before Java Edition 26.3, Bedrock Edition, compiling
existing general-purpose languages.

## 2. Target platform

Java Edition 26.3 and later only ([D1](decisions.md#d1-target-java-edition-263-and-later-only-2026-10-31)).
Java Edition 26.3 introduced arithmetic number providers, `/compute`, and
`int_value_check` / `float_value_check` predicates, which define the compiler's
arithmetic and comparison model. Generated packs are pinned to data pack format
`121.0`.

### 2.1 mcfunction as an instruction set

| mcfunction | Consequence for the language |
|---|---|
| Registers are unbounded (fake player × objective). There is no register allocation; the currency is command count and tick time. | The cost model counts commands and estimates time. Functions may declare `cost <= N` contracts. |
| There is no indirect addressing. Dynamic indices and function values exist only through macro functions (`$(x)`), which re-parse on a cache miss. | `dyn` marks every macro splice the program asks for at the use site; a macro required by storage layout (an entity's `nbt` field) is marked by its declaration (3.4). |
| The execution context (`@s`, position, rotation, dimension) is an implicit register set that `execute` writes for one command. A called function cannot change its caller's context. | Every named function declares a context requirement row (3.2). |
| Scoreboard arithmetic is 32-bit two's complement with floor division and wraps on overflow. Number providers (26.3) evaluate `int` and `float` expression trees in one command and cancel on `int` overflow. | `int` is `i32` with floor division; overflow is a contract violation. `float` lives in NBT and is computed with providers (3.4). |
| Loops are recursive function calls bounded by the `max_command_sequence_length` game rule. `return` is early exit. `execute as` forks are bounded by `max_command_forks`. | `max_command_sequence_length` is the `chain` metric of the cost model (3.9). |
| Failure does not stop a function. A failing command (unset score read, division by zero, empty selector) is skipped and the function continues. Success and result of any command are observable with `execute store`. | Contracts and watched arithmetic turn silent failures into chat diagnostics in debug builds (3.7). |
| `schedule` runs a function later with no context. | Multi-tick code (`async fn`) compiles to a state machine that re-establishes its own context on wake-up (3.8). |

The exact 26.3 mechanics and server measurements that the compiler relies on
are documented in [internals.md](internals.md#2-java-edition-263-game-model).

## 3. Core model

### 3.1 Two sides and the seam

- **World side:** entities, tags, the execution context, selectors. Values here
  are contexts, not data. They cannot be put in a variable without paying for
  it (3.3).
- **Computation side:** `int`, `float`, `bool`, `string`, `enum`, compile-time
  constants, expression trees. Values here have a storage location (3.4).
- **The seam:** constructs that move information between the world and
  computation. Every crossing is explicit in the source:
  - Computation to world: command splices (`${expr}`, `dyn ${expr}`), branch
    conditions (`if`, `while`, `match`), and `await`.
  - World to computation: `result of <command>`, `success of <command>`,
    `count(<query>)`, `exists(<query>)`, and reading entity fields.
  - Entering a world context: `for`, `if let`, `at this`, `positioned`, `in`,
    `anchored`, `summon`, `attach`.

Declarations follow the two sides: a world-side name is bound with `let`
(`let b = this.attacker`, `let q = @e[Boss]`), whereas a datum declares its
location with `score`, `nbt`, or `const`. There is no untyped `let x = 5`.

### 3.2 Context rows

Every named function declares a requirement row with three slots:

| Slot | Values | A requirement arises from | Provided by |
|---|---|---|---|
| `this` | `none`, or an entity class `T` | `this`, field access, method calls, `@s` | `for b in <query>`, `if let b = <relation>`, `summon` and `attach` blocks, `entity` blocks (implicit) |
| `at` | `none`, `some`, `this` | `~` and `^` coordinates, `@p`, `@n`, selectors with `distance`, `dx`/`dy`/`dz`, `sort=nearest` or `sort=furthest`, `summon`, and position-dependent vanilla commands (3.11) | `at this`, `positioned`, `for b in q at b`, `if let b = r at b`, `summon` blocks |
| `in` | a dimension, or `any` | calling a function that requires a specific dimension | `in` blocks |

Rules:

- **Rows are requirements only.** A function never changes its caller's
  context, because `execute` modifiers scope to a single command. Blocks are
  the only providers; a vanilla `execute` prefix provides context only to the
  rest of its own line (3.11), never to the statements after it.
- **`anchored eyes { }` and `anchored feet { }`** change the anchor from which
  `^` local coordinates measure and leave the row unchanged.
- **Call compatibility.** A call type-checks when the caller's current row
  satisfies the callee's declared row:
  - `this` by class subtyping (`Elite <: Boss <: Entity`);
  - `at` by the ordering `this >= some >= none`;
  - `in` by equality, where any known dimension satisfies `any`.
- **`at: this` vs `at: some`.** `at: this` means the execution position is the
  executor's own position, taken when the block was entered (as after
  `execute at @s`). `execute as` changes the executor without moving the
  execution position, so inside `for b in @e[Boss] { ... }` (without `at b`)
  an outer position becomes `at: some`: a valid position still exists, but it
  is no longer the current executor's. A method that uses `~` or `^` relative
  to its own entity declares `at this` and can only be called from
  `for b in q at b`, `if let b = r at b`, or an `at this` block.
- **Stale position warning after moving `@s` ([D28](decisions.md#d28-a-position-used-after-the-executor-moved-is-a-warning-not-a-fourth-at-state-2026-11-01)).**
  In Minecraft, moving the executor (`tp @s ~ ~5 ~`) does not move the current
  execution position; subsequent `~` coordinates in the same context still
  measure from where `execute at` was entered. Under `at: this`, a vanilla
  command that moves the executor (`tp` or `teleport` with `@s` or no target,
  `ride @s mount`, `spreadplayers` on `@s`, unless an `execute as` prefix made
  `@s` another entity) marks the position stale for the rest of the block and
  enclosing blocks of the same executor (propagating out of `if`, `while`,
  range `for`, `match`, `anchored`, `in`, `at this`, and `positioned`, but not
  past `for b in q`, `if let`, or `summon`, whose executor is a different
  entity). The first subsequent statement that uses the position emits a
  warning:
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

  `execute at` also sets the execution rotation to the entity's rotation, so
  `at: this` carries the executor's rotation for `^` coordinates; `positioned`
  preserves the surrounding rotation. Because a selector with `distance`,
  `dx`/`dy`/`dz`, or `x`/`y`/`z` only matches entities in the current execution
  dimension, `at b` over such a selector preserves a known `in` dimension; an
  unbounded selector, a relation, or a spliced query resets `in` to `any`.
- **Defaults.** Rows are explicit on every named function ([D5](decisions.md#d5-context-requirement-rows-are-explicit-on-every-named-function-2026-10-31)).
  Inside an `entity T { ... }` block, `this: T` is implicit. Free functions
  default to `{ this: none, at: none, in: any }`. `tick` and `load` are fixed
  at that default. Block rows are inferred.
- **Local diagnostics.** Row errors point directly at the call site (naming the
  callee's declared row) or at the construct inside a function body that raised
  an unprovided requirement:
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

An entity appears in a program at three multiplicity tiers ([D2](decisions.md#d2-entity-references-context-relation-and-query-only-handles-deferred-2026-10-31)),
plus captures ([D18](decisions.md#d18-fourth-review-the-chain-accounting-watched-arithmetic-dimensions-defaults-proposals-2026-10-31)):

| Tier | Form | Type | Meaning |
|---|---|---|---|
| 0 | `this` (or `@s`) | `T` | Exactly one entity: the current executor. Usable directly as a context; cannot be stored in a data variable. |
| 1 | `this.attacker`, `this.owner`, `@s[Boss, hp < 100]`, `@p`, `@e[Boss, limit = 1]` | `T?` | Zero or one entity. Must be bound with `if let` before use. |
| 1 | `@e[Boss, distance <= 10]`, `this.passengers` | `Query<T>` | Zero or more entities (lazy selector or relation). Bound with `for` or queried with `count()` / `exists()`. |
| Capture | `let me = this` used inside an inner entity binding | `T` | The outer executor accessed from inside a fork over another entity; costs one scan of `T` per use. |

Relations correspond to the game's `execute on` relations:

| Relation | Type |
|---|---|
| `attacker`, `controller`, `leasher`, `origin`, `owner`, `target`, `vehicle` | `Entity?` |
| `passengers` | `Query<Entity>` |

Rules:

- **Narrowing.** A relation's entity has type `Entity?` (or `Query<Entity>`)
  until narrowed by a class filter: `this.attacker[Player]` has type `Player?`
  ([D18](decisions.md#d18-fourth-review-the-chain-accounting-watched-arithmetic-dimensions-defaults-proposals-2026-10-31)).
  A filtered `@s` inside a binding does the same: `@s[Player]` has type
  `Player?` because the filter may reject the current executor.
- **Binding is entering a context.** In `if let b = this.attacker { ... }` and
  `for b in @e[Boss] { ... }`, the executor inside the body is the bound
  entity: `this` names the new executor, and `b` is an alias for it. In
  `if let b = expr { then } else { otherwise }`, the relation or single-entity
  selector is evaluated once; nothing the `then` branch does can cause the
  `else` branch to run.
- **Captures ([D18](decisions.md#d18-fourth-review-the-chain-accounting-watched-arithmetic-dimensions-defaults-proposals-2026-10-31)).**
  To refer to the outer executor from inside a `for` or `if let` body that runs
  as another entity, bind it before the fork (`let me = this`, or use an
  enclosing fork's variable) and reference `me` inside. Reading or writing
  `me.field`, calling `me.method()`, or splicing `${me}` into a vanilla command
  identifies the captured entity by a unique per-entity ID score and scans its
  class once per use.
- **Constructors (`summon`).** `summon Boss { ... }` ([D10](decisions.md#d10-the-name-is-seam-constructors-command-results-if-let--at-result-anchored-2026-10-31))
  requires `at` and summons an entity of `Boss`'s vanilla type at the current
  position, applies the tags of `Boss` and its ancestors, initializes all
  `score` and `nbt` fields to their declared defaults, and runs the block as
  the new entity with row `{ this: Boss, at: this }`. A class without a vanilla
  entity type in its ancestry cannot be summoned. In debug builds, class
  invariants are checked immediately after the constructor block.
- **Dynamic attachment (`attach` and `detach`, [D18](decisions.md#d18-fourth-review-the-chain-accounting-watched-arithmetic-dimensions-defaults-proposals-2026-10-31)).**
  `attach T { ... }` requires an executor whose static class is compatible with
  `T`'s vanilla type. If the executor is of that vanilla type and does not yet
  have `T`'s class tag, `attach` adds the tags of `T` and its ancestors,
  initializes any unset `score` and `nbt` fields to their defaults, and runs
  the optional block as `T` at the unchanged position (checking invariants
  afterwards in debug builds). If the entity is already a `T`, `attach` does
  nothing, so `for p in @a { attach Adventurer }` in `tick` safely attaches
  new players. `detach T` removes the class tags of `T` and its subclasses
  while keeping the entity's scores and `nbt` record intact so a subsequent
  `attach` finds the previous state.
- **Lazy queries.** `let q = @e[Boss]` binds a name to the selector; every use
  of `q` re-evaluates the selector against the world.
- **Fields.** An entity class may declare:
  - `score name: type [= default]` — per-entity `int`, `bool`, or `enum` stored
    in a scoreboard objective named `name` (defaults to `0`, `false`, or the
    first enum variant).
  - `tag name` — per-entity `bool` stored as an entity tag `name` (starts
    `false`).
  - `nbt name: type [= default]` — per-entity `int`, `float`, `bool`, `string`,
    or `enum` stored in the entity's NBT storage record (3.4).
- **Entity lifetime and record cleanup ([D30](decisions.md#d30-a-kill-of-the-executor-drops-its-record-the-sweep-waits-for-v030-2026-11-01)).**
  Entities die, despawn, and unload in the game outside the program's control;
  there are no general destructors, and a `for` loop body may run on an entity
  killed by an earlier iteration (`requires alive` checks that `@s` still
  exists). However, when the program kills the current executor with a
  whole-statement `kill`, `kill @s`, `kill ${this}`, or `kill ${b}` (where `b`
  is the executor) and the class has `nbt` fields and is not a player class,
  the compiler drops the entity's `nbt` storage record before executing `kill`.
  A `kill` under an `execute` prefix, a filtered `kill @s[...]`, or a bulk
  `kill @e[Boss]` does not drop records; write `for b in @e[Boss] { kill @s }`
  to drop each record. A player's record is never dropped.

### 3.4 Values and locations

Every computation-side variable or field declares where it lives:

| Location | Holds | Comparison & branching | Arithmetic |
|---|---|---|---|
| `score` | `int`, `bool`, `enum` | `execute if score` (cheapest) | Scoreboard operations or inline integer providers |
| `nbt` (storage) | `int`, `float`, `bool`, `string`, `enum` | Value-check predicates (`execute if data` for strings) | Inline number providers via `data modify ... compute` |
| `const` | `int`, `float`, `bool`, `string`, `enum` | Folded at compile time | Folded at compile time |

Rules:

- **Explicit moves.** Because every variable declares its location
  (`score x = ...`, `nbt f = ...`), assigning between a `score` place and an
  `nbt` place is an explicit, visible move. The compiler never chooses or
  migrates variable locations behind the scenes.
- **`int` ([D3](decisions.md#d3-integer-semantics-2026-10-31-accepted-by-default)).**
  32-bit signed two's-complement integer (`-2147483648` to `2147483647`).
  Division `/` and modulo `%` are floor-based (rounding toward $-\infty$,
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
- **`enum` and `match` ([D27](decisions.md#d27-enum-and-match-with-one-lowering-2026-11-01)).**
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
- **`float` ([D16](decisions.md#d16-the-remaining-values-storage-floats-strings-dyn-global-coroutines-names-2026-10-31), [D29](decisions.md#d29-a-debug-build-watches-float-results-that-are-not-finite-2026-11-01)).**
  32-bit IEEE 754 floating-point number; lives only in `nbt` or `const`.
  - Built-in functions: `sqrt`, `sin`, `cos`, `pow(base, exp)`, `floor`,
    `ceil`, `round` (half up), `truncate`, `avg`, `min`, `max`, `abs`.
  - Conversions: `float(i)` converts an `int` to `float` (exact up to
    $2^{24} = 16,777,216$; larger integers round to the nearest representable
    32-bit float, so unbounded counters such as game time should be reduced
    first, e.g. `float(t % 1200)`). `int(f)` converts a `float` to `int` by
    truncating toward zero.
  - In debug builds, every computed `float` expression and `int(f)` conversion
    is watched: a result that is not finite (overflow to $\pm\infty$, division
    by zero, `sqrt` of a negative number) or an `int(f)` outside 32-bit `int`
    range reports the expression to chat and stores `0.0` (or `0`).
- **`string` ([D16](decisions.md#d16-the-remaining-values-storage-floats-strings-dyn-global-coroutines-names-2026-10-31), [D18](decisions.md#d18-fourth-review-the-chain-accounting-watched-arithmetic-dimensions-defaults-proposals-2026-10-31), [D26](decisions.md#d26-a-splice-in-a-text-component-displays-its-value-as-a-component-2026-11-01)).**
  Lives in `nbt` or `const`.
  - Supported operations without `dyn`: string literals, variable copies,
    `len(s)` (character length), `==` and `!=` against a string literal, and
    display inside a text component argument (`tellraw @a "Hello ${s}"`).
  - Splicing a string's raw characters into command syntax requires
    `dyn ${s}` (3.6). Comparing two runtime string variables and string
    concatenation are not supported.
- **Entity `nbt` fields ([D16](decisions.md#d16-the-remaining-values-storage-floats-strings-dyn-global-coroutines-names-2026-10-31), [D18](decisions.md#d18-fourth-review-the-chain-accounting-watched-arithmetic-dimensions-defaults-proposals-2026-10-31)).**
  Global and local `nbt` variables live at static storage paths and cost one
  command per access. An `nbt` field declared on an entity class lives in an
  individual storage record keyed by the entity's runtime ID score, so every
  statement that reads or writes an entity's `nbt` field compiles to a
  statement-level macro call. `seam cost` includes this cost automatically, and
  no `dyn` keyword is needed at the use site: the field declaration
  `nbt name: type` on the class is the explicit opt-in.

### 3.5 Functions, calls and forks

- **Evaluation order.** Function arguments are evaluated left to right. Nested
  calls (`f(1, g(2))`) and self-recursive calls (`hanoi(n - 1, a, c, b)`)
  preserve caller arguments without clobbering.
- **Recursion ([D15](decisions.md#d15-recursion-the-caller-saves-itself-on-the-nbt-stack-2026-10-31)).**
  Synchronous functions may be directly or mutually recursive; callers inside a
  recursive cycle save and restore their live state on an NBT stack. Recursion
  through `dyn` calls and recursion among `async` functions are compile errors.
- **Parameters and return values ([D18](decisions.md#d18-fourth-review-the-chain-accounting-watched-arithmetic-dimensions-defaults-proposals-2026-10-31), [D33](decisions.md#d33-return-result-of-command-is-the-games-return-run-the-migration-page-2026-11-01)).**
  Functions may take parameters and return a value of type `int`, `bool`,
  `enum`, `float`, or `string`. Entities cannot be passed as parameters or
  returned (use context rows instead).
  - `return expr` returns the value of `expr`.
  - `return result of <command>` and `return success of <command>` return the
    integer result or boolean success (`1` or `0`) of a vanilla command. At the
    top level of a function body, `return result of <command>` compiles to a
    single `return run <command>` line.
- **Control flow across blocks and forks ([D17](decisions.md#d17-third-review-corrections-and-two-proposals-2026-10-31), [D18](decisions.md#d18-fourth-review-the-chain-accounting-watched-arithmetic-dimensions-defaults-proposals-2026-10-31)).**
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
  path, tag, or raw message text. An entity cannot be used in a `dyn` splice.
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
  static cost checker and checks that bound at runtime in debug builds.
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
| `assume` | Reports on entry and before each `for` over the query | Same | Same |
| `ensures` and `invariant` on exit | Reports | Not allowed / not checked | Not checked |
| Arithmetic overflow, `/ 0`, or non-finite `float` (3.4) | Reports, stores `0` / `0.0` | Reports, stores `0` / `0.0` | Reports, stores `0` / `0.0` |
| `invariant` after `summon` or `attach` | Reports | Reports | Reports |

`cost <= N` is verified statically at compile time (in both `seam check` and
`seam build`) against the symbolic `chain` cost of the release build (3.9),
substituting `k` for every selector count bounded by an `assume count(q) <= k`
clause on the same function. Any remaining unbounded selector, `while` loop, or
unknown external call (`+ ?`), or a total exceeding `N`, is a compile error.

### 3.8 Multi-tick control flow (flat async)

`async fn` functions may suspend execution across ticks using `await <time>`,
`await until <expr>`, and `await <call>()` ([D6](decisions.md#d6-flat-async-in-version-1-2026-10-31),
[D13](decisions.md#d13-coroutine-clocks-come-from-the-game-time-2026-10-31),
[D16](decisions.md#d16-the-remaining-values-storage-floats-strings-dyn-global-coroutines-names-2026-10-31),
[D18](decisions.md#d18-fourth-review-the-chain-accounting-watched-arithmetic-dimensions-defaults-proposals-2026-10-31)):

- **Signature and context reset.** Only functions whose declared row is
  `{ this: T }` (an entity coroutine) or `{ this: none }` (a global coroutine)
  may be `async`. Because `schedule` drops the caller's execution context,
  resuming after any `await` resets the row to `{ this: T, at: this, in: any }`
  for an entity coroutine and `{ this: none, at: none, in: any }` for a global
  coroutine. When only one branch of an `if` awaits, the row after the `if` is
  the meet of the two branches (3.2).
- **Where `await` may appear.** `await` may appear at the top level of an
  `async fn` body and inside `if`/`else`, `while`, and integer-range `for`
  blocks where `this` is the coroutine's owner. It is a compile error inside
  `for b in q`, `if let`, `match`, `summon`, `attach`, `at this`, `positioned`,
  `in`, or `anchored` blocks.
- **Starting, awaiting, and cancelling.**
  - `start f(args)` or `start b.f(args)` launches an async function as a
    background coroutine and returns immediately.
  - `cancel f()` or `cancel b.f()` stops a running instance immediately.
  - `await f(args)` or `await this.f(args)` (inside an `async fn`) runs another
    async function owned by the same entity (or global) and resumes the caller
    when it finishes. The callee is inlined into the caller's state machine;
    awaiting a coroutine on a different entity (`await b.f()`) or recursive
    `await` chains are compile errors.
- **Locals across `await`.** Only `score` locals (and parameters) may be live
  across an `await`. An `nbt` local variable used after an `await` (or inside a
  loop that awaits) is a compile error.
- **Single instance per owner.** At most one instance of a given coroutine may
  run per entity (or globally for a global coroutine) at a time. Calling
  `start` while an instance is already running is a contract violation in debug
  builds and restarts the coroutine from the beginning in release builds.
- **Entity death, unloading, and `/reload`.**
  - If an entity dies or is discarded while waiting, its coroutine is cancelled
    silently. (A player's scores and tags survive death, so a player coroutine
    continues across respawn.)
  - If an entity's chunk is unloaded (or a player logs out) when its wake tick
    arrives, it is skipped and resumes at the next wake or poll of that
    coroutine after it reloads.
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
  - 1 for the top-level `function` call that starts the chain;
  - 1 for every `execute` modifier on a line (counted once regardless of how
    many entities the prefix forks into, and counted even when an `if`/`unless`
    condition fails);
  - 1 for the command after `run`, per context it executes in;
  - for a `function` call (or `execute if/unless function` of this program),
    1 plus the callee's chain cost, per context;
  - `0` for `return <value>`, and the inner command's cost alone for top-level
    `return result of <command>` (`return run`).
- **`time`:** A weighted relative cost derived from server benchmarks
  ([internals.md](internals.md#5-lowering-cost-weights)) that the compiler uses
  to choose between scoreboard operations and inline providers/predicates.

Chain costs are symbolic in selector cardinalities and loop bounds, e.g.
`cost ns:pulse = 3 + 5*|@e[type=zombie,tag=ns.Boss,distance=..10]|`. Any
modifier that can match multiple entities (`as`, `at`, `positioned as`,
`rotated as`, `facing entity`, and `on passengers`) multiplies the cost of the
rest of its line by that selector's cardinality variable; selectors limited to
at most one entity (`@s`, `@p`, `@n`, `@r`, or `limit = 1`) do not fork and add
no variable.

A call to a `function` in another namespace, a `#tag`, or an unchecked command
block that calls or forks has an unknown chain cost, printed as `+ ?` (e.g.
`6 + ?`). A function whose cost contains `?` cannot declare a `cost <= N`
clause.

### 3.10 Entry points and pack boundaries

- **`load` and `tick`.** All `load { ... }` blocks compile into `<ns>:load`
  (registered in `#minecraft:load`, after compiler runtime initialization), and
  all `tick { ... }` blocks compile into `<ns>:tick` (registered in
  `#minecraft:tick`).
- **Load order.** Minecraft runs `#minecraft:load` entries in data pack order.
  `load` sees another pack initialized only if that pack is ordered before the
  Seam pack in the world; therefore, `load` should not call functions of other
  packs (`tick` and regular functions may).
- **Stable public names.**
  - Free function `fn f()` -> `<ns>:f`
  - Method `fn hit()` on `entity Boss` -> `<ns>:boss/hit` (class name in
    lowercase)
  - Entry points -> `<ns>:tick` and `<ns>:load`
  - Class tag for `entity Boss` -> `<ns>.Boss`
  - Entity `score` and `tag` fields -> the bare field name (`hp`, `enraged`),
    so vanilla commands and external packs share them directly without
    translation.
  - All other generated functions (`.body`, `.k<n>`, `.m<n>`, `.arm<n>`,
    `_rt/`, `_dbg/`), objectives (`<ns>.seam`, `<ns>.id`, `<ns>.co.*`), and
    `$`-prefixed score holders belong to the compiler and may change between
    builds ([internals.md](internals.md#31-naming-and-runtime-layout)).
- **Output directory and `--merge` ([D31](decisions.md#d31-the-output-directory-belongs-to-the-compiler---merge-brings-a-hand-written-pack-2026-11-01)).**
  `seam build <file> -o <out>` owns `<out>/data/<ns>/function/` and clears it
  before writing, warning if any files from a previous build were removed.
  Hand-written data pack files (predicates, loot tables, structures, or
  hand-written functions) are kept in a separate directory and merged at build
  time with `--merge <pack-dir>` (repeatable): tag JSON files (`data/*/tags/**/*.json`)
  have their `values` arrays merged, `pack.mcmeta` in merged directories is
  ignored with a warning, and any other path collision is an error checked
  before modifying `<out>`.

### 3.11 Vanilla commands in source

A statement whose first token is a vanilla command name (and is not followed by
an assignment operator or `(`, `.`, `[`) is a vanilla command
([syntax.md](syntax.md#61-vanilla-commands), [D8](decisions.md#d8-vanilla-commands-are-statements-backticks-are-inline-assembly-2026-10-31),
[D23](decisions.md#d23-row-inference-reads-an-execute-prefix-and-skips-quoted-text-2026-11-01),
[D24](decisions.md#d24-command-arguments-are-read-against-the-embedded-tree-by-shape-and-by-kind-2026-11-01),
[D25](decisions.md#d25-a-vanilla-line-is-taken-apart-its-function-resolved-its-execute-structured-its-row-read-from-the-arguments-2026-11-01)).

- **Command tree validation.** Every vanilla command line is parsed against the
  embedded Java Edition 26.3 command tree:
  - Unknown subcommands, missing arguments, and extra arguments are compile
    errors (with nearest-subcommand suggestions).
  - Checked argument contents: integer and float bounds, ranges, time literals,
    selectors (keys, `limit`, `sort`, `gamemode`, ranges, and single-entity vs
    player-only constraints), resource locations, code-defined `minecraft:`
    registries (`attribute`, `block`, `entity_type`, `item`, `mob_effect`,
    `particle_type`, `point_of_interest_type`), objective names, scoreboard
    operations, and coordinates (`^` cannot be mixed with `~` or absolute
    coordinates).
  - Consumed by shape only: text components, NBT compounds and paths, item
    components, block states, loot tables, dimensions, teams, and data-driven
    registries (enchantments, biomes, damage types, etc.), as well as IDs in
    non-`minecraft` namespaces and `#tags`.
- **Context row inference.** The compiler walks the parsed command and its
  `execute` subcommands from left to right:
  - `@s` requires `this`.
  - Relative (`~`) or local (`^`) coordinates, `@p`, `@n`, and distance-based
    selector keys (`distance`, `dx`, `dy`, `dz`, `sort=nearest`,
    `sort=furthest`) require `at`.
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
- **Function resolution.** A `function <ns>:<path>` argument (including inside
  `execute if/unless function` or ` execute run function`) in the program's own
  namespace must name a declared function or method (`<ns>:<class>/<method>`),
  and its required context row must be satisfied at that point by the enclosing
  function's row plus the line's `execute` prefix. (`schedule function` and
  `debug function` run from the server with an empty context, so they cannot
  target a function with a non-empty row.) Calls to functions in the program's
  namespace are included in the call graph and cost calculation. Functions in
  other namespaces and `#tags` pass through with unknown cost (`+ ?`).
- **Splices (`${...}`, [D17](decisions.md#d17-third-review-corrections-and-two-proposals-2026-10-31), [D18](decisions.md#d18-fourth-review-the-chain-accounting-watched-arithmetic-dimensions-defaults-proposals-2026-10-31)).**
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
  | `dyn ${expr}` | Macro placeholder `$(a<i>)` (3.6) |

- **Text component splices ([D26](decisions.md#d26-a-splice-in-a-text-component-displays-its-value-as-a-component-2026-11-01)).**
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
  - Inside quoted strings of non-component arguments (such as `say "HP: ${hp}"`),
    splicing a runtime `score` or `nbt` place is a compile error unless marked
    `dyn ${hp}`, because the game would print the literal holder name `@s hp`.
- **Unchecked commands ([syntax.md](syntax.md#62-unchecked-commands)).**
  Single-line backticks (`` `...` ``) and triple-backtick blocks (` ``` ... ``` `)
  are inline assembly: emitted verbatim with a cost of 1 per line and no
  parsing, row inference, or splice expansion.
- **Boundary of guarantees.** A checked vanilla command is guaranteed to parse
  against the 26.3 command tree, satisfy its inferred context row, resolve
  same-namespace function calls, and count accurately toward `chain` cost. It
  is not prevented from mutating class tags (`tag @s remove ...`), resetting
  compiler-managed scores, or invoking a method under an unchecked raw
  `execute as <selector>`.
