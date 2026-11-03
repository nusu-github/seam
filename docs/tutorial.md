# Seam in 15 Minutes

This tutorial walks through the core features of Seam for anyone familiar with
Minecraft data packs and `.mcfunction`. Every step is self-contained: you can
copy each snippet into a `.seam` file on your machine, run the compiler, and
inspect the generated `.mcfunction` files or load them into a Java Edition 26.3
world with `/reload`.

> [!TIP]
> **Looking for the reference?** See [Syntax, Built-ins & CLI Reference](syntax.md) for lookup tables of statements, selectors, events, and built-in functions, or [Language Specification](spec.md) for the complete semantic rules.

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
ok: 3 items in namespace `gaze` from 1 file, 2 classes, 1 functions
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
  `health` (the exact field name, or a custom objective name if declared with
  `in "custom_obj"`).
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

The build prints one warning, on `data get entity @s Health`: the game
serializes the whole entity for every NBT read, and `watch` runs every tick.
A mob has no health score and Seam has no damage event for mobs, so this
example accepts the price for one king; the warning is there so that you
notice it before a hundred kings pay it.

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
        cost <= 6
    {
        particle minecraft:crit ~ ~ ~ 0 0 0 0 1
        tp @s ^ ^ ^0.5
        life -= 1
        if life <= 0 {
            kill @s
        }
    }
}

fn update_all()
    assume count(@e[Bullet]) <= 100
    cost <= 603
{
    for b in @e[Bullet] at b {
        b.step()
    }
}
```

Run `seam cost bullets.seam`:

```text
ok: 2 items in namespace `bullets` from 1 file, 3 classes, 1 functions
cost bullets:bullet/step = 6
cost bullets:update_all = 3 + 6*|@e[type=armor_stand,tag=bullets.Bullet]|
cost bullets:bullet/new = 3
cost bullets:bullet/attach = 3
cost bullets:load = 3
```

(`bullet/new` and `bullet/attach` are the constructor and the `attach`
function the class gets; `load` creates the objective.) In `update_all`, the
`assume count(@e[Bullet]) <= 100` clause tells the static checker that at most
100 bullets exist at once (and in `--debug` builds, the compiled pack verifies
this assumption at runtime). Under that bound, `3 + 6 * 100 = 603`,
satisfying `cost <= 603`.

Now add one extra command—`say step`—as the first line of `step()` and run
`seam check bullets.seam`:

```text
error: `bullet/step` costs up to 7 commands per chain, more than its budget of 6
  --> bullets.seam:7:17
  |
7 |         cost <= 6
  |                 ^ chain cost 7 under the assumptions
  |
  = help: raise the budget, tighten the assumptions, or shorten the function

error: `update_all` costs up to 703 commands per chain, more than its budget of 603
   --> bullets.seam:21:13
   |
21 |     cost <= 603
   |             ^^^ chain cost 3 + 7*|@e[type=armor_stand,tag=bullets.Bullet]| under the assumptions
   |
   = help: raise the budget, tighten the assumptions, or shorten the function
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

async fn launch() as Entity at this {
    for i in 0..3 {
        playsound minecraft:block.note_block.pling master @a ~ ~ ~ 1 1
        particle minecraft:campfire_cosy_smoke ~ ~ ~ 0.3 0.1 0.3 0.05 20
        await 1s
    }
    playsound minecraft:entity.generic.explode master @a ~ ~ ~ 1 1
    effect give @s minecraft:levitation 2 30
    for t in 0..20 {
        particle minecraft:firework ~ ~ ~ 0.2 0.2 0.2 0.1 15
        await 2t
    }
    effect give @s minecraft:slow_falling 10 0
}
```

Build and run `/execute as @e[type=pig,distance=..5] at @s run function rocket:launch`
to launch nearby pigs into the sky. Declaring `as Entity at this` on `launch()`
ensures that both the initial segment before the first `await` and every resumed
segment after an `await` run at the entity's current position (`@s`). The
compiler splits `launch` at each `await`, stores loop counters in per-entity
scores, and wakes sleeping entities using `/schedule` and game-time timestamps
so coroutines survive chunk unloads and cancel cleanly if the program changes on
`/reload`.

A coroutine has no stack (it is a stackless state machine, like a
Protothreads one): its program counter and the values that live across an
`await` are scores of the entity. That is why only `score` values may be live
across an `await`, why `await f()` inlines `f` into the caller and cannot
recurse or wait on another entity's coroutine, and why each entity runs at most
one instance of a coroutine ([Language Specification](spec.md#_3-8-multi-tick-control-flow-flat-async)).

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

## 6. Events, triggers, and periodic tasks (`on` and `every`)

Instead of polling every player and entity inside `tick { }`, you can react to
player actions, `/trigger` commands, score changes, and fixed time intervals
directly:

```seam
namespace arena

