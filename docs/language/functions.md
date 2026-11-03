# Functions and Context Rows

A function declares its parameters, its return type, an optional call guard,
its context requirement row (`as`, `at`, `in`) and its clauses, and is called
as a statement or as a value. This page covers the signature, the context
rows that every function and block carries, calls and forks, recursion, and
`extern fn` declarations of functions in other data packs. Clauses
(`requires`, `ensures`, `assume`, `cost`) are [Contracts and Cost](contracts.md);
`async fn`, `await` and `poll every` are [Coroutines](coroutines.md); the
statements of a body are [Statements and Expressions](statements.md).

```seam
fn pulse() at
    assume count(@e[Boss, distance <= 10]) <= 8
    cost <= 150
{
    for b in @e[Boss, distance <= 10] { b.hit(5) }
}

extern fn #mylib:hooks() cost <= 18
extern fn other:compute() -> int
```

## Signature

```ebnf
[ async ] fn name ( [ param, ... ] ) [ -> type ] [ when expr ] [ row ] { clause | poll every TIME } block
extern fn FUNCTION_ID ( ) [ -> "int" ] [ row ] [ "cost" "<=" INT ]
```

| Part | Form | Meaning |
|---|---|---|
| Parameters | `name: type`, with `type` one of `int`, `bool`, an `enum`, `float`, `string` | Values passed by the caller. Entities are not parameters: they reach a function through its context row. |
| Return type | `-> type` | The value of `return expr`, `return result of <command>` or `return success of <command>`. |
| Call guard | `when <expr>` | A test of `this`'s `score` and `tag` fields that a selector can write; when it fails the body does not run ([below](#call-guards-when)). |
| Context row | `[as <Class>] [at [this]] [in <dimension>]`, in this order | What the caller must provide ([below](#context-rows)). |
| Clauses | `requires`, `ensures`, `assume`, `cost <= N`, in any order; `poll every <time>` among them on an entity coroutine | Contracts and budgets ([Contracts and Cost](contracts.md)); polling ([Coroutines](coroutines.md)). |

A method is a function declared inside `entity Name { ... }`; its executor
is `this: Name`, written without `as`, and its fields and sibling methods are
reached bare (`hp`, `burst()`) or through `this` (`this.hp`, `this.burst()`).
A method or an entity coroutine that uses `~`, `^` or a position-dependent
command around its own entity declares `at this`; a bare `at` on a method
compiles with a warning.

## Context rows

Every function and block has a context row with three slots. A row is a
requirement: it says what the caller provides, and a function never changes
its caller's row.

| Slot | States | Required by | Provided by |
|---|---|---|---|
| `this` (`as`) | `none`, or an entity class `T` | `this`, field access, method calls, `@s`, commands whose omitted target is the executor | `for b in <query>`, `if let b = <relation>`, `summon` and `attach` blocks, the `entity` block (implicit), `on` handlers |
| `at` | `none`, `some`, `this` | `~` and `^` coordinates, `@p`, `@n`, selectors with `distance`, `dx`/`dy`/`dz` (unless `x`, `y` and `z` are all present), `sort=nearest` or `sort=furthest`, `summon`, and position-dependent commands ([Vanilla Commands](commands.md)) | `at this`, `positioned`, `for b in q at b`, `if let b = r at b`, `summon` blocks, `on` handlers |
| `in` | a dimension id, or `any` | calling a function that requires a dimension | `in <dimension>` blocks |

`at this` means the position is the current executor's own position and
rotation, taken when the block was entered, as after `execute at @s`. `at`
(`some`) means a position exists that need not be the executor's: entering
`for b in @e[Boss] { ... }` without `at b` changes the executor but not the
position, so an outer `at this` weakens to `some`. `anchored eyes { }` and
`anchored feet { }` change the anchor of `^` coordinates and leave the row
unchanged.

### How constructs change the row

| Construct | `this` | `at` | `in` |
|---|---|---|---|
| `for b in q { }`, `if let b = r { }` | `b` | `this` weakens to `some`; `some` and `none` stay | unchanged |
| `for b in q at b { }`, `if let b = r at b { }` | `b` | `this` | kept when `q` is a selector with `distance`, `dx`/`dy`/`dz` or `x`/`y`/`z`; otherwise reset to `any` |
| `at this { }` | unchanged | `this` | reset to `any`, unless `at` was already `this` |
| `positioned x y z { }` | unchanged | `some` | unchanged |
| `in d { }` | unchanged | unchanged | `d` |
| `summon T { }` | `T` | `this` | unchanged |
| `attach T { }` | `T` | unchanged | unchanged |
| after `await` | the coroutine's owner | `this` (`none` if global) | `any` |
| after `if`/`else` or `match` | unchanged | the weaker branch | kept only when all branches agree |

A selector with `distance`, `dx`/`dy`/`dz` or `x`/`y`/`z` matches only
entities in the current dimension, so `at b` over such a selector keeps a
known `in`; an unbounded selector, a relation or a spliced query resets `in`
to `any`.

### Fixed origins

A selector that gives all three of `x`, `y` and `z`
(`@a[x = 0, y = 64, z = 0, dx = 32, dy = 16, dz = 32]`,
`@e[Boss, x = 0, y = 80, z = 0, distance <= 24]`) measures from that origin
and needs no `at`. It still searches the current dimension. `tick`, `load`,
`every` and scheduled bodies run in the dimension of the world spawn, the
Overworld unless the spawn was moved, so a box elsewhere goes inside an `in`
block:

```seam
in minecraft:the_nether {
    for p in @a[x = 0, y = 64, z = 0, dx = 32, dy = 16, dz = 32] { ... }
}
```

### A moved executor

The game's execution position is a value taken by `execute at`, not a live
reference to the executor: after `tp @s ~ ~5 ~`, `~` still measures from
where the block was entered. Under `at this`, a command that moves `@s` (`tp`
or `teleport` with `@s` or no target, `ride @s mount`, `spreadplayers` on
`@s`) makes the position stale, and the first later statement that uses it
gets a warning:

```text
warning: `@s` was moved by `tp`, so the position is no longer the executor's
help: wrap the statements after the `tp` in `at this { ... }`
```

`at this { ... }` after the move takes the new position. To keep the old one
on purpose, pin it: `positioned ~ ~ ~ { tp @s ~ ~5 ~; particle ... ~ ~ ~ }`,
whose row is `at` (`some`).

### Diagnostics

A row error points at the call, naming the callee's declared row, or at the
construct inside a body that raised a requirement nothing provides:

```text
error: `pulse` requires a position, but `tick` has none
  note: `pulse` declares `at` in its signature
  help: give it one: `for p in @a at p { pulse() }`, `at this { ... }` or `positioned ... { ... }`
```

## Calls and forks

A call `f(args)`, `hit(5)`, `b.hit(5)` runs the function for the current
executor (or for `b`, under `execute as`). `for b in q { ... }` forks over
every entity of `q`; a fork whose body is one call or one `if` is tested in
the fork's selector ([below](#rules), fork guards), so entities that fail the
test cost no chain at all.

### Call guards (`when`)

```seam
entity Grunt : minecraft:zombie {
    score hp: int = 20
    tag   stunned

    fn attack() when hp > 0 && !stunned at this cost <= 12 { ... }
}
fn rally() when hp <= 5 as Grunt { ... }
```

A guard is what a selector can test of `this`: a `score` field compared with
a constant (`==`, `<`, `<=`, `>`, `>=`), a `bool` score field, a `tag` field,
`!` on a tag field, joined by `&&`. When it fails, the body is skipped and
the call yields `0` (`false`, the first enum variant). A guard is part of the
program in every build, unlike `requires`, which reports a violation in
`--debug` builds only. Over a fork, `for b in q { b.attack() }` becomes one
selector:

```mcfunction
execute as @e[type=zombie,tag=ns.Grunt,tag=!stunned,scores={hp=1..}] run function ns:grunt/attack
```

## Recursion

Synchronous functions may call themselves directly or through others; a
function in a recursive cycle keeps its live state on the program's NBT
stack around each call in the cycle. Recursion through `dyn` calls and among
`async` functions is an error.

## External functions

```seam
extern fn #mylib:hooks() cost <= 18
extern fn old_pack:boss/death_effects() as Boss at this cost <= 12
extern fn other:compute() -> int cost <= 5

score lib_in: int in "$in mylib.io"

fn boss_died() as Boss at this cost <= 35 {
    lib_in = 21
    #mylib:hooks()
    old_pack:boss/death_effects()
    score r = other:compute() + 1
}
```

An `extern fn` names a function or a function tag of another data pack
(a library, or a `--merge` pack) with the row and the chain cost its author
asserts. It takes no parameters and has no body; values cross through globals
bound with `in "<holder> <objective>"` ([Values and Locations](values.md)).
The call `ns:path()` or `#ns:path()` is checked against the declared row like
any call and counts `1 + N` toward the chain when the declaration has
`cost <= N`. A vanilla `function ns:path` line still runs the function,
unchecked and at an unknown cost; the compiler points at the declaration and
suggests the call. Entry points that take macro arguments
(`function #bs.raycast:run {with:{max_distance:10}}`) are called with the
vanilla line ([Migrating a Data Pack](../migration.md#_4-calling-external-mcfunction-files-and-libraries-from-seam)).

## Rules

1. **Signature.** A function is `[async] fn name(params) [-> type] [when expr] [row] clauses block`, the row written in the order `as`, `at`, `in`. A parameter has type `int`, `bool`, an `enum`, `float` or `string`; an entity is neither a parameter nor a return value. A function returns `int`, `bool`, an `enum`, `float` or `string` through `return expr`, `return result of <command>` or `return success of <command>` (`1` or `0`). At the top level of a body, `return result of <command>` emits the single line `return run <command>`.
2. **Methods.** A function inside `entity T { ... }` has the row `this: T` and does not write `as`. A method or entity coroutine that uses the position around its own entity declares `at this`; a bare `at` on a method is accepted with a warning.
3. **Rows are requirements.** A function never changes the row of its caller. Blocks are the only constructs that provide context across statements; an `execute` prefix of a vanilla line provides context to the rest of that line only ([Vanilla Commands](commands.md#rules): context inference).
4. **Call compatibility.** A call type-checks when the caller's current row satisfies the callee's declared row: `this` by class subtyping (`Elite <: Boss <: Entity`); `at` by the order `this >= some >= none`; `in` by equality, any known dimension satisfying `any`.
5. **`at: this` and `at: some`.** `at: this` is the current executor's own position and rotation, taken when the providing block was entered. A binding that changes the executor without moving the position (`for b in q { }`, `if let b = r { }`) weakens `this` to `some`. A function that declares `at this` is callable only where `at` is `this`.
6. **Transitions.** Each construct updates the row as the table under [How constructs change the row](#how-constructs-change-the-row) says. `at b` over a selector with `distance`, `dx`/`dy`/`dz` or `x`/`y`/`z` keeps a known `in`; over an unbounded selector, a relation or a spliced query it resets `in` to `any`. After an `if`/`else` or a `match`, `at` is the weaker of the branches and `in` is kept only when every branch agrees.
7. **Fixed origins.** A selector that names all of `x`, `y` and `z` requires no `at`. It matches in the current execution dimension; `tick`, `load`, `every` and scheduled bodies run in the dimension of the world spawn, so a selector for another dimension stands inside `in <dimension> { ... }`.
8. **Stale position.** Under `at: this`, a vanilla command that moves `@s` (`tp` or `teleport` with `@s` or no target, `ride @s mount`, `spreadplayers` on `@s`, unless an `execute as` prefix made `@s` another entity) marks the position stale for the rest of the block and of the enclosing blocks of the same executor. The first later statement that uses the position (`~`, `^`, `@p`, `distance`, a call that requires `at`) is a warning. Entering `at this { }`, `positioned`, `for b in q at b`, `if let b = r at b`, `summon { }`, or resuming after an `await` takes a fresh position.
9. **Defaults.** A free function without a row has `{ this: none, at: none, in: any }`. `tick`, `load` and `every <time>` have that row and cannot declare one. `on` handlers have `{ this: <Class>, at: this, in: any }` ([Events and Periodic Entries](events.md)). The rows of blocks are inferred.
10. **Diagnostics.** A row error points at the call site, naming the callee's declared row, or at the construct in a body that raised the requirement.
11. **Evaluation order.** Arguments are evaluated left to right. Nested calls (`f(1, g(2))`) and self-recursive calls (`hanoi(n - 1, a, c, b)`) leave the caller's arguments intact.
12. **Recursion.** Synchronous functions may be directly or mutually recursive. Recursion through `dyn` calls and recursion among `async` functions are errors. A recursive call that the game cuts short at `max_command_sequence_length` leaves its frames on the program's stack and its result stale until the next `load`, which clears the stack; later calls still work. Running `load` (`/reload` among them) from inside a recursive call is undefined.
13. **Guards.** A `when <expr>` guard is allowed on a synchronous method or `as <Class>` function that returns nothing, `int`, `bool` or an enum. `<expr>` is `&&` over: a `score` field of `this` (`hp`, `this.hp`) compared with a constant by `==`, `<`, `<=`, `>` or `>=`; a `bool` score field; a `tag` field; `!` on a `tag` field. Tests of one field intersect. `!` on a score test, `!=`, `||`, `nbt` fields, parameters, globals and calls are errors, and so is a guard no entity can pass. A score that was never set fails every test.
14. **A failed guard.** When the guard fails, the body does not run and the call yields `0`, `false`, or the first enum variant. The test is the function's first line, so a vanilla `function` call from another pack meets it too; a call whose result is not used tests it at the call as well, so that a failing entity does not enter the function.
15. **Fork guards.** A fork (`execute as <selector> run <one command>`) tests every selected entity against the command's leading conditions before the command runs for any of them. The compiler moves the tests a selector can write (`scores=`, `tag=`, `tag=!` of the forked entity) into the fork's selector: for `for b in q { b.f(...) }` over a `when` function with constant arguments, for `for b in q { if <cond> { ... } }` without `else` (the sides of an `&&` a selector can write move, the rest stays), and for `attach`. A selector with `limit` or `sort` keeps the tests outside. A body that changes the tested field of another selected entity does not change whether that entity runs; a fork body of two or more statements tests each entity just before its turn.
16. **`extern fn`.** `extern fn [#]ns:path() [-> int] [row] [cost <= N]` declares a function (or, with `#`, a function tag) of another data pack: the id is `namespace:path` in lower case without spaces, in a namespace other than the program's (a function of the program is a `fn`), declared once. It has no parameters, no body and no clause besides its row and `cost <= N`; the return type is `int` or nothing.
17. **Calling an `extern fn`.** The call is `ns:path()` or `#ns:path()`, as a statement or, with `-> int`, as a value. It is checked against the declared row by rule 4, and an error names the declaration as well as the call. A value is `0` when the function does not `return`. The destination of `x = ns:f()` (a field, a global, a local) is read before the call and written after it, as the right side of any assignment: `acc = 1 + ns:f()`, `acc = ns:f() * ns:f()` and `acc = 1 + f()` compute their right side before writing `acc`, and the same holds for `x = result of <command>` when the command calls a function.
18. **An `extern fn` is synchronous.** `start`, `cancel` and `await` of one are errors; a `schedule` inside the other pack's function is invisible to the program's coroutines.
19. **Declared cost.** With `cost <= N` a call counts `1 + N` toward the chain and `seam cost` marks it `(declared: <id>)`; without it the call's cost is unknown (`+ ?`) and no function that reaches it can carry `cost <= M`. No build measures the bound; a wrong bound is a wrong budget at run time.
20. **Vanilla `function` lines.** A vanilla `function <id>` line keeps its meaning whether or not `<id>` is declared: it passes through unchecked, at an unknown cost. When the statement is `function <id>` alone and `<id>` is a declared `extern fn`, the compiler warns and suggests `<id>()`. No other line warns: under an `execute` prefix, as a condition (`execute if function`), in `result of`, with macro arguments (`{...}`, `with ...`) or detached (`schedule function`), `<id>()` would mean something else.
21. **Same-namespace `function` lines.** A `function <ns>:<path>` argument in the program's own namespace (inside `execute if/unless function` and `execute run function` included) names a declared function or method (`<ns>:<class>/<method>`), and its row is satisfied by the enclosing row plus the line's `execute` prefix. `schedule function` and `debug function` run from the server with an empty row, so they cannot name a function with a non-empty one.
22. **Reading a function id.** In an `extern fn` and in a call, the id runs up to `(` as one run of characters without spaces. A `/` or `..` before the `:` is an operator (`a/ns:f()` divides, `0..ns:f()` is a range); a `-` is not, so `a-ns:f()` reads the id `a-ns:f` and a subtraction is written `a - ns:f()` ([Lexical Structure](lexical.md)).
