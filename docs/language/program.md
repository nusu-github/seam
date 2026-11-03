# Programs and Files

This page describes a program as a whole: its files and `import`, the
namespace, the top-level items, the two kinds of names (entities and values),
the entry points and the order the game runs them in, the names other packs
can see, and the output directory. The pages that follow describe each item;
[Command-Line Reference](../cli.md) describes the build.

## Files and `import`

A program is a root file and the files it imports. The root file begins with
a `namespace` declaration, followed by any `import` declarations and the
top-level items in any order. An imported file may omit `namespace` and then
belongs to the root file's namespace, so that a library file can be imported
into any program without edits:

```seam
namespace arena

import "waves"          // waves.seam next to this file
import "lib/zone"       // lib/zone.seam (namespace `arena`)
```

Every declaration of every file is visible across the whole program.

## Top-level items

| Item | Form | Page |
|---|---|---|
| **Import** | `import "<path>"` | this page |
| **Entity class** | `entity Name [: Parent] { ... }` | [Entities](entities.md) |
| **Function** | `[async] fn name(...) [-> type] [when expr] [row] [clauses, poll every <time>] { ... }` | [Functions and Context Rows](functions.md), [Coroutines](coroutines.md) |
| **External function** | `extern fn [#]ns:path() [-> int] [row] [cost <= N]` | [Functions and Context Rows](functions.md) |
| **Global variable** | `score x: int [in "..."] = 0`<br>`nbt s: string = "hi"` | [Values and Locations](values.md) |
| **Constant** | `const NAME [: type] = expr` | [Values and Locations](values.md) |
| **Enumeration** | `enum Name { Variant1, Variant2 = 5 }` | [Values and Locations](values.md) |
| **Entry point** | `tick { ... }`<br>`load { ... }`<br>`every <time> { ... }` | this page, [Events and Periodic Entries](events.md) |
| **Event handler** | `on Player.<event> [filter] [at this] [cost <= N] { ... }`<br>`on trigger <name>[(v: int)] [at this] [cost <= N] { ... }` | [Events and Periodic Entries](events.md) |
| **Record sweep** | `sweep every <time> [grace <time>]` | [Entities](entities.md) |

## Entities and values

A program names two kinds of things, and they do not mix:

- **Entities** are execution targets: the executor `this`, a selector, a
  relation such as `this.attacker`. They are bound with `let`
  (`let b = this.attacker`, `let q = @e[Boss]`, `let me = this`) or entered
  with `for` and `if let` ([Entities](entities.md)).
- **Values** are data: `int`, `float`, `bool`, `string`, and enums. Every
  value declares where it lives, `score`, `nbt` or `const`; there is no
  location-free `let x = 5` ([Values and Locations](values.md)).

Values and commands cross in both directions. A value reaches a command
through a splice (`${expr}`, `dyn ${expr}`), a branch condition (`if`,
`while`, `match`, `when`), or `await`. A command reaches a value through
`result of <command>`, `success of <command>`, `count(<query>)`,
`exists(<query>)`, and a read of an entity field.

## Entry points

The game enters the program through `tick` and `load` blocks, `every` blocks,
`on` handlers, and the wake-ups of coroutines. Any file may declare `load`,
`tick`, `every` and `on` items. Within one server tick the phases run in this
order:

| Order | Phase | Run by |
|---|---|---|
| 1 | Action handlers (`on <PlayerClass>.<action>`) | The game, at the moment of the player's action |
| 2 | Scanned handlers (`leave`, `join`, `death`, `stat`, `on trigger`) | The start of `<ns>:tick` |
| 3 | Change handlers (`on change <field>`) | `<ns>:tick`, right after the scanned handlers |
| 4 | The `tick { ... }` blocks | The rest of `<ns>:tick` |
| 5 | Scheduled entries (`every <time>`, coroutine wake-ups, the record sweep) | The game's schedule queue, after `#minecraft:tick` |

So a score written in a `tick` block fires its change handler on the next
tick, while a score written in an action handler, which runs before
`<ns>:tick`, is seen by the change handler of the same tick.

`load` and `tick` blocks of several files run one after another in
depth-first import order, imported files first. That order follows the
import graph and moves with it, so a `load` that needs another file's state
calls that file's initializer (`init_zone()`) rather than counting on the
library's `load` having run.

## Other packs and load order

