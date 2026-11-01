# Seam in fifteen minutes

For someone who writes mcfunction and wants to see what the compiler adds.
Each step builds one of the programs in
[examples/](https://github.com/nusu-github/seam/tree/main/examples)
and looks at what came out; nothing here needs a server beyond a world you
can `/reload`. The syntax reference is [syntax.md](syntax.md); the language
semantics are in [spec.md](spec.md).

## 0. The binary

Take `seam` from the [releases page](https://github.com/nusu-github/seam/releases)
(an archive per platform; `cargo binstall --git
https://github.com/nusu-github/seam seam-cli` does the same) and put it on
your `PATH`. The `.vsix` next to it is a VS Code extension with the
highlighting. Check:

```sh
seam check examples/01_gaze.seam
```

```text
ok: 3 items in namespace `gaze`, 2 classes, 1 functions
```

## 1. A vanilla command, and the position it runs at

`examples/01_gaze.seam` is three vanilla commands and almost nothing else:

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

Build it into a world and `/reload`: a flame hangs where every player
looks, and `/function gaze:midas` turns the block you look at into diamond.

```sh
seam build examples/01_gaze.seam -o <world>/datapacks/gaze
```

The compiler printed the generated files and three costs:

```text
cost gaze:midas = 3
cost gaze:tick = 4 + |@a|
cost gaze:load = 2
```

A cost is the number of commands the game counts against
`max_command_sequence_length` when the function runs, measured on a
server; `|@a|` is the number of players. Open
`data/gaze/function/tick.mcfunction` in the output: it is the `execute as
@a at @s run ...` you would have written, with the `anchored eyes` and the
particle inside, and the first line of every file is a comment with the
context the function needs.

Now delete ` at p` on the `for` line and check again:

```text
error: `particle minecraft:flame ^ ^ ^${DISTANC…` needs a position, but `tick` has none
   --> examples/01_gaze.seam:18:38
   |
18 |             particle minecraft:flame ^ ^ ^${DISTANCE} 0 0 0 0 10
   |                                      ^ needs a position
   |
   = note: `~` and `^` coordinates measure from the executor's position
   = help: run it inside `for p in @a at p { ... }`, `at this { ... }` or a function that declares `at`
```

That is the compiler's whole premise. Every function and block has a
context row: an executor, a position, a dimension. A vanilla command is
read against the game's own command tree, and what it needs (`^` needs a
position, `@s` needs an executor, `@p` needs a position) must be provided
by the block it stands in. The hand-written `execute as @a run particle
^ ^ ^5` would have burned at the world spawn without a word.

## 2. A class, a field, a method, a query

`examples/03_slime_king.seam` keeps state on an entity:

```seam
entity King : minecraft:slime {
    score health: int = MAX_HEALTH
    tag   split

    fn watch() at this {
        score now = result of data get entity @s Health
        if now < health { hurt(health - now) }
        health = now
    }

    fn hurt(dmg: int) at this
        requires dmg > 0
    {
        if let a = this.attacker at a {
            effect give @s minecraft:levitation 2 5
            particle minecraft:angry_villager ~ ~2 ~ 0 0 0 0 5
        }
        ...
    }
}

tick {
    for k in @e[King] at k { k.watch() }
}
```

A `score` field is a scoreboard objective named `health`, exactly that
name, so the rest of your pack reads it as before; a `tag` field is a tag;
the class itself is the tag `slime_king.King`, and the vanilla type after
the colon says what the entity is, so `@e[King]` compiles to
`@e[type=slime,tag=slime_king.King]`. A method runs as the entity (`this`
is `@s`), and `for k in @e[King] at k { k.watch() }` is the `execute as
... at @s run function` fork, with its cost counted per king.

`this.attacker` is the relation the game keeps on a mob, typed `Entity?`
because a fall leaves no attacker, so it can only be used through `if
let`: inside that block `@s` and `~` are the attacker, and the compiler
knows it. `/execute positioned ~ ~ ~5 run function slime_king:spawn`,
then hit the king: you are thrown into the air, and at half health three
small slimes split off.

Build it and read `data/slime_king/function/king/watch.mcfunction`: the
field write is one `scoreboard players` line, the method is a function of
its own with a stable name any other pack can call, and the `#` line at
the top says `{ this: King, at: this }`.

## 3. A budget as a build error

`examples/06_bullets.seam` is a bullet hell with its tick cost proved
before the game starts:

```seam
entity Bullet : minecraft:armor_stand {
    score life: int = 100

    fn step() at this
        cost <= 8
    { ... }
}

fn update_all()
    assume count(@e[Bullet]) <= 100
    cost <= 803
{
    for b in @e[Bullet] at b { b.step() }
}
```

`seam cost examples/06_bullets.seam` prints `3 + 8*|@e[type=armor_stand,
tag=bullets.Bullet]|` for `update_all`: the formula, with the count left
open. The `assume` states the bound the proof rests on, and `cost <= 803`
asks the compiler to check it. Add one line to `step`, `say step`, and
check:

```text
error: `bullet/step` costs up to 9 commands per chain, more than its budget of 8
   --> examples/06_bullets.seam:22:17
   |
22 |         cost <= 8
   |                 ^ chain cost 9 under the assumptions
   |
   = help: raise the budget, tighten the assumptions, or shorten the function

error: `update_all` costs up to 903 commands per chain, more than its budget of 803
```

A pack that outgrows `max_command_sequence_length` loses the rest of its
tick silently; here the worst case is a build error. The `assume` is not
taken on faith either: a debug build (step 5) checks it at run time, and
`Emitter.fire` keeps it true by refusing to spawn past `MAX_BULLETS`.

## 4. Time, read from top to bottom

`examples/02_rocket.seam`:

```seam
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

Build, `/reload`, stand somewhere and `/function rocket:launch`; or
`/execute as @e[type=pig,distance=..5] run function rocket:launch` for
the pigs. A countdown, a launch, a trail, with no timer objective and no
state machine in the source: the compiler cuts the function at each
`await`, keeps the loop counters in scores on the entity, and wakes the
sleeping instances from a runtime function it generates. `seam cost
examples/02_rocket.seam` prints what a waking tick costs,
`5 + 50*|@e[tag=rocket.co.launch]|`: that is the price of every rocket in
flight, visible before you fire one.

Notice `at this` written out inside the loop. An `async` function starts
with no position of its own, and after an `await` the entity may have
moved, so each block says where its `~` is measured: where the rocket is
now, not where it took off. A `~` after a `tp @s` in a plain function gets
a warning for the same reason.

## 5. Contracts, checked in a debug build

`examples/04_shop.seam`:

```seam
fn buy(price: int) -> bool
    requires price > 0
    ensures  result && gold == old(gold) - price || !result && gold == old(gold)
{
    if gold < price { return false }
    gold -= price
    sold += 1
    return true
}
```

In a release build the clauses cost nothing: `seam build` writes `buy` as
the four commands you expect. Build with `--debug`:

```sh
seam build --debug examples/04_shop.seam -o <world>/datapacks/shop
```

and `buy` becomes a wrapper that checks `requires` before the body,
snapshots `old(gold)`, checks `ensures` after, and reports a failure to
chat with the clause and the values it saw: `buy: ensures result && gold
== old(gold) - price || !result && gold == old(gold) failed: result = 1,
gold = 69, old(gold) = 100, price = 30`. Plant the bug the file's header
suggests, `gold -= price + 1`, rebuild with `--debug`, `/function
shop:open`, `/function shop:buy_sword`: the shop still sells the sword
and the report names the broken clause at once. Debug builds also watch
every arithmetic operation for an overflow or a division by zero, and
every float result for an infinity, and report those the same way.

## 6. Next to your own pack

You do not have to start over. Keep your pack where it is and build the
Seam program into the same output:

```sh
seam build my_program.seam -o <world>/datapacks/my_pack --merge old-pack/
```

The hand-written files are copied in next to the generated ones, tag
files that both write (`tick.json`, `load.json`) are merged, and a path
that both write is an error. Your functions call Seam's by their stable
names (`<ns>:x`, `<ns>:<class>/<method>`) with the context their header
line asks for; a Seam function calls yours as a plain vanilla line.
[migration.md](migration.md) walks through lifting one function at a
time.

## 7. Where to read next

- [examples/](https://github.com/nusu-github/seam/tree/main/examples): the ten programs by level,
  each with what to change in its header.
- [syntax.md](syntax.md): every form, with the grammar.
- [spec.md](spec.md): what each construct means and what it costs;
  section 3.2 for context rows, 3.9 for the cost model, 3.7 for contracts.
- [internals.md](internals.md): how the compiler lowers Seam to 26.3
  commands, providers, and state machines.
- [migration.md](migration.md): bringing an existing pack over.
- The [index page](index.md#skip-seam-when) (or the repository README), in
  case this is not the tool you need.
