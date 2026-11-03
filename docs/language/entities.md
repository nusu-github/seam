# Entities

An entity class names a kind of entity in the world, the per-entity state the
program keeps on it, and the methods that run as it. This page covers class
declarations, fields and their physical names, how many entities a name
stands for, relations, captures, constructors, and the lifetime of an
entity's storage record. Context rows and methods as functions are in
[Functions and Context Rows](functions.md); selector arguments in
[Selectors](selectors.md); the types and locations of field values, and the
price of NBT in per-tick code, in [Values and Locations](values.md); `on
change` handlers in [Events and Periodic Entries](events.md).

## Classes

```seam fragment
entity Boss : minecraft:zombie {
    score hp: int in "boss_hp" = 500
    score phase: Phase = Phase.Idle
    tag   enraged in "boss.enraged"
    nbt   title: string = "Ancient King"
    invariant hp >= 0

    on change hp at this {
        if hp <= 100 && old(hp) > 100 {
            enraged = true
        }
    }

    fn hit(dmg: int) when hp > 0 { ... }
}
```

| Declaration | Meaning |
|---|---|
| `entity Name : minecraft:zombie` | A class over a vanilla entity type (written with its namespace). `@e[Name]` compiles to `@e[type=zombie,tag=<ns>.Name]`. |
| `entity Elite : Boss` | A class derived from another class: it carries the ancestor's class tags (`<ns>.Boss` and `<ns>.Elite`), fields, invariants and methods. |
| `entity Marked` | A class with no parent: it matches any entity carrying `<ns>.Marked` and cannot be summoned. |
| `Entity`, `Player` | The built-in root classes. `Player` is the class of `@a`, `@p` and `@r`. |

## Fields

Every field declares where its value lives:

| Declaration | Allowed types | Default if omitted | Underlying storage |
|---|---|---|---|
| `score <name>[: <type>] [in "<obj>"] [= <const>]` | `int` (the default), `bool`, or an `enum` | `0`, `false`, or the first variant | Scoreboard objective `<name>` (or `<obj>`) on the entity |
| `tag <name> [in "<tag>"]` | `bool` | `false` (no initializer) | Entity tag `<name>` (or `<tag>`) |
| `nbt <name>: <type> [= <const>]` | `int`, `float`, `bool`, `string`, or an `enum` | `0`, `0.0`, `false`, `""`, or the first variant | The entity's record `<ns>:seam/e/<id>` in command storage |

`in "..."` gives a `score` or `tag` field its **physical name**: the objective
or the tag that every command the compiler writes for the field uses. The
source and the diagnostics keep the field's own name. A physical name binds
an objective another pack already uses (`score hp: int in "boss_hp"`), or
gives two classes separate objectives for one field name.

