# Selectors

A selector in Seam is a vanilla selector whose arguments may name a class,
its fields and compile-time constants. This page covers the argument forms,
the ranges the compiler writes, the origin and dimension of a selector, and
the type a selector has. The classes and fields a selector tests are in
[Entities](entities.md); the context a selector requires in
[Functions and Context Rows](functions.md); selectors inside vanilla command
lines in [Vanilla Commands](commands.md).

```seam fragment
@e[Boss, enraged, hp <= 100, distance <= 10]
@e[Boss, !enraged, phase == Idle, limit = 1, sort = nearest]
@a[x = ZONE_X + i * 16, y = 64, z = 0, dx = 15, dy = 10, dz = 15]
```

## Argument forms

| Form in Seam | Meaning | Compiled argument |
|---|---|---|
| `Boss` | A class, first among the arguments when fields follow | `type=zombie,tag=<ns>.Boss` |
| `enraged`, `!enraged` | A `tag` field of the class, set or not set | `tag=enraged`, `tag=!enraged` |
| `hp <= 100`, `hp < 100`, `hp == 100`, `10 <= hp <= 50` | A `score` `int` field compared with a constant | `scores={hp=..100}`, `scores={hp=..99}`, `scores={hp=100}`, `scores={hp=10..50}` |
| `phase == Idle`, `phase == Phase.Idle` | A `score` `enum` field equal to a variant | `scores={phase=0}` |
| `distance <= 10`, `5 <= distance <= 10`, `level >= 5`, `x_rotation <= 0` | A vanilla range key: `distance`, `level`, `x_rotation`, `y_rotation` | `distance=..10`, `distance=5..10`, `level=5..`, `x_rotation=-90..0` |
| `x = 0`, `dx = SIZE - 1` | An origin or box key (`x`, `y`, `z`, `dx`, `dy`, `dz`) with a literal or a constant expression | `x=0`, `dx=31` |
| `limit = N` | The most entities matched: an `int` literal or a constant `int` name | `limit=3`; `limit = 1` makes the selector `T?` |
| `key = value`, `key = !value` | Any other vanilla key (`sort`, `gamemode`, `team`, `type`, `tag`, `name`, `predicate`, `nbt={...}`) | Passed through (`gamemode=!spectator`) |

Tests of one field or key are joined: `hp >= 5, hp <= 10` compiles to
`scores={hp=5..10}`, and `distance <= 5, distance >= 1` to `distance=1..5`.

## Origin and dimension

A selector with `distance`, a box (`dx`, `dy`, `dz`) or `sort = nearest`
measures from the execution position and needs `at`. A selector that gives
all three of `x`, `y` and `z` measures from that point instead and needs no
position:

```seam fragment
tick {
    for p in @a[x = 0, y = 64, z = 0, dx = 32, dy = 16, dz = 32] { ... }
    in minecraft:the_nether {
        for p in @a[x = 0, y = 64, z = 0, dx = 32, dy = 16, dz = 32] { ... }
    }
}
```

Either selector searches the execution dimension only. `tick`, `load` and
`every` run in the dimension of the world spawn, so a box in another
dimension is written inside `in <dimension> { ... }`.

## Multiplicity

| Selector | Type | Use |
|---|---|---|
| `@s` | `T`, the executor's class | Directly, as `this` |
| `@s[...]` (`@s[Player]`) | `T?` | `if let p = @s[Player] { ... }` |
| `@p[...]`, `@n[...]`, `@r[...]` | `Player?` (`@p`, `@r`) or `Entity?` (`@n`), narrowed to `T?` by a class `T` in `[...]` | `if let p = @p[distance <= 10] { ... }` |
| `@e[..., limit = 1]`, `@a[..., limit = 1]` | `T?` | `if let b = @e[Boss, limit = 1] { ... }` |
| `@e[...]`, `@a[...]` without `limit = 1` | `Query<T>` | `for b in @e[Boss] { ... }`, `count(...)`, `exists(...)` |

## Rules

