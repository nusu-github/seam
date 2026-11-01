# Migrating a data pack

This page is for an author with a working data pack who wants one part of
it in Seam, or all of it eventually, without a day when nothing works. It
assumes `seam` is installed ([tutorial.md](tutorial.md#0-the-binary)) and that
you know mcfunction. The syntax reference is [syntax.md](syntax.md); the
language specification is in [spec.md](spec.md).

The short version: keep your pack as it is, put the Seam program next to
it, build both into one pack with `--merge`, call across the boundary by
function name, and lift functions into Seam one at a time, starting with
the ones that would benefit from a check or a cost.

## 1. One pack from two directories

`seam build` writes a data pack from one `.seam` file. Your existing pack
stays in its own directory and comes along at build time:

```sh
seam build my_program.seam -o <world>/datapacks/my_pack --merge old-pack/
```

`old-pack/` is laid out as a data pack root (`data/...`). Its files are
copied into the output byte for byte, structures and other binary files
included, next to the generated ones; its `pack.mcmeta` is ignored (the
generated one wins) and a tag file that both write, such as
`data/minecraft/tags/function/tick.json`, has its `values` merged. Any
other path that both write is an error, so a hand-written function cannot
shadow a generated one by accident. `--merge` may be repeated.

The output directory belongs to the compiler: `data/<ns>/function/` is
cleared before each build, and the files of an earlier build that are not
written again are listed in a warning, so a renamed function leaves no
callable old name. Keep hand-written files in the `--merge` directory,
never in the output.

Choose the Seam program's `namespace` so that it does not collide with
your pack's: the compiler owns `data/<ns>/function/` of its namespace, and
a merged function there would be an error if the compiler generated the
same path. The simplest rule is one namespace per side.

## 2. Stable names

Every Seam function has a fixed path in the pack, so the other side can
call it:

| In Seam | In the pack |
|---|---|
| `fn x()` | `<ns>:x` |
| `fn hit()` inside `entity Boss` | `<ns>:boss/hit` (the class name in lower case) |
| `tick { }`, `load { }` | `<ns>:tick`, `<ns>:load`, registered in the tags |

Everything else the compiler writes is its own: `.body`, `.k<n>`,
`.m<n>`, `.arm<n>`, `.<n>`, `_rt/`, `_dbg/`. Those names change between
builds and are not for calling. The first line of every generated function
is a comment with its context row, `# <ns>:boss/hit  { this: Boss }`,
which tells you what it needs when you call it from outside.

## 3. Calling Seam from vanilla

A Seam function that declares a row needs that context provided by the
caller, as any mcfunction does:

```mcfunction
# a method of Boss with `at this`
execute as @e[type=zombie,tag=<ns>.Boss] at @s run function <ns>:boss/burst
# a free function `fn f() at`
execute positioned 0 64 0 run function <ns>:f
```

The class tag is `<ns>.<Class>`; a function with no row (`fn f()`,
`tick`, `load`) runs from anywhere. Arguments are registers whose names
are not a stable boundary: to call a Seam function with arguments from
vanilla, wrap it in a Seam function without arguments that reads scores or
storage your pack writes, and call that.

## 4. Calling vanilla from Seam

A vanilla command is a statement in Seam, so a call into your pack is one:

```seam
fn boss_died() as Boss {
    function old_pack:boss/death_effects
    execute as @e[tag=old_pack.minion] run function old_pack:minion/flee
}
```

A `function` of another namespace is accepted and left alone: it is not
checked against anything, its context row is not known, and its chain
cost prints as `?` in `seam cost`, so a `cost <= n` clause on a function
that calls it is an error. A `function <ns>:x` of the Seam program's own
namespace is resolved: it must exist, and its row must be provided where
it runs.

## 5. Lifting one function at a time

Start with the function that would benefit most from the checks: one that
runs every tick over many entities (a cost), one whose `execute at` is
easy to get wrong (a row), or one that holds state in scores a class
should own. Paste its lines into a function body between triple
backticks, as inline assembly:

````seam
fn pulse() as Boss at this {
    ```
    particle minecraft:flame ~ ~1 ~ 1 1 1 0 50
    scoreboard players remove @s hp 5
    execute if score @s hp matches ..0 run function old_pack:boss/die
    ```
}
````

Everything inside the fence is emitted as written and counts one command
per line; nothing is checked or resolved. The row of the function is yours
to declare: look at how your pack called the function (`execute as ... at
@s run function ...` gives `as Boss at this`). Build, run, and the pack
behaves as before.

Then lift lines out of the fence, one at a time, and let the compiler
read them:

- `# comment` lines become `//`. The compiler says so when it meets a
  `#` at the start of a statement; `#` inside a command (`#boss.timer`, a
  function tag) is unchanged.
- `$macro $(x)` lines become splices: `scoreboard players set @s hp
  $(hp)` is `scoreboard players set @s hp ${hp}` when `hp` is a Seam
  value, or `dyn ${hp}` when the value must be spliced as text (a
  resource id, a count in a path). The macro function and its `with
  storage` call are generated for you.
- `return run <command>` becomes `return result of <command>`, which
  compiles to the same line; `return <n>` is `return <n>`. `return fail`
  has no spelling: give the function a return type and return a value the
  caller tests.
- `execute as @e[...] run function x` over the function's own entities
  becomes `for b in @e[Boss] { b.x() }`, and `execute if entity
  @e[...,limit=1] run` becomes `if let b = @e[Boss, limit = 1] { }`. The
  compiler now knows the row of the body and the fan-out's cost.
- Scores your pack keeps per entity become `score` fields of a class;
  their objective names are the field names, unchanged, so the rest of
  the pack still reads them. Values kept in storage become `nbt` fields,
  which move to the entity's record (`<ns>:seam/e/<id>`) and are no longer
  at the old path: lift the readers in the same step.
- The `tick` and `load` tags become `tick { }` and `load { }` blocks; the
  pack's own tag files keep their entries through the `--merge` tag
  merge.
- `schedule function x <n>t` inside a sequence becomes `await <n>t` in an
  `async fn`, with the rest of the sequence after it; the state machine
  is generated.

Each lifted line gets the checks: the argument shapes against the 26.3
command tree, selector keys, ids of the code-defined registries, the
context row (an `~` with no position is an error, a `tp @s` followed by
an `~` is a warning), and the chain cost in `seam cost`. A line the
compiler cannot read yet goes back into a fence.

## 6. What does not lift

- A function whose lines all call into another pack: leave it where it is
  and call it (section 4).
- Macro lines whose expansion is a whole command, not a value: keep them
  in a fence or as `dyn`.
- `return fail`: no spelling (section 5).
- Predicates, loot tables, advancements, recipes, structures: not Seam's
  business, stay in the merged directory and are referenced by id as
  before.

## 7. What a pasted pack meets first

A survey of the top 50 Modrinth data packs for 26.3 (2026-11-01, #52)
found that, of the 28 packs with functions, 61% have `#` comment lines
and 43% have them on a tenth of their lines or more, 36% have `$` macro
lines, 29% use `return run`, 39% have a self-recursive function and 46%
use `schedule`. The order of section 5 follows that: comments first,
macros second, then `return run`, then the fan-out and `schedule`
patterns that the language has forms for.
