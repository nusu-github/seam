# Events and Periodic Entries

An `on` handler runs when something happens to a player or to an entity's
score; an `every` block runs on a period. This page covers the three kinds of
handler, what each is paid per occurrence or per tick, and the periodic
entries. The other entry points, `tick` and `load`, are in
[Programs and Files](program.md); coroutines started from a handler in
[Coroutines](coroutines.md); the budget tables in
[Contracts and Cost](contracts.md) and the
[Command-Line Reference](../cli.md#reading-seam-cost---tick).

```seam fragment
// 1. An action handler: a hidden advancement, paid only when the action occurs
on Player.kill of Grunt at this {
    kills += 1
    particle minecraft:happy_villager ~ ~1 ~ 0.5 0.5 0.5 0 10
}

// 2. Scanned handlers: a scoreboard criterion or /trigger, scanned once a tick
on Player.join at this {
    attach Hero
}

on trigger shop(choice: int) at this {
    if choice == 1 { buy_potion() }
}

// 3. A change handler: a score field compared with its previous value once a tick
entity Grunt : minecraft:zombie {
    score hp: int = 20
    on change hp at this {
        if hp <= 5 && old(hp) > 5 { enrage() }
    }
}

// 4. A periodic entry
every 1s {
    update_timer()
}
```

Every `on` handler runs with the row `{ this: <Class>, at: this, in: any }`;
`every` runs with `{ this: none, at: none, in: any }`, the row of `tick`.

## Handler forms

| Form | Placement | Fires |
|---|---|---|
| `on <PlayerClass>.kill of <Class> { ... }`<br>`on <PlayerClass>.killed by <Class> { ... }`<br>`on <PlayerClass>.hurt by <Class> { ... }`<br>`on <PlayerClass>.consume <item\|#tag> { ... }`<br>`on <PlayerClass>.place <block\|#tag> { ... }`<br>`on <PlayerClass>.use_on <block\|#tag> { ... }`<br>`on <PlayerClass>.inventory { ... }`<br>`on <PlayerClass>.dimension <dim> { ... }`<br>`on <PlayerClass>.sleep { ... }`<br>`on <PlayerClass>.tame { ... }`<br>`on <PlayerClass>.trade { ... }` | Top level | Per occurrence |
| ``on <PlayerClass>.advancement <trigger> [`<json>`] { ... }`` | Top level | Per occurrence |
| `on <PlayerClass>.death { ... }`<br>`on <PlayerClass>.join { ... }`<br>`on <PlayerClass>.leave { ... }`<br>`on <PlayerClass>.stat <criterion> { ... }` | Top level | Per tick (a scan of the players) |
| `on trigger <name>[(v: int)] { ... }` | Top level | Per tick (a scan of the players) |
| `on change <field> [at this] [cost <= N] { ... }` | Inside `entity <Class>` | Per tick (a scan of the class) |
| `every <time> { ... }` | Top level | Per tick, amortized over the period |
| `sweep every <time> [grace <time>]` | Top level, once | Per tick, amortized ([Entities](entities.md#rules)) |
| `async fn f() [row] poll every <time> { ... }` | On an entity coroutine | Per tick, amortized ([Coroutines](coroutines.md#rules)) |

## Action handlers

An **action handler** is declared on `Player` or on a class derived from
`Player` (`entity Hero : Player`). Each becomes one hidden advancement whose
reward function is the handler: nothing runs on a tick when the action does
not occur.

| Event | Advancement trigger | Filter | The other entity in the body |
|---|---|---|---|
| `kill of T` | `minecraft:player_killed_entity` | Victim class `T` | Not reachable (`this.target` is empty on a player) |
| `killed by T` | `minecraft:entity_killed_player` | Killer class `T` | `if let a = this.attacker` |
| `hurt by T` | `minecraft:entity_hurt_player` | Attacker class `T` | `if let a = this.attacker` |
| `consume <item>` | `minecraft:consume_item` | Item id or `#tag` | — |
| `place <block>` | `minecraft:placed_block` | Block id or `#tag` | — |
| `use_on <block>` | `minecraft:item_used_on_block` | Block id or `#tag` | — |
| `inventory` | `minecraft:inventory_changed` | None | — |
| `dimension <dim>` | `minecraft:changed_dimension` | Destination dimension id | — |
| `sleep` | `minecraft:slept_in_bed` | None | — |
| `tame` | `minecraft:tame_animal` | None | — |
| `trade` | `minecraft:villager_trade` | None | — |

Any other trigger is reached through the escape hatch, with its conditions
as raw JSON:

```seam fragment
on Player.advancement minecraft:enchanted_item `{"item": {"items": "minecraft:book"}}` at this {
    tellraw @s "A book, enchanted"
}
```

## Scanned handlers

A **scanned handler** reads a scoreboard criterion or a `trigger` objective
once per tick over the players, at the start of `<ns>:tick`.

| Handler | Criterion | Runs |
|---|---|---|
| `on <PlayerClass>.death { ... }` | `deathCount` | On the first tick after the player respawned, at the respawn position |
| `on <PlayerClass>.join { ... }` | `minecraft.custom:minecraft.leave_game` and the world's load count | On the first join, after a disconnect, a kick or a timeout, and after a singleplayer world was reopened or the server restarted |
| `on <PlayerClass>.leave { ... }` | The same | On the tick the player returns, right before that player's `join` handlers; not on the first join |
| `on <PlayerClass>.stat <criterion> { ... }` | `<criterion>` (`minecraft.custom:minecraft.jump`) | When the criterion's score is 1 or more |
| `on trigger <name>[(v: int)] { ... }` | `trigger` objective `<ns>.t.<name>` | When a player's `/trigger <ns>.t.<name> [set\|add <v>]` leaves a value other than `0` |

A `/trigger` handler is the way a chat link or a dialog button reaches the
program:

```seam fragment
on trigger shop(choice: int) at this {
    if choice == 1 { give @s minecraft:golden_apple 1 }
}
```

## Change handlers

A **change handler** sits inside a class and watches one `score` field of
the class or of an ancestor. Once a tick, every instance whose field differs
from its value at the previous tick runs the handler, with `old(<field>)` as
the previous value, which makes rising-edge (`if x > old(x)`), falling-edge
(`if hp < old(hp)`) and threshold (`if hp <= 5 && old(hp) > 5`) tests one
line each.

## Periodic entries

`every <time> { ... }` runs its block every `<time>` from the moment the pack
loads. The sweep of [Entities](entities.md) and the `poll every` of
[Coroutines](coroutines.md) are **periodic entries** of the same kind. A
block that must keep a period longer than the time between restarts compares
the game time with a score it stored, since every load restarts the period.

## Rules

1. **Handlers.** An `on` handler is a top-level item, except `on change`,
   which is a member of a class. Every `on` handler runs with the row
   `{ this: <Class>, at: this, in: any }`, takes an optional `at this` and an
   optional `cost <= N`, and may not `await`; `start f()` runs a coroutine
   from a handler ([Coroutines](coroutines.md#rules)).
2. **Cost.** An action handler is paid per occurrence: `1 + body` for the
   chain of one occurrence, which its `cost <= N` bounds. A scanned handler
   and a change handler are paid per tick, by the scan that finds them; an
   `every` block is paid `1 + body` per firing, amortized over its period.
   `seam cost --tick` reports both tables
   ([Command-Line Reference](../cli.md#reading-seam-cost---tick)).
3. **Action handler.** An action handler is declared on `Player` or on a
   class derived from `Player`. Each handler is one hidden advancement under
   `data/<ns>/advancement/on/` whose reward function
   `<ns>:on/<event>_<n>` first revokes the advancement and then runs the
   body. The reward is a chain of its own: when the chain limit cuts it, the
   action that fired it is done and stays done, the body's writes up to the
   cut stay, and the next occurrence fires.
4. **Filters.** `of T` filters the victim, `by T` the killer or attacker, by
   the class's vanilla type and class tag; a derived player class
   (`on Hero.kill of Grunt`) filters the player the same way. No entity NBT
   is read for a filter. An item or block filter takes an id or a `#tag`; a
   dimension filter takes the destination dimension id. In the body of
   `killed by T` and `hurt by T` the other party is `this.attacker`; the
   victim of `kill of T` is not reachable.
5. **Escape hatch.** ``on <PlayerClass>.advancement <trigger> [`<json>`]``
   takes any advancement trigger id and an optional `conditions` object in
   backticks, checked for JSON syntax and emitted as written. A trigger that
   the game tests on a timer (`minecraft:tick`, `minecraft:location`) or
   continuously while a state holds (`minecraft:using_item`,
   `minecraft:enter_block`) runs its handler on every matching tick, and
   such a handler is per-tick code for the price tags of NBT
   ([Values and Locations](values.md#rules)).
6. **Several action handlers.** Each handler has its own advancement. When
   several match one action, their order is unspecified.
7. **Scanned handlers run for a live player.** The scan at the start of
   `<ns>:tick` selects players who are not on the death screen. A death, a
   stat, a `/trigger` or a return that happened while the player was dead
   stays in its score until the respawn, and a player who never respawns runs
   none of these handlers.
8. **`death`.** Runs on the first tick after the player respawned, at the
   respawn position, and resets `deathCount` to `0`.
9. **`join` and `leave`.** `join` runs on a player's first join, after a
   reconnect from a disconnect, a kick or a timeout, and after a singleplayer
   world was reopened or the server restarted. `leave` runs on the tick the
   player returns, before that player's `join` handlers, and not on the first
   join. A `leave` handler cannot run while the player is gone: it runs at
   the return position, and the time of leaving is unknown. A load of the
   pack with no player online counts as every player having left, so
   closing and reopening a singleplayer world runs `leave` then `join` on the
   first tick. Acting the moment someone leaves is done by counting `@a` in
   an `every` block.
10. **`stat`.** Runs when the criterion's score is 1 or more and resets it to
    `0`. The criterion is checked at compile time: its shape, its stat type,
    and its name against the registries of the release (a stat of another
    namespace passes). Criteria a command cannot reset (`health`, `food`,
    `air`, `armor`, `xp`, `level`) and criteria nothing counts (`dummy`,
    `trigger`) are errors.
11. **Several handlers on one score.** The score is reset once, before the
    handlers run, and the handlers run in declaration order, each only for a
    player who is of its class on that tick: a death before a player became a
    `Hero` does not fire `on Hero.death`. A handler that kills the player or
    is cut short by the chain limit does not fire again.
12. **`trigger`.** `on trigger <name>` creates the objective `<ns>.t.<name>`
    and enables it for every player each tick. The handler runs when a
    player's `/trigger` leaves a positive value, or, with `(v: int)`
    declared, any value but `0`; it binds `v` to the value and returns the
    score to `0`. `0` is the value at rest, so `set 0` runs nothing; without
    a parameter a negative value runs nothing and stays until the player sets
    a positive one. A name has one handler; a second `on trigger` of the same
    name is an error. Any player may run `/trigger`: the value is input.
13. **Change handler.** `on change <field>` watches a `score` field of the
    class or of an ancestor. Its shadow objective is `<ns>.prev.<obj>`, where
    `<obj>` is the field's physical name, created by `load`. Once a tick,
    after the scan of rule 7 and before the `tick` blocks, every instance of
    the class whose field differs from its shadow sets the shadow to the new
    value and runs the handlers. Two writes in one tick are one change, and
    a write undone in the tick is none. Handlers on one field run in
    declaration order, a class's and its subclass's alike, and all see the
    same `old(<field>)`. A handler that kills the entity or is cut short by
    the chain limit does not fire again.
14. **The objective is the identity.** The scan, the shadow and the old value
    belong to the field's objective: a write to it by another pack or a
    vanilla command is a change, and two classes whose fields share a name
    but not an objective are scanned apart.
15. **`old(<field>)`.** Inside the body, `old(<field>)` and
    `old(this.<field>)` are the value of the previous tick. It reads no other
    field, and not inside `for` or `if let`, where the name means another
    entity's field. A write to the field in the body, on this instance or
    another, is a change on the next tick, so `on change hp { hp = hp + 1 }`
    fires every tick.
16. **Shadow initialization.** `summon` sets the shadow to the field after
    its block, so a new instance and the block's writes are not changes.
    `attach` sets the shadow only if it is unset, so an instance already
    watched for the field through another class keeps a change it has not
    reported. An instance whose field is unset does not fire, and the field
    stays unset; one whose field is set and whose shadow is not, such as an
    instance from before the handler existed, fires once.
17. **`every`.** `every <time> { ... }` is a top-level item with the row of
    `tick`; `await` in it is an error, and `start f()` is allowed. The block
    runs every `<time>` after `#minecraft:tick` in the same server tick, and
    a body cut short by the chain limit keeps its period.
18. **Phases.** The blocks of one period start on distinct ticks: the `k`-th
    block of a period starts `1 + (k mod period)` ticks after `load`, before
    the user's `load` blocks run. Blocks of coprime periods (`5t` and `7t`)
    coincide once per product of the periods. The sweep and the `poll every`
    entries are numbered after the blocks, the sweep first and then the
    coroutines in source order, so declaring one moves no block's phase.
19. **Every load restarts the period.** A `/reload` does not double a block,
    and it drops what remained of the block's period: a block fires within
    its phase of every `/reload` and every server start, the latter with no
    player online, and a period longer than the time between restarts never
    completes. A block removed from the program needs nothing: its pending
    schedule finds no function.
20. **Per-tick NBT.** A block of a period under `20t` is per-tick code for
    the price tags of NBT; one of `20t` or more turns the error on a player's
    NBT into a warning and keeps the other warnings, marked "periodically"
    ([Values and Locations](values.md#rules)).
