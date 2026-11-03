# Cheatsheet

Every form on one page, each with the page that holds its rules.

## Program ([Programs and Files](program.md))

| Form | Meaning |
|---|---|
| `namespace arena` | The pack's namespace; first line of the root file |
| `import "lib/zone"` | Reads `lib/zone.seam` relative to this file; it may omit `namespace` |
| `tick { ... }`, `load { ... }` | Run every tick, on load |
| `every 1s { ... }` | Runs every period ([Events](events.md)) |
| `sweep every 10s grace 7d` | Deletes the records of entities gone for the grace ([Entities](entities.md)) |

## Keywords ([Lexical Structure](lexical.md))

`anchored as assume async at attach await break cancel const continue cost
detach dyn else ensures entity enum extern false fn for if import in
invariant let load match namespace nbt old positioned requires return score
start summon tag this tick true until when while`

Contextual: `on of by advancement trigger change every sweep poll grace
alive count exists min max abs swap float int len wrapping_add wrapping_sub
wrapping_mul sqrt sin cos pow floor ceil round truncate avg result success
eyes feet Entity Player Query`

Time literals: `40t` (ticks), `2s` (20 ticks each), `1d` (24,000 ticks each).

## Entities ([Entities](entities.md))

| Form | Meaning |
|---|---|
| `entity Boss : minecraft:zombie { ... }` | A class over a vanilla type; `@e[Boss]` is `@e[type=zombie,tag=<ns>.Boss]` |
| `entity Elite : Boss { ... }` | A subclass; `entity Marked { ... }` a class over any entity |
| `score hp: int in "boss_hp" = 500` | A per-entity score (`int`, `bool`, an enum); `in` names the objective |
| `tag enraged in "boss.enraged"` | A per-entity `bool` kept as an entity tag |
| `nbt title: string = "Ancient King"` | A per-entity value in the entity's record |
| `invariant hp >= 0` | Checked in `--debug` builds around every method |
| `on change hp at this { ... }` | A change handler ([Events](events.md)) |
| `fn hit(dmg: int) when hp > 0 { ... }` | A method; `this` is the entity |
| `summon Boss { ... }`, `attach Boss { ... }`, `detach Boss` | Constructor, attachment, detachment |
| `this.attacker`, `.controller`, `.leasher`, `.origin`, `.owner`, `.target`, `.vehicle` | Relations of type `Entity?`; `this.passengers` is `Query<Entity>` |
| `this.attacker[Player]` | The relation narrowed to a class |
| `let me = this` | Captures the executor for use inside a fork |

## Values ([Values and Locations](values.md))

| Form | Meaning |
|---|---|
| `score kills: int = 0` | A global score; `in "$in mylib.io"` or `in "mylib.calls"` binds a holder and objective |
| `nbt last_winner: string = "none"` | A global in storage |
| `const BASE_DAMAGE: int = 5` | A compile-time constant; the type may be inferred |
| `enum Phase { Idle, Charge = 5, Laser }` | An `int`-backed enumeration |
| `int`, `bool`, `float`, `string`, `<Enum>` | Value types; `float` and `string` live in `nbt` or `const` only |
| `<Class>`, `<Class>?`, `Query<<Class>>` | One entity, zero or one, zero or more |

## Functions ([Functions and Context Rows](functions.md))

| Form | Meaning |
|---|---|
| `fn pulse() at { ... }` | A free function needing a position |
| `fn hit(dmg: int) -> bool when hp > 0 at this requires dmg > 0 { ... }` | Parameters, return type, guard, row, clauses, in that order |
| `as Boss`, `at`, `at this`, `in minecraft:the_nether` | The context row: executor, position, dimension |
| `extern fn #mylib:hooks() cost <= 18` | A function or tag of another pack; called as `#mylib:hooks()` |
| `async fn phase2() at this poll every 5s { ... }` | A coroutine ([Coroutines](coroutines.md)) |

## Clauses ([Contracts and Cost](contracts.md))

| Clause | Meaning |
|---|---|
| `requires expr` | Precondition, checked in `--debug` builds; `requires alive` checks that `@s` exists |
| `ensures expr` | Postcondition; may read `result` and `old(expr)` |
| `assume count(q) <= k` | Bounds a selector for `cost`; checked in `--debug` builds |
| `cost <= N` | Static bound on the chain cost |

## Statements ([Statements and Expressions](statements.md))