score kills: int = 0

entity Grunt : minecraft:zombie {
    score hp: int = 20
    tag   enraged

    on change hp at this {
        if hp <= 5 && old(hp) > 5 {
            enraged = true
            effect give @s minecraft:speed 30 1
        }
    }
}

on Player.kill of Grunt at this {
    kills += 1
    playsound minecraft:entity.experience_orb.pickup master @s ~ ~ ~ 1 1
}

on trigger start_wave at this {
    summon Grunt
    tellraw @s "Wave started! Total kills: ${kills}"
}

every 1s {
    for g in @e[Grunt, enraged] {
        effect give @s minecraft:glowing 2 0 true
    }
}
```

- **`on Player.kill of Grunt`** compiles to a hidden advancement and reward
  function that revokes itself on entry—paying zero commands on ticks when no
  `Grunt` is killed.
- **`on trigger start_wave`** enables `/trigger arena.t.start_wave` for all
  players and runs when a player triggers it (for example from a chat link or
  dialog button).
- **`on change hp`** compares each `Grunt`'s `hp` score against its previous
  tick's value and provides `old(hp)` for threshold checks.
- **`every 1s`** reschedules itself every 20 ticks via `/schedule`. A class
  name is a selector argument only in Seam's own constructs (`for`, `if let`,
  `count`, `${...}`), not inside a vanilla command, so the block forks with
  `for` and runs the command as `@s`.

Run `seam cost --tick arena.seam` to inspect the combined per-tick and
per-event command budget:

```text
ok: 6 items in namespace `arena` from 1 file, 3 classes, 0 functions
per tick
  _ev/scan                 4 + 9*|@e[type=player,scores={arena.t.start_wave=1..}]|
  on change                3 + 8*|@e[type=zombie,tag=arena.Grunt,scores={hp=-2147483648..}]|
  tick                     1
  every/0 (20t)            (3 + |@e[type=zombie,tag=arena.Grunt,tag=enraged]|) / 20
  total                    8 + 9*|@e[type=player,scores={arena.t.start_wave=1..}]| + 8*|@e[type=zombie,tag=arena.Grunt,scores={hp=-2147483648..}]| + (3 + |@e[type=zombie,tag=arena.Grunt,tag=enraged]|) / 20
  scans per tick           1 + 1 / 20
  chain limit              65536 (the default)
per event
  on change hp (Grunt)     8
  on Player.kill of Grunt  4
  on trigger start_wave    9
```

The `per tick` table is what every tick pays whether or not anything happens:
the scan for `/trigger`, the `on change` comparison over every `Grunt`, and
the `every` block amortized over its period. The `per event` table is the
chain of one occurrence of each handler.

## 7. Merging with an existing data pack

You do not need to rewrite an existing data pack to use Seam. Keep your
hand-written pack in its own folder (`old-pack/data/...`) and pass `--merge`
when building:

```sh
seam build my_feature.seam -o <world>/datapacks/my_pack --merge old-pack/
```

`seam build` copies your existing files (functions, loot tables, predicates,
dialogs, structures) alongside the generated files, merges shared `tick.json`
and `load.json` function tags, and errors if two files collide. See
[Migrating a Data Pack](migration.md) for a step-by-step guide to calling across
the boundary with `extern fn` and `in "..."` and lifting `.mcfunction` files
into Seam one function at a time.

## 8. Splitting a program into files (`import`)

As a data pack grows, split declarations across multiple `.seam` files with
`import "<path>"` (resolved relative to the importing file; `.seam` is
optional). Every declaration in any file is visible across the pack. Only the
root file passed to `seam build` must declare `namespace`; imported files can
omit `namespace` and inherit the root file's namespace, making library modules
reusable across projects without edits:

```seam
// main.seam (root file)
namespace arena

import "waves"
import "lib/zone"

entity Grunt : minecraft:zombie {
    score hp: int = 20
}
```

```seam
// lib/zone.seam (no namespace declaration; reusable in any pack)
const ZONE_X = 0
const ZONE_Y = 64
const ZONE_Z = 0
const ARENA_RADIUS = 24

score players_in_arena: int

fn count_in_arena() {
    players_in_arena = count(@a[x = ZONE_X, y = ZONE_Y, z = ZONE_Z, distance <= ARENA_RADIUS])
}
```

Build the multi-file pack by passing the root file to `seam build`:

```sh
seam build main.seam -o <world>/datapacks/arena
```

Every file may have its own `load` and `tick` blocks, and all of them run.
Their relative order follows the imports and changes when the imports do, so
do not rely on it: when `main.seam`'s `load` needs the zone's globals set, it
calls a function of the library (`init_zone()`) rather than counting on
`lib/zone.seam`'s `load` running first
([Language Specification](spec.md#_3-10-entry-points-and-pack-boundaries)).
