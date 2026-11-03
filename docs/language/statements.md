# Statements and Expressions

This page lists every statement form, the operators and their precedence,
and the built-in functions, and states how expressions are evaluated. The
statements that bind entities (`for`, `if let`, `summon`, `attach`) are
explained on [Entities](entities.md), the coroutine statements on
[Coroutines](coroutines.md), and vanilla command statements on
[Vanilla Commands](commands.md).

## Statements

| Category | Syntax | Description |
|---|---|---|
| **Data local** | `score x: int = expr`<br>`score x = expr`<br>`nbt f: float = expr`<br>`const k = expr` | Declares a local variable with an explicit location (`score` defaults to `int` if `: type` is omitted). |
| **World binding** | `let q = @e[Boss, distance <= 10]`<br>`let a = this.attacker`<br>`let me = this` | Binds a name to a lazy query, a relation, or the current executor (`this`). Never used for numbers or strings. |
| **Command result** | `score y = result of <command>`<br>`ok = success of <command>` | Runs a vanilla command and stores its integer `result` or boolean `success` (`1`/`0`) into a `score` place. |
| **Assignment** | `place = expr`<br>`place += expr` (`-=`, `*=`, `/=`, `%=`) | Assigns or updates a local, global, or entity field (`hp`, `this.hp`, `b.hp`). |
| **In-place swap** | `swap(place1, place2)` | Swaps the values of two places of the same type. |
| **Function / method call** | `pulse()`, `hit(5)`, `b.hit(5)`, `#mylib:hooks()`, `other:compute()` | Calls a free function, an entity method, or a declared `extern fn` (no arguments; with `-> int`, also a value). |
| **Conditional** | `if expr { ... } else if expr { ... } else { ... }` | Branches on a `bool` expression at run time. |
| **Compile-time conditional** | `const if expr { ... } else if expr { ... } else { ... }` | Keeps the branch a constant `bool` selects ([Values and Locations](values.md#rules): `const if`). |
| **Pattern match** | `match expr { pat => { ... } _ => { ... } }` | Branches on an `enum` or `int` value against disjoint patterns (`Idle`, `Phase.Idle`, `5`, `0..10`, `a, b`, or `_`). |
| **Optional entity binding** | `if let b = expr [at b] { ... } [else { ... }]` | Binds a `T?` relation or single-entity selector as the new executor `b` (`this`). With `at b`, also moves the execution position to `b`. |
| **Entity query loop** | `for b in query [at b] { ... }` | Forks execution over every entity matching `query` (`Query<T>`). Inside the body, `b` and `this` refer to the current entity. |
| **Integer range loop** | `for i in start..end { ... }` | Loops `i` (a `score` `int`) at run time from `start` up to `end` (half-open: `end` is excluded). |
| **Compile-time loop** | `const for i in start..end { ... }` | Unrolls the body at compile time with `i` a `const int` in each copy ([Values and Locations](values.md#rules): `const for`). |
| **While loop** | `while expr { ... }` | Repeats while `expr` is `true`. Unbounded in `seam cost`, so a function with one cannot declare `cost <= N`. |
| **Context block** | `at this { ... }`<br>`positioned ~ ~1 ~ { ... }`<br>`in minecraft:the_nether { ... }`<br>`anchored eyes { ... }` (`feet`) | Establishes the execution position, the dimension, or the anchor of local coordinates (`^`) for the enclosed statements ([Functions and Context Rows](functions.md)). |
| **Constructor** | `summon Boss`<br>`summon Boss { ... }` | Requires `at`. Summons `Boss`'s vanilla entity type, adds the class tags, sets the default fields, and runs the block as the new `Boss` with `{ this: Boss, at: this }`. |
| **Dynamic class attachment** | `attach Boss`<br>`attach Boss { ... }`<br>`detach Boss` | `attach` makes the current executor a `Boss` (if its vanilla type matches and it is not already one), initializes unset fields, and runs the block. `detach` removes the class tags of `Boss` and its subclasses. |
| **Return** | `return`<br>`return expr`<br>`return result of <command>`<br>`return success of <command>` | Exits the enclosing function or handler. Allowed inside `if`, `if let`, `match`, `while`, range `for`, `const for`, `const if`, and context blocks; forbidden inside `for b in q` forks and `summon` blocks. |
| **Loop control** | `break`<br>`continue` | `break` exits a range `for` or `while` loop (forbidden in `for b in q` forks). `continue` skips the rest of the current iteration in any loop or fork. Neither is allowed inside a loop that `await`s, nor where the innermost loop is a `const for`. |
| **Coroutine suspension** | `await 40t`<br>`await until expr`<br>`await callee(args)` | Suspends an `async fn` for a duration, until a condition holds (polled each tick), or until a same-owner async `callee` finishes ([Coroutines](coroutines.md)). |
| **Coroutine control** | `start b.phase2()`<br>`cancel b.phase2` | Starts or cancels an `async fn` coroutine on an entity (or globally) and returns immediately. |
| **Vanilla command** | `particle minecraft:flame ~ ~1 ~ 1 1 1 0 50` | A validated 26.3 command statement ([Vanilla Commands](commands.md)). |
| **Unchecked command** | `` `kill @s` `` or ` ``` ... ``` ` | Emitted verbatim ([Vanilla Commands](commands.md#unchecked-commands)). |

## Operator precedence

From lowest to highest:

| Level | Operators | Associativity and notes |
|---|---|---|
| 0 | `dyn <expr>` | Prefix modifier for macro command splices |
| 1 | `\|\|` | Logical OR (short-circuiting) |
| 2 | `&&` | Logical AND (short-circuiting) |
| 3 | `==`, `!=`, `<`, `<=`, `>`, `>=` | Non-associative (chained `a <= x <= b` only inside selectors) |
| 4 | `+`, `-` | Left-associative addition and subtraction |
| 5 | `*`, `/`, `%` | Left-associative multiplication, division, modulo: floor `/` and `%` on `int`; on `float`, `%` truncates (the sign of the dividend) |
| 6 | `-`, `!` | Unary negation and logical NOT |
| 7 | `f(x)`, `a.b`, `a.b(x)`, `rel[Class]` | Postfix calls, field and method access, relation class narrowing |

## Built-in functions

### Integer and general math

| Function | Signature | Description |
|---|---|---|
| `min(a, b)` | `(int, int) -> int` or `(float, float) -> float` | Minimum of two numbers. |
| `max(a, b)` | `(int, int) -> int` or `(float, float) -> float` | Maximum of two numbers. |
| `abs(x)` | `(int) -> int` or `(float) -> float` | Absolute value. |
| `swap(a, b)` | Statement on two mutable places of equal type | Swaps the values stored in `a` and `b`. |
| `wrapping_add(a, b)` | `(int, int) -> int` | 32-bit two's-complement wrapping addition (never a debug overflow violation). |
| `wrapping_sub(a, b)` | `(int, int) -> int` | 32-bit two's-complement wrapping subtraction. |
| `wrapping_mul(a, b)` | `(int, int) -> int` | 32-bit two's-complement wrapping multiplication. |

### Floating-point math (`float`, stored in `nbt` or `const`)

| Function | Signature | Description |
|---|---|---|
| `sqrt(x)` | `(float) -> float` | Square root. Negative input is a contract violation in `--debug` builds. |
| `sin(x)` | `(float) -> float` | Sine of `x` (in radians) from the game's table of 65536 values per turn: within `1e-4` of the exact sine while `\|x\|` is below about `8.8e14`, unrelated to it beyond, where the table's index saturates; the same when folded. |
| `cos(x)` | `(float) -> float` | Cosine of `x` (in radians), from the same table. |
| `pow(base, exp)` | `(float, float) -> float` | Exponentiation; `pow(0.0, 0.0)` is not finite. |
| `floor(x)` | `(float) -> float` | Largest integer value `≤ x` (rounds toward `−∞`). |
| `ceil(x)` | `(float) -> float` | Smallest integer value `≥ x` (rounds toward `+∞`), saturating at the `int` range. |
| `round(x)` | `(float) -> float` | Rounds to the nearest integer value, half up toward `+∞` (`-2.5` → `-2.0`, `2.5` → `3.0`), saturating at the `int` range. |
| `truncate(x)` | `(float) -> float` | Drops the fractional part (rounds toward `0`). |
| `avg(a, b)` | `(float, float) -> float` | Arithmetic mean `(a + b) / 2`. |

### Type conversions

| Function | Signature | Description |
|---|---|---|
| `float(x)` | `(int) -> float` | Converts a 32-bit `int` to a 32-bit `float` (exact up to `±16777216`). |
| `int(x)` | `(float) -> int` or `(Enum) -> int` | Converts a `float` to `int` by truncating toward zero, or gives the integer behind an `enum` value. |

### World queries, strings and contracts

| Intrinsic | Context | Signature | Description |
|---|---|---|---|
| `count(query)` | Any expression | `(Query<T>) -> int` | The number of entities matching `query` when the expression is evaluated. Inside `assume`, bounds the selector for `seam cost`. |
| `exists(query)` | Any expression | `(Query<T>) -> bool` | `true` when at least one entity matches `query`. |
| `len(s)` | Any expression | `(string) -> int` | The character length of a `string`. |
| `old(expr)` | `ensures` clause or `on change <field>` body | `(T) -> T` | In `ensures`, the value of `expr` on function entry. In `on change <field>`, the previous tick's value of `<field>`. |
| `result` | `ensures` clause only | Return type of `fn` | The value the function returns. |
| `alive` | `requires` clause only | `bool` | `true` when the current executor `@s` still exists in the world. |

## Rules

### Expressions

1. **Evaluation order.** Function arguments are evaluated left to right.
   Nested calls (`f(1, g(2))`) and self-recursive calls
   (`hanoi(n - 1, a, c, b)`) see the caller's argument values as written.
2. **Where built-ins fold.** The numeric and conversion built-ins (`min`,
   `max`, `abs`, `sqrt`, `sin`, `cos`, `pow`, `floor`, `ceil`, `round`,
   `truncate`, `avg`, `float`, `int`) fold at compile time in a constant
   position and, inside a copy of a `const for`, in any expression whose
   arguments are constants, to the value the game's provider of the same
   name computes at run time; a result that is not finite, or an `int(x)`
   outside the `int` range, is then a compile error. Elsewhere they run in
   the game ([Values and Locations](values.md#rules): constants and
   folding).
3. **Short circuit.** `&&` and `||` evaluate their right operand only when
   the left one does not decide the result.
4. **`count` and `exists`.** `count(q)` is the number of entities `q`
   matches when the expression is evaluated; `exists(q)` is `true` when at
   least one does, and stops at the first match when `q` has no `sort`.
5. **`old`, `result` and `alive`** are valid only where their table row
   says; elsewhere they are errors.

### `match`

6. **Scrutinee and patterns.** `match expr { pat => { ... } }` matches an
   `enum` or `int` expression against arms whose patterns are enum variants
   (`Idle` or `Phase.Idle`), integer literals (`5`, `-1`), half-open integer
   ranges (`0..10`), comma-separated combinations of these, or `_`. The
   scrutinee is evaluated once.
7. **Disjoint arms.** The patterns of a `match` are disjoint; overlapping
   patterns are a compile error, so the order of the arms carries no
   meaning.
8. **Exhaustiveness.** A `match` over an enum without `_` covers every
   variant. A `match` over an `int` without `_` does nothing when no arm
   matches.
9. **No `await`** inside a `match` arm.

### Assignment and `swap`

10. **Places.** The left side of an assignment is a local, a global, or an
    entity field (`hp`, `this.hp`, `b.hp`); `+=`, `-=`, `*=`, `/=` and `%=`
    apply the operator to the place's value and the right side.
11. **Reading before writing.** The right side is evaluated before the place
    is written, including when the right side calls a function that reads
    the place ([Functions and Context Rows](functions.md#rules): calls).
12. **`swap(a, b)`** exchanges the values of two places of the same type.

### Loops and blocks

13. **Range loops.** `for i in start..end` binds `i` as a `score` `int` and
    runs the body for each value from `start` up to but excluding `end`.
14. **`while`.** `while expr { ... }` repeats while `expr` is `true`. Its
    chain cost is unbounded, so a function containing one cannot declare
    `cost <= N`.
15. **`return`** exits the enclosing function or handler. It is allowed
    inside `if`, `if let`, `match`, `while`, range `for`, `const for`,
    `const if` and context blocks, and is a compile error inside a
    `for b in q` fork and a `summon` block.
16. **`continue`** skips the rest of the current iteration of the innermost
    loop, `for b in q` forks included.
17. **`break`** exits the innermost `while` or range `for` loop, and is a
    compile error inside a `for b in q` fork.
18. **Loops that await.** Neither `break` nor `continue` may appear in a
    loop whose body contains `await`; neither may have a `const for` as its
    innermost loop.
19. **Command results.** `result of <command>` is the integer result of the
    command and `success of <command>` its success as `1` or `0`; both are
    stored into a `score` place or returned (`return result of`,
    `return success of`).
