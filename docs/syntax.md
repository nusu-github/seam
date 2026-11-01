# Surface syntax

> Status: decided 2026-10-31 (D7; extended by D10, D17, D18, D23 and D24). The language is Seam;
> source files use the extension `.seam`.

Three criteria, applied in this order whenever a choice was open: does it
look like vanilla Minecraft, is it a programming-language convention, and is
it natural English. The places where the criteria disagreed and a judgement
was made are listed in [decisions.md](decisions.md) under D7. The meaning of
every construct is in [spec.md](spec.md); this document only fixes the
spelling.

## 1. Lexical structure

- Source files are UTF-8. Keywords and identifiers are ASCII.
- Comments: `//` to the end of the line, and `/* ... */`, which does not
  nest. `#` is not a comment character: it belongs to score holder names
  and function tags in mcfunction. A pasted `.mcfunction` meets this
  first ([#30](https://github.com/nusu-github/seam/issues/30)).
- Identifiers: `[A-Za-z_][A-Za-z0-9_]*`. By convention entity classes are
  `UpperCamelCase`, everything else `lower_snake_case`, constants
  `UPPER_SNAKE_CASE`. Case carries no meaning.
- Resource locations such as `minecraft:zombie` or `boss_fight:phase2` are
  not tokens. Where the grammar expects a resource location, the parser
  reads `ident [ ":" path ]`, written without spaces; `path` is identifiers
  separated by `/`. Without a namespace the namespace is `minecraft`.
- Integer literals are decimal, without a sign; `-` is the unary operator.
  Float literals have a decimal point: `1.5`. String literals use double
  quotes and the escapes `\"`, `\\`, `\n`; any other escaped character
  stands for itself.
- Time literals follow `/schedule`: `40t` (ticks), `2s` (seconds, 20 ticks
  each), `1d` (days, 24000 ticks).
- Coordinates follow `execute positioned`: `~`, `~1`, `~-1.5`, `^`, `^2`,
  and plain numbers with an optional sign, `-1 64 0`. The number is
  attached to `~` or `^` without a space, so `~ ~1 ~` is three coordinates.
- Selector variables: `@e`, `@a`, `@s`, `@p`, `@n`, `@r`, optionally followed
  by `[` arguments `]` (section 8).
- A statement whose first token is a vanilla command name is a vanilla
  command and runs to the end of the line (section 6.1). Its text is taken
  from the source as written; the tokens above are not applied inside it.
  It may not contain a backtick, and a comment cannot follow it on the
  same line.
- Unchecked command text is inline assembly (section 6.2): one line between
  single backticks, `` `kill @s` ``, or any number of lines between a line
  holding only three backticks and another such line. Nothing inside is
  interpreted, and a line may not contain a backtick.
- Statements end at a line break, at a `;`, or before a `}`, so
  `{ hit(5) }` is a block of one statement. A `;` is the only way to put
  two statements on one line. A line break does not end a
  statement that is incomplete at that point: inside an open `(` or `[`,
  after a binary operator, `=`, or `,`, or when the statement still lacks
  its block. Between `fn` and the body's `{`, line breaks are whitespace,
  so clauses can each take their own line.

Keywords: `anchored`, `as`, `assume`, `async`, `at`, `attach`, `await`,
`break`, `cancel`, `const`, `continue`, `cost`, `detach`, `dyn`, `else`,
`ensures`, `entity`, `enum`, `false`, `fn`, `for`, `if`, `in`,
`invariant`, `let`, `load`, `match`, `namespace`, `nbt`, `old`,
`positioned`, `requires`, `return`, `score`, `start`, `summon`, `tag`,
`this`, `tick`, `true`, `until`, `while`.

`alive`, `count`, `exists`, `min`, `max`, `abs`, `swap`, `float`, `int`,
`len`, `wrapping_add`, `wrapping_sub`, `wrapping_mul`, `sqrt`, `sin`, `cos`, `pow`, `floor`, `ceil`, `round`, `truncate`, `avg`,
`result`, `success`, `of`, `eyes`, `feet` and `Query` are names, not
keywords; they are built in or contextual.

Operators and punctuation: `( ) { } [ ] , : ; . .. -> => ? ! = += -= *= /=
%= == != < <= > >= + - * / % && || ~ ^` and the backtick.

## 2. Program structure

```seam
namespace boss_fight
```

A file starts with its data pack namespace. Everything else is an item:
an entity declaration, a function, a global, a constant, an enum, or an
entry point (`tick`, `load`). Items may appear in any order; names are
resolved across the whole file.

## 3. Entities

```seam
entity Boss : minecraft:zombie {
    score hp: int
    score phase: int
    tag   enraged
    invariant hp >= 0

    fn hit(dmg: int) { ... }
}
```

- `entity Name [ : parent ] { members }`. The parent is another entity
  class, or a vanilla entity type written with its namespace, such as
  `minecraft:zombie`; a bare name is always a class. Without a parent the
  class matches any entity type and consists of its tag alone.
- Fields declare their location ([spec.md](spec.md#33-entities-classes-and-multiplicity)): `score name` holds an `int`;
  `score name: bool` a boolean; `score name: Phase` an enum (section 9);
  `tag name` is a boolean that compiles to an entity tag; `nbt name: type`
  lives in storage keyed by the entity's id ([spec.md](spec.md#34-values-and-locations), D16).
  `score hp: int = 500` gives a default; a field without one starts at 0,
  `false`, or the enum's first variant. A `tag` has no initializer.
- `invariant expr` may appear any number of times. In debug builds it is
  checked on entry to and exit from every method, and at every resume of an
  async method.
- Methods are functions declared inside the block. `this` is the executor
  and is implicit: a method never writes `as`. Field names and method names
  resolve to `this` without a prefix; `this.hp` is also allowed.
- `summon Boss { ... }` is the constructor (syntax 6). It creates an
  entity of the class's vanilla type at the current position, adds the
  tags of the class and its ancestors, sets every field to its default, and runs the block as the new
  entity. A class without a vanilla parent cannot be summoned.

## 4. Functions

```seam
fn pulse() at
    assume count(@e[Boss, distance <= 10]) <= 8
    cost <= 150
{
    for b in @e[Boss, distance <= 10] { b.hit(5) }
}
```

```ebnf
[ async ] fn name ( params ) [ -> type ] [ row ] { clause } block
```

- Parameters are `name: type`, separated by commas.
- `-> type` declares a return value; `return expr` supplies it.
- The row ([spec.md](spec.md#32-context-rows)) comes after the parameters, in this order:
  `as Class` (free functions only), then `at` or `at this`, then
  `in <dimension>`. A function without a row requires nothing. `tick` and
  `load` cannot have a row. A method that writes a bare `at` gets a warning,
  because it usually means `at this`. A method runs as its entity, which
  does not move the position: `execute as` keeps the caller's position, so
  a method that uses `~` or `^` around its own entity must say `at this`.
- Clauses follow the row, in any order, each on its own line or the same
  line: `requires expr`, `ensures expr`, `assume expr`, `cost <= n`. Inside
  `ensures`, `old(expr)` is the value on entry. `requires alive` is the
  built-in check that the executor still exists.
- `assume` states a bound the cost model may use, such as
  `count(@e[Boss]) <= 8`; debug builds check it. `cost <= n` is verified
  statically against the symbolic chain cost; a cost that cannot be bounded
  with the given assumptions is a compile error.
- `async fn` marks a function that may `await`. It may have `requires`,
  `invariant` through its class, `assume` and `cost`; it may not have
  `ensures`. The other restrictions are in [spec.md](spec.md#38-multi-tick-control-flow-flat-async).

## 5. Globals and constants

```seam
score kills: int
score round_active: bool
nbt  log: string
const BASE_DAMAGE = 5
```

Top-level `score` and `nbt` declarations are globals: a `score` global is a
score holder in the compiler's objective, an `nbt` global is a storage
path. An initializer is optional and runs on `load`. `const` is known at
compile time; its type is inferred from the initializer or written as
`const NAME: type = expr`. An enum (section 9) lives in any of the three:
`score phase: Phase = Phase.Idle`, `const START: Phase = Phase.Idle`.

```seam
enum Phase { Idle, Charge = 5, Laser, Exhausted }
```

`enum Name { variants }` declares an enum at the top level: its variants
are names with values, a value written as `= n` (an integer, possibly
negative) or the previous value plus one, the first 0; every value is
distinct. `enum` names share the namespace of classes.

## 6. Statements

| Statement | Form |
|---|---|
| local with a location | `score x: int = expr`, `score x = expr` (an `int`), `nbt f: float = expr`, `const k = expr` |
| command result | `score y = result of <command>`, `ok = success of <command>` |
| world-side name | `let q = @e[Boss, distance <= 10]`, `let a = this.attacker` |
| assignment | `place = expr`, and `+=`, `-=`, `*=`, `/=`, `%=` |
| swap, min, max | `swap(x, y)` (a statement; both arguments are places), `x = min(x, y)`, `x = max(x, y)` |
| call | `hit(5)`, `b.hit(5)`, `pulse()` |
| conditional | `if expr { } else if expr { } else { }` |
| match | `match expr { Idle => { } Charge, Laser => { } _ => { } }`, `match n { 0..10 => { } 10 => { } _ => { } }` |
| binding | `if let b = expr { } else { }`, `if let b = expr at b { }` |
| query loop | `for b in expr { }`, `for b in expr at b { }` |
| integer loop | `for i in a..b { }` (half-open, `b` excluded) |
| while loop | `while expr { }` |
| context block | `at this { }`, `positioned ~ ~1 ~ { }`, `in minecraft:the_nether { }`, `anchored eyes { }` |
| return | `return`, `return expr`, `return result of <command>`, `return success of <command>` |
| loop exit | `break` (range and `while` loops), `continue` (loops and `for b in q`) |
| wait | `await 40t`, `await 2s`, `await until expr` |
| coroutine | `start b.phase2()`, `cancel b.phase2()`, `await phase3()` |
| constructor | `summon Boss`, `summon Boss { }` |
| class change | `attach Boss`, `attach Boss { }`, `detach Boss` |
| vanilla command | `kill @s`, `particle minecraft:flame ~ ~1 ~ 1 1 1 0 50` (6.1) |
| unchecked command | `` `kill @s` ``, or a triple-backtick block (6.2) |

- A `let` only names a world-side value: a query, a relation, or `this`.
  Data declares its location with `score`, `nbt` or `const`; `let x = 5` is
  an error whose help says to write `score x = 5` or `const x = 5`.
  `let me = this` keeps a name for the current executor, so that a fork can
  still reach it; using the name inside the fork is a capture through the
  id score `<ns>.id` ([spec.md](spec.md#33-entities-classes-and-multiplicity), D18): an id for the executor before the
  fork, and a fork over its class filtered by that id at each use.
- Inside `for b in q { }` and `if let b = r { }` the executor is `b`, and
  `this` names it too. `return` is not allowed inside `for b in q { }`
  bodies or `summon` bodies, which run for several entities or for a new
  one; the body of an `if let` runs for one entity, so a `return` may
  leave it, as it may leave the `else`. `await` is allowed in none of
  those bodies, nor inside `at this`, `positioned`, `in`, `anchored` or
  `attach` blocks ([spec.md](spec.md#35-functions-calls-and-forks) and [3.8](spec.md#38-multi-tick-control-flow-flat-async)). Assigning between
  variables of different locations is allowed and is the explicit move of
  [spec.md](spec.md#34-values-and-locations); the declarations make it visible.
- `place` is a local, a global, a field (`hp`, `this.hp`) or a field of a
  bound name (`b.hp`).
- `match expr { arms }` runs the one arm whose pattern holds for the
  value, an `int` or an enum ([spec.md](spec.md#34-values-and-locations), D27). An arm is one or more
  patterns, `,` between them, then `=>` and a block. A pattern is a
  variant, bare (`Idle`) or qualified (`Phase.Idle`), an integer (`5`,
  `-1`), a half-open range (`0..10`, as in `for i in 0..10`), or `_` for
  everything the other arms leave. The arms are disjoint, so their order
  carries no meaning, and an overlap is an error; a `match` over an enum
  without `_` names every variant; a `match` over an `int` without `_`
  does nothing when no arm holds. Each arm is a block of its own:
  `return`, `break` and `continue` propagate out of it as out of an `if`,
  and the executor and position are unchanged. `await` inside an arm is
  not supported in this version. A `match` on a constant keeps only the
  arm it selects.
- `for b in q at b { }`, `if let b = r at b { }` and `at this { }` are the
  ways to obtain `at this`; `for b in q { }` keeps the enclosing position,
  which is then `some`, no longer the executor's ([spec.md](spec.md#32-context-rows)). `at b` and
  `at this` move the dimension too, so a known `in` is forgotten there,
  except when `q` is a selector with `distance`, `dx`/`dy`/`dz` or
  `x`/`y`/`z`, which matches only in the execution dimension, and in an
  `at this` block whose `at` already was `this` ([spec.md](spec.md#32-context-rows)).
- `if let b = this.attacker` binds an `Entity?`; the `else` branch runs
  when the relation is empty. `if let b = expr at b { }` also takes the
  bound entity's position, as `for b in q at b` does. A class is regained
  inside the binding with a filtered `@s`: `if let p = @s[Player] { }`.
- `break` leaves the innermost range or `while` loop; `continue` skips the
  rest of the innermost loop body, in a range loop, a `while` loop or a
  `for b in q` fork. `break` cannot stop a fork, whose other iterations run
  regardless, and neither is allowed in a loop that awaits ([spec.md](spec.md#35-functions-calls-and-forks)).
- `attach Boss { ... }` makes the executor a `Boss` when its vanilla type
  matches and it is not one yet: the class tags, the defaults of the fields
  that are unset, then the block as the new `Boss` at the same position.
  It does nothing to an entity that already is one, so a `tick` may attach
  every player: `for p in @a { attach Adventurer }`. `detach Boss` removes
  the class and its subclasses. Both need an executor ([spec.md](spec.md#33-entities-classes-and-multiplicity)).
- `this.attacker[Player]` narrows a relation to a class, `Player?` here,
  so that `if let p = this.attacker[Player] { }` binds a player.
- `summon Boss { ... }` creates an entity of a class declared in this file
  at the current position, so the statement requires `at`. The block runs
  as the new entity, with row `{ this: Boss, at: this }`; without a block the
  entity is created with its defaults. `summon` followed by anything other
  than a class of this file is the vanilla command.
- `anchored eyes { }` and `anchored feet { }` move the anchor that `^`
  coordinates measure from; the row is unchanged.
- `score y = result of <command>` and `ok = success of <command>` run a
  vanilla command and take its result, or its success as 1 or 0, into a
  score. The command runs to the end of the line as in 6.1. The form is
  allowed only as the right side of an assignment or of a `score`
  declaration, and after `return`, and lowers to `execute store result
  score` or `execute store success score`. `return result of <command>`
  at the top of a function is the game's `return run <command>`, one
  line; `return success of <command>`, a `function` command, or a return
  inside a block go through a register, as `return expr` does ([spec.md](spec.md#35-functions-calls-and-forks), D33).
- `await 40t` suspends for 40 ticks. `await until expr` polls `expr` every
  tick; the word `until` is there so that the polling cost is visible.
- `await f(args)` runs another async function inside this coroutine, as
  its owner, and continues after it ends; the callee is inlined ([spec.md](spec.md#38-multi-tick-control-flow-flat-async)), so it may await, loop and `return`. Only `f()` or `this.f()`: to
  wait on another entity, `start b.f()`. A chain of `await f()` that
  comes back to its start is an error.
- `start` runs an async function as a coroutine and returns at once;
  `cancel` stops it. Both take a call expression.

### 6.1 Vanilla commands

```seam
particle minecraft:flame ~ ~1 ~ 1 1 1 0 50
tellraw @a "The boss is enraged"
scoreboard players set @s hp 0
```

A statement whose first token is a vanilla command name is a vanilla
command, unless its second token is an assignment operator (`=`, `+=`, `-=`,
`*=`, `/=`, `%=`) or a `(`, `.` or `[` written directly after the name. It
runs to the end of the line, or to a `;` or an unmatched `}` that is outside
quotes and outside any `{ }` or `[ ]`, so a one-line block such as
`for b in q { kill @s }` works and SNBT arrays such as `[I; 1, 2]` survive.
So `kill @s` is a command
and `kill(this)` a call; `time = 5` is an assignment and `time set day` a
command. The compiler reads the command against the command tree of Java
Edition 26.3, the game's own description of its command syntax:

- The shape is checked: an unknown subcommand (with the nearest one
  suggested), a missing or an extra argument is an error. The content of
  these argument kinds is checked too: numbers and their bounds, ranges,
  times (`40t`, `2s`), selectors (their keys, `limit`, `sort`, `gamemode`,
  the ranges, and that an argument for one entity or for players gets
  one), resource locations, the `minecraft:` ids of items, blocks, entity
  types, mob effects, particles, attributes and points of interest (with
  the nearest id suggested), objective names, scoreboard operations, and
  coordinates. Everything else is read for its shape only: text
  components, NBT and paths, item components and block states, loot
  tables, dimensions, teams, and the ids of the data-driven registries
  (enchantments, damage types, biomes, ...). Ids in other namespaces and
  `#tags` always pass. A command the compiler cannot express otherwise
  goes in an unchecked command (6.2), which hands it to the game as
  written.
- Its row requirement is inferred from the parsed arguments. A selector
  argument `@s` requires `this`. Relative or local coordinates, `@p`,
  `@n`, and the selector arguments `distance`, `dx`, `dy`, `dz` and
  `sort = nearest` require `at`. A command that acts on the executor when
  its target is left out (`kill`, `clear`, `gamemode <mode>`,
  `tp <destination>`, `effect clear`, `team join`, `trigger`, `spectate`,
  `transfer`) requires `this`, and one that acts at the executor's
  position when its position is left out (`summon <type>`,
  `particle <effect>`, `setworldspawn`, `spawnpoint`, `locate`, `place`)
  requires `at` ([spec.md](spec.md#311-vanilla-commands-in-source)). An `execute` prefix provides what it
  establishes to the rest of its own line: after `as`, the `@s` of the
  command after `run` needs nothing from the function; after `at` or
  `positioned`, neither does a `~`; what the prefix's own arguments need
  (`execute as @e[distance=..5]`) is still required. Quoted text counts
  where the game reads it: the selectors of a message (`say "@s"`
  requires `this`), and the strings a text component resolves against
  the executor, the values of `selector`, of the `name` of a `score`, of
  `entity` and of `block`; other quoted text is text.
- A `kill` of the executor as a whole statement (`kill`, `kill @s`,
  `kill ${this}`, or `kill ${b}` where `b` is the executor) first drops the
  entity's `nbt` record, when its class has `nbt` fields and is not a
  player's: one call of `<class>/drop` before the `kill`. `kill @e[...]`,
  a filtered `kill @s[...]` and a `kill` under an `execute` prefix drop
  nothing; write `for b in @e[Boss] { kill @s }` to drop each record
  ([spec.md](spec.md#33-entities-classes-and-multiplicity)).
- A command that moves the executor (`tp` or `teleport` with `@s` or no
  target, `ride @s mount`, `spreadplayers` on `@s`) does not move the
  position of an `at this` block, which was taken when the block was
  entered. A statement after it in the same block, or in a nested `if`,
  loop or context block of the same executor, that uses the position (a
  `~` or `^`, `@p`, a selector with `distance`, a `summon`, a call of a
  function declared `at`) gets a warning, once per move:
  `` `@s` was moved by `tp`, so the position is no longer the executor's ``,
  with the help to wrap the statements after the move in `at this { }`,
  which takes the new position. To act at the old position on purpose,
  pin it first: `positioned ~ ~ ~ { tp @s ~ ~5 ~  particle ~ ~ ~ }`. A
  `for b in q at b`, an `if let ... at b`, a `summon` block and the
  statements after an `await` take their position afresh, and a line
  whose own `execute at` provides it is not affected. A selector other
  than `@s` that may include the executor (`tp @e[...]`) is not read
  ([spec.md](spec.md#32-context-rows)).
- Names the program declares are their own objective and tag names
  ([spec.md](spec.md#310-entry-points-and-pack-boundaries)), so `hp` in `scoreboard players set @s hp 0` and `enraged`
  in `tag @s add enraged` work as written, and so do the objectives and
  tags of other packs; the compiler translates none of them.
- A `function` argument in the program's namespace names a function of
  this program, `function ns:f` for `fn f` and `function ns:boss/hit` for
  `Boss.hit`: it must be declared (the generated functions are not for
  calling), and its row must be provided where it runs, by the calling
  function's row or by the line's `execute` prefix, so
  `function ns:boss/hit` needs an executor unless it runs under
  `execute as ...` or in a function `as Boss`. `schedule function` runs
  the function as the server, so a function with a row cannot be
  scheduled this way. The call is followed into the cost and the call
  graph. `function other:f` and `function #ns:tag` name other packs'
  functions and pass unread.
- A field name is the name of its objective, shared by every class that
  declares it; two classes that declare the same field name must agree on
  its kind and type (a checker rule still to be written).
- `${expr}` splices an expression: a constant becomes its value, a `score`
  variable or field its place (`#f.x <ns>.seam`, `@s hp`), an expression
  the place of a temporary that holds it, `this`, a bound name or a query
  its selector, and a captured entity a selector that holds for the one
  command ([spec.md](spec.md#311-vanilla-commands-in-source)). A relation cannot be spliced. `dyn ${expr}` puts
  the *value* itself into the text, through a macro: a score, an `nbt`
  value, a constant, a string ([spec.md](spec.md#36-dynamic-features-dyn)); an entity cannot be a `dyn`
  splice.
- In a text component argument (`tellraw`, `title`, `bossbar ... name`,
  `team modify ... displayName`, `scoreboard objectives ... displayname`,
  ...) a splice displays its value: `tellraw @a "HP: ${hp} / ${MAX_HP}"`
  becomes one `tellraw` with the component array
  `["HP: ",{"score":{"name":"@s","objective":"hp"}}," / 500"]`, and a
  splice in component position, `["",{"text":"HP: ","color":"red"},${hp}]`,
  becomes the component object, which is how a colour or style is
  written. A `score` value shows as a `score` component, an `nbt` value
  as a `storage` component (a `string` plainly; a `float` with its `f`
  suffix, as the game writes the tag, so `${int(f * 100.0)}` shows a
  float as fixed-point), an entity as a `selector` component (its name),
  a constant as text; `dyn ${expr}` stays the macro's value ([spec.md](spec.md#311-vanilla-commands-in-source),
  D26). The string is JSON: use double quotes and JSON escapes; a splice
  inside a single-quoted SNBT string is an error. Inside quoted text of
  any other argument (`say "HP: ${hp}"`) only a constant, `dyn ${expr}`
  or an entity may be spliced: a place would land as its text, `@s hp`,
  so the checker rejects it.
- The command counts as the game counts it ([spec.md](spec.md#39-cost-model)): one per
  `execute` modifier and one for the command itself, with every fork
  (`as`, `at`, `positioned as`, `rotated as`, `facing entity`,
  `on passengers`) multiplying what follows it by the selector's count,
  and a `function` or `if function` of this program followed into its
  callee. A command that calls a `function` of another pack has an
  unknown cost (`+ ?`), so a `cost` clause over it is an error. A checked
  command is parsed and its requirement counted; it can still add a class
  tag, reset a field or run a function of the program as another class
  through `execute as`, which the language's guarantees do not follow
  ([spec.md](spec.md#311-vanilla-commands-in-source)).
- `execute` is allowed and taken apart: each subcommand provides to the
  rest of the line what it establishes, forks are counted, and the
  command after `run` (a nested `execute` included) is read the same way.
- A statement that starts with a language keyword is a language statement
  even when the word is also a command: `return` is the language's keyword,
  so `return run <command>` is written `return result of <command>` (the
  same one line) and `return fail`, a function that ends with no result,
  has no spelling. `tag` and `tick` at
  the start of a statement are commands, because their language uses never
  appear inside a body. `summon` followed by the name of an entity class
  declared in the file is the constructor; any other `summon` is the vanilla
  command. `function other:f` calls a function of another pack;
  a function of this program is called as `f()`, or as `function ns:f`
  when a vanilla line needs it. `schedule` is allowed, but `await` is the
  intended way to wait.
- A vanilla command may not contain a backtick, and may not be a macro
  line (`$...`); `dyn` generates those. A comment cannot follow a command
  on the same line: `//` and `/*` inside the command are part of its text,
  because a command may carry them inside JSON or a URL (`https://...`),
  and telling those apart would mean following every argument's own
  quoting. Put the comment on the line above.

### 6.2 Unchecked commands

Inline assembly: text the compiler hands to the game unread.

````seam
`kill @s`

```
bossbar add boss_fight:boss "Boss"
bossbar set boss_fight:boss max 500
```
````

- One line between single backticks, or any number of lines between a line
  holding only three backticks and another such line. The lines are
  emitted as written, after removing the indentation they share and
  dropping empty lines.
- Nothing inside is checked, resolved or spliced. Each line costs one
  command and contributes no row requirement, so the enclosing function
  must declare whatever the lines need.
- Use it for a command the compiler cannot parse yet, or for a command of a
  newer snapshot.

## 7. Expressions

Precedence, lowest first:

| Level | Operators |
|---|---|
| 0 | `dyn`, before a whole expression |
| 1 | `\|\|` |
| 2 | `&&` |
| 3 | `== != < <= > >=` (not chained outside selectors) |
| 4 | `+ -` |
| 5 | `* / %` |
| 6 | unary `-`, `!` |
| 7 | postfix: call `f(x)`, field `a.b`, method `a.b(x)`, index `a[i]` |

- Integer semantics are those of [spec.md](spec.md#34-values-and-locations): `/` and `%` are floor-based,
  overflow and division by zero are contract violations. `wrapping_add`
  and friends are built-in functions.
- `this.attacker`, `this.owner`, `this.vehicle`, `this.target` and the
  other `execute on` relations are fields of type `Entity?`;
  `this.passengers` is a `Query<Entity>`. `rel[Class]` narrows a relation
  to a class with the same multiplicity, `this.attacker[Player]` is a
  `Player?`; a filtered `@s` inside the binding does the same (section 8).
- Built-ins on numbers: `min`, `max`, `abs`. On `float`: `sqrt`, `sin`,
  `cos`, `pow`, `floor`, `ceil`, `round`, `truncate`, `avg`. Conversions:
  `float(i)` and `int(f)`, the latter toward zero; fixed-point goes through
  them, as in `score cents = int(price * 100.0)`. On the world:
  `count(query)`, `exists(query)`. On `string`: `len`. In contracts: `old(expr)` and `result`,
  the return value, in `ensures` only; `alive` in `requires` only.
- `dyn` marks a splice that lowers to a macro function: `dyn ${expr}` in a
  command puts the value itself into the text (6.1, [spec.md](spec.md#36-dynamic-features-dyn)). `dyn` before a
  whole expression parses in the grammar and is rejected by the checker.
  Indexing with `[ ]` narrows a relation when the index is a class name
  (`this.attacker[Player]`); any other index is rejected by the checker.
- Selectors are expressions (section 8). A query is lazy: every use
  re-evaluates it.

## 8. Selectors

```seam
@e[Boss, enraged, hp <= 100, distance <= 10]
@e[Boss, !enraged, limit = 1, sort = nearest]
@a[5 <= distance <= 10]
```

`@var[ arg, ... ]`. Each argument is one of:

| Argument | Meaning | Vanilla |
|---|---|---|
| a class name `Boss` | the class's type filter and tag | `type=zombie,tag=<ns>.Boss` ([spec.md](spec.md#310-entry-points-and-pack-boundaries)) |
| a `tag` field `enraged`, negated `!enraged` | the entity tag | `tag=enraged`, `tag=!enraged` |
| a `score` field with a comparison `hp <= 100` | a score range | `scores={hp=..100}` |
| an enum field with a variant `phase == Idle`, `phase == Phase.Idle` | the variant's value | `scores={phase=0}` |
| a vanilla numeric key with a comparison `distance <= 10`, `level >= 5`, `5 <= distance <= 10` | a range | `distance=..10`, `level=5..`, `distance=5..10` |
| `key = value` | passed through | `limit=1`, `sort=nearest`, `gamemode=creative`, `nbt={...}`, `predicate=ns:id`, `team=red`, `name="x"` |

- Ranges are closed intervals. `<` and `>` on a floating-point key such as
  `distance` are errors; use `<=` and `>=`. On integer keys `hp < 100`
  means `..99`.
- A score field takes `==`, `<`, `<=`, `>` and `>=`; `hp == 100` is
  `scores={hp=100}`. `!=` is not available on scores, because vanilla has no
  negated score range. An enum field takes `==` with a variant, written
  bare or qualified. A tag field is written bare or with `!`. A vanilla key
  takes `=`, and `= !value` where vanilla allows negation.
- In `name <= 10` the name on the left is the key. In a double comparison
  the key is the name in the middle, so a constant bound is written
  `MIN <= distance <= MAX`.
- Field names in a selector are resolved against the class named in the
  same selector; a selector without a class may only use vanilla keys.
- The type of a selector: `@s` without arguments is `this`; `@s[...]`,
  `@p`, `@n` and `@r` are `T?`, because a filter can reject the executor;
  any selector with `limit = 1` is `T?`; everything else is `Query<T>`,
  where `T` is the class named in the selector, `Player` for `@a`, `@p`,
  `@r`, the executor's class for `@s`, and `Entity` for `@e` and `@n`.

## 9. Types

| Type | Values | Location ([spec.md](spec.md#34-values-and-locations)) |
|---|---|---|
| `int` | 32-bit integer | `score`, `nbt`, `const` |
| `bool` | `true`, `false` | `score`, `nbt`, `const` |
| `float` | 32-bit float in NBT | `nbt`, `const` |
| `string` | text; literals, copies, `len`, equality with a literal and display are plain, splices are `dyn`, concatenation is not in the first version (D16, D18) | `nbt`, `const` |
| `Phase` (an `enum`) | one of its variants, an `int` underneath; assignment, `==` and `!=` with a variant or a value of the same enum, `match`, the selector comparison `phase == Idle`, and `int(e)` for its value; no arithmetic, no ordering (D27) | `score`, `nbt`, `const` |
| `Boss` | exactly one entity, as the executor | none, context only |
| `Boss?` | zero or one entity: `@p`, `limit = 1`, a filtered `@s`; a relation is `Entity?` | none, bound with `if let` |
| `Query<Boss>` | zero or more entities, re-evaluated at use | none, bound with `for` |

`Entity` and `Player` are built-in classes; vanilla entity types are
available as `minecraft:zombie` and the like in parent position.

A variant is written `Phase.Idle`. The bare name `Idle` is allowed only
where the enum is already known: as a `match` pattern and on the right of
a selector comparison. `phase = Idle` is an error whose help gives the
full name. A place of an enum type without an initializer starts at the
first variant.

## 10. Grammar

Informal EBNF. `NL` is a statement-ending line break, a `;`, or the
position before a `}`. Tokens in capitals are lexical.

```ebnf
program     = "namespace" ident NL { item } ;
item        = entity | function | global | constant | enum | entry ;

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
            | "return" [ expr ] NL
            | "await" TIME NL
            | "await" "until" expr NL
            | "await" call NL
            | ( "start" | "cancel" ) call NL
            | COMMAND NL                        (* 6.1 *)
            | RAW NL | RAWBLOCK NL              (* 6.2 *)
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
call        = postfix ;                      (* must end in args *)
primary     = INT | FLOAT | STRING | "true" | "false" | "this" | ident
            | selector | "(" expr ")" | "old" "(" expr ")" ;

selector    = SELECTOR [ "[" [ sel_arg { "," sel_arg } ] "]" ] ;
sel_arg     = ident                           (* class or tag field *)
            | "!" ident
            | ident cmp_op add_expr
            | add_expr cmp_op ident cmp_op add_expr   (* 5 <= distance <= 10 *)
            | sel_key "=" sel_value ;
sel_key     = ident | "tag" | "nbt" ;         (* vanilla keys that are keywords *)
sel_value   = ident | resource | [ "-" ] ( INT | FLOAT ) | STRING | "!" sel_value
            | NBT ;                           (* `{...}` passed through *)

type        = "int" | "float" | "bool" | "string"
            | ident                               (* an enum, or a class *)
            | ident "?" | "Query" "<" ident ">" ; (* a class *)
resource    = ident [ ":" ident { "/" ident } ] ;
coord       = REL | LOCAL | [ "-" ] ( INT | FLOAT ) ;
```

## 11. Correspondence with the specification

[spec.md](spec.md) and [internals.md](internals.md) use the spellings of this
document throughout. The one difference is in cost formulas, which write a
selector's count as `|@e[...]|`, as `seam cost` prints it; in source it is
`count(@e[...])`. D7 in [decisions.md](decisions.md) gives the reasons for the
spellings that replaced the first sketch's placeholders (`spawn f()`,
`Boss[]`, `@cost` and `@assume` attributes).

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
    // Unchecked: the compiler does not read these two lines.
    ```
    bossbar add boss_fight:boss "Boss"
    bossbar set boss_fight:boss max 500
    ```
}
````

`burst()` inside `phase2` type-checks because the row after an `await` is
`{ this: Boss, at: this }`; the same call inside `hit` would be rejected,
because `hit` has no `at`. `cost <= 150` holds: `pulse` costs
`3 + 17 * count(@e[Boss, distance <= 10])` as the game counts ([spec.md](spec.md#39-cost-model)): the call, the hoisted argument and the `as`, then seventeen per
boss, because `hit` sets `hp`, tests the `if` with two conditions, starts
`phase2` and binds the attacker in the same chain; `seam cost` lists the
parts. The assumption bounds the count by 8, so 139 at most; every build checks
that bound, and a debug build also checks the assumption at run time. `summon Boss` in `spawn_boss` needs that
function's `at`, and
its block runs as the new boss, whose `hp` starts at the field's default.
`gametime = result of time query gametime` is the seam in the other
direction: one `execute store result score`.