An `nbt` field lives in a record keyed by the entity's runtime id, so each
statement that reads or writes one is a macro call on that record. Where such
a statement runs every tick, the compiler puts a price tag on it
([Values and Locations](values.md#rules): per-tick NBT).

## Methods, invariants and `on change`

- **Methods** are functions declared inside the class. Their executor is the
  instance (`this: Name`); a method never writes `as`. Fields and sibling
  methods are reached bare (`hp`, `burst()`) or through `this` (`this.hp`,
  `this.burst()`).
- **Position.** Running as an entity does not place the execution position at
  that entity. A method that uses `~`, `^` or a position-dependent command
  around its own entity declares `at this`
  ([Functions and Context Rows](functions.md)).
- **`invariant <expr>`** is a class invariant, checked in `--debug` builds
  ([Contracts and Cost](contracts.md)).
- **`on change <field> [at this] [cost <= N] { ... }`** runs when the `score`
  field changed since the previous tick; `old(<field>)` is the previous value
  ([Events and Periodic Entries](events.md)).

## Multiplicity

A name for an entity stands for exactly one, at most one, or any number of
entities, and the type says which:

| Tier | Form | Type | Use |
|---|---|---|---|
| Single | `this` (or `@s`) | `T` | The current executor. A context, not a value: it cannot be stored in a variable. |
| Optional | `this.attacker`, `this.owner`, `@s[Boss, hp < 100]`, `@p`, `@e[Boss, limit = 1]` | `T?` | Zero or one entity. Bound with `if let` before use. |
| Query | `@e[Boss, distance <= 10]`, `this.passengers` | `Query<T>` | Zero or more entities, evaluated at each use. Bound with `for`, or asked with `count()` and `exists()`. |
| Capture | `let me = this`, used inside a binding of another entity | `T` | The outer executor reached from inside a fork over another entity. |

## Relations

Every entity (`this`, or a bound name `b`) exposes the game's `execute on`
relations as fields. `[ClassName]` after the relation narrows it to a class:

| Relation | Type | Narrowed | The entity it names |
|---|---|---|---|
| `this.attacker` | `Entity?` | `this.attacker[Player]` → `Player?` | The last entity that damaged `@s` in the previous 5 seconds |
| `this.controller` | `Entity?` | `this.controller[Player]` → `Player?` | The entity riding and steering `@s` |
| `this.leasher` | `Entity?` | `this.leasher[Player]` → `Player?` | The entity holding `@s` on a lead |
| `this.origin` | `Entity?` | `this.origin[Boss]` → `Boss?` | The entity that shot, threw or summoned `@s` (projectiles, area effect clouds, evoker fangs) |
| `this.owner` | `Entity?` | `this.owner[Player]` → `Player?` | The owner of a tameable mob or a projectile |
| `this.target` | `Entity?` | `this.target[Player]` → `Player?` | The attack target of a mob |
| `this.vehicle` | `Entity?` | `this.vehicle[Entity]` → `Entity?` | The entity `@s` rides |
| `this.passengers` | `Query<Entity>` | `this.passengers[Player]` → `Query<Player>` | Every entity riding `@s` directly (`for p in this.passengers`) |

## Binding and captures

`if let b = this.attacker { ... }` and `for b in @e[Boss] { ... }` enter the
bound entity's context: inside the body, `this` is that entity and `b` is a
name for it. The outer executor is reached by binding it first:

```seam fragment
entity Grunt : minecraft:zombie {
    score atk: int = 1
}

entity Leader : minecraft:zombie {
    score atk: int = 5

    fn rally() at this {
        let me = this
        for g in @e[Grunt, distance <= 16] {
            g.atk = me.atk        // a field of the outer entity
            tp @s ${me}           // the outer entity as a command target
        }
    }
}
```

Each use of `me` inside the fork scans `me`'s class for the entity. An inner
loop that only reads a scalar field of the outer entity copies it into a
local before the loop (`score my_atk = this.atk`) and spares the scan.

## Constructors and attachment

```seam fragment
fn spawn() at {
    summon Boss {
        data merge entity @s {CustomName:"Ancient King"}
    }
}

for p in @a { attach Adventurer }
detach Adventurer
```

`summon T` creates an entity of `T`'s vanilla type at the execution position
and runs the block as the new entity. `attach T` turns the current executor
into a `T` when it is of `T`'s vanilla type and not a `T` yet; `detach T`
takes the class off again and keeps the entity's state for a later `attach`.

## Records and their lifetime

The game kills, despawns and unloads entities outside the program's control,
and the program has no destructor to run then. An entity's `score` and `tag`
fields vanish with the entity; its `nbt` record in command storage does not.
The compiler drops the record where it sees the entity die, which is a
`kill` of the executor written in the program, and a `sweep every` deletes
the records of entities that died any other way:

```seam fragment
sweep every 10s grace 7d
```

Each period, the sweep looks up a batch of recorded ids; an id whose entity
is missing for longer than the grace loses its record. A mob whose chunk
stays unloaded longer than the grace is indistinguishable from a dead one
and loses its state, so the grace is chosen longer than any chunk that holds
such mobs stays unloaded.

## Rules

1. **Class.** A class is an optional vanilla entity type and the class tag
   `<ns>.<Name>`. An instance of the class is an entity of that type, or of
   any type when the class has none in its ancestry, carrying the tags of the
   class and of every ancestor. `@e[Name]` compiles to
   `@e[type=<vanilla type>,tag=<ns>.Name]`, and a selector of a class matches
   the instances of every class derived from it. `Entity` and `Player` are
   the built-in roots; a derived class inherits the fields, invariants,
   methods and `on change` handlers of its ancestors.
2. **`score` field.** `score name[: type] [in "<obj>"] [= default]` holds an
   `int` (the default type), a `bool` or an `enum` in a scoreboard objective
   on the entity; the default value is `0`, `false` or the first variant. The
   objective is `name`, or `<obj>` when `in` is written.
3. **`tag` field.** `tag name [in "<tag>"]` holds a `bool` as an entity tag,
   `name` or `<tag>`. It starts `false` and takes no initializer.
4. **`nbt` field.** `nbt name: type [= default]` holds an `int`, `float`,
   `bool`, `string` or `enum` in the entity's record `<ns>:seam/e/<id>`
   ([Values and Locations](values.md)); the default value is `0`, `0.0`,
   `false`, `""` or the first variant. An `nbt` field has no physical name:
   `in` after one is an error. An `nbt` field cannot be tested in a selector
   ([Selectors](selectors.md#rules)).
5. **Physical names.** A physical name is made of letters, digits, `_`, `.`,
   `+` and `-`, and does not start with `<ns>.`, which is the compiler's.
   Two fields of one class and its ancestors cannot share an objective or a
   tag; fields of unrelated classes may. A subclass that redeclares an
   inherited field gives it the same kind, type and physical name. Every
   command the compiler writes for the field uses the physical name: reads
   and writes, selector arguments (`@e[Boss, hp < 5, enraged]`), `when`
   guards, text component splices, the defaults of `summon` and `attach`, the
   objectives `load` creates, and the shadow objective of `on change`
   ([Events and Periodic Entries](events.md#rules)). Diagnostics use the
   field's name.
6. **Methods.** A function declared inside `entity T { ... }` has the implicit
   row `this: T` and never writes `as`; its fields and sibling methods are
   named bare or through `this`. Bare `at` on a method is a warning
   ([Functions and Context Rows](functions.md#rules)).
7. **Invariants.** `invariant <expr>` is checked in `--debug` builds on
   entry to and exit from every method of the class, after a `summon` or
   `attach` block, and on every resume of an `async` method
   ([Contracts and Cost](contracts.md#rules)).
8. **Tiers.** `this` and an unfiltered `@s` have type `T`, the executor's
   class. A relation, a filtered `@s[...]`, `@p`, `@n`, `@r`, and a selector
   with `limit = 1` have type `T?`. Any other selector, and `passengers`,
   have type `Query<T>`. A `T` is a context and cannot be stored in a data
   variable; a `T?` is bound with `if let` before use; a `Query<T>` is bound
   with `for` or passed to `count()` and `exists()`.
9. **Narrowing.** A relation has type `Entity?` (`passengers`:
   `Query<Entity>`) until a class filter narrows it: `this.attacker[Player]`
   has type `Player?`. A filtered `@s` is narrowed the same way: `@s[Player]`
   has type `Player?`, since the filter may reject the executor.
10. **Binding enters a context.** Inside `if let b = r { ... }` and
    `for b in q { ... }`, the executor is the bound entity: `this` names it
    and `b` is an alias. In `if let b = e { then } else { otherwise }` the
    relation or selector is evaluated once, and nothing the `then` branch
    does makes the `else` branch run.
11. **Captures.** A name bound before a fork (`let me = this`, or the
    variable of an enclosing fork) names the outer entity inside the fork.
    Reading or writing `me.field`, calling `me.method()`, or splicing
    `${me}` into a command identifies the entity by its id score and scans
    its class once per use.
12. **Lazy queries.** `let q = @e[Boss]` binds the selector; every use of `q`
    evaluates it against the world again.
13. **`summon`.** `summon T` and `summon T { ... }` require `at`. They create
    an entity of `T`'s vanilla type at the execution position, add the tags
    of `T` and its ancestors, set every `score` and `nbt` field to its
    default, set the shadow of every watched field, and run the block as the
    new entity with the row `{ this: T, at: this }`. A class without a
    vanilla type in its ancestry cannot be summoned. In `--debug` builds the
    invariants are checked after the block.
14. **`attach` and `detach`.** `attach T` requires an executor whose static
    class is compatible with `T`'s vanilla type. When the executor is of that
    type and has no `T` tag, `attach` adds the tags of `T` and its ancestors,
    sets every unset `score` and `nbt` field to its default, sets every unset
    shadow of a watched field, and runs the optional block as `T` at the
    unchanged position; in `--debug` builds the invariants are checked after
    the block. When the executor is a `T` already, `attach` does nothing.
    `detach T` removes the tags of `T` and of its subclasses and keeps the
    entity's scores and record, so that a later `attach` finds them.
15. **Lifetime.** Entities die, despawn and unload outside the program's
    control, and there is no destructor. The body of a `for` may run on an
    entity that an earlier iteration killed; `requires alive` tests that
    `@s` still exists ([Contracts and Cost](contracts.md#rules)).
16. **Eager drop.** A whole-statement `kill`, `kill @s`, `kill ${this}` or
    `kill ${b}` where `b` is the executor, on a class that has `nbt` fields
    and is not a player class (one whose vanilla type, own or inherited, is
    `minecraft:player`), deletes the entity's record `<ns>:seam/e/<id>`
    before the kill. A `kill` under an `execute` prefix, a filtered
    `kill @s[...]` and a bulk `kill @e[Boss]` delete nothing; `for b in
    @e[Boss] { kill @s }` deletes each record. A player's record is never
    deleted. With `sweep every`, the drop removes every `nbt` field the sweep
    knows (an entity attached to a second class keeps that class's fields in
    the same record) and the sweep's entry for the id.
17. **Without a sweep.** Nothing deletes the record of a non-player entity
    that dies outside a program `kill` (killed by a player, by a vanilla
    `kill @e[...]`, by another pack, or despawned). `seam build` prints one
    note naming the classes with `nbt` fields whose instances cannot be
    players.
18. **`sweep every <time> [grace <time>]`.** A program declares at most one
    sweep. The period is `1t` to `2147483647t`; the grace is `1t` to
    `2147483646t` and defaults to three periods.
19. **What a sweep tracks.** The sweep tracks the records of classes whose
    instances cannot be players: classes whose vanilla type, own or
    inherited, is known and is not `minecraft:player`. A record enters the
    sweep's index at its next write by the constructor, by `attach`, or by any
    method or binding that writes a field; a record last written by a build
    without `sweep every` enters the index at its next write. A player's
    record, and that of a class under `Player`, of the type
    `minecraft:player`, or without a vanilla type, is never indexed. A build
    without `sweep every` leaves an existing index unused. Ids are never
    reused.
20. **What a run does.** Each period the sweep visits the next 32 indexed
    ids. An id whose entity is found is cleared of its stamp. An id whose
    entity is missing is stamped with the game time if it has no stamp; once
    the stamp is `grace` ticks old, the record and the index entry are
    deleted. A run cut short by the chain limit loses no entry and doubles
    none; a cut inside a deletion can leave a second entry for the id, which
    stays until the entity is missing for the grace and costs one lookup per
    visit.
21. **Capacity.** With `n` indexed ids, each id is visited once every
    ⌈n/32⌉ periods, and at most 32 records are deleted per period. Mobs that
    die outside `kill` faster than that grow the index; a shorter period
    raises the capacity.
22. **Cost.** A lookup stops at the first match; a missing id has none, so
    each miss scans every loaded entity. A run with 32 missing ids scans 32
    times in one tick, and `seam cost --tick` counts the 32 lookups of a run
    as scans ([Command-Line Reference](../cli.md#reading-seam-cost---tick)).
23. **Grace.** The game time is read modulo 2147483647, so a stamp is at
    most 2147483646 ticks old, and a stamp from before the wrap is aged across
    it. A mob whose chunk stays unloaded longer than the grace is treated as
    dead: its record is deleted, and when the chunk loads again its `nbt`
    fields are missing from storage, with no default written back; the entity
    keeps its id and its tags. The grace is a lower bound, since an entity is
    seen again only when a run visits its id while it is loaded. With
    `sweep every 1d` the default grace is three in-game days, one hour of
    server time.