The game runs `#minecraft:load` in data pack order, so `load` sees what
another pack's `load` set up only when that pack comes first. `tick`,
`every` and ordinary functions may call another pack at any time;
[Migrating a Data Pack](../migration.md#_4-calling-external-mcfunction-files-and-libraries-from-seam)
gives the steps that put a pack before the Seam pack in an existing world.

## Public names

The names below are stable across builds, so vanilla commands and other
packs use them directly:

| Declared | Public name |
|---|---|
| `fn f()` | Function `<ns>:f` |
| `fn hit()` in `entity Boss` | Function `<ns>:boss/hit` (class name in lower case) |
| `tick { ... }`, `load { ... }` | Functions `<ns>:tick` and `<ns>:load`, in `#minecraft:tick` and `#minecraft:load` |
| `entity Boss` | Entity tag `<ns>.Boss` |
| `score hp: int`, `tag enraged` on a class | Objective `hp`, tag `enraged`; or the name given by `in "<name>"` ([Entities](entities.md#rules): physical names) |
| `score x: int in "<holder> <obj>"` | Holder `<holder>` in objective `<obj>`; with `in "<obj>"`, holder `#<name>` in `<obj>` |

Every other generated name, among them handler and periodic functions
(`<ns>:on/...`, `<ns>:every/<n>`), helper functions (`.body`, `.k<n>`,
`.m<n>`, `.arm<n>`, `.every`, `.end`, `_ev/`, `_rt/`, `_dbg/`), objectives
(`<ns>.seam`, `<ns>.id`, `<ns>.co.*`, `<ns>.ev.*`, `<ns>.t.*`,
`<ns>.prev.*`) and the `$`-prefixed holders in `<ns>.seam`, belongs to the
compiler and may change between builds
([Compiler Internals 3.1](../internals.md#_3-1-naming-and-runtime-layout)).

## The output directory

`seam build <root.seam> -o <out>` owns `<out>/data/<ns>/function/` and
`<out>/data/<ns>/advancement/on/` and clears both before writing. Hand-written
files (predicates, loot tables, structures, dialogs, enchantments, item
modifiers, functions) stay in a separate directory and are merged at build
time with `--merge <pack-dir>` ([Command-Line Reference](../cli.md#seam-build),
[Migrating a Data Pack](../migration.md#_1-combining-directories-with---merge)).

## Rules

1. **Root file.** A program is the root file given to `seam check`,
   `seam build` or `seam cost` and the files it imports. The root file
   declares `namespace <ns>`.
2. **Imports.** `import "<path>"` reads the file at `<path>` relative to the
   importing file; the `.seam` extension may be omitted. `import`
   declarations stand at the top of a file, after `namespace` when there is
   one. Imports are transitive, each file is read once, and an import cycle
   is allowed.
3. **One namespace.** An imported file omits `namespace` or declares the
   root file's namespace; a different namespace is an error. Every top-level
   declaration of every file is visible in every file; there is no
   visibility modifier.
4. **Entry points.** Any file may declare `load`, `tick`, `every` and `on`
   items. The `load` blocks run one after another in depth-first import
   order, imported files before the importing file, and so do the `tick`
   blocks. Nothing else orders them.
5. **Order within a tick.** Action handlers run when the action happens.
   `<ns>:tick` runs the scanned handlers, then the change handlers, then the
   `tick` blocks. Scheduled entries run after `#minecraft:tick`. A score
   written in a `tick` block is a change on the following tick; a score
   written in an action handler is a change on the same tick.
6. **Load order.** `#minecraft:load` runs in data pack order; `load` sees
   another pack's state only when that pack is ordered before the Seam pack.
   A pack found in the world's `datapacks` folder for the first time is
   enabled after the packs already enabled, several new packs in ascending
   order of their `file/<name>`, and the world keeps each enabled pack's
   position across restarts and later additions.
7. **Shared objectives.** `load` creates every objective the program uses,
   bound ones included, with `scoreboard objectives add <obj> dummy`, which
   changes nothing when the objective exists. When the Seam pack loads before
   the pack that owns an objective, that pack's own `add` fails and the
   objective stays `dummy`, whatever criterion the owner gives it; an
   objective counted by a criterion therefore needs its owner ordered before
   the Seam pack.
8. **Stable public names.** A free function `f` is `<ns>:f`; a method `hit`
   of class `Boss` is `<ns>:boss/hit`; the entry points are `<ns>:tick` and
   `<ns>:load`; the class tag of `Boss` is `<ns>.Boss`; a `score` or `tag`
   field is its bare name or its `in "..."` name; a global `score` with
   `in "<holder> <obj>"` is `<holder>` in `<obj>`, with `in "<obj>"` the
   holder `#<name>` in `<obj>`. These do not change between builds.
9. **Compiler-owned names.** Every other generated function, objective, tag,
   storage and holder belongs to the compiler and may change between builds.
10. **Output directory.** `seam build` owns `<out>/data/<ns>/function/` and
    `<out>/data/<ns>/advancement/on/`, clears both before writing, and warns
    for each file of an earlier build it removed. With `--merge <pack-dir>`,
    repeatable, a tag file (`data/*/tags/**/*.json`) written by both sides
    has its `values` merged, `<pack-dir>/pack.mcmeta` is ignored with a
    warning, and any other path written by both sides is an error, found
    before anything is written.
