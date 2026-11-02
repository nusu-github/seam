# Syntax, Built-ins & CLI Reference

This document is the quick reference for Seam's surface syntax, operators,
built-in functions, entity relations, selector syntax, EBNF grammar, and CLI
commands. For the full semantic specification and type-checking rules, see
[Language Specification](spec.md).

## 1. Lexical structure

| Element | Syntax & Rules | Examples |
|---|---|---|
| **Encoding** | UTF-8 source files (`.seam`). Keywords and identifiers are ASCII. | `boss_fight.seam` |
| **Comments** | Line comments start with `//`. Block comments use `/* ... */` (non-nesting). `#` is **not** a comment character—it prefixes score holders and function tags in vanilla commands. | `// single-line comment` |
| **Identifiers** | `[A-Za-z_][A-Za-z0-9_]*`. Convention: `UpperCamelCase` for entity classes and enums, `lower_snake_case` for functions, fields, and variables, `UPPER_SNAKE_CASE` for constants. | `Boss`, `hit_count`, `MAX_HP` |
| **Resource locations** | `ident [ ":" path ]` where `path` is `/`‑separated identifiers (no spaces). Omitting `<ns>:` defaults to `minecraft:`. | `minecraft:zombie`, `boss_fight:phase2` |
| **Integers (`int`)** | Decimal digits (32-bit signed two's complement, `-2147483648` to `2147483647`). `-` is the unary negation operator. | `0`, `42`, `-10` |
| **Floats (`float`)** | Decimal digits with a decimal point (32-bit IEEE 754 float). | `0.0`, `1.5`, `-3.14` |
| **Strings (`string`)** | Double-quoted text supporting `\"`, `\\`, and `\n` escapes. | `"The boss is enraged"` |
| **Time literals** | Integer followed by `t` (ticks), `s` (seconds = 20 ticks), or `d` (days = 24,000 ticks), matching `/schedule`. | `40t`, `2s`, `1d` |
| **Coordinates** | Relative (`~`, `~1`, `~-1.5`), local (`^`, `^2`), or absolute (`-1 64 0`). Offsets attach directly to `~` or `^` without spaces. | `~ ~1 ~`, `^ ^ ^5` |
| **Selectors** | `@e`, `@a`, `@s`, `@p`, `@n`, `@r`, optionally followed by `[ ... ]` ([Section 8](#_8-selectors)). | `@a`, `@e[Boss, distance <= 10]` |

### Statement termination

Statements end at a **line break**, at `;`, or before `}`. A semicolon `;` is
only needed when placing multiple statements on a single line.

A line break does **not** terminate an incomplete statement:

- Inside unclosed `(` ... `)` or `[` ... `]` brackets.
- Immediately after a binary operator, `=`, or `,`.
- Between a `fn` header (parameters, context row, and clauses) and its opening `{`.

### Keywords and built-in names

- **Keywords:**
  `anchored`, `as`, `assume`, `async`, `at`, `attach`, `await`, `break`,
  `cancel`, `const`, `continue`, `cost`, `detach`, `dyn`, `else`, `ensures`,
  `entity`, `enum`, `false`, `fn`, `for`, `if`, `import`, `in`, `invariant`,
  `let`, `load`, `match`, `namespace`, `nbt`, `old`, `positioned`, `requires`,
  `return`, `score`, `start`, `summon`, `tag`, `this`, `tick`, `true`, `until`,
  `while`.
- **Contextual and built-in identifiers** (not reserved keywords):
  `on`, `of`, `by`, `advancement` (event handlers),
  `alive`, `count`, `exists`, `min`, `max`, `abs`, `swap`, `float`, `int`,
  `len`, `wrapping_add`, `wrapping_sub`, `wrapping_mul`, `sqrt`, `sin`, `cos`,
  `pow`, `floor`, `ceil`, `round`, `truncate`, `avg`, `result`, `success`, `of`,
  `eyes`, `feet`, `Entity`, `Player`, `Query`.
- **Operators and punctuation:**
  `( ) { } [ ] , : ; . .. -> => ? ! = += -= *= /= %= == != < <= > >= + - * / % && || ~ ^`
  and `` ` ``.

---

## 2. Program structure

A program is a root file and the files it imports. The root file begins with
a `namespace` declaration; `import` lines follow it, then the top-level items
in any order (names are resolved across every file of the program). A file
read through `import` may leave the `namespace` out and inherits the root's
([spec 3.10](spec.md#_3-10-entry-points-and-pack-boundaries)):

```seam
namespace boss_fight

import "waves"          // waves.seam next to this file
import "lib/zone"       // lib/zone.seam, which declares no namespace
```

| Top-level item | Syntax | Description |
|---|---|---|
| **Entity class** | `entity Name [: Parent] { ... }` | Declares an entity class with fields, invariants, and methods ([Section 3](#_3-entities)). |
| **Function** | `[async] fn name(...) [-> type] [row] { ... }` | Declares a free function or coroutine ([Section 4](#_4-functions)). |
| **Global variable** | `score x: int = 0` / `nbt s: string = "hi"` | Declares a module-wide scoreboard or storage variable ([Section 5](#_5-globals-and-constants)). |
| **Constant** | `const NAME [: type] = expr` | Declares a compile-time constant ([Section 5](#_5-globals-and-constants)). |
| **Enumeration** | `enum Name { Variant1, Variant2 = 5 }` | Declares an integer-backed enumeration ([Section 5](#_5-globals-and-constants)). |
| **Entry point** | `tick { ... }` / `load { ... }` | Runs every tick (`#minecraft:tick`) or on data pack load (`#minecraft:load`). Every file may have them; the bodies run in file order, an imported file's first. |
| **Import** | `import "<path>"` | Reads another file of the program, relative to this one (`.seam` optional); only at the top of the file, after `namespace`. |
| **Event handler** | `on Player.kill of Grunt [at this] [cost <= N] { ... }` | Runs as the player when the game pushes the event, through a hidden advancement ([spec 3.12](spec.md#_3-12-events)). Events: `kill of T`, `killed by T`, `hurt by T`, `consume <item>`, `place <block>`, `use_on <block>`, `inventory`, `dimension <dim>`, `sleep`, `tame`, `trade`, and ``advancement <trigger> [`<json>`]`` for any trigger. |

---

## 3. Entities

```seam
entity Boss : minecraft:zombie {
    score hp: int = 500
    score phase: Phase = Phase.Idle
    tag   enraged
    nbt   title: string = "Ancient King"
    invariant hp >= 0

    fn hit(dmg: int) { ... }
}
```

### Inheritance and parents

- `entity Name : minecraft:zombie` — Inherits from a vanilla entity type (written with a namespace). `@e[Boss]` compiles to `@e[type=zombie,tag=<ns>.Boss]`.
- `entity Elite : Boss` — Inherits from another Seam entity class, carrying all ancestor class tags (`<ns>.Boss` and `<ns>.Elite`), fields, and invariants.
- `entity Marked` (no parent) — Matches any entity carrying `<ns>.Marked`. Cannot be instantiated with `summon` because it has no vanilla entity type.
- `Entity` and `Player` are built-in root classes.

### Entity fields

Every field explicitly declares its storage location ([spec 3.3](spec.md#_3-3-entities-classes-and-multiplicity)):

| Declaration | Allowed types | Default if omitted | Underlying Minecraft storage |
|---|---|---|---|
| `score <name>[: <type>] [= <const>]` | `int` (default if type omitted), `bool`, or an `enum` | `0`, `false`, or first enum variant | Scoreboard objective named `<name>` on `@s` |
| `tag <name>` | `bool` (implicit) | Always starts `false` (no `= ...` initializer) | Entity tag `<name>` on `@s` |
| `nbt <name>: <type> [= <const>]` | `int`, `float`, `bool`, `string`, or an `enum` | `0`, `0.0`, `false`, `""`, or first enum variant | Per-entity storage record `<ns>:seam/e/<id>` |

### Methods and invariants

- **`invariant <expr>`** — Checked in `--debug` builds on entry to and exit from every method of the class, after `summon` and `attach` blocks, and on every resume of an `async` method.
- **Methods** — Functions declared inside `entity Name { ... }` have `this: Name` as their implicit executor (never write `as` on a method). Fields and sibling methods can be accessed bare (`hp`, `burst()`) or via `this` (`this.hp`, `this.burst()`).
- **Position in methods** — Running as an entity (`execute as`) does **not** automatically set the execution position to that entity. A method that uses `~`, `^`, or position-dependent commands around its own entity must declare `at this` (writing bare `at` on a method emits a warning).

---

## 4. Functions

```seam
fn pulse() at
    assume count(@e[Boss, distance <= 10]) <= 8
    cost <= 150
{
    for b in @e[Boss, distance <= 10] { b.hit(5) }
}
```

### Signature syntax

```ebnf
[ async ] fn name ( [ param, ... ] ) [ -> type ] [ row ] { clause } block
```

1. **Parameters:** `name: type` (`int`, `bool`, `enum`, `float`, or `string`). Entities are passed via the context row, not as parameters.
2. **Return type (`-> type`):** Supplied via `return expr`, `return result of <command>`, or `return success of <command>`.
3. **Context requirement row ([spec 3.2](spec.md#_3-2-context-rows)):** Written after the parameter list and return type in this fixed order:
   - `as <Class>` — Required executor class (free functions only; implicit on methods).
   - `at` or `at this` — Required execution position (`at` requires any valid position; `at this` requires the current executor's own position and rotation). An `async fn` on an entity may declare `at this` and nothing else here ([spec 3.8](spec.md#_3-8-multi-tick-control-flow-flat-async)).
   - `in <dimension>` — Required dimension (e.g. `in minecraft:the_nether`).
   - Omitting the row requires no context (`{ this: none, at: none, in: any }`). `tick` and `load` cannot declare a row.
4. **Contract & cost clauses ([spec 3.7](spec.md#_3-7-contracts)):** Follow the row in any order:

| Clause | Allowed on | Meaning |
|---|---|---|
| `requires <expr>` | Sync & `async` functions | Precondition checked on entry in `--debug` builds (`requires alive` verifies that `@s` exists). |
| `ensures <expr>` | Sync functions only | Postcondition checked on exit in `--debug` builds. May reference `result` and `old(expr)`. |
| `assume count(<query>) <= <k>` | Sync & `async` functions | Bounds selector cardinality `<query>` by `<k>` for static cost analysis; verified at runtime in `--debug` builds. |
| `cost <= <N>` | Sync & `async` functions | Static compile-time check that the worst-case release `chain` cost does not exceed `<N>` commands. |

---

## 5. Globals and constants

```seam
score kills: int = 0
score round_active: bool
nbt   last_winner: string = "none"
const BASE_DAMAGE: int = 5

enum Phase {
    Idle,
    Charge = 5,
    Laser,
    Exhausted,
}
```

- **Global variables (`score` / `nbt`):** Declared at the top level. A `score` global lives in holder `#<name>` of `<ns>.seam`; an `nbt` global lives in storage `<ns>:seam` at `g.<name>`. Initializers run in `<ns>:load` (and may be any expression or `result of <command>` / `success of <command>` on a `score` global); uninitialized globals are set to their zero default only if unset, preserving their value across `/reload`.
- **Constants (`const`):** Evaluated at compile time. The type annotation `: <type>` is optional and inferred from the initializer.
- **Enumerations (`enum`):** Backed by `int`. Variants default to `0` for the first variant and increment by `1` unless assigned `= <int>` (which may be negative). All variant values in an enum must be distinct.

---

## 6. Statements

| Category | Syntax | Description |
|---|---|---|
| **Data local** | `score x: int = expr`<br>`score x = expr`<br>`nbt f: float = expr`<br>`const k = expr` | Declares a local variable with an explicit storage location (`score` defaults to `int` if `: type` is omitted). |
| **World binding** | `let q = @e[Boss, distance <= 10]`<br>`let a = this.attacker`<br>`let me = this` | Binds a name to a lazy query, a relation, or the current executor (`this`). Never used for numbers or strings. |
| **Command result** | `score y = result of <command>`<br>`ok = success of <command>` | Runs a vanilla command and stores its integer `result` or boolean `success` (`1`/`0`) into a `score` place. |
| **Assignment** | `place = expr`<br>`place += expr` (`-=`, `*=`, `/=`, `%=`) | Assigns or updates a local, global, or entity field (`hp`, `this.hp`, `b.hp`). |
| **In-place swap** | `swap(place1, place2)` | Swaps the values of two places. |
| **Function / method call** | `pulse()`, `hit(5)`, `b.hit(5)` | Calls a free function or entity method. |
| **Conditional** | `if expr { ... } else if expr { ... } else { ... }` | Branches on a `bool` expression. |
| **Pattern match** | `match expr { pat => { ... } _ => { ... } }` | Branches on an `enum` or `int` value against disjoint patterns (`Idle`, `Phase.Idle`, `5`, `0..10`, `a, b`, or `_`). |
| **Optional entity binding** | `if let b = expr [at b] { ... } [else { ... }]` | Binds a `T?` relation or single-entity selector as the new executor `b` (`this`). With `at b`, also moves execution position to `b`. |
| **Entity query loop** | `for b in query [at b] { ... }` | Forks execution over every entity matching `query` (`Query<T>`). Inside the body, `b` and `this` refer to the current entity. |
| **Integer range loop** | `for i in start..end { ... }` | Loops `i` (`score` `int`) from `start` up to `end` (half-open: `end` is excluded). |
| **While loop** | `while expr { ... }` | Repeats while `expr` is `true`. (Unbounded in `seam cost`, so incompatible with `cost <= N`). |
| **Context block** | `at this { ... }`<br>`positioned ~ ~1 ~ { ... }`<br>`in minecraft:the_nether { ... }`<br>`anchored eyes { ... }` (`feet`) | Establishes execution position, dimension, or local coordinate (`^`) anchor for the enclosed statements. |
| **Constructor** | `summon Boss`<br>`summon Boss { ... }` | Requires `at`. Summons `Boss`'s vanilla entity type, adds class tags, sets default fields, and runs the block as the new `Boss` with `{ this: Boss, at: this }`. |
| **Dynamic class attachment** | `attach Boss`<br>`attach Boss { ... }`<br>`detach Boss` | `attach` turns the current executor `@s` into a `Boss` (if its vanilla type matches and it is not already a `Boss`), initializes unset fields, and runs the block. `detach` removes the class tags of `Boss` and its subclasses. |
| **Return** | `return`<br>`return expr`<br>`return result of <command>`<br>`return success of <command>` | Exits the enclosing function. Allowed inside `if`, `if let`, `match`, `while`, range `for`, and context blocks; forbidden inside `for b in q` forks and `summon` blocks. |
| **Loop control** | `break`<br>`continue` | `break` exits a range `for` or `while` loop (forbidden in `for b in q` entity forks). `continue` skips the rest of the current iteration in any loop or fork. Neither is allowed inside a loop that `await`s. |
| **Coroutine suspension** | `await 40t`<br>`await until expr`<br>`await callee(args)` | Suspends an `async fn` for a duration, until a condition holds (polled each tick), or until a same-owner async `callee` finishes. |
| **Coroutine control** | `start b.phase2()`<br>`cancel b.phase2()` | Starts or cancels an `async fn` coroutine on an entity (or globally) and returns immediately. |
| **Vanilla command** | `particle minecraft:flame ~ ~1 ~ 1 1 1 0 50` | Validated 26.3 command statement ([Section 6.1](#_6-1-vanilla-commands)). |
| **Unchecked command** | `` `kill @s` `` or ` ``` ... ``` ` | Inline assembly emitted verbatim ([Section 6.2](#_6-2-unchecked-commands)). |

### 6.1 Vanilla commands

A statement whose first token is a vanilla 26.3 command name is parsed as a
vanilla command, unless the name is immediately followed by an assignment
operator (`=`, `+=`, `-=`, `*=`, `/=`, `%=`) or `(`, `.`, `[` without whitespace
(so `kill @s` is a command, `kill(this)` is a function call, and `time = 5` is
an assignment).

A command runs to the end of the line, `;`, an unmatched `}`, or a ` //`
preceded by whitespace, all outside quotes (`"..."` and `'...'`) and brackets;
the rest of such a line is a comment (`effect give @s minecraft:speed 5 1 true // dash buff`).
A `//` inside quoted text or a JSON component (`"https://..."`) is part of the
command. A block comment (`/* ... */`) cannot start on a command line.

#### Command tree validation & context inference

Every vanilla command is checked against the embedded Java Edition 26.3
command tree:

- **Validated:** Subcommand keywords (with typo suggestions), argument counts,
  numeric bounds, ranges, time literals, selector keys and single-entity /
  player-only constraints, resource locations, code-defined `minecraft:`
  registries (`attribute`, `block`, `entity_type`, `item`, `mob_effect`,
  `particle_type`, `point_of_interest_type`), scoreboard operations, and
  coordinates.
- **Shape-checked only:** JSON text components, SNBT compounds and paths, item
  components, block states, dimensions, teams, data-driven registries
  (enchantments, biomes, damage types, etc.), non-`minecraft:` IDs, and `#tags`.
- **Inferred context requirements:**
  - `@s` or omitted entity targets (`kill`, `clear`, `gamemode <mode>`, `tp <dest>`, `effect clear`, `team join`, `trigger`, `spectate`, `transfer`) require `this`.
  - `~` or `^` coordinates, `@p`, `@n`, spatial selector keys (`distance`, `dx`, `dy`, `dz` without all of `x`, `y`, `z`; `sort=nearest`, `sort=furthest`), or omitted positions (`summon <type>`, `particle <effect>`, `setworldspawn`, `spawnpoint`, `locate`, `place`) require `at`.
  - An `execute` prefix (`as`, `at`, `positioned`, `on`, `summon`) provides what it establishes to the rest of its own line.
- **Stale position warning after moving `@s`:**
  Moving the executor (`tp @s`, `teleport @s`, `ride @s mount`, `spreadplayers` on `@s`) inside an `at this` context leaves Minecraft's execution position at the old coordinates. Using `~`, `^`, `@p`, `distance`, or calling an `at` function afterwards emits a compile-time warning; wrap subsequent statements in `at this { ... }` to re-anchor at the new position, or `positioned ~ ~ ~ { ... }` to intentionally keep the old position.
- **Automatic record cleanup on `kill`:**
  A whole-statement `kill`, `kill @s`, `kill ${this}`, or `kill ${b}` (where `b` is the executor) on a non-player class with `nbt` fields automatically drops the entity's `<ns>:seam/e/<id>` storage record before running `kill`.

#### Command splices (`${expr}` and `dyn ${expr}`)

Inside a vanilla command, `${expr}` substitutes the compiled form of `expr`:

| Spliced expression | Substituted syntax in `.mcfunction` | Example |
|---|---|---|
| `const` value `${BASE_DAMAGE}` | Literal constant text | `particle ... ^ ^ ^${DISTANCE}` → `^ ^ ^5` |
| `score` local, global, or field `${hp}` | `<holder> <objective>` pair | `scoreboard players set ${hp} 0` → `@s hp 0` |
| Computed integer expression `${hp / 2}` | Temporary `<holder> <objective>` evaluated before the line | `scoreboard players operation ... = ${hp / 2}` |
| `nbt` variable `${v}` | `storage <ns>:seam <path>` triple | `data get ${v}` |
| Executor `${this}`, bound entity `${b}`, query `${q}` | Entity selector (`@s`, `@e[...]`) | `effect give ${b} minecraft:speed 5 1` |
| Captured outer entity `${me}` | Scoped tag selector `@e[tag=<ns>.sel<n>,limit=1]` | `tp @s ${me}` |
| `dyn ${expr}` | Macro placeholder `$(a<i>)` via generated macro function | `particle ... ~ ~${dyn height} ~` |

#### Text component splices (`tellraw`, `title`, `bossbar`, ...)

In any command argument whose parser is `minecraft:component` (`tellraw`,
`title`, `bossbar ... name`, `team modify ... displayName`, `scoreboard
objectives ... displayname`), `${expr}` inside a double-quoted string or JSON
array formats the value as a native Minecraft text component **without**
generating a macro:

```seam
tellraw @a "HP: ${hp} / ${MAX_HP}"
// Emits: tellraw @a ["HP: ",{"score":{"name":"@s","objective":"hp"}}," / 500"]

tellraw @a ["", {"text": "Boss: ", "color": "red"}, ${this}, " has ", ${hp}, " HP"]
```

| Spliced type in text component | Generated JSON component |
|---|---|
| `score` variable, field, or `int` expression | `{"score": {"name": "<holder>", "objective": "<obj>"}}` |
| `nbt` `string` variable or field | `{"storage": "<id>", "nbt": "<path>", "interpret": true}` |
| `nbt` `int`, `bool`, or `float` (`1.5f`) | `{"storage": "<id>", "nbt": "<path>"}` |
| Entity (`this`, `b`, `q`) | `{"selector": "<selector>"}` |
| `const` | Folded directly into the surrounding string literal |

> [!WARNING]
> **Splices in non-component strings:** In plain string arguments such as `say "HP: ${hp}"`, the game does not evaluate JSON components, so splicing a runtime `score` or `nbt` place without `dyn` is a compile error (write `say "HP: ${dyn hp}"` or use `tellraw`).

### 6.2 Unchecked commands

Wrap a single command in backticks (`` `...` ``) or multiple lines in a
triple-backtick block (` ``` ... ``` `) to bypass command-tree parsing, context
inference, and splice expansion:

````seam
`kill @s`

```
bossbar add boss_fight:boss "Boss"
bossbar set boss_fight:boss max 500
```
````

Each line inside an unchecked block is emitted verbatim after stripping common
leading indentation and counts `1` toward the function's `chain` cost (unless
the line calls `function` or forks via `execute`, which marks the function's
cost unknown `+ ?` and prevents declaring `cost <= N`).

---

## 7. Expressions and built-in functions

### Operator precedence (lowest to highest)

| Level | Operators | Associativity & Notes |
|---|---|---|
| 0 | `dyn <expr>` | Prefix modifier for macro command splices |
| 1 | `\|\|` | Logical OR (short-circuiting) |
| 2 | `&&` | Logical AND (short-circuiting) |
| 3 | `==`, `!=`, `<`, `<=`, `>`, `>=` | Non-associative (chained `a <= x <= b` only inside selectors) |
| 4 | `+`, `-` | Left-associative addition and subtraction |
| 5 | `*`, `/`, `%` | Left-associative multiplication, floor division, floor modulo |
| 6 | `-`, `!` | Unary negation and logical NOT |
| 7 | `f(x)`, `a.b`, `a.b(x)`, `rel[Class]` | Postfix calls, field/method access, relation class narrowing |

### Built-in functions and intrinsics

#### Integer & general math

| Function | Signature | Description |
|---|---|---|
| `min(a, b)` | `(int, int) -> int` or `(float, float) -> float` | Minimum of two numbers. |
| `max(a, b)` | `(int, int) -> int` or `(float, float) -> float` | Maximum of two numbers. |
| `abs(x)` | `(int) -> int` or `(float) -> float` | Absolute value. |
| `swap(a, b)` | Statement on two mutable places of equal type | Swaps the values stored in `a` and `b`. |
| `wrapping_add(a, b)` | `(int, int) -> int` | 32-bit two's-complement wrapping addition (never triggers debug overflow error). |
| `wrapping_sub(a, b)` | `(int, int) -> int` | 32-bit two's-complement wrapping subtraction. |
| `wrapping_mul(a, b)` | `(int, int) -> int` | 32-bit two's-complement wrapping multiplication. |

#### Floating-point math (`float`, stored in `nbt` or `const`)

| Function | Signature | Description |
|---|---|---|
| `sqrt(x)` | `(float) -> float` | Square root (`√x`). Negative input is a contract violation in `--debug` builds. |
| `sin(x)` | `(float) -> float` | Sine of `x` (in radians), evaluated via 26.3 float provider. |
| `cos(x)` | `(float) -> float` | Cosine of `x` (in radians), evaluated via 26.3 float provider. |
| `pow(base, exp)` | `(float, float) -> float` | Exponentiation (`base` raised to `exp`). |
| `floor(x)` | `(float) -> float` | Largest integer value `≤ x` (rounds toward `−∞`). |
| `ceil(x)` | `(float) -> float` | Smallest integer value `≥ x` (rounds toward `+∞`). |
| `round(x)` | `(float) -> float` | Rounds to nearest integer value (half up). |
| `truncate(x)` | `(float) -> float` | Drops fractional part (rounds toward `0`). |
| `avg(a, b)` | `(float, float) -> float` | Arithmetic mean `(a + b) / 2`. |

#### Type conversions

| Function | Signature | Description |
|---|---|---|
| `float(x)` | `(int) -> float` | Converts 32-bit `int` to 32-bit `float` (exact up to `±16,777,216`). |
| `int(x)` | `(float) -> int` or `(Enum) -> int` | Converts `float` to `int` by truncating toward zero, or extracts the underlying integer discriminant of an `enum`. |

#### World queries, strings, and contracts

| Intrinsic | Context | Signature | Description |
|---|---|---|---|
| `count(query)` | Any expression | `(Query<T>) -> int` | Returns the number of entities currently matching `query`. Inside `assume`, bounds selector cardinality for `seam cost`. |
| `exists(query)` | Any expression | `(Query<T>) -> bool` | Returns `true` if at least one entity matches `query` (`execute if entity`). |
| `len(s)` | Any expression | `(string) -> int` | Character length of a `string`. |
| `old(expr)` | `ensures` clause only | `(T) -> T` | Value of `expr` captured on entry to the function before the body ran. |
| `result` | `ensures` clause only | Return type of `fn` | The value returned by the function. |
| `alive` | `requires` clause only | `bool` | Checks that the current executor `@s` still exists in the world (`execute if entity @s`). |

### Entity relations (`execute on`)

Every entity (`this` or a bound entity `b`) exposes Minecraft's `execute on`
relations as built-in fields. Append `[ClassName]` to narrow the relation to a
declared entity class:

| Relation field | Type | Narrowed form | Underlying `execute on` target |
|---|---|---|---|
| `this.attacker` | `Entity?` | `this.attacker[Player]` → `Player?` | Last entity that damaged `@s` in the previous 5 seconds |
| `this.controller` | `Entity?` | `this.controller[Player]` → `Player?` | Entity riding and controlling `@s` |
| `this.leasher` | `Entity?` | `this.leasher[Player]` → `Player?` | Entity holding `@s` on a lead |
| `this.origin` | `Entity?` | `this.origin[Boss]` → `Boss?` | Entity that shot, threw, or summoned `@s` (projectiles, area effect clouds, evoker fangs) |
| `this.owner` | `Entity?` | `this.owner[Player]` → `Player?` | Owner of a tameable mob or projectile |
| `this.target` | `Entity?` | `this.target[Player]` → `Player?` | Current attack target of a mob |
| `this.vehicle` | `Entity?` | `this.vehicle[Entity]` → `Entity?` | Vehicle entity that `@s` is riding |
| `this.passengers` | `Query<Entity>` | `this.passengers[Player]` → `Query<Player>` | All entities directly riding `@s` (bound with `for p in this.passengers`) |

---

## 8. Selectors

```seam
@e[Boss, enraged, hp <= 100, distance <= 10]
@e[Boss, !enraged, phase == Idle, limit = 1, sort = nearest]
@a[5 <= distance <= 10, gamemode = survival]
@a[x = X0, y = 64, z = X0 + 16, dx = SIZE - 1, dy = 10, dz = SIZE - 1]
```

### Selector argument forms

| Form in Seam | Meaning | Compiled vanilla selector argument |
|---|---|---|
| `Boss` | Entity class name (must appear first if filtering fields) | `type=zombie,tag=<ns>.Boss` |
| `enraged` / `!enraged` | `tag` field of the class (positive or negated) | `tag=enraged` / `tag=!enraged` |
| `hp <= 100`, `hp < 100`, `hp == 100`, `10 <= hp <= 50` | `score` `int` field comparison (`<` on integers adjusts by 1) | `scores={hp=..100}`, `scores={hp=..99}`, `scores={hp=100}`, `scores={hp=10..50}` |
| `phase == Idle` or `phase == Phase.Idle` | `score` `enum` field equality | `scores={phase=0}` |
| `distance <= 10`, `5 <= distance <= 10`, `level >= 5` | Vanilla numeric range key (`distance`, `x_rotation`, `y_rotation`, `level`) | `distance=..10`, `distance=5..10`, `level=5..` |
| `x = 0`, `dx = SIZE - 1`, `x = X0 + 16` | Spatial point key (`x`, `y`, `z`, `dx`, `dy`, `dz`): one number, a literal or a compile-time constant expression | `x=0`, `dx=7`, `x=116` |
| `key = value` / `key = !value` | Vanilla key-value filter (`limit`, `sort`, `gamemode`, `team`, `type`, `tag`, `name`, `predicate`, `nbt={...}`) | Passed through (`limit=1`, `gamemode=!spectator`, etc.) |

> [!NOTE]
> **Selector range rules:**
> - Selector intervals in Minecraft are closed (`a..b` includes both `a` and `b`).
> - On integer `score` fields, `<` and `>` are adjusted automatically (`hp < 100` compiles to `..99`). `!=` is not supported on score fields because vanilla selectors have no negated score range.
> - On floating-point keys such as `distance`, strict `<` and `>` are compile errors; use `<=` and `>=`.
> - `x`, `y`, `z`, `dx`, `dy`, `dz` take one number, never a range. A selector that gives all three of `x`, `y`, `z` measures from that point and needs no `at`; one with `distance` or `dx`/`dy`/`dz` alone measures from the execution position ([spec 3.2](spec.md#_3-2-context-rows)).

### Selector multiplicity and types

| Selector | Static type in Seam | How to use |
|---|---|---|
| `@s` (no `[...]` filter) | `T` (current executor's class) | Directly usable as `this` |
| `@s[...]` (with filter, e.g. `@s[Player]`) | `T?` | Unwrap with `if let p = @s[Player] { ... }` |
| `@p[...]`, `@n[...]`, `@r[...]` | `Player?` (`@p`, `@r`) or `Entity?` (`@n`), narrowed to `T?` if class `T` is in `[...]` | Unwrap with `if let p = @p[distance <= 10] { ... }` |
| `@e[..., limit = 1]`, `@a[..., limit = 1]` | `T?` | Unwrap with `if let b = @e[Boss, limit = 1] { ... }` |
| `@e[...]`, `@a[...]` (without `limit = 1`) | `Query<T>` | Iterate with `for b in @e[Boss] { ... }`, or pass to `count(...)` / `exists(...)` |

---

## 9. Types

| Type | Values | Allowed locations | Notes |
|---|---|---|---|
| `int` | 32-bit signed integer (`i32`) | `score`, `nbt`, `const` | Floor division `/` and `%`. Overflow and `/ 0` are watched in `--debug` builds. |
| `bool` | `true`, `false` | `score`, `nbt`, `const`, `tag` (entity fields) | Represented as `1` and `0` in scoreboards and NBT. |
| `float` | 32-bit IEEE 754 float (`f32`) | `nbt`, `const` | Computed via 26.3 float providers. Non-finite results (`Infinity`, `NaN`) are watched in `--debug` builds. |
| `string` | UTF-8 text | `nbt`, `const` | Supports literals, variable copies, `len(s)`, `==` / `!=` against literals, `tellraw` display `${s}`, and `dyn ${s}`. |
| `<Enum>` | Named variants backed by `int` | `score`, `nbt`, `const` | Supports `=`, `==`, `!=`, `match`, selector `field == Variant`, and `int(e)`. No arithmetic or `<`/`>` ordering. |
| `<Class>` | Single entity (`this` / `@s`) | Execution context only | Cannot be stored in a data variable; captured across forks via `let me = this`. |
| `<Class>?` | Zero or one entity | Bound via `if let` | Produced by relations (`this.attacker`), `@p`, `@n`, `@r`, `@s[...]`, and `limit = 1` selectors. |
| `Query<<Class>>` | Zero or more entities (lazy) | Bound via `for` | Re-evaluated against the world at each use. |

---

## 10. Grammar

Formal EBNF of Seam. `NL` denotes a statement-ending line break, `;`, or the
position immediately before `}`. Uppercase names (`INT`, `FLOAT`, `STRING`,
`TIME`, `SELECTOR`, `REL`, `LOCAL`, `COMMAND`, `RAW`, `RAWBLOCK`, `NBT`) are
lexical tokens ([Section 1](#_1-lexical-structure)).

```ebnf
program     = [ "namespace" ident NL ] { "import" STRING NL } { item } ;
item        = entity | function | global | constant | enum | entry | handler ;
handler     = "on" ident "." ident [ filter ] [ "at" "this" ] [ "cost" "<=" INT ] block ;
filter      = ( "of" | "by" ) ident | resource | "#" resource
            | "advancement" resource [ RAW ] ;

enum        = "enum" ident "{" variant { "," variant } [ "," ] "}" ;
variant     = ident [ "=" [ "-" ] INT ] ;

entity      = "entity" ident [ ":" parent ] "{" { member } "}" ;
parent      = ident | resource ;
member      = field NL | "invariant" expr NL | function ;
field       = "score" ident [ ":" ( "int" | "bool" | ident ) ] [ "=" expr ]
            | "tag" ident
            | "nbt" ident ":" type [ "=" expr ] ;

function    = [ "async" ] "fn" ident "(" [ param { "," param } ] ")"
              [ "->" type ] [ row ] { clause } block ;
param       = ident ":" type ;
row         = [ "as" ident ] [ "at" [ "this" ] ] [ "in" resource ] ;
clause      = "requires" expr | "ensures" expr | "assume" expr
            | "cost" "<=" INT ;

global      = ( "score" ident [ ":" type ] | "nbt" ident ":" type ) [ "=" rhs ] NL ;
constant    = "const" ident [ ":" type ] "=" expr NL ;
entry       = ( "tick" | "load" ) block ;

block       = "{" { stmt } "}" ;
stmt        = ( "score" | "nbt" | "const" ) ident [ ":" type ] "=" rhs NL
            | "let" ident "=" expr NL
            | place assign_op rhs NL
            | "if" expr block { "else" "if" expr block } [ "else" block ]
            | "match" expr "{" arm { arm } "}"
            | "if" "let" ident "=" expr [ "at" ident ] block
              { "else" "if" expr block } [ "else" block ]
            | "for" ident "in" expr [ "at" ident ] block
            | "for" ident "in" expr ".." expr block
            | "while" expr block
            | "at" "this" block
            | "positioned" coord coord coord block
            | "in" resource block
            | "summon" ident ( block | NL )
            | "attach" ident ( block | NL )
            | "detach" ident NL
            | "break" NL | "continue" NL
            | "swap" "(" place "," place ")" NL
            | "anchored" ( "eyes" | "feet" ) block
            | "return" [ rhs ] NL
            | "await" TIME NL
            | "await" "until" expr NL
            | "await" call NL
            | ( "start" | "cancel" ) call NL
            | COMMAND NL
            | RAW NL | RAWBLOCK NL
            | expr NL ;
arm         = pattern { "," pattern } "=>" block ;
pattern     = "_" | ident [ "." ident ] | [ "-" ] INT [ ".." [ "-" ] INT ] ;
assign_op   = "=" | "+=" | "-=" | "*=" | "/=" | "%=" ;
rhs         = expr | ( "result" | "success" ) "of" COMMAND ;
place       = ident | "this" "." ident | ident "." ident ;

expr        = [ "dyn" ] or_expr ;
or_expr     = and_expr { "||" and_expr } ;
and_expr    = cmp_expr { "&&" cmp_expr } ;
cmp_expr    = add_expr [ cmp_op add_expr ] ;
cmp_op      = "==" | "!=" | "<" | "<=" | ">" | ">=" ;
add_expr    = mul_expr { ( "+" | "-" ) mul_expr } ;
mul_expr    = unary { ( "*" | "/" | "%" ) unary } ;
unary       = ( "-" | "!" ) unary | postfix ;
postfix     = primary { "." ident [ args ] | "[" expr "]" | args } ;
args        = "(" [ expr { "," expr } ] ")" ;
call        = postfix ;
primary     = INT | FLOAT | STRING | "true" | "false" | "this" | ident
            | selector | "(" expr ")" | "old" "(" expr ")" ;

selector    = SELECTOR [ "[" [ sel_arg { "," sel_arg } ] "]" ] ;
sel_arg     = ident
            | "!" ident
            | ident cmp_op add_expr
            | add_expr cmp_op ident cmp_op add_expr
            | sel_key "=" ( sel_value | add_expr ) ;
sel_key     = ident | "tag" | "nbt" ;
sel_value   = ident | resource | [ "-" ] ( INT | FLOAT ) | STRING | "!" sel_value
            | NBT ;

type        = "int" | "float" | "bool" | "string" | ident ;
resource    = ident [ ":" ident { "/" ident } ] ;
coord       = REL | LOCAL | [ "-" ] ( INT | FLOAT ) ;
```

---

## 11. CLI and cost formula reference

### CLI subcommands

| Command | Flags | Behavior |
|---|---|---|
| `seam check <file.seam>` | None | Parses, type-checks, and lowers the program rooted at `<file.seam>` (its imports are read relative to it) in memory, verifying all `cost <= N` budgets and printing any errors or warnings. Exits `0` on success, non-zero on error. |
| `seam build <file.seam> -o <out-dir>` | `-o <dir>` (required)<br>`--debug`<br>`--merge <pack-dir>` (repeatable) | Compiles `<file.seam>` into a Java Edition 26.3 data pack at `<out-dir>` and prints the chain cost of every function.<br>• `--debug`: Emits runtime contract checks (`requires`, `ensures`, `invariant`, `assume`) and watched arithmetic overflow / non-finite float diagnostics.<br>• `--merge <dir>`: Copies a hand-written data pack directory into `<out-dir>`, merging shared function tag JSON files ([Migrating a Data Pack](migration.md)). |
| `seam cost <file.seam>` | `--debug` | Prints the symbolic worst-case `chain` cost of every function (and coroutine wake dispatcher) without writing files to disk. |

### Reading `seam cost` output

`seam cost` prints symbolic formulas representing the worst-case number of
commands counted against `max_command_sequence_length`:

```text
cost boss_fight:pulse = 3 + 17*|@e[type=zombie,tag=boss_fight.Boss,distance=..10]|
```

- **`|<selector>|`:** Represents the runtime number of entities matched by
  `<selector>`. In source code (`assume` clauses), write `count(<selector>)`.
- **`+ ?`:** Indicates an unbounded or external cost (a `while` loop, a
  recursive cycle, or a call to a `function` in another namespace). Functions
  whose cost contains `?` cannot declare a static `cost <= N` budget.

---

## 12. Complete example

````seam
namespace boss_fight

const BASE_DAMAGE = 5
score gametime: int

entity Boss : minecraft:zombie {
    score hp: int = 500
    tag   enraged
    invariant hp >= 0

    fn hit(dmg: int)
        requires dmg > 0
        ensures  hp == old(hp) - dmg || hp == 0
    {
        hp = max(hp - dmg, 0)
        if hp < 100 && !enraged {
            enraged = true
            start phase2()
        }
        if let a = this.attacker at a {
            particle minecraft:angry_villager ~ ~2 ~ 0 0 0 0 5
        }
    }

    fn burst() at this {
        anchored eyes {
            particle minecraft:flame ^ ^ ^1 1 1 1 0 50
        }
    }

    async fn phase2() {
        tellraw @a "The boss is enraged"
        await 40t
        for i in 0..3 {
            burst()
            await 10t
        }
        await until hp == 0
        kill @s
    }
}

fn spawn_boss() at {
    summon Boss {
        tellraw @a "A boss has appeared"
    }
}

fn pulse() at
    assume count(@e[Boss, distance <= 10]) <= 8
    cost <= 150
{
    for b in @e[Boss, distance <= 10] { b.hit(BASE_DAMAGE) }
}

tick {
    gametime = result of time query gametime
    // The boss bar follows the boss: shown to everyone while one exists.
    bossbar set boss_fight:boss players @a
    if let b = @e[Boss, limit = 1] {
        bossbar set boss_fight:boss visible true
        execute store result bossbar boss_fight:boss value run scoreboard players get @s hp
    } else {
        bossbar set boss_fight:boss visible false
    }
    for p in @a at p { pulse() }
}

load {
    // Unchecked: emitted verbatim without command-tree parsing.
    ```
    bossbar add boss_fight:boss "Boss"
    bossbar set boss_fight:boss max 500
    ```
}
````

### How the compiler checks this program

1. **Context rows:** Calling `burst()` inside `phase2()` type-checks because resuming after an `await` on an entity coroutine resets the row to `{ this: Boss, at: this }`. Calling `burst()` directly inside `hit()` would be rejected because `hit()` does not declare `at this`.
2. **Static cost budget:** `pulse()` costs `3 + 17 * |@e[Boss, distance <= 10]|` commands (1 for the call to `pulse`, 1 for hoisting `BASE_DAMAGE`, 1 for `execute as`, and 17 per matched boss inside `hit()`). Under `assume count(@e[Boss, distance <= 10]) <= 8`, the worst-case chain cost is `3 + 17 * 8 = 139 <= 150`.
3. **Constructors and defaults:** `summon Boss` in `spawn_boss()` requires `at`, summons a `minecraft:zombie` tagged `boss_fight.Boss`, sets `hp = 500`, and runs the constructor block as the new entity.
4. **The seam:** `gametime = result of time query gametime` bridges the world side to the computation side via a single `execute store result score` command.
