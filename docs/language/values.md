# Values and Locations

Every scalar in a Seam program declares where it lives: in a scoreboard
(`score`), in command storage (`nbt`), in the compiler (`const`), or, for a
`bool` on an entity, as a tag (`tag`). This page covers the locations, the
types `int`, `bool`, `float`, `string` and `enum`, global variables and
constants, compile-time evaluation (`const`, `const for`, `const if`), and
the price of NBT in code that runs every tick. Entity fields are declared on
[Entities](entities.md); the statements that read and write values are on
[Statements and Expressions](statements.md).

## Locations

| Location | Holds | Comparison and branching | Arithmetic |
|---|---|---|---|
| `score` | `int`, `bool`, `enum` | `execute if score` (cheapest) | Scoreboard operations or inline integer providers |
| `nbt` (storage) | `int`, `float`, `bool`, `string`, `enum` | Value-check predicates (`execute if data` for strings) | Inline number providers via `data modify ... compute` |
| `const` | `int`, `float`, `bool`, `string`, `enum` | Folded at compile time | Folded at compile time |
| `tag` (entity fields only) | `bool` | `execute if entity @s[tag=...]` | None |

Because every variable names its location (`score x = ...`, `nbt f = ...`),
an assignment between a `score` place and an `nbt` place is a visible move.
There is no location-untyped `let x = 5`: `let` binds entities, never
numbers or strings ([Entities](entities.md)).

## Types

| Type | Values | Allowed locations | Notes |
|---|---|---|---|
| `int` | 32-bit signed integer (`i32`) | `score`, `nbt`, `const` | Floor division `/` and `%`. Overflow and `/ 0` are watched in `--debug` builds. |
| `bool` | `true`, `false` | `score`, `nbt`, `const`, `tag` (entity fields) | Represented as `1` and `0` in scoreboards and NBT. |
| `float` | 32-bit IEEE 754 float (`f32`) | `nbt`, `const` | Computed by the game's float providers, or folded at compile time for `const` to the same value. Non-finite results (`Infinity`, `NaN`) are watched in `--debug` builds and are compile errors in a constant. |
| `string` | UTF-8 text | `nbt`, `const` | Supports literals, variable copies, `len(s)`, `==` / `!=` against literals, `tellraw` display `${s}`, and `dyn ${s}`. |
| `<Enum>` | Named variants backed by `int` | `score`, `nbt`, `const` | Supports `=`, `==`, `!=`, `match`, selector `field == Variant`, and `int(e)`. No arithmetic or `<`/`>` ordering. |
| `<Class>` | Single entity (`this` / `@s`) | Execution context only | Cannot be stored in a data variable; captured across forks via `let me = this`. |
| `<Class>?` | Zero or one entity | Bound via `if let` | Produced by relations (`this.attacker`), `@p`, `@n`, `@r`, `@s[...]`, and `limit = 1` selectors. |
| `Query<<Class>>` | Zero or more entities (lazy) | Bound via `for` | Re-evaluated against the world at each use. |

The three entity types are described on [Entities](entities.md) and
[Selectors](selectors.md).

## Globals and constants

```seam
score kills: int = 0
score lib_in: int in "$in mylib.io"
score lib_calls: int in "mylib.calls"
nbt   last_winner: string = "none"
const BASE_DAMAGE: int = 5

enum Phase {
    Idle,
    Charge = 5,
    Laser,
    Exhausted,
}
```

- **Global variables (`score` / `nbt`)** are declared at the top level. A
  `score` global lives in holder `#<name>` of the objective `<ns>.seam`
  unless `in "..."` binds it to a physical name: `in "<holder> <obj>"`
  names both, `in "<obj>"` keeps holder `#<name>` in `<obj>`. An `nbt`
  global lives in storage `<ns>:seam` at `g.<name>` and takes no `in`.
  Initializers run in `<ns>:load`; a global without one is set to its zero
  default only when it is unset, so its value survives `/reload`.
- **Constants (`const`)** are evaluated at compile time, `float` arithmetic
  and the math built-ins included, to the value the game's providers compute.
  The type annotation `: <type>` is optional and inferred from the
  initializer.
- **Enumerations (`enum`)** are backed by `int`. The first variant is `0`
  and each following one is the previous plus `1`, unless written
  `= <int>` (which may be negative): `enum Phase { Idle, Charge = 5, Laser }`
  gives `Idle = 0`, `Charge = 5`, `Laser = 6`. Outside `match` patterns and
  selector comparisons, a variant is written qualified (`Phase.Idle`).

## Compile-time evaluation

