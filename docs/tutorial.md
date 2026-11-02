# Seam in 15 Minutes

This tutorial walks through the core ideas of Seam for anyone familiar with
Minecraft data packs and `.mcfunction`. Every step is self-contained: you can
copy each snippet into a `.seam` file on your machine, run the compiler, and
inspect the generated `.mcfunction` files or load them into a Java Edition 26.3
world with `/reload`.

> [!TIP]
> **Looking for the reference?** See [Syntax, Built-ins & CLI Reference](syntax.md) for lookup tables of statements, selectors, and built-in functions, or [Language Specification](spec.md) for the complete semantic rules.

## 0. Install the CLI

Download the `seam` archive for your platform from the
[releases page](https://github.com/nusu-github/seam/releases) and place `seam`
on your `PATH` (or install with `cargo binstall --git https://github.com/nusu-github/seam seam-cli`).
To get syntax highlighting in VS Code, install `seam-language-<version>.vsix`
from the same release.

Verify that the binary runs:

```sh
seam --version
```

## 1. Vanilla commands and execution contexts

Create a file named `gaze.seam` with the following contents:

```seam
namespace gaze

const DISTANCE = 5

tick {
    for p in @a at p {
        anchored eyes {
            particle minecraft:flame ^ ^ ^${DISTANCE} 0 0 0 0 10
        }
    }
}

fn midas() as Entity at this {
    anchored eyes {
        setblock ^ ^ ^${DISTANCE} minecraft:diamond_block
    }
}
```

Check and build it into a world's `datapacks/` folder:

```sh
seam check gaze.seam
seam build gaze.seam -o <world>/datapacks/gaze
```

`seam check` and `seam build` report the worst-case command-chain cost of every
function:

```text
ok: 3 items in namespace `gaze`, 2 classes, 1 functions
cost gaze:midas = 3
cost gaze:tick = 4 + |@a|
cost gaze:load = 2
```

A cost is the exact number of operations the game counts against the
`max_command_sequence_length` gamerule when the function runs (`|@a|` is the
number of matched players). Run `/reload` in your world: a flame particle
floats where every player looks, and `/function gaze:midas` turns the block you
are looking at into a diamond block.

If you open `data/gaze/function/tick.mcfunction` in the output directory, you
will see the exact `execute as @a at @s anchored eyes run particle ...` command
you would have written by hand, preceded by a comment documenting the required
context row.

### Catching missing context at compile time

Now edit `gaze.seam`, delete `at p` from `for p in @a at p`, and run
`seam check gaze.seam`:

```text
error: `particle minecraft:flame ^ ^ ^${DISTANC…` needs a position, but `tick` has none
  --> gaze.seam:8:38
   |
 8 |             particle minecraft:flame ^ ^ ^${DISTANCE} 0 0 0 0 10
   |                                      ^ needs a position
   |
   = note: `~` and `^` coordinates measure from the executor's position
   = help: run it inside `for p in @a at p { ... }`, `at this { ... }` or a function that declares `at`
```

In raw `.mcfunction`, writing `execute as @a run particle ... ^ ^ ^5` without
`at @s` silently spawns particles at the world spawn point instead of at each
player. In Seam, every function and block tracks its execution context row:

- **`this` (`as`)** — who the current executor `@s` is.
- **`at`** — whether an execution position is established (`at` for any position, `at this` for the executor's own position and rotation).
- **`in`** — which dimension the command runs in.

As a rule of thumb:
- Write **`at this`** on entity methods and `as <Class>` functions (like `fn midas() as Entity at this`) when their commands should run at the executing entity's own position and rotation (`@s`).
- Write bare **`at`** on free functions that have no executor (like `fn spawn() at` in the next section) when they only need *some* position supplied by the caller (for example via `at e { spawn() }` or `positioned x y z { spawn() }`).

Every vanilla command is checked against the embedded Java Edition 26.3 command
tree: using `~` or `^` coordinates, `@p`, or `distance` requires `at`; using
`@s` requires `this`.

## 2. Entity classes, fields, and relations

In vanilla data packs, per-entity state is scattered across scoreboard
objectives and entity tags. Seam groups them into an `entity` class.

Create `slime_king.seam`:

```seam
namespace slime_king

const MAX_HEALTH = 20

entity King : minecraft:slime {
    score health: int = MAX_HEALTH
    tag   split

    fn watch() at this {
        score now = result of data get entity @s Health
        if now < health {
            hurt(health - now)
        }
        health = now
    }

    fn hurt(dmg: int) at this
        requires dmg > 0
    {
        if let a = this.attacker at a {
            effect give @s minecraft:levitation 2 5
            particle minecraft:angry_villager ~ ~2 ~ 0 0 0 0 5
        }
        if !split && health - dmg <= MAX_HEALTH / 2 {
            split = true
            for i in 0..3 {
                summon minecraft:slime ~ ~ ~ {Size:0}
            }
        }
    }
}

fn spawn() at {
    summon King {
        data merge entity @s {Size:3,CustomName:"Slime King"}
    }
}

tick {
    for k in @e[King] at k {
        k.watch()
    }
}
```

Here is how each piece maps to the game:

- **`entity King : minecraft:slime`** defines a class backed by `type=slime`
  and the class tag `slime_king.King`. Writing `@e[King]` in a selector
  automatically expands to `@e[type=slime,tag=slime_king.King]`.
- **`score health: int = MAX_HEALTH`** declares a scoreboard objective named
  `health` (the exact field name, so vanilla commands and external packs can
  read it directly).
- **`tag split`** declares an entity tag named `split` used as a boolean field.
- **`summon King { ... }`** summons a `minecraft:slime` at the current position,
  adds `slime_king.King`, initializes `health` to `20`, and runs the constructor
  block as the new entity.
- **`this.attacker`** accesses Minecraft's `execute on attacker` relation.
  Because an entity might have taken fall damage with no attacker,
  `this.attacker` has the optional type `Entity?` and must be unwrapped with
  `if let a = this.attacker`. Inside that block, **both `@s` and `this` switch
  to the attacker `a`** (and `~` measures from `a` thanks to `at a`). If you
  also need the outer `King` inside the block, capture it beforehand with
  `let me = this` (or copy a scalar field into a local `score` variable before
  entering a loop).

Build the pack, run `/execute positioned ~ ~ ~5 run function slime_king:spawn`
in game, and hit the slime: you are launched into the air, and at half health
three small slimes split off.

## 3. Proving a tick budget at compile time

When a data pack exceeds `max_command_sequence_length` (65,536 commands by
default), Minecraft silently drops the remaining commands in the tick. Seam can
verify your worst-case command count at compile time.

Create `bullets.seam`:

```seam
namespace bullets

entity Bullet : minecraft:armor_stand {
    score life: int = 100

    fn step() at this
        cost <= 8
    {
        tp @s ^ ^ ^0.5
        particle minecraft:crit ~ ~ ~ 0 0 0 0 1
        life -= 1
        if life <= 0 {
            kill @s
        }
    }
}

fn update_all()
    assume count(@e[Bullet]) <= 100
    cost <= 803
{
    for b in @e[Bullet] at b {
        b.step()
    }
}
```

Run `seam cost bullets.seam`:

```text
cost bullets:bullet/step = 8
cost bullets:update_all = 3 + 8*|@e[type=armor_stand,tag=bullets.Bullet]|
cost bullets:load = 2
```

In `update_all`, the `assume count(@e[Bullet]) <= 100` clause tells the static
checker that at most 100 bullets exist at once (and in `--debug` builds, the
compiled pack verifies this assumption at runtime). Under that bound,
`3 + 8 * 100 = 803`, satisfying `cost <= 803`.

Now add one extra command—`say step`—inside `step()` and run `seam check bullets.seam`:

```text
error: `bullet/step` costs up to 9 commands per chain, more than its budget of 8
  --> bullets.seam:7:17
   |
 7 |         cost <= 8
   |                 ^ chain cost 9 under the assumptions
   |
   = help: raise the budget, tighten the assumptions, or shorten the function

error: `update_all` costs up to 903 commands per chain, more than its budget of 803
```

Exceeding a tick budget becomes an immediate build error rather than a silent
in-game failure.

## 4. Multi-tick coroutines (`async fn` and `await`)

Multi-tick sequences—boss phases, cutscenes, countdowns—usually require
hand-written timer scores and state machines across multiple `.mcfunction`
files. In Seam, you write them top to bottom with `async fn` and `await`.

Create `rocket.seam`:

```seam
namespace rocket

async fn launch() as Entity {
    for i in 0..3 {
        at this {
            playsound minecraft:block.note_block.pling master @a ~ ~ ~ 1 1
            particle minecraft:campfire_cosy_smoke ~ ~ ~ 0.3 0.1 0.3 0.05 20
        }
        await 1s
    }
    at this {
        playsound minecraft:entity.generic.explode master @a ~ ~ ~ 1 1
    }
    effect give @s minecraft:levitation 2 30
    for t in 0..20 {
        at this {
            particle minecraft:firework ~ ~ ~ 0.2 0.2 0.2 0.1 15
        }
        await 2t
    }
    effect give @s minecraft:slow_falling 10 0
}
```

Build and run `/function rocket:launch` (or
`/execute as @e[type=pig,distance=..5] run function rocket:launch` to launch
nearby pigs). The compiler splits `launch` at each `await`, stores loop
counters in per-entity scores, and wakes sleeping entities using `/schedule`
and game-time timestamps so coroutines survive chunk unloads and cancel cleanly
if the program changes on `/reload`.

> [!NOTE]
> **Why is `at this` needed in `rocket.seam`?** Every `await` on an entity coroutine wakes with `execute as @e[...] at @s`, so resumption after a top-level `await` automatically provides `at: this`. However, an `async fn` signature only declares `as Entity` (not `at this`), so `launch` enters with `at: none`. Because the first iteration of `for i in 0..3` runs before any `await` (and a range loop's exit context merges its entry context with its body's context), `at` remains `none` outside a top-level `await`, and `at this { ... }` establishes the entity's current position for the positional commands.

## 5. Contracts and `--debug` builds

Seam supports preconditions (`requires`), postconditions (`ensures`), and class
invariants (`invariant`). In release builds they compile away to zero commands;
in `--debug` builds they generate runtime checks that report failures directly
to in-game chat.

Create `shop.seam`:

```seam
namespace shop

score gold: int = 100
score sold: int = 0

fn buy(price: int) -> bool
    requires price > 0
    ensures  result && gold == old(gold) - price || !result && gold == old(gold)
{
    if gold < price {
        return false
    }
    gold -= price
    sold += 1
    return true
}

fn open() {
    gold = 100
    sold = 0
}

fn buy_sword() {
    score ok: bool = buy(30)
}
```

In a normal `seam build`, `buy` compiles to four plain scoreboard commands.
Now introduce an off-by-one bug by changing `gold -= price` to
`gold -= price + 1`, and build with `--debug`:

```sh
seam build --debug shop.seam -o <world>/datapacks/shop
```

Run `/reload`, `/function shop:open`, and `/function shop:buy_sword` in game.
The debug wrapper snapshots `old(gold)` on entry, evaluates `ensures` on exit,
and prints the exact violation and variable values to chat:

```text
[seam] buy: ensures result && gold == old(gold) - price || !result && gold == old(gold) failed: result = 1, gold = 69, old(gold) = 100, price = 30
```

Debug builds also automatically watch every integer arithmetic operation for
32-bit overflow or division by zero, and every `float` calculation for
`Infinity` or `NaN`.

## 6. Merging with an existing data pack

You do not need to rewrite an existing data pack to use Seam. Keep your
hand-written pack in its own folder (`old-pack/data/...`) and pass `--merge`
when building:

```sh
seam build my_feature.seam -o <world>/datapacks/my_pack --merge old-pack/
```

`seam build` copies your existing files (functions, loot tables, predicates,
structures) alongside the generated `.mcfunction` files, merges shared
`tick.json` and `load.json` function tags, and errors if two files collide. See
[Migrating a Data Pack](migration.md) for a step-by-step guide to calling across
the boundary and lifting `.mcfunction` files into Seam one function at a time.

## 7. Splitting a program into files

A program grows past one file: the waves of an arena, its events, a library
of helpers shared between packs. `import "<path>"` reads another file,
relative to the one that imports it (`.seam` is optional), and every name
declared in any file is visible from every other, as if the program were one
file. Only the root file (the one you pass to `seam build`) has to declare the
namespace; a file read through `import` may leave it out and inherits the
root's, so a library file works in any pack unchanged.

```seam
// arena.seam (the root)
namespace arena

import "waves"
import "lib/zone"

entity Grunt : minecraft:zombie {
    score hp: int = 20
}
```

```seam
// lib/zone.seam: no namespace, so it can be imported from any pack
const ARENA_RADIUS = 24.0

score in_arena: int

fn count_in_arena() at {
    in_arena = count(@a[distance <= ARENA_RADIUS])
}
```

Build with the root: `seam build arena.seam -o out`. Imports are transitive
and each file is read once, so two files may import each other. `tick` and
`load` blocks may appear in any file; their bodies run in file order, an
imported file's before the importer's, and a program should not depend on
that order. A diagnostic names the file it points into.

## Next steps

- Explore all ten complete programs in the
  [`examples/`](https://github.com/nusu-github/seam/tree/main/examples)
  directory of the repository.
- Keep [Syntax, Built-ins & CLI Reference](syntax.md) open for quick tables of
  statements, built-in functions, selector keys, and CLI options.
- Read [Language Specification](spec.md) for the complete rules on context
  rows, `score` vs `nbt` locations, coroutines, and cost accounting.
