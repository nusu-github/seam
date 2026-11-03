# Syntax, Built-ins & CLI Reference

This document is the quick reference for Seam's surface syntax, operators,
built-in functions, entity relations, selector syntax, event handlers, EBNF
grammar, and CLI commands. For the full semantic specification and type-checking
rules, see [Language Specification](spec.md).

## 1. Lexical structure

| Element | Syntax & Rules | Examples |
|---|---|---|
| **Encoding** | UTF-8 source files (`.seam`). Keywords and identifiers are ASCII. | `boss_fight.seam` |
| **Comments** | Line comments start with `//` (including at the end of a vanilla command when preceded by whitespace outside quotes and brackets). Block comments use `/* ... */` (non-nesting). `#` is **not** a comment character—it prefixes score holders, function tags, and registry tags. | `// single-line comment` |
| **Identifiers** | `[A-Za-z_][A-Za-z0-9_]*`. Convention: `UpperCamelCase` for entity classes and enums, `lower_snake_case` for functions, fields, and variables, `UPPER_SNAKE_CASE` for constants. | `Boss`, `hit_count`, `MAX_HP` |
| **Resource locations** | `ident [ ":" path ]` where `path` is `/`-separated identifiers (no spaces). Omitting `<ns>:` defaults to `minecraft:`. Prefixing `#` names a tag. | `minecraft:zombie`, `#minecraft:logs` |
| **Function ids** | In `extern fn` and in a call of one: `[#]namespace:path` written without spaces, read as one run of characters and checked as a resource location (lower case; `.` and `-` allowed in the namespace; keywords allowed in the path). A `/` or `..` before the `:` ends what comes before (`a/ns:f()`, `0..ns:f()`); a `-` does not, so `a - ns:f()` needs its spaces. | `ns:load`, `#bs.raycast:run`, `my-pack:fx/burst` |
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
- Between a `fn` header (parameters, `when` guard, context row, and clauses) and its opening `{`.

### Keywords and built-in names

- **Keywords:**
  `anchored`, `as`, `assume`, `async`, `at`, `attach`, `await`, `break`,
  `cancel`, `const`, `continue`, `cost`, `detach`, `dyn`, `else`, `ensures`,
  `entity`, `enum`, `extern`, `false`, `fn`, `for`, `if`, `import`,
  `in`, `invariant`, `let`, `load`, `match`, `namespace`, `nbt`, `old`,
  `positioned`, `requires`, `return`, `score`, `start`, `summon`, `tag`, `this`,
  `tick`, `true`, `until`, `when`, `while`.
- **Contextual and built-in identifiers** (not reserved keywords):
  `on`, `of`, `by`, `advancement`, `trigger`, `change`, `every`, `sweep`, `poll`, `grace`,
  `alive`, `count`, `exists`, `min`, `max`, `abs`, `swap`, `float`, `int`,
  `len`, `wrapping_add`, `wrapping_sub`, `wrapping_mul`, `sqrt`, `sin`, `cos`,
  `pow`, `floor`, `ceil`, `round`, `truncate`, `avg`, `result`, `success`,
  `eyes`, `feet`, `Entity`, `Player`, `Query`.
- **Operators and punctuation:**
  `( ) { } [ ] , : ; . .. -> => ? ! # = += -= *= /= %= == != < <= > >= + - * / % && || ~ ^`
  and `` ` ``.

---

## 2. Program structure

A program is a root file and the files it imports. The root file begins with a
`namespace` declaration, followed by any `import` declarations and top-level
items in any order. A file loaded via `import` may omit `namespace` to inherit
the root file's namespace ([spec 3.10](spec.md#_3-10-entry-points-and-pack-boundaries)):

```seam
namespace arena