1. **Class argument.** A class name is written first when field arguments
   follow; it compiles to the class's vanilla type and class tag
   ([Entities](entities.md#rules)). A `tag` field compiles to `tag=<name>`
   or `tag=!<name>`; a `score` field compared with a constant, or an `enum`
   field compared with a variant, compiles to an entry of `scores={...}`,
   both under the field's physical name. An `nbt` field cannot be tested
   (`@e[Mage, mana > 1]` is an error): it lives in the entity's record, not
   in a score.
2. **Closed intervals.** A vanilla range `a..b` includes both ends. On an
   integer `score` field, `<` and `>` are adjusted by one (`hp < 100`
   compiles to `scores={hp=..99}`); `!=` on a score field is an error, since
   a selector has no negated score range. In an expression, `hp > 2147483647`
   is simply false; in a selector it leaves no value and is an error.
3. **One argument per key.** The tests of one `score` field, of `distance`
   and of `level` in a selector intersect into one argument, and a
   `scores = {...}` written out joins the score fields' tests. Tests that
   leave no value (`hp > 5, hp < 3`, `5 < hp < 6`, `hp > 2147483647`,
   `0.6 <= distance <= 0.5`) are an error.
4. **`distance` and `level`.** Neither is negative: a negative low end reads
   as 0 (`-1 <= distance <= 3` compiles to `distance=0..3`), and a negative
   high end (`level < 0`) matches no entity. The key stays in the selector
   either way, and with it its effect: `distance` confines the selector to
   the execution dimension and `level` to players.
5. **Strict comparison on floating-point keys.** `<` and `>` on `distance`,
   `x_rotation` and `y_rotation` are errors; `<=` and `>=` are written.
6. **Rotations.** `x_rotation` is the pitch, in -90..90; `y_rotation` is the
   yaw, in -180..180, where 180 and -180 are one direction. Both ends are
   read as `float`; an end beyond the extent is an error. Both ends are
   written, an open end as the end of the extent (`x_rotation <= 0` compiles
   to `x_rotation=-90..0`, `y_rotation >= 90` to `y_rotation=90..180`), and a
   range over the whole extent leaves the key out.
7. **A reversed rotation range** (higher end first) is the arc across 180:
   `170 <= y_rotation <= -170` matches a yaw in 170..180 or -180..-170, and
   `45 <= x_rotation <= -45` a pitch in 45..90 or -90..-45. Each rotation key
   is tested once in a selector.
8. **Point and box keys.** `x`, `y`, `z`, `dx`, `dy`, `dz` take one number
   or one constant expression (`x = X0`, `dx = SIZE - 1`). A selector that
   gives all three of `x`, `y` and `z` measures from that origin and requires
   no `at`; otherwise `distance`, `dx`, `dy`, `dz`, `sort = nearest` and
   `sort = furthest` require `at`, and so do `@p` and `@n`
   ([Functions and Context Rows](functions.md#rules)).
9. **Dimension.** A selector with `distance`, a box or an origin matches only
   entities in the execution dimension. `tick`, `load`, `every` and
   scheduled bodies run in the dimension of the world spawn (the Overworld,
   unless the spawn was moved); a box or a sphere elsewhere is written inside
   `in <dimension> { ... }`. Without the block, the selector compiles and
   matches only entities at those coordinates in the spawn's dimension.
10. **`limit`.** `limit = N` takes an `int` literal or a constant `int` name
    (a global, a local, or a `const for` variable), from 1 to 2147483647, and
    is written as its value in each copy. `limit = 1` makes the selector
    `T?`. Any other vanilla key and value pass through unchanged.
11. **Types.** An unfiltered `@s` has type `T`, the executor's class. `@s[...]`,
    `@p`, `@n`, `@r` and a selector with `limit = 1` have type `T?`, where `T`
    is the class named in the arguments, else `Player` for `@p`, `@r` and
    `@a`, else `Entity`. Every other selector has type `Query<T>`.
12. **Hoisted tests.** In `for b in q { if <cond> { ... } }` without `else`,
    the tests of `b`'s `score` and `tag` fields in `<cond>` move into `q`'s
    selector when `q` has no `limit` and no `sort`; so do the tests of a
    `when` guard of a method called in the fork
    ([Functions and Context Rows](functions.md#rules): fork guards).
13. **`nbt = ...`.** A selector with an `nbt` argument reads the entity's NBT
    and carries a price tag in per-tick code
    ([Values and Locations](values.md#rules): per-tick NBT).
