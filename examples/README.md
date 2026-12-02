# Seam Examples

Eleven self-contained programs ordered by complexity, from a 20-line gaze
particle effect to a 32-bit float ray tracer, boids simulation, and a five-file
tactical boss arena. Every program is compiled in both release and `--debug`
mode by the test suite and runs on a headless Java Edition 26.3 server.

| Level | File | What it demonstrates | What to experiment with |
|---|---|---|---|
| 1 · Play | [`01_gaze.seam`](01_gaze.seam) | Vanilla commands as statements; `at` and `anchored eyes` context checking | Change `DISTANCE` or the particle type |
| 2 · Time | [`02_rocket.seam`](02_rocket.seam) | `async fn`, `await <time>`, and loops across ticks on any entity | Adjust the wait durations or levitation amplifier |
| 3 · World | [`03_slime_king.seam`](03_slime_king.seam) | `if let` on `this.attacker`, `summon` constructors, and `result of` | Change the split count or health threshold |
| 4 · Safety | [`04_shop.seam`](04_shop.seam) | `requires`, `ensures`, `old()`, `result`, and `--debug` chat reports | Plant an off-by-one bug in `buy` and build with `--debug` |
| 4 · Math | [`05_wisp.seam`](05_wisp.seam) | `nbt` floats, `sin` and `cos` providers, `dyn`, `at` vs `at this`, and the price tag of an `nbt` field read every tick | Change `RADIUS` or `SPEED` |
| 5 · Showcase | [`06_bullets.seam`](06_bullets.seam) | `assume count(...)` and `cost <= N`: proving a tick budget at compile time | Add a command to `step` to trigger a budget error |
| 5 · Showcase | [`07_mandelbrot.seam`](07_mandelbrot.seam) | Spreading a heavy nested loop across ticks with a single `await` | Adjust `MAX_ITER` or the block palette |
| 5 · Showcase | [`08_hanoi.seam`](08_hanoi.seam) | Recursive functions with automatic NBT stack frame management | Change `DISCS` |
| 5 · Showcase | [`09_raytrace.seam`](09_raytrace.seam) | 32-bit float providers, recursive reflection, and `await` rendering a scene | Adjust the spheres or reflection `DEPTH` |
| 5 · Showcase | [`10_boids.seam`](10_boids.seam) | Quadratic flock interactions, entity captures (`let me = this`), cost scaling, and the price tag of writing `Pos` every tick | Tweak the separation, alignment, and cohesion weights |
| 5 · Showcase | [`11_arena/`](11_arena/main.seam) | Five-file wave and boss arena: `import`, action/scanned/change `on` handlers, `every`, `when` guards, `const for` geometry, `cancel` mid-cast, `poll every`, `sweep every`, and `seam cost --tick` | Run `/trigger ready`, soak the four Pylons to cancel `cataclysm`, or inspect [`11_arena/README.md`](11_arena/README.md) |

Additional test programs in this directory:

- [`boss.seam`](boss.seam) — The boss fight of the README's "At a glance", extended with a constructor and a global score; the reference program of the snapshot tests.
- [`fact.seam`](fact.seam) — Minimal recursive factorial function.

## Building and running an example

Build any `.seam` file into your world's `datapacks/` folder:

```sh
seam build examples/02_rocket.seam -o <world>/datapacks/rocket
```

Run `/reload` in game and execute the `/function` command shown in the example
file's header comment. Use `seam cost <file>` to inspect the symbolic
command-chain cost of each function, or pass `--debug` to `seam build` to enable
runtime contract and arithmetic checks.

### Warnings three examples print on purpose

`seam build` and `seam check` put a price tag on NBT that per-tick code reads
or writes ([Values and Locations](../docs/language/values.md#rules)): the game
serializes the whole entity for each access, about ten scores' worth of time
([the weight table](../docs/internals.md#5-lowering-cost-weights)). Three
examples keep such accesses, and their builds warn:

- **`03_slime_king`** (2 warnings): `King.watch` reads the slime's `Health`
  with `data get entity` from `tick`, since a mob has no health score and
  Seam has no damage event for mobs; `hurt`, which `watch` calls, merges a
  child's `Size` once per king. One king costs about ten scores a tick.
  Moving `watch` to an `every 1s` block reads it once a second, at the price
  of noticing a hit up to a second late, and the warnings say "periodically"
  instead of "every tick".
- **`05_wisp`** (1 warning over 5 sites): the `nbt` field `angle` is turned
  every tick, and each statement on an `nbt` field is a macro call on the
  wisp's record (about six scores, and three times that above 8 wisps, where
  every call misses the macro cache). A `score angle: int` in thousandths of
  a radian, read into a `float` local with `float(angle) / 1000.0`, removes
  the warning.
- **`10_boids`** (3 warnings): `Bird.store_position` writes `Pos[0]`, `Pos[1]`
  and `Pos[2]` with `execute store result entity`, which serializes each bird
  three times a tick. A vanilla command cannot take a position from scores
  any other way short of a macro `tp`, which re-parses for every bird, so the
  example pays this price, and the warning shows it.

How each example is run on the test server is in
[CONTRIBUTING.md](../CONTRIBUTING.md#server-verification).
