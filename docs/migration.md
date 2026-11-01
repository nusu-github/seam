# Migrating a Data Pack

This guide shows how to adopt Seam incrementally in an existing Minecraft Java
Edition 26.3 data pack without a "flag day" rewrite.

The workflow is straightforward:

1. Keep your existing data pack in its own directory (`old-pack/`).
2. Write new or migrated logic in a `.seam` file and combine both into one output
   pack at build time with `seam build ... --merge old-pack/`.
3. Call across the boundary using stable function, objective, and tag names.
4. Lift existing `.mcfunction` files into Seam one function at a time, starting
   with the functions that benefit most from context checking, coroutines, or
   static cost budgets.

## 1. Combining directories with `--merge`

`seam build` compiles a `.seam` source file into a data pack directory. When you
pass `--merge <dir>` (which may be repeated for multiple directories), the
compiler merges your hand-written pack alongside the generated files:

```sh
seam build boss_fight.seam -o <world>/datapacks/my_pack --merge old-pack/
```

Here is how `seam build --merge` handles files:

| File type | Behavior |
|---|---|
| Hand-written functions, loot tables, predicates, advancements, recipes, structures | Copied byte-for-byte from `old-pack/data/...` into the output directory. |
| Function tag JSON (`data/minecraft/tags/function/tick.json`, `load.json`, etc.) | If both Seam and the merged pack write the same tag file, their `values` arrays are combined automatically. |
| `pack.mcmeta` | The compiler's generated `pack.mcmeta` (format `121.0`) is used; `old-pack/pack.mcmeta` is ignored. |
| Path collisions | Any other file path written by both sides is a build error, preventing a hand-written file from silently shadowing a generated function. |

> [!WARNING]
> **Output directory ownership:** The output directory `<out>/data/<ns>/function/` belongs to the compiler and is cleared before each build so renamed functions do not leave stale `.mcfunction` files behind. **Never edit files directly inside the `-o` output directory**—keep all hand-written files inside your `--merge` source directory.
>
> To avoid path collisions, give your `.seam` file its own `namespace` distinct from your hand-written namespace, or migrate one namespace at a time.

## 2. Public naming and ABI boundary

Seam generates predictable, human-readable names for every top-level declaration
so your existing `.mcfunction` files can interact with Seam code directly:

| Declared in Seam | Generated in data pack |
|---|---|
| `fn pulse()` | Function `<ns>:pulse` |
| `fn hit()` inside `entity Boss` | Function `<ns>:boss/hit` (class name in lowercase) |
| `tick { ... }`, `load { ... }` | Functions `<ns>:tick` and `<ns>:load` (registered in `#minecraft:tick` and `#minecraft:load`) |
| `entity Boss : minecraft:zombie` | Entity tag `<ns>.Boss` (selectors expand `@e[Boss]` to `@e[type=zombie,tag=<ns>.Boss]`) |
| `score hp: int` on an entity class | Scoreboard objective `hp` (exact field name) |
| `tag enraged` on an entity class | Entity tag `enraged` (exact field name) |

> [!NOTE]
> **Compiler-internal names:** Generated helper functions (`.body`, `.k<n>`, `.m<n>`, `.arm<n>`, `.<n>`, `_rt/*`, `_dbg/*`), internal objectives (`<ns>.seam`, `<ns>.id`, `<ns>.co.*`), and `$`-prefixed score holders belong to the compiler and may change between builds. Do not call or read them from hand-written functions.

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
class) or wrap the call in a parameterless Seam entry function that reads the
scoreboard objective or NBT storage path your vanilla pack writes to.

## 4. Calling vanilla `.mcfunction` from Seam

Because vanilla commands are first-class statements in Seam, calling into your
existing data pack is a single line:

```seam
fn boss_died() as Boss at this {
    function old_pack:boss/death_effects
    execute as @e[tag=old_pack.minion] at @s run function old_pack:minion/flee
}
```

- **External namespaces (`function other_ns:path`) and function tags (`function #ns:tag`):**
  Accepted as-is and emitted verbatim. Because the compiler cannot see the body
  of an external pack's function, `seam cost` reports its chain cost as `+ ?`
  (unknown), and a Seam function that calls an external function cannot declare
  a static `cost <= N` budget.
- **Same-namespace calls (`function <ns>:path`):**
  Resolved against the Seam file's own declarations, checked for context row
  compatibility, and included in `seam cost`.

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
`execute` (like the `execute ... run function` line above) marks the function's
cost as unknown (`+ ?`) until lifted. Build and test: the pack behaves
identically to before.

Next, move lines out of the backtick fence one by one so the compiler can
type-check and optimize them:

### Step 1: Comments (`#` → `//`)

In Seam, `#` is reserved for fake player score holders (`#timer`) and function
tags (`#minecraft:tick`), so comments use `//` or `/* ... */`.

```seam
// Spawns flame particles around the boss
particle minecraft:flame ~ ~1 ~ 1 1 1 0 50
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

### Step 4: Entity fan-out (`execute as ... run function`) → `for` and `if let`

Replace manual `execute as` helper functions with `for` and `if let` blocks:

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
fields on an `entity` class:

```seam
entity Boss : minecraft:zombie {
    score hp: int = 500
    tag   enraged
}
```

Because `score hp: int` uses the scoreboard objective `hp` directly and
`tag enraged` uses the entity tag `enraged`, your unmigrated `.mcfunction` files
can continue reading and writing `@s hp` and `@s[tag=enraged]` without changes.

> [!WARNING]
> **Migrating storage (`nbt`) fields:** Unlike `score` and `tag` fields, an `nbt` field on an `entity` class is stored in the compiler's per-entity record (`<ns>:seam/e/<id>`). When moving a custom storage path into an entity `nbt` field, migrate all readers and writers of that path in the same step.

### Step 6: `schedule` chains → `async fn` and `await`

Multi-file `schedule function` chains and scoreboard countdown timers can be collapsed into a single `async fn`:

```seam
async fn phase2() as Boss {
    tellraw @a "The boss is enraged!"
    await 40t
    for i in 0..3 {
        at this {
            particle minecraft:flame ~ ~1 ~ 1 1 1 0 50
        }
        await 10t
    }
}
```

## 6. What stays in vanilla files

Some parts of a data pack are data assets rather than procedural code and should
remain in your `--merge` directory:

- **JSON data assets:** Loot tables, predicates, item modifiers, advancements,
  recipes, worldgen, and `.nbt` structure files stay in `old-pack/data/...` and
  are referenced by resource location in Seam commands as usual.
- **Whole-command dynamic macros:** If a macro expands an entire command name
  from storage (`$$(cmd)`) rather than splicing arguments into a known command,
  keep that macro function in `old-pack/` and invoke it via `function`.
- **`return fail`:** Seam functions return typed values (`bool`, `int`, etc.)
  rather than terminating via raw `return fail`. If an external caller relies on
  `return fail`, keep a one-line wrapper in `old-pack/` or inside a backtick
  block.