| Form | Meaning |
|---|---|
| `score x = expr`, `nbt f: float = expr`, `const k = expr` | A local with its location |
| `let q = @e[Boss]`, `let a = this.attacker`, `let me = this` | An entity binding |
| `score y = result of <command>`, `ok = success of <command>` | A command's result or success |
| `place = expr`, `+=`, `-=`, `*=`, `/=`, `%=` | Assignment |
| `swap(a, b)` | Swaps two places |
| `pulse()`, `b.hit(5)`, `#mylib:hooks()` | Calls |
| `if c { } else if c { } else { }` | Branch |
| `const if c { } else { }` | Compile-time branch |
| `match e { Idle => { } 0..10 => { } _ => { } }` | Pattern match |
| `if let b = this.attacker at b { } else { }` | Binds zero or one entity |
| `for b in @e[Boss] at b { }` | Forks over a query |
| `for i in 0..10 { }`, `const for i in 0..10 { }` | A range loop; unrolled at compile time |
| `while c { }` | Loop (unbounded in `seam cost`) |
| `at this { }`, `positioned ~ ~1 ~ { }`, `in minecraft:the_nether { }`, `anchored eyes { }` | Context blocks |
| `return`, `return expr`, `return result of <command>` | Exit |
| `break`, `continue` | Loop control |
| `await 40t`, `await until c`, `await f()` | Suspend ([Coroutines](coroutines.md)) |
| `start b.f()`, `cancel b.f` | Start, cancel a coroutine |
| `particle minecraft:flame ~ ~1 ~ 1 1 1 0 50` | A vanilla command ([Vanilla Commands](commands.md)) |
| `` `kill @s` ``, ` ``` ... ``` ` | An unchecked command, emitted verbatim |

Operators, lowest to highest: `dyn`, `\|\|`, `&&`, comparisons, `+ -`,
`* / %`, unary `- !`, postfix.

## Built-ins ([Statements and Expressions](statements.md))

| Group | Names |
|---|---|
| Integer and general | `min`, `max`, `abs`, `swap`, `wrapping_add`, `wrapping_sub`, `wrapping_mul` |
| Float | `sqrt`, `sin`, `cos`, `pow`, `floor`, `ceil`, `round`, `truncate`, `avg` |
| Conversion | `float(i)`, `int(f)`, `int(enum)` |
| World and strings | `count(q)`, `exists(q)`, `len(s)` |
| Contracts | `old(e)`, `result`, `alive` |

## Splices ([Vanilla Commands](commands.md))

| Form | Meaning |
|---|---|
| `${BASE_DAMAGE}` | A constant's text |
| `${hp}`, `${hp / 2}` | A score as `<holder> <objective>` |
| `${v}` | An `nbt` value as `storage <id> <path>` |
| `${this}`, `${b}`, `${q}`, `${me}` | A selector |
| `dyn ${expr}` | A macro argument |
| `tellraw @a "HP: ${hp}"` | A text component |

## Selectors ([Selectors](selectors.md))

| Form | Meaning |
|---|---|
| `@e[Boss, enraged, hp <= 100, distance <= 10]` | Class, tag field, score field, range key |
| `@e[Boss, !enraged, phase == Idle, limit = 1, sort = nearest]` | Negated tag, enum field, limit (makes it `T?`), vanilla key |
| `@a[x = 0, y = 64, z = 0, dx = 15, dy = 10, dz = 15]` | A box from a fixed origin; needs no `at` |
| `10 <= hp <= 50`, `5 <= distance <= 10` | Closed ranges |
| `@s`, `@s[Player]`, `@p[...]`, `@n[...]`, `@r[...]` | `T`, `T?`, `T?` |

## Events ([Events and Periodic Entries](events.md))

| Form | Fires |
|---|---|
| `on Player.kill of Boss { }`, `.killed by`, `.hurt by`, `.consume`, `.place`, `.use_on`, `.inventory`, `.dimension`, `.sleep`, `.tame`, `.trade` | Per occurrence |
| ``on Player.advancement <trigger> `{...}` { }`` | Per occurrence, any trigger |
| `on Player.death { }`, `.join`, `.leave`, `.stat <criterion>` | Per tick, by a scan |
| `on trigger start_wave(v: int) { }` | Per tick, by a scan |
| `on change hp { }` | Per tick, inside a class |
| `every 1s { }` | Per period |
