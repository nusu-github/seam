# Migrating a Data Pack

This guide shows how to adopt Seam incrementally in an existing Minecraft Java
Edition 26.3 data pack without a "flag day" rewrite.

The workflow is straightforward:

1. Keep your existing data pack in its own directory (`old-pack/`).
2. Write new or migrated logic in `.seam` files and combine both into one output
   pack at build time with `seam build ... --merge old-pack/`.
3. Call across the boundary using stable function names, `extern fn`
   declarations, and `in "..."` scoreboard/tag bindings.
4. Lift existing `.mcfunction` files into Seam one function at a time, starting
   with the functions that benefit most from context checking, coroutines, event
   handlers, or static cost budgets.

## 1. Combining directories with `--merge`

`seam build` compiles a `.seam` program into a data pack directory. When you
pass `--merge <dir>` (which may be repeated for multiple directories), the
compiler merges your hand-written pack alongside the generated files:

```sh
seam build boss_fight.seam -o <world>/datapacks/my_pack --merge old-pack/
```

Here is how `seam build --merge` handles files:

| File type | Behavior |
|---|---|
| Hand-written functions, loot tables, predicates, advancements, dialogs, enchantments, recipes, structures | Copied byte-for-byte from `old-pack/data/...` into the output directory. |
| Function tag JSON (`data/minecraft/tags/function/tick.json`, `load.json`, etc.) | If both Seam and the merged pack write the same tag file, their `values` arrays are combined automatically. |
| `pack.mcmeta` | The compiler's generated `pack.mcmeta` (format `121.0`) is used; `old-pack/pack.mcmeta` is ignored, and with it its `overlays` list. |
| Path collisions | Any other file path written by both sides is a build error, preventing a hand-written file from silently shadowing a generated function or advancement. |

Every other file is copied whatever its path, so two kinds of directory reach
the output and are never read:

- **Overlay directories** (`overlay_121/data/<ns>/function/...`, say) apply
  only when `pack.mcmeta` lists them under `overlays`, and the generated
  `pack.mcmeta` lists none. Each function then runs from its base `data/`
  copy, which may be the one written for an older version.
- **Plural folders of before 1.21** (`data/<ns>/functions/`,
  `tags/functions/`, `advancements/`, `loot_tables/`, ...). 26.3 reads only
  the singular names (`function/`, `tags/function/`, ...), so code that
  exists only under `functions/` disappears without an error.

Before merging such a pack, pick the 26.3 copy of each file: flatten the
overlay that applies to format 121 into `data/`, delete the other overlay
directories, and move anything that exists only under a plural folder to
its singular name, then delete the plural folder.

> [!WARNING]
> **Output directory ownership:** The directories `<out>/data/<ns>/function/` and `<out>/data/<ns>/advancement/on/` belong to the compiler and are cleared before each build so renamed functions or removed event handlers do not leave stale files behind. **Never edit files directly inside the `-o` output directory**—keep all hand-written files inside your `--merge` source directory.

## 2. Public naming and ABI boundary

Seam generates predictable, human-readable names for top-level declarations and
lets you bind exact scoreboard objectives, holders, and tags with `in "..."` so
your existing `.mcfunction` files can interact with Seam code directly:

| Declared in Seam | Generated / Bound in data pack |
|---|---|
| `fn pulse()` | Function `<ns>:pulse` |
| `fn hit()` inside `entity Boss` | Function `<ns>:boss/hit` (class name in lowercase) |
| `tick { ... }`, `load { ... }` | Functions `<ns>:tick` and `<ns>:load` (registered in `#minecraft:tick` and `#minecraft:load`) |
| `entity Boss : minecraft:zombie` | Entity tag `<ns>.Boss` (selectors expand `@e[Boss]` to `@e[type=zombie,tag=<ns>.Boss]`) |
| `score hp: int` on an entity class | Scoreboard objective `hp` (or `<obj>` when written `score hp: int in "<obj>"`) |
| `tag enraged` on an entity class | Entity tag `enraged` (or `<tag>` when written `tag enraged in "<tag>"`) |
| `score x: int in "$in old_pack.vars"` | Score holder `$in` in objective `old_pack.vars` |

> [!NOTE]
> **Compiler-internal names:** Generated helper functions (`.body`, `.k<n>`, `.m<n>`, `.arm<n>`, `.<n>`, `on/*`, `every/*`, `_ev/*`, `_rt/*`, `_dbg/*`), internal objectives (`<ns>.seam`, `<ns>.id`, `<ns>.co.*`, `<ns>.ev.*`, `<ns>.t.*`, `<ns>.prev.*`), and `$`-prefixed score holders in `<ns>.seam` belong to the compiler and may change between builds. Do not call or read them from hand-written functions.

## 3. Calling Seam from vanilla `.mcfunction`

Every generated `.mcfunction` file begins with a header comment showing its
required execution context row, for example:

```mcfunction
# boss_fight:boss/burst  { this: Boss, at: this }
```

When calling a Seam function from a hand-written `.mcfunction`, provide the
context listed in its header:

```mcfunction
# Calling a method of Boss declared `at this`
execute as @e[type=zombie,tag=boss_fight.Boss] at @s run function boss_fight:boss/burst

# Calling a free function declared `fn pulse() at`
execute positioned 0 64 0 run function boss_fight:pulse

# Calling a free function with no context row (`fn reset_arena()`)
function boss_fight:reset_arena
```

Function parameter registers are internal to the compiler. To pass values from
vanilla `.mcfunction` into Seam, read shared entity scores (`score` fields on a
class) or global scores bound with `in "<holder> <objective>"`.

## 4. Calling external `.mcfunction` files and libraries from Seam

You can call functions in another namespace or `#function_tag` either directly
via a vanilla `function` command or through a typed `extern fn` declaration:

```seam
// Bind the other pack's scoreboard registers
score lib_in:  int in "$in mylib.io"
score lib_out: int in "$out mylib.io"

// Declare its functions and function tags with the row and the cost bound
// their author asserts
extern fn mylib:double() cost <= 2
extern fn #mylib:hooks() cost <= 6
extern fn old_pack:boss/death_effects() as Boss at this cost <= 12

fn boss_died() as Boss at this cost <= 35 {
    lib_in = 21
    mylib:double()
    #mylib:hooks()
    old_pack:boss/death_effects()
}
```

- **Declared external functions (`extern fn`):**
  `extern fn [#]ns:path() [-> int] [row] [cost <= N]` lets the compiler verify
  that callers satisfy `row` (`as`, `at`, `in`), read an integer return value
  when `-> int` is specified (`score r = other:compute()`; the target is set to
  `0` first, since a function that does not `return` leaves it untouched), and
  include `1 + N` (marked `(declared: <id>)` in `seam cost`) when verifying
  `cost <= M` budgets. The bound is the declaration's claim: nothing measures
  it. An `extern fn` takes no parameters; values cross through bound registers
  as above.
- **Undeclared external calls (`function other_ns:path`):**
  Accepted as-is in vanilla command statements with unknown cost (`+ ?`). The
  statement `function other_ns:path` alone, for a declared `extern fn`, still
  runs, with a warning that points at the declaration and suggests
  `other_ns:path()`, the same call with the row check and the declared cost.
- **Entry points with macro arguments:** an `extern fn` has no parameters, so a
  function or tag that takes macro arguments, such as Bookshelf's
  `function #bs.raycast:run {with:{max_distance:10}}`, is called with the
  vanilla line, as in `tools/programs/bookshelf.seam`; its cost is `+ ?` and
  its outputs are read with `result of scoreboard players get ...`.
- **Load order:** `load` runs in data pack order, so it should not call another
  pack's functions; `tick`, `every` and ordinary functions may. `load` does
  create the objectives that `in "..."` binds, as `dummy`; when it runs first,
  the other pack's own `scoreboard objectives add` fails. For a `dummy`
  objective that loses only the other pack's display name. For an objective
  the other pack creates with a criterion (`deathCount`, a statistic), it stays
  `dummy` for good and never counts. Order that pack before the Seam pack.
  The server appends a pack it finds for the first time after the packs
  already enabled, several new packs in ascending order of their
  `file/<name>`, and level.dat keeps that position across restarts and later
  additions (`tools/scenarios/bookshelf.txt`). On a fresh world, name the
  files so that the other pack sorts first.
  An installed pack is already enabled, and `datapack enable ... before ...`
  refuses it, so: `/datapack disable "file/<pack>"`, then
  `/scoreboard objectives remove <obj>` if Seam already created it, then
  `/datapack enable "file/<pack>" before "file/<seam pack>"`, which reloads
  with the other pack's `load` first. Removing the objective before the
  `disable` does not work: `disable` reloads, and Seam's `load` creates it
  again.

## 5. Lifting functions one at a time