import "waves"          // waves.seam next to this file
import "lib/zone"       // lib/zone.seam (inherits namespace `arena`)
```

| Top-level item | Syntax | Description |
|---|---|---|
| **Import** | `import "<path>"` | Includes another `.seam` file relative to the current file (`.seam` extension optional). Placed at the top of the file after `namespace`. |
| **Entity class** | `entity Name [: Parent] { ... }` | Declares an entity class with fields, invariants, `on change` handlers, and methods ([Section 3](#_3-entities)). |
| **Function** | `[async] fn name(...) [-> type] [when expr] [row] [clauses, poll every <time>] { ... }` | Declares a free function or coroutine ([Section 4](#_4-functions)). |
| **External function** | `extern fn [#]ns:path() [-> int] [row] [cost <= N]` | Declares a function or `#function_tag` of another data pack, with the row and the cost its author asserts ([Section 4](#_4-functions), [spec 3.11](spec.md#_3-11-vanilla-commands-in-source)). |
| **Global variable** | `score x: int [in "..."] = 0`<br>`nbt s: string = "hi"` | Declares a pack-wide scoreboard or storage variable ([Section 5](#_5-globals-and-constants)). |
| **Constant** | `const NAME [: type] = expr` | Declares a compile-time constant ([Section 5](#_5-globals-and-constants)). |
| **Enumeration** | `enum Name { Variant1, Variant2 = 5 }` | Declares an integer-backed enumeration ([Section 5](#_5-globals-and-constants)). |
| **Entry point** | `tick { ... }`<br>`load { ... }`<br>`every <time> { ... }` | Runs every tick (`#minecraft:tick`), on pack load (`#minecraft:load`), or every `<time>` via `/schedule` ([spec 3.10](spec.md#_3-10-entry-points-and-pack-boundaries)). |
| **Event handler** | `on Player.<event> [filter] [at this] [cost <= N] { ... }`<br>`on trigger <name>[(v: int)] [at this] [cost <= N] { ... }` | Runs when a player action, scoreboard criterion, or `/trigger` fires ([Section 9](#_9-events-and-periodic-tasks)). |
| **Record sweep** | `sweep every <time> [grace <time>]` | At most one per program. Deletes the `<ns>:seam/e/<id>` records of non-player entities missing for the grace (default three periods), 32 ids a run ([spec 3.3](spec.md#_3-3-entities-classes-and-multiplicity), [Section 9](#_9-events-and-periodic-tasks)). |

---

## 3. Entities

```seam
entity Boss : minecraft:zombie {
    score hp: int in "boss_hp" = 500
    score phase: Phase = Phase.Idle
    tag   enraged in "boss.enraged"
    nbt   title: string = "Ancient King"
    invariant hp >= 0

    on change hp at this {
        if hp <= 100 && old(hp) > 100 {
            enraged = true
        }
    }

    fn hit(dmg: int) when hp > 0 { ... }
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
| `score <name>[: <type>] [in "<obj>"] [= <const>]` | `int` (default if type omitted), `bool`, or an `enum` | `0`, `false`, or first enum variant | Scoreboard objective `<name>` (or `<obj>`) on `@s` |
| `tag <name> [in "<tag>"]` | `bool` (implicit) | Always starts `false` (no `= ...` initializer) | Entity tag `<name>` (or `<tag>`) on `@s` |
| `nbt <name>: <type> [= <const>]` | `int`, `float`, `bool`, `string`, or an `enum` | `0`, `0.0`, `false`, `""`, or first enum variant | Per-entity storage record `<ns>:seam/e/<id>` |

`in "..."` names the objective or tag the field lives in, for every command
the compiler writes for it; the source and the diagnostics keep the field's
name. The name takes letters, digits, `_`, `.`, `+` and `-`, cannot start
with `<ns>.` (the compiler's names), and is not shared by two fields of one
class and its ancestors. A field redeclared in a subclass keeps the kind, the
type and the physical name of the inherited one. An `nbt` field takes no `in`
([spec 3.3](spec.md#_3-3-entities-classes-and-multiplicity)).

### Methods, invariants, and `on change`

- **`invariant <expr>`** — Checked in `--debug` builds on entry to and exit from every method of the class, after `summon` and `attach` blocks, and on every resume of an `async` method.
- **`on change <field> [at this] [cost <= N] { ... }`** — Runs at the start of `<ns>:tick` (with `{ this: Name, at: this }`) whenever the `score` field `<field>` changed since the previous tick. Inside the body, `old(<field>)` evaluates to the previous tick's value ([spec 3.12](spec.md#_3-12-events)).
- **Methods** — Functions declared inside `entity Name { ... }` have `this: Name` as their implicit executor (never write `as` on a method). Fields and sibling methods can be accessed bare (`hp`, `burst()`) or via `this` (`this.hp`, `this.burst()`).
- **Position in methods** — Running as an entity (`execute as`) does **not** automatically set the execution position to that entity. A method (or entity `async fn`) that uses `~`, `^`, or position-dependent commands around its own entity declares `at this` (writing bare `at` on a method emits a warning).

---

## 4. Functions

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

### Signature syntax

```ebnf
[ async ] fn name ( [ param, ... ] ) [ -> type ] [ when expr ] [ row ] { clause | poll every TIME } block
extern fn FUNCTION_ID ( ) [ -> "int" ] [ row ] [ "cost" "<=" INT ]
```

1. **Parameters:** `name: type` (`int`, `bool`, `enum`, `float`, or `string`). Entities are passed via the context row, not as parameters.
2. **Return type (`-> type`):** Supplied via `return expr`, `return result of <command>`, or `return success of <command>`.
3. **Call guard (`when <expr>`):** Optional on synchronous methods and `as <Class>` functions that return nothing, `int`, `bool` or an enum ([spec 3.5](spec.md#_3-5-functions-calls-and-forks)). `<expr>` joins with `&&` what a selector can test of `this`: a `score` field compared with a constant (`==`, `<`, `<=`, `>`, `>=`), a `bool` score field, a `tag` field or `!` on one. When it fails, the body is skipped and the call yields `0` (`false`, the first variant). A `for b in q { b.f(...) }` with constant arguments moves the guard into `q`'s selector.
4. **Context requirement row ([spec 3.2](spec.md#_3-2-context-rows)):** Written in this fixed order:
   - `as <Class>` — Required executor class (free functions only; implicit on methods).
   - `at` or `at this` — Required execution position (`at` requires any valid position; `at this` requires the current executor's own position and rotation, and is supported on both synchronous functions and entity `async fn` coroutines).
   - `in <dimension>` — Required dimension (e.g. `in minecraft:the_nether`; not allowed on `async fn`).
   - Omitting the row requires no context (`{ this: none, at: none, in: any }`). `tick`, `load`, and `every` cannot declare a row.
5. **External functions (`extern fn`):** No parameters, no body, and no clause besides the row and `cost <= N`. The id is in another namespace than the program's; `#` names a function tag. The return type is `int` or nothing. Calls are written `ns:path()` or `#ns:path()`, checked against the declared row, and never `async` ([spec 3.11](spec.md#_3-11-vanilla-commands-in-source)).
6. **Unloaded coroutine polling (`poll every <time>`):** Optional on an entity `async fn` that awaits ([spec 3.8](spec.md#_3-8-multi-tick-control-flow-flat-async)), once, anywhere among the clauses of item 7; an error on a synchronous function and on a global coroutine, and a warning where a coroutine without it awaits one with it (the awaited body is inlined into the caller's instance). A periodic function `<fn>.every` calls the wake dispatcher every `<time>` while `#<fn>.$active` (the running instances) is above 0, so an instance whose wake passed while it was unloaded resumes within `<time>` of being loaded again. `.wake` itself keeps its `append` schedule.
7. **Contract & cost clauses ([spec 3.7](spec.md#_3-7-contracts)):** Follow the row in any order, `poll every` among them:

| Clause | Allowed on | Meaning |
|---|---|---|
| `requires <expr>` | Sync & `async` functions | Precondition checked on entry in `--debug` builds (`requires alive` verifies that `@s` exists). |
| `ensures <expr>` | Sync functions only | Postcondition checked on exit in `--debug` builds. May reference `result` and `old(expr)`. |
| `assume count(<query>) <= <k>` | Sync & `async` functions | Bounds selector cardinality `<query>` by `<k>` for static cost analysis; verified at runtime in `--debug` builds. |
| `cost <= <N>` | Sync, `async`, `extern` functions & `on` handlers | Static compile-time check that the worst-case release `chain` cost does not exceed `<N>` commands. On an `extern fn` it is an assertion the compiler does not check: a call counts `1 + N`. |

---

## 5. Globals and constants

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

- **Global variables (`score` / `nbt`):** Declared at the top level. By default, a `score` global lives in holder `#<name>` of `<ns>.seam`; adding `in "<holder> <obj>"` (or `in "<obj>"`, which uses holder `#<name>` in `<obj>`) binds it to that exact scoreboard holder and objective. The holder is one score holder (not a selector or `*`, and without `"` or `\`), the objective follows the rules of a field's `in`, and two globals cannot bind the same score. An `nbt` global takes no `in`. An `nbt` global lives in storage `<ns>:seam` at `g.<name>`. Initializers run in `<ns>:load`; uninitialized globals are set to their zero default only if unset, preserving their value across `/reload`.
- **Constants (`const`):** Evaluated at compile time, including `float` arithmetic and the math built-ins, to the value the game's providers compute ([spec 3.4](spec.md#_3-4-values-and-locations)). A constant may read constants of any file of the program, declared before or after it; one that reads itself through others is an error. A global constant and a field of any class may not share a name. The type annotation `: <type>` is optional and inferred from the initializer.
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
| **Function / method call** | `pulse()`, `hit(5)`, `b.hit(5)`, `#mylib:hooks()`, `other:compute()` | Calls a free function, entity method, or declared `extern fn` (no arguments; with `-> int`, also a value). |
| **Conditional** | `if expr { ... } else if expr { ... } else { ... }` | Branches on a `bool` expression at runtime. |
| **Compile-time conditional** | `const if expr { ... } else if expr { ... } else { ... }` | Evaluates each constant `bool` at compile time and emits only the taken branch. Only that branch is type-checked, unless the condition reads a `const for` variable: then both are, and each copy keeps its own. No `await` inside. |
| **Pattern match** | `match expr { pat => { ... } _ => { ... } }` | Branches on an `enum` or `int` value against disjoint patterns (`Idle`, `Phase.Idle`, `5`, `0..10`, `a, b`, or `_`). |
| **Optional entity binding** | `if let b = expr [at b] { ... } [else { ... }]` | Binds a `T?` relation or single-entity selector as the new executor `b` (`this`). With `at b`, also moves execution position to `b`. |
| **Entity query loop** | `for b in query [at b] { ... }` | Forks execution over every entity matching `query` (`Query<T>`). Inside the body, `b` and `this` refer to the current entity. |
| **Integer range loop** | `for i in start..end { ... }` | Loops `i` (`score` `int`) at runtime from `start` up to `end` (half-open: `end` is excluded). |
| **Compile-time loop** | `const for i in start..end { ... }` | Unrolls the body at compile time (up to 4,096 copies, nested loops counted together) with `i` bound as a `const int` in each copy ([spec 3.4](spec.md#_3-4-values-and-locations)). The bounds are constant `int`s; no `await` inside, and no `break` or `continue` whose innermost loop is the `const for`. |
| **While loop** | `while expr { ... }` | Repeats while `expr` is `true`. (Unbounded in `seam cost`, so incompatible with `cost <= N`). |
| **Context block** | `at this { ... }`<br>`positioned ~ ~1 ~ { ... }`<br>`in minecraft:the_nether { ... }`<br>`anchored eyes { ... }` (`feet`) | Establishes execution position, dimension, or local coordinate (`^`) anchor for the enclosed statements. |
| **Constructor** | `summon Boss`<br>`summon Boss { ... }` | Requires `at`. Summons `Boss`'s vanilla entity type, adds class tags, sets default fields, and runs the block as the new `Boss` with `{ this: Boss, at: this }`. |
| **Dynamic class attachment** | `attach Boss`<br>`attach Boss { ... }`<br>`detach Boss` | `attach` turns the current executor `@s` into a `Boss` (if its vanilla type matches and it is not already a `Boss`), initializes unset fields, and runs the block. `detach` removes the class tags of `Boss` and its subclasses. |
| **Return** | `return`<br>`return expr`<br>`return result of <command>`<br>`return success of <command>` | Exits the enclosing function or handler. Allowed inside `if`, `if let`, `match`, `while`, range `for`, `const for`, `const if`, and context blocks; forbidden inside `for b in q` forks and `summon` blocks. |
| **Loop control** | `break`<br>`continue` | `break` exits a range `for` or `while` loop (forbidden in `for b in q` entity forks). `continue` skips the rest of the current iteration in any loop or fork. Neither is allowed inside a loop that `await`s, nor where the innermost loop is a `const for`, which is no loop at run time. |
| **Coroutine suspension** | `await 40t`<br>`await until expr`<br>`await callee(args)` | Suspends an `async fn` for a duration, until a condition holds (polled each tick), or until a same-owner async `callee` finishes. |
| **Coroutine control** | `start b.phase2()`<br>`cancel b.phase2` | Starts or cancels an `async fn` coroutine on an entity (or globally) and returns immediately. |
| **Vanilla command** | `particle minecraft:flame ~ ~1 ~ 1 1 1 0 50` | Validated 26.3 command statement ([Section 6.1](#_6-1-vanilla-commands)). |
| **Unchecked command** | `` `kill @s` `` or ` ``` ... ``` ` | Inline assembly emitted verbatim ([Section 6.2](#_6-2-unchecked-commands)). |

### 6.1 Vanilla commands

A statement whose first token is a vanilla 26.3 command name is parsed as a
vanilla command, unless the name is immediately followed by an assignment
operator (`=`, `+=`, `-=`, `*=`, `/=`, `%=`) or `(`, `.`, `[` without whitespace
(so `kill @s` is a command, `kill(this)` is a function call, and `time = 5` is
an assignment).

A command runs to the end of the line, `;`, an unmatched `}`, or a trailing `//`
comment (preceded by whitespace) outside quotes (`"..."`, `'...'`) and brackets
(`[...]`, `{...}`).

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
  - `~` or `^` coordinates, `@p`, `@n`, spatial selector keys (`distance`, `dx`, `dy`, `dz` when any of `x`, `y`, `z` is omitted; `sort=nearest`, `sort=furthest`), or omitted positions (`summon <type>`, `particle <effect>`, `setworldspawn`, `spawnpoint`, `locate`, `place`) require `at`.
  - An `execute` prefix (`as`, `at`, `positioned`, `on`, `summon`) provides what it establishes to the rest of its own line.
- **Stale position warning after moving `@s`:**
  Moving the executor (`tp @s`, `teleport @s`, `ride @s mount`, `spreadplayers` on `@s`) inside an `at this` context leaves Minecraft's execution position at the old coordinates. Using `~`, `^`, `@p`, `distance`, or calling an `at` function afterwards emits a compile-time warning; wrap subsequent statements in `at this { ... }` to re-anchor at the new position, or `positioned ~ ~ ~ { ... }` to intentionally keep the old position.
- **Per-tick NBT diagnostics:**
  In per-tick code (`tick`, `every` with a period under `20t`, `on change` and `on Player.stat` handlers, action handlers on triggers tested every tick such as `minecraft:using_item`, `await until` conditions, the first segment of a coroutine a `start` there runs, and every function they call), a player's entity NBT (`@a[nbt={...}]`, `data get entity @s` as a `Player`, `execute as @a if data entity @s ...`, `execute store ... entity` on a player) is a compile error, and an entity `nbt` field or another entity's NBT is a warning. Code reached only from an `every` of `20t` or more gets a warning for a player too. Each diagnostic names the chain of calls from the per-tick entry ([spec 3.4](spec.md#_3-4-values-and-locations)).
- **Automatic record cleanup on `kill`:**
  A whole-statement `kill`, `kill @s`, `kill ${this}`, or `kill ${b}` (where `b` is the executor) on a class with `nbt` fields whose vanilla type is not `minecraft:player` automatically drops the entity's `<ns>:seam/e/<id>` storage record before running `kill`.

#### Command splices (`${expr}` and `dyn ${expr}`)

Inside a vanilla command, `${expr}` substitutes the compiled form of `expr`:

| Spliced expression | Substituted syntax in `.mcfunction` | Example |
|---|---|---|
| `const` value `${BASE_DAMAGE}` | Literal constant text; a `float` in the shortest digits of its `f32`, never with an exponent | `particle ... ^ ^ ^${DISTANCE}` → `^ ^ ^5`; `~${dx}` → `~0.00000013113417` |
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
inference, per-tick NBT diagnostics, and splice expansion:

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
| 5 | `*`, `/`, `%` | Left-associative multiplication, division, modulo: floor `/` and `%` on `int`; on `float`, `%` truncates (the sign of the dividend) |
| 6 | `-`, `!` | Unary negation and logical NOT |
| 7 | `f(x)`, `a.b`, `a.b(x)`, `rel[Class]` | Postfix calls, field/method access, relation class narrowing |

### Built-in functions and intrinsics

All numeric and conversion functions below (`min`, `max`, `abs`, `sqrt`, `sin`,
`cos`, `pow`, `floor`, `ceil`, `round`, `truncate`, `avg`, `float`, `int`) also
fold at compile time in a constant position (a `const` initializer, a `const
for` bound, a `const if` condition, a splice or a selector argument of
constants) and, inside a copy of a `const for`, in any expression whose
arguments are constants, to the value the 26.3 provider of the same name
computes at run time ([spec 3.4](spec.md#_3-4-values-and-locations)); a result
that is not finite, or an `int(x)` outside the `int` range, is then a compile
error. Elsewhere they run at run time.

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
| `sin(x)` | `(float) -> float` | Sine of `x` (in radians) from the game's table of 65536 values per turn: within `1e-4` of the exact sine while `|x|` is below about `8.8e14`, unrelated to it beyond, where the table's index saturates; the same when folded. |
| `cos(x)` | `(float) -> float` | Cosine of `x` (in radians), from the same table. |
| `pow(base, exp)` | `(float, float) -> float` | Exponentiation (`base` raised to `exp`); `pow(0.0, 0.0)` is not finite. |
| `floor(x)` | `(float) -> float` | Largest integer value `≤ x` (rounds toward `−∞`). |
| `ceil(x)` | `(float) -> float` | Smallest integer value `≥ x` (rounds toward `+∞`), saturating at the `int` range. |
| `round(x)` | `(float) -> float` | Rounds to the nearest integer value, half up toward `+∞` (`-2.5` → `-2.0`, `2.5` → `3.0`), saturating at the `int` range. |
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
| `old(expr)` | `ensures` clause or `on change <field>` body | `(T) -> T` | In `ensures`, the value of `expr` captured on function entry. In `on change <field>`, the previous tick's value of `<field>`. |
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
@a[x = ZONE_X + i * 16, y = 64, z = 0, dx = 15, dy = 10, dz = 15]
```

### Selector argument forms

| Form in Seam | Meaning | Compiled vanilla selector argument |
|---|---|---|
| `Boss` | Entity class name (must appear first if filtering fields) | `type=zombie,tag=<ns>.Boss` |
| `enraged` / `!enraged` | `tag` field of the class (positive or negated) | `tag=enraged` / `tag=!enraged` |
| `hp <= 100`, `hp < 100`, `hp == 100`, `10 <= hp <= 50` | `score` `int` field comparison (`<` on integers adjusts by 1) | `scores={hp=..100}`, `scores={hp=..99}`, `scores={hp=100}`, `scores={hp=10..50}` |
| `phase == Idle` or `phase == Phase.Idle` | `score` `enum` field equality | `scores={phase=0}` |
| `distance <= 10`, `5 <= distance <= 10`, `level >= 5`, `x_rotation <= 0` | Vanilla numeric range key (`distance`, `x_rotation`, `y_rotation`, `level`) | `distance=..10`, `distance=5..10`, `level=5..`, `x_rotation=-90..0` |
| `x = 0`, `dx = SIZE - 1` | Spatial origin / box dimension key (`x`, `y`, `z`, `dx`, `dy`, `dz`); accepts any literal or compile-time `const` expression | `x=0`, `dx=31` |
| `limit = N` | The most entities matched: an `int` literal or a constant `int` name (global, local, or a `const for` variable), from 1 to 2147483647 | Written as its value (`limit = i` → `limit=3` in that copy); a value of 1 makes the selector `T?` |
| `key = value` / `key = !value` | Vanilla key-value filter (`sort`, `gamemode`, `team`, `type`, `tag`, `name`, `predicate`, `nbt={...}`) | Passed through (`gamemode=!spectator`, etc.) |

> [!NOTE]
> **Selector range & origin rules:**
> - Selector intervals in Minecraft are closed (`a..b` includes both `a` and `b`).
> - On integer `score` fields, `<` and `>` are adjusted automatically (`hp < 100` compiles to `..99`). `!=` is not supported on score fields because vanilla selectors have no negated score range.
> - Tests of one score field, `distance` or `level` intersect into one argument, since vanilla reads one `scores` that keeps only the last entry of an objective, and refuses a range key written twice: `hp >= 5, hp <= 10` compiles to `scores={hp=5..10}`, `distance <= 5, distance >= 1` to `distance=1..5`, and a `scores = {...}` written out joins the score fields' tests. Tests that leave no value (`hp > 5, hp < 3`, `5 < hp < 6`, `hp > 2147483647`, `0.6 <= distance <= 0.5`) are a compile error, since vanilla refuses to read such a range. (In an expression, `hp > 2147483647` is simply false.)
> - `distance` and `level` are never negative: a negative low end reads as 0 (`-1 <= distance <= 3` compiles to `distance=0..3`), and a negative high end (`level < 0`) matches no entity. The key stays, since `distance` keeps a selector in the execution dimension and `level` keeps it to players.
> - Rotations are angles in degrees inside the key's extent: `x_rotation` is the pitch, which the game keeps in -90..90, and `y_rotation` the yaw, read in -180..180, where 180 and -180 are one direction. Their ends are read as `float`, as vanilla reads them, and an end beyond the extent is a compile error. Both ends are written out, an open one as the end of the extent (`x_rotation <= 0` compiles to `x_rotation=-90..0`, `y_rotation >= 90` to `y_rotation=90..180`), since vanilla reads an open end as 0 or 359; a range over the whole extent leaves the key out.
> - A rotation's range from a higher to a lower end is the arc across 180, as vanilla reads it: `170 <= y_rotation <= -170` matches a yaw in 170..180 or -180..-170, and `45 <= x_rotation <= -45` a pitch in 45..90 or -90..-45. Such an arc and a second test could leave two arcs, which one vanilla range cannot write, so each rotation key is tested once in a selector.
> - A `for b in q { if <cond> { ... } }` without `else` moves the tests of `b`'s `score` and `tag` fields in `<cond>` into `q`'s selector when `q` has no `limit` or `sort` ([spec 3.5](spec.md#_3-5-functions-calls-and-forks)).
> - On floating-point range keys (`distance`, `x_rotation`, `y_rotation`), strict `<` and `>` are compile errors; use `<=` and `>=`.
> - Point and box keys (`x`, `y`, `z`, `dx`, `dy`, `dz`) take a single number or compile-time constant expression (`x = X0`). When all three of `x`, `y`, and `z` are specified, the selector measures from that origin and does not require `at` on the enclosing function or block.
> - Such a selector still searches only the execution dimension. `tick`, `load` and `every` bodies run in the world spawn's dimension (the Overworld unless the spawn was moved), so a box elsewhere goes inside `in minecraft:the_nether { ... }` ([spec 3.2](spec.md#_3-2-context-rows)).

### Selector multiplicity and types

| Selector | Static type in Seam | How to use |
|---|---|---|
| `@s` (no `[...]` filter) | `T` (current executor's class) | Directly usable as `this` |
| `@s[...]` (with filter, e.g. `@s[Player]`) | `T?` | Unwrap with `if let p = @s[Player] { ... }` |
| `@p[...]`, `@n[...]`, `@r[...]` | `Player?` (`@p`, `@r`) or `Entity?` (`@n`), narrowed to `T?` if class `T` is in `[...]` | Unwrap with `if let p = @p[distance <= 10] { ... }` |
| `@e[..., limit = 1]`, `@a[..., limit = 1]` | `T?` | Unwrap with `if let b = @e[Boss, limit = 1] { ... }` |
| `@e[...]`, `@a[...]` (without `limit = 1`) | `Query<T>` | Iterate with `for b in @e[Boss] { ... }`, or pass to `count(...)` / `exists(...)` |

---

## 9. Events and periodic tasks

All `on` handlers execute with context row `{ this: <Class>, at: this, in: any }`
([spec 3.12](spec.md#_3-12-events)). `every <time>` executes with
`{ this: none, at: none, in: any }`. `every` blocks, the record sweep and
`poll every` share one lowering: a function that reschedules itself first,
started from `load` at its phase among the entries of its period.

| Form | Placement | Lowering & Cost category |
|---|---|---|
| `on <PlayerClass>.kill of <Class> { ... }`<br>`on <PlayerClass>.killed by <Class> { ... }`<br>`on <PlayerClass>.hurt by <Class> { ... }`<br>`on <PlayerClass>.consume <item\|#tag> { ... }`<br>`on <PlayerClass>.place <block\|#tag> { ... }`<br>`on <PlayerClass>.use_on <block\|#tag> { ... }`<br>`on <PlayerClass>.inventory { ... }`<br>`on <PlayerClass>.dimension <dim> { ... }`<br>`on <PlayerClass>.sleep { ... }`<br>`on <PlayerClass>.tame { ... }`<br>`on <PlayerClass>.trade { ... }` | Top-level | Hidden advancement + reward function with `advancement revoke` (`per event`: `1 + body` per occurrence). |
| ``on <PlayerClass>.advancement <trigger> [`<json>`] { ... }`` | Top-level | Hidden advancement for any 26.3 trigger with raw `conditions` JSON (`per event`). |
| `on <PlayerClass>.death { ... }`<br>`on <PlayerClass>.join { ... }`<br>`on <PlayerClass>.leave { ... }`<br>`on <PlayerClass>.stat <criterion> { ... }` | Top-level | Scoreboard criteria & world-epoch scan over `@a` in `<ns>:_ev/scan` (`per tick`). `<criterion>` is checked against the release, as in `minecraft.custom:minecraft.jump`. |
| `on trigger <name>[(v: int)] { ... }` | Top-level | `trigger` objective `<ns>.t.<name>` scanned and re-enabled over `@a` in `<ns>:_ev/scan` (`per tick`); one handler per name; `0` is the value at rest and fires nothing. |
| `on change <field> { ... }` | Inside `entity <Class>` | Compares `score` field `<field>` against shadow `<ns>.prev.<obj>` (`<obj>` is the field's objective: its name, or its `in "..."` name) in `<ns>:tick`; provides `old(<field>)` (`per tick`). |
| `every <time> { ... }` | Top-level | Self-rescheduling `/schedule` function `<ns>:every/<n>` with staggered start phase in `load` (`per tick`: `(1 + body) / period`). |
| `sweep every <time> [grace <time>]` | Top-level, once | Self-rescheduling `<ns>:_rt/sweep`, started after the `every` blocks: looks up 32 indexed record ids a run, each a world scan when missing (`per tick`: `(1 + body) / period`, 32 scans a run). |
| `async fn f() [row] poll every <time> { ... }` | On an entity coroutine | Self-rescheduling `<fn>.every`, started after the sweep: calls `<fn>.wake` while `#<fn>.$active >= 1` (`per tick`: `(1 + body) / period`). |

---

## 10. Types

| Type | Values | Allowed locations | Notes |
|---|---|---|---|
| `int` | 32-bit signed integer (`i32`) | `score`, `nbt`, `const` | Floor division `/` and `%`. Overflow and `/ 0` are watched in `--debug` builds. |
| `bool` | `true`, `false` | `score`, `nbt`, `const`, `tag` (entity fields) | Represented as `1` and `0` in scoreboards and NBT. |
| `float` | 32-bit IEEE 754 float (`f32`) | `nbt`, `const` | Computed via 26.3 float providers, or folded at compile time for `const` to the same value. Non-finite results (`Infinity`, `NaN`) are watched in `--debug` builds and are compile errors in a constant. |
| `string` | UTF-8 text | `nbt`, `const` | Supports literals, variable copies, `len(s)`, `==` / `!=` against literals, `tellraw` display `${s}`, and `dyn ${s}`. |
| `<Enum>` | Named variants backed by `int` | `score`, `nbt`, `const` | Supports `=`, `==`, `!=`, `match`, selector `field == Variant`, and `int(e)`. No arithmetic or `<`/`>` ordering. |
| `<Class>` | Single entity (`this` / `@s`) | Execution context only | Cannot be stored in a data variable; captured across forks via `let me = this`. |
| `<Class>?` | Zero or one entity | Bound via `if let` | Produced by relations (`this.attacker`), `@p`, `@n`, `@r`, `@s[...]`, and `limit = 1` selectors. |
| `Query<<Class>>` | Zero or more entities (lazy) | Bound via `for` | Re-evaluated against the world at each use. |

---

## 11. Grammar

Formal EBNF of Seam. `NL` denotes a statement-ending line break, `;`, or the
position immediately before `}`. Uppercase names (`INT`, `FLOAT`, `STRING`,
`TIME`, `SELECTOR`, `REL`, `LOCAL`, `COMMAND`, `RAW`, `RAWBLOCK`, `NBT`) are
lexical tokens ([Section 1](#_1-lexical-structure)).

```ebnf
program     = [ "namespace" ident NL ] { "import" STRING NL } { item } ;
item        = entity | function | extern_fn | global | constant | enum
            | entry | handler | sweep ;

handler     = "on" ident "." ident [ filter | CRITERION ] [ "at" "this" ] [ "cost" "<=" INT ] block
            | "on" "trigger" ident [ "(" ident ":" "int" ")" ] [ "at" "this" ]
              [ "cost" "<=" INT ] block ;
filter      = ( "of" | "by" ) ident | resource | "#" resource
            | "advancement" resource [ RAW ] ;
sweep       = "sweep" "every" TIME [ "grace" TIME ] NL ;

enum        = "enum" ident "{" variant { "," variant } [ "," ] "}" ;
variant     = ident [ "=" [ "-" ] INT ] ;

entity      = "entity" ident [ ":" parent ] "{" { member } "}" ;
parent      = ident | resource ;
member      = field NL | "invariant" expr NL | change_hdl | function ;
field       = "score" ident [ ":" ( "int" | "bool" | ident ) ] [ "in" STRING ] [ "=" expr ]
            | "tag" ident [ "in" STRING ]
            | "nbt" ident ":" type [ "=" expr ] ;
change_hdl  = "on" "change" ident [ "at" "this" ] [ "cost" "<=" INT ] block ;

function    = [ "async" ] "fn" ident "(" [ param { "," param } ] ")"
              [ "->" type ] [ "when" expr ] [ row ]
              { clause | "poll" "every" TIME } block ;
extern_fn   = "extern" "fn" FUNCTION_ID "(" ")"
              [ "->" "int" ] [ row ] [ "cost" "<=" INT ] NL ;
param       = ident ":" type ;
row         = [ "as" ident ] [ "at" [ "this" ] ] [ "in" resource ] ;
clause      = "requires" expr | "ensures" expr | "assume" expr
            | "cost" "<=" INT ;

global      = ( "score" ident [ ":" type ] [ "in" STRING ] | "nbt" ident ":" type )
              [ "=" rhs ] NL ;
constant    = "const" ident [ ":" type ] "=" expr NL ;
entry       = ( "tick" | "load" ) block | "every" TIME block ;

block       = "{" { stmt } "}" ;
stmt        = ( "score" | "nbt" | "const" ) ident [ ":" type ] "=" rhs NL
            | "let" ident "=" expr NL
            | place assign_op rhs NL
            | [ "const" ] "if" expr block { "else" "if" expr block } [ "else" block ]
            | "match" expr "{" arm { arm } "}"
            | "if" "let" ident "=" expr [ "at" ident ] block
              { "else" "if" expr block } [ "else" block ]
            | "for" ident "in" expr [ "at" ident ] block
            | [ "const" ] "for" ident "in" expr ".." expr block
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
            | FUNCTION_ID | selector | "(" expr ")" | "old" "(" expr ")" ;

selector    = SELECTOR [ "[" [ sel_arg { "," sel_arg } ] "]" ] ;
sel_arg     = ident
            | "!" ident
            | ident cmp_op add_expr
            | add_expr cmp_op ident cmp_op add_expr
            | sel_key "=" sel_value ;
CRITERION   = (* one run of adjacent tokens, only after the event `stat`: `minecraft.custom:minecraft.jump`, `deathCount` *) ;
FUNCTION_ID = (* [ "#" ] one run of adjacent characters [a-z0-9_.-/:] holding a `:`, a resource location: `bs.raycast:run`, `#ns:x`;
                 as a `primary` only right before `(` *) ;
sel_key     = ident | "tag" | "nbt" ;
sel_value   = add_expr | resource | STRING | "!" sel_value | NBT ;

type        = "int" | "float" | "bool" | "string" | ident ;
resource    = ident [ ":" ident { "/" ident } ] ;
coord       = REL | LOCAL | [ "-" ] ( INT | FLOAT ) ;
```

---

## 12. CLI and cost formula reference

### CLI subcommands

| Command | Flags | Behavior |
|---|---|---|
| `seam check <file.seam>` | None | Parses, type-checks, and lowers the program rooted at `<file.seam>` (resolving `import` declarations relative to each file) in memory, verifying all `cost <= N` budgets and printing any errors or warnings (such as a statement `function <id>` alone naming a declared `extern fn`). Exits `0` on success, non-zero on error. |
| `seam build <file.seam> -o <out-dir>` | `-o <dir>` (required)<br>`--debug`<br>`--merge <pack-dir>` (repeatable)<br>`--chain-limit <N>` | Compiles `<file.seam>` into a Java Edition 26.3 data pack at `<out-dir>` and prints function costs.<br>• `--debug`: Emits runtime contract checks (`requires`, `ensures`, `invariant`, `assume`) and watched arithmetic overflow / non-finite float diagnostics.<br>• `--merge <dir>`: Copies a hand-written data pack directory into `<out-dir>`, merging shared function tag JSON files ([Migrating a Data Pack](migration.md)).<br>• `--chain-limit <N>`: Adds `<ns>:_rt/chain_limit`, holding `gamerule max_command_sequence_length <N>`, first in `#minecraft:load`, so the chains that start after it (`<ns>:load` among them) run under the new limit ([spec 3.9](spec.md#per-tick-cost-summary-seam-cost-tick-and-chain-limit)). |
| `seam cost <file.seam>` | `--debug`<br>`--tick` | Prints the symbolic worst-case `chain` cost of every function (`--debug` for the debug build), or with `--tick`, prints the aggregated `per tick` and `per event` entry-point cost table. |

### Reading `seam cost` and `seam cost --tick` output

`seam cost` prints symbolic formulas representing the worst-case number of
commands counted against `max_command_sequence_length`:

```text
cost boss_fight:pulse = 3 + 17*|@e[type=zombie,tag=boss_fight.Boss,distance=..10]|
```

With `--tick`, `seam cost --tick` aggregates all entry points that execute on a
tick schedule alongside occurrence-driven event handlers:

```text
per tick
  _ev/scan                 4 + 3*|@e[type=player,scores={ar.t.ready=1..}]|
  on change                3 + 14*|@e[type=zombie,tag=ar.Grunt,scores={hp=-2147483648..}]|
  tick                     4 + |@e[type=zombie,tag=ar.Grunt]|
  grunt/attack.wake        5 + 5*|@e[type=zombie,tag=ar.Grunt,tag=ar.co.grunt.attack]|   (coroutine, when a wake is due)
  grunt/attack.poll        5 + 5*|@e[type=zombie,tag=ar.Grunt,tag=ar.co.grunt.attack]|   (coroutine, while one waits on a condition)
  every/0 (20t)            3 / 20
  total                    21 + 3*|@e[type=player,scores={ar.t.ready=1..}]| + 14*|@e[type=zombie,tag=ar.Grunt,scores={hp=-2147483648..}]| + 10*|@e[type=zombie,tag=ar.Grunt,tag=ar.co.grunt.attack]| + |@e[type=zombie,tag=ar.Grunt]| + 3 / 20
  scans per tick           4
  with `assume`            1271 + 3*|@e[type=player,scores={ar.t.ready=1..}]| + 3 / 20
  chain limit              65536 (the default)
per event
  on change hp (Grunt)     14
  on Player.kill of Grunt  3
  on trigger ready         3
```

- **`|<selector>|`:** Runtime number of entities matched by the selector. In
  source code (`assume` clauses), write `count(<selector>)`.
- **Coroutine rows:** `<fn>.wake` is the chain of a wake dispatcher on a tick
  when a wake is due, `<fn>.poll` that of the poll on a tick when an instance
  waits on `await until`; each is counted as if due on every tick.
- **`with `assume``:** The `total` with every selector that an `assume` clause
  bounds replaced by its bound; selectors no clause bounds stay symbolic.
- **`per event`:** The chain of one occurrence of each handler. An `on change`
  row here is one firing; its scan is already in `per tick`.
- **`scans per tick`:** Number of selector evaluations per tick that walk every
  loaded entity. `@e` with `type=player`, with `limit = 1`, with a bound `distance`
  or with a box does not count; each counted one costs about 0.03 µs per entity.
- **`(declared: <id>, ...)`:** After the formula, names the `extern fn`s whose
  asserted `cost <= N` the formula counts as `1 + N` per call; the compiler
  does not measure them:

  ```text
  cost ex:run_double = 6 (declared: xl:double)
  cost ex:run_silent = 6 + ?
  ```

  (`tools/programs/extern.seam`: `xl:double` is declared `cost <= 2`,
  `xl:silent` without a bound.)
- **`+ ?`:** Indicates a cost the compiler cannot count: a vanilla `function`
  line or `#tag` of another pack, a call of an `extern fn` declared without
  `cost <= N`, or an unchecked line that calls or forks. Functions whose cost
  contains `?` cannot declare a static `cost <= N` budget.