A constant position is a `const` initializer, a `const for` bound, a
`const if` condition, a `${...}` splice of constants, a selector argument,
or a field default. Expressions there fold at compile time; an expression
elsewhere, such as `score x = int(2.5 * 2.0)`, runs in the game unless it is
arithmetic on `int` constants.

`const for` unrolls a loop at compile time, with the loop variable a
constant in each copy:

```seam
const for i in 0..4 {
    for p in @a[x = ZONE_X + i * 16, y = 64, z = 0, dx = 15, dy = 10, dz = 15] {
        tellraw @s "You are in zone ${i}"
    }
}
```

`const if` keeps one branch:

```seam
const if DEBUG_SPAWNS {
    say spawning wave
}
```

## Entity `nbt` fields and the price of NBT

A global or local `nbt` variable lives at a fixed storage path and costs one
command per access. An `nbt` field of an entity class lives in that entity's
record `<ns>:seam/e/<id>`, reached through a macro function on each
statement that touches it.

The chain cost of [Contracts and Cost](contracts.md) counts commands, not
time, and NBT is where the two part: the game serializes a whole entity for
every read or write of its NBT. Taking a score as the unit, a mob's NBT read
or write costs 10 to 15 scores; a player's NBT test costs about 30 scores,
plus one per unlocked recipe (over a thousand with every recipe unlocked); a
statement on an `nbt` field costs about 6 scores while its macro's argument
set is among the 8 cached, and about 18 once more than 8 entities pass
through it in a tick. The weights are in
[Compiler Internals 5](../internals.md#_5-lowering-cost-weights). The
compiler puts a price tag on these accesses where they run every tick
(rules 32 to 38).

## Rules

### Locations

1. **Declared locations.** Every variable, field and constant declares its
   location: `score` holds `int`, `bool` and `enum`; `nbt` holds `int`,
   `float`, `bool`, `string` and `enum`; `const` holds any of these; a `tag`
   field holds a `bool`. An entity (`<Class>`, `<Class>?`, `Query<T>`) is
   not a value and has no location.
2. **Moves.** An assignment between a `score` place and an `nbt` place of
   the same type is a move and is allowed; the value is converted to the
   destination's representation.

### Globals and physical names

3. **Default names.** A `score` global `x` is the score `#x` of the
   objective `<ns>.seam`. An `nbt` global `x` is the path `g.x` of the
   storage `<ns>:seam`.
4. **Bound globals.** `score x: T in "<holder> <objective>"` makes `x` that
   score; `in "<objective>"` makes it the score `#x` of `<objective>`. The
   holder is one score holder, not a selector and not `*`, without `"` or
   `\`. The objective follows the rules of a bound field
   ([Entities](entities.md#rules): physical names). Two globals cannot bind
   the same holder and objective. An `nbt` global takes no `in`.
5. **Initialization.** `<ns>:load` runs every global's initializer. A global
   without one is set to its zero default (`0`, `0.0`, `false`, `""`, the
   first variant) only when it is unset, a bound global as any other.

### `int`

6. **Range and division.** `int` is a 32-bit signed two's-complement integer
   (`-2147483648` to `2147483647`). `/` and `%` are floor operations: the
   quotient rounds toward `−∞` and the remainder has the sign of the
   divisor.
7. **Overflow and division by zero** are contract violations. In a `--debug`
   build every arithmetic operation is watched: a violation reports the
   expression to chat, stores `0`, and execution continues. In a release
   build the result of a violation is unspecified.
8. **Wrapping arithmetic.** `wrapping_add(a, b)`, `wrapping_sub(a, b)` and
   `wrapping_mul(a, b)` wrap in two's complement in every build and are never
   violations.

### `enum`

9. **Declaration.** An `enum` names variants backed by distinct `int`
   values: the first is `0` and each next one is the previous plus `1`
   unless given `= <int>`, which may be negative. Two variants with one value
   are an error.
10. **Operations.** An enum value supports assignment, `==` and `!=` with a
    variant or a value of the same enum, `match`
    ([Statements and Expressions](statements.md#rules): `match`), the
    selector comparison `field == Variant`, and `int(e)`. Arithmetic,
    ordering (`<`, `<=`, `>`, `>=`) and conversion from `int` are errors.
11. **Qualification.** Outside a `match` pattern and a selector comparison,
    a variant is written `Enum.Variant`.
12. **Default.** An enum variable or field without an initializer starts at
    its first variant.

### `float`

13. **Representation.** `float` is a 32-bit IEEE 754 number and lives only
    in `nbt` or `const`. Every operation computes in `f32`.
14. **Built-ins.** `sqrt`, `sin`, `cos`, `pow(base, exp)`, `floor`, `ceil`,
    `round`, `truncate`, `avg`, `min`, `max` and `abs` compute what the
    game's provider of the same name computes. `sin` and `cos` take radians
    and read the game's table of 65536 sines of one turn: the result is
    within `1e-4` of the exact value while `|x|` is below about `8.8e14`, and
    unrelated to it beyond, where the table's index saturates. `round` is
    half up, toward `+∞` (`round(-2.5)` is `-2.0`, `round(2.5)` is `3.0`);
    `round` and `ceil` saturate at the `int` range. `pow(0.0, 0.0)` is not
    finite.
15. **Division and remainder.** `/` and `%` on `float` are the `f32`
    operations; `%` truncates, so the result has the sign of the dividend
    (`-7.5 % 2.0` is `-1.5`).
16. **Conversions.** `float(i)` converts an `int` to the nearest `float`,
    exact up to `2²⁴ = 16777216`. `int(f)` converts a `float` to `int` by
    truncating toward zero.
17. **Watches.** In a `--debug` build every computed `float` expression and
    every `int(f)` is watched: a result that is not finite (overflow to
    `±∞`, division by zero, `sqrt` of a negative number) or an `int(f)`
    outside the `int` range reports the expression to chat and stores `0.0`
    (or `0`). In a release build such a result is unspecified.

### `string`

18. **Representation.** `string` is UTF-8 text and lives only in `nbt` or
    `const`.
19. **Operations.** Without `dyn`, a string supports a literal, a copy
    between variables, `len(s)` (the character length), `==` and `!=`
    against a string literal, and display inside a text component argument
    (`tellraw @a "Hello ${s}"`). Splicing a string's characters into command
    syntax requires `dyn ${s}` ([Vanilla Commands](commands.md#rules):
    `dyn`). Comparing two run-time strings and concatenation are not
    supported.

### Constants and folding

20. **Reading order.** A `const` initializer, global or local, may read
    `const` declarations from any file of the program, declared before or
    after it. A constant that reads itself through others is an error.
21. **Names.** A global constant and a field of any class may not share a
    name.
22. **What folds.** A constant position folds `int` arithmetic (32-bit,
    floor `/` and `%`), `float` arithmetic in `f32` (each operand and each
    result rounded to `f32`), comparisons, `==` and `!=` of strings, `&&`,
    `||`, `!`, `float(i)`, `int(f)` and the built-ins of rule 14, to the
    value the game's providers compute at run time.
23. **Errors in a constant.** An overflow, a division by zero, a `float`
    that is not finite (a literal beyond the `f32` range included) and an
    `int(f)` outside the `int` range are compile errors in a constant
    position.
24. **Where folding applies.** Every constant position folds: `const`
    initializers, `const for` bounds, `const if` conditions, `${...}`
    splices of constants, selector arguments and field defaults. Inside a
    copy of a `const for` body, any expression of constants folds, and one
    that has no value in that copy is an error of the copy, whatever
    position it stands in. An expression elsewhere runs in the game unless
    it is arithmetic on `int` constants.

### `const for`

25. **Unrolling.** `const for i in start..end { ... }` takes constant `int`
    bounds and places one copy of its body inline for each `i` in
    `start..end` (half-open), where `i` is a `const int` that folds in
    expressions, local `const` declarations, selector arguments
    (`@a[x = X0 + i * 16]`, `limit = i`) and `${...}` splices.
26. **Splices of floats.** A `float` spliced from a copy prints the shortest
    digits that read back as the same `f32`, never with an exponent.
27. **Function ids.** A `function` id cannot hold `i` (`function ns:f${i}`
    is an error).
28. **Limit.** At most 4096 copies of a body, counting the copies the loops
    around it make, as they are made: `const for i in 0..91 { const for j in
    0..i { } }` makes 4095. The copies count as written in the chain cost
    ([Contracts and Cost](contracts.md#rules): chain), so `cost <= N` sees
    them.
29. **Checking.** The body is type-checked once, with `i` a constant whose
    value is not known, so a diagnostic in it is reported once. An error
    that depends on `i`, such as a division by zero in one copy or a vanilla
    line that one copy's constants make invalid (in a statement, `result of`
    or `success of`), is reported when that copy is lowered, once, with a
    note naming the copy (`in the copy where i = 3`); the rest of that copy
    is not lowered.
30. **Forbidden inside.** `await` is not allowed in a `const for` or a
    `const if`. `break` and `continue` whose innermost loop is a `const for`
    are errors. `return` is allowed.

### `const if`

31. **Selection.** `const if <expr> { ... } else if <expr> { ... } else
    { ... }` takes constant `bool` conditions; `const` covers the whole
    chain. When the condition folds where the statement stands, only the
    selected branch is type-checked and lowered, so the other may name what
    does not exist. When it reads the variable of an enclosing `const for`,
    both branches are type-checked, and each copy lowers the branch its value
    selects. A `const if` whose selected branch returns counts as a path
    that ends in `return`.

### NBT in per-tick code

32. **Per-tick code** is a `tick` block, an `every` block of a period under
    `20t`, the condition of an `await until`, an `on change` handler, an
    `on Player.stat` handler, an action handler on a trigger the game tests
    on every tick of a player (`minecraft:tick`, `location`, `using_item`,
    `enter_block`, `slide_down_block`, `levitation`,
    `ride_entity_in_lava`), and every function they call, directly, through
    `await f()`, or through a `function` line of a vanilla command
    (`schedule function` included). The other action handlers, `death`,
    `join`, `leave`, `on trigger` and `load` run once per occurrence and
    are not per-tick code.
33. **A coroutine's first segment.** `start f()` runs the first segment of
    `f` in the caller's chain, so that segment is per-tick code when the
    `start` is: every statement the coroutine can reach without waiting. A
    statement ends the segment when no path through it reaches the next
    statement without a wait: an `await` of a time or a condition, a
    `return`, an `if` with an `else` or a `match` with a `_` arm each of
    whose branches waits or returns (a `match` without `_` may be given a
    value no arm takes), a `for` over constant bounds that runs at least
    once or a `while true` without `break` whose body always waits, and an
    `await f()` of a coroutine that waits on every path (its `return`
    continues the caller in the same chain). A loop that may run no time, or
    an `if` without an `else`, does not end it. An `await f()`, and a
    `function` line naming a coroutine, run `f`'s first segment the same
    way. The later segments run in chains of their own and are not priced.
34. **An access of NBT** is a selector with `nbt = ...` (of the language or
    of a vanilla line), the entity target of `data get|merge|modify|remove
    entity`, of `data modify ... from entity`, of `execute if|unless data
    entity`, of `execute store result|success entity` and of `function <id>
    with entity`, and a read or write of an `nbt` field. A selector keeps
    its price when a `${...}` splice stands inside its `nbt=` value, and a
    constant spliced into a selector is read as written. The selectors of a
    message (`say @a[nbt=...]`, at every `@`) and of a text component
    argument (`{"selector": "@a[nbt=...]"}`) are accesses, and so are those
    of NBT loaded into a block or an entity (a sign's `messages`, a text
    display's `text`), including one under a key the game does not resolve,
    such as an entity's `CustomName`; NBT kept in storage or passed to a
    macro function is not. Whose NBT it is comes from the selector (`@a`,
    `@p`, `@r` or `type=player` are players; another `type` or class is
    not), from the executor's class for `@s`, and from the `execute as`
    selector that `@s` stands for after one; the entity of an
    `execute summon` is never a player.
35. **A player's NBT in per-tick code is an error**, with the help to keep
    the value in a `score` or `tag` field or to test items with
    `execute if items`. Reached only from an `every` of `20t` or more, it is
    a warning instead.
36. **Another entity's NBT and an `nbt` field in per-tick code are
    warnings**, and so are they where an `every` of `20t` or more reaches
    them, with the note ``this runs periodically: `every 1s` → ...``. An
    entity that may be a player (`@e` with no `type`, the root `Entity`
    class, the executor after `execute on`) gets the warning, with a note
    that a player would cost more. A name bound by `for p in @e[type =
    player]` is of the root `Entity` class, so its NBT gets this warning and
    not the error. The accesses of one `nbt` field in one function make one
    warning.
37. **Diagnostics name the path.** Each price tag names how the access comes
    to run every tick, as in ``this runs every tick: `tick` → `update` →
    `Bird.fly` ``. An unchecked line ([Vanilla Commands](commands.md#rules):
    unchecked commands) is not read and has no price tag. A `let` of a
    selector with `nbt = ...` is priced where it is written, whether or not
    the query is used. Not detected: later coroutine segments that run every
    tick because their loop awaits `1t`, a function that reschedules itself
    every tick with `schedule function`, NBT that a text component reads
    through its `nbt` key, and a selector in a single-quoted SNBT string of
    a text component (`{"nbt": ..., "entity": ...}`).
38. **No `nbt` field in a selector.** An `nbt` field cannot be tested in a
    selector (`@e[Mage, mana > 1]` is an error): it lives in the entity's
    record, not in a score.
