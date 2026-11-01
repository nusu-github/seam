# Seam Examples

Ten self-contained programs ordered by complexity, from a 20-line gaze particle
effect to a 32-bit float ray tracer and boids simulation. Every program is
compiled in both release and `--debug` mode by the test suite and verified
against a headless Java Edition 26.3 server in `tools/scenarios/ex-*.txt`.

| Level | File | What it demonstrates | What to experiment with |
|---|---|---|---|
| 1 · Play | [`01_gaze.seam`](01_gaze.seam) | Vanilla commands as statements; `at` and `anchored eyes` context checking | Change `DISTANCE` or the particle type |
| 2 · Time | [`02_rocket.seam`](02_rocket.seam) | `async fn`, `await <time>`, and loops across ticks on any entity | Adjust the wait durations or levitation amplifier |
| 3 · World | [`03_slime_king.seam`](03_slime_king.seam) | `if let` on `this.attacker`, `summon` constructors, and `result of` | Change the split count or health threshold |
| 4 · Safety | [`04_shop.seam`](04_shop.seam) | `requires`, `ensures`, `old()`, `result`, and `--debug` chat reports | Plant an off-by-one bug in `buy` and build with `--debug` |
| 4 · Math | [`05_wisp.seam`](05_wisp.seam) | `nbt` floats, `sin` and `cos` providers, `dyn`, and `at` vs `at this` | Change `RADIUS` or `SPEED` |
| 5 · Showcase | [`06_bullets.seam`](06_bullets.seam) | `assume count(...)` and `cost <= N`: proving a tick budget at compile time | Add a command to `step` to trigger a budget error |
| 5 · Showcase | [`07_mandelbrot.seam`](07_mandelbrot.seam) | Spreading a heavy nested loop across ticks with a single `await` | Adjust `MAX_ITER` or the block palette |
| 5 · Showcase | [`08_hanoi.seam`](08_hanoi.seam) | Recursive functions with automatic NBT stack frame management | Change `DISCS` |
| 5 · Showcase | [`09_raytrace.seam`](09_raytrace.seam) | 32-bit float providers, recursive reflection, and `await` rendering a scene | Adjust the spheres or reflection `DEPTH` |
| 5 · Showcase | [`10_boids.seam`](10_boids.seam) | Quadratic flock interactions, entity captures (`let me = this`), and cost scaling | Tweak the separation, alignment, and cohesion weights |

Additional test programs in this directory:

- [`boss.seam`](boss.seam) — Complete annotated boss fight program from [docs/syntax.md](../docs/syntax.md).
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

## Running against the headless server

To run an automated server scenario (see the [root README](../README.md)):

```sh
cargo run -p seam-cli -- build examples/08_hanoi.seam -o target/seam-ex-hanoi
python tools/mcserver.py run server tools/scenarios/ex-hanoi.txt --pack target/seam-ex-hanoi --report server/reports/ex-hanoi
```

For `09_raytrace.seam`, the rendered block canvas can be compared pixel-by-pixel
against a 32-bit IEEE 754 float reference after running its scenario:

```sh
python tools/read_blocks.py server/world 0 100 0 191 227 0 | python tools/raytrace_reference.py target/raytrace
```