When migrating a complex `.mcfunction` file into Seam, start by pasting its
contents inside a triple-backtick (` ``` `) unchecked command block. Declare the
function's context row to match how callers invoke it (`execute as ... at @s`
becomes `as Boss at this`):

````seam
fn pulse() as Boss at this {
    ```
    particle minecraft:flame ~ ~1 ~ 1 1 1 0 50
    scoreboard players remove @s hp 5
    execute if score @s hp matches ..0 run function old_pack:boss/die
    ```
}
````

Everything inside ` ``` ... ``` ` is emitted verbatim. Each plain command line
counts `1` toward `chain` cost, while a line that calls `function` or forks via
`execute` marks the function's cost as unknown (`+ ?`) until lifted. Build and
test: the pack behaves identically to before.

Next, move lines out of the backtick fence one by one so the compiler can
type-check and optimize them:

### Step 1: Comments (`#` → `//`)

In Seam, `#` is reserved for fake player score holders (`#timer`), function
tags (`#minecraft:tick`), and registry tags (`#minecraft:logs`), so comments use
`//` (on their own line or after whitespace at the end of a command) or
`/* ... */`.

```seam
// Spawns flame particles around the boss
particle minecraft:flame ~ ~1 ~ 1 1 1 0 50 // trailing comment
```

### Step 2: Macro lines (`$(x)`) → Splices (`${expr}` and `dyn ${expr}`)

Replace manual macro functions and `with storage` boilerplate with inline
splices:

- When splicing a score holder, storage path, selector, constant, or `tellraw`
  text component, use `${expr}` (zero macro overhead):
  ```seam
  scoreboard players set @s hp ${initial_hp}
  tellraw @a "Boss HP: ${hp}"
  ```
- When splicing a runtime value as raw command text (such as a dynamic
  coordinate, resource ID, or particle count), add `dyn`:
  ```seam
  particle minecraft:flame ~ ~${dyn height} ~ 0 0 0 0 10
  ```
  The compiler generates the helper macro function and `with storage` arguments
  automatically.

> [!TIP]
> **Macro cache awareness:** Minecraft caches up to 8 distinct argument combinations per macro function (`MacroFunction.MAX_CACHE_ENTRIES`). `dyn ${expr}` is fast when argument values repeat across calls, but splicing a value that takes a new value every tick (such as a continuously varying `float`) misses the cache and re-parses the command on every call (~18× a scoreboard operation). Prefer entity movement (`tp @s`) or fixed steps when running in hot per-tick loops.

### Step 3: `return run` → `return result of`

Seam uses `return` as its language keyword. To return the integer result or
success of a vanilla command, write `return result of <command>` or
`return success of <command>`:

```seam
fn query_daytime() -> int {
    return result of time query daytime
}
```

At the top level of a function, `return result of <command>` compiles to a
single `return run <command>` line.

### Step 4: Entity fan-out (`execute as ... run function`) → `for`, `if let`, and `when`

Replace manual `execute as` helper functions with `for` and `if let` blocks (or
`when` guards on methods, which hoist selector conditions automatically):

- **Before (`.mcfunction` across two files):**
  ```mcfunction
  execute as @e[type=zombie,tag=boss_fight.Boss,distance=..10] at @s run function boss_fight:boss_tick
  ```
- **After (`.seam` in one block):**
  ```seam
  for b in @e[Boss, distance <= 10] at b {
      b.hit(5)
  }
  ```

### Step 5: Per-entity objectives and tags → `entity` fields

Declare the objectives and tags your entities already use as `score` and `tag`
fields on an `entity` class (using `in "..."` if the existing objective or tag
name differs from the field identifier):

```seam
entity Boss : minecraft:zombie {
    score hp: int in "boss_hp" = 500
    tag   enraged in "boss.enraged"
}
```

Your unmigrated `.mcfunction` files can continue reading and writing
`@s boss_hp` and `@s[tag=boss.enraged]` without changes.

> [!WARNING]
> **Migrating storage (`nbt`) fields:** Unlike `score` and `tag` fields, an `nbt` field on an `entity` class is stored in the compiler's per-entity record (`<ns>:seam/e/<id>`). When moving a custom storage path into an entity `nbt` field, migrate all readers and writers of that path in the same step.

### Step 6: `schedule` chains → `async fn` and `await`

Multi-file `schedule function` chains and scoreboard countdown timers can be
collapsed into a single `async fn`:

```seam
async fn phase2() as Boss at this {
    tellraw @a "The boss is enraged!"
    await 40t
    for i in 0..3 {
        particle minecraft:flame ~ ~1 ~ 1 1 1 0 50
        await 10t
    }
}
```

### Step 7: Advancement rewards, `/trigger` polls, and timers → `on` and `every`

Hand-written advancement reward functions (and their manual `advancement revoke`
lines), `deathCount` / `/trigger` polling loops in `tick.mcfunction`, and
self-rescheduling `/schedule` timers can be replaced with `on` and `every`
declarations ([Syntax Reference 9](syntax.md#_9-events-and-periodic-tasks)):

```seam
on Player.kill of Boss at this {
    playsound minecraft:ui.toast.challenge_complete master @s ~ ~ ~ 1 1
}

on trigger shop(choice: int) at this {
    if choice == 1 { give @s minecraft:golden_apple 1 }
}

every 1s {
    bossbar set boss_fight:boss players @a
}
```

## 6. What stays in vanilla files

Static data assets are not procedural code and remain in your `--merge`
directory:

- **JSON data assets:** Loot tables, predicates, item modifiers, dialogs,
  enchantments, recipes, worldgen, and `.nbt` structure files stay in
  `old-pack/data/...` and are referenced by resource location in Seam commands
  and `on` handlers as usual.
- **Whole-command dynamic macros:** If a macro expands an entire command name
  from storage (`$$(cmd)`) rather than splicing arguments into a known command,
  keep that macro function in `old-pack/` and invoke it via `function`.
- **`return fail`:** Seam functions return typed values (`bool`, `int`, etc.)
  rather than terminating via raw `return fail`. If an external caller relies on
  `return fail`, keep a one-line wrapper in `old-pack/` or inside a backtick
  block.
