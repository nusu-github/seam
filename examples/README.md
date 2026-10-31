# Examples

Eight small programs, from a flame on the end of your gaze to a recursive
solver, each a single file with what to try in its header comment. Every one
compiles in the test suite, in release and in debug, and has a server scenario
in `tools/scenarios/ex-*.txt`.

| Level | File | What it shows | Change this |
|---|---|---|---|
| 1 Play | [01_gaze](01_gaze.seam) | vanilla commands as they are; `at` is checked | `DISTANCE`, the particle |
| 2 Time | [02_rocket](02_rocket.seam) | `async`, `await` and loops across ticks, on any entity | the waits, the strength |
| 3 World | [03_slime_king](03_slime_king.seam) | `if let` on `this.attacker`, `summon`, `result of` | the number of slimes |
| 4 Safety | [04_shop](04_shop.seam) | `requires`, `ensures`, `result` and the debug build | plant the bug in `buy` |
| 4 Math | [05_wisp](05_wisp.seam) | `nbt` floats, `sin` and `cos`, `dyn`; `at` against `at this` | `RADIUS`, `SPEED` |
| 5 Showcase | [06_bullets](06_bullets.seam) | `assume` and `cost <= n`: the tick budget as a build error | add a command to `step` |
| 5 Showcase | [07_mandelbrot](07_mandelbrot.seam) | a heavy loop spread over ticks with one `await` | `MAX_ITER`, the palette |
| 5 Showcase | [08_hanoi](08_hanoi.seam) | recursion, with stack code only in the recursive function | `DISCS` |

[boss.seam](boss.seam) is the complete example of the syntax document, and
[fact.seam](fact.seam) the smallest recursion.

## Running one

```
cargo run -p seam-cli -- build examples/02_rocket.seam -o <world>/datapacks/rocket
```

Then `/reload` in that world and run the command in the file's header. `seam
cost <file>` prints the chain cost of every function, and `--debug` on `build`
adds the contract checks, whose reports go to chat.

To run a scenario against the headless server (see the top-level README), name
the pack `seam-*`, so that the driver replaces it on the next run:

```
cargo run -p seam-cli -- build examples/08_hanoi.seam -o target/seam-ex-hanoi
python tools/mcserver.py run server tools/scenarios/ex-hanoi.txt --pack target/seam-ex-hanoi --report server/reports/ex-hanoi
```

The scenarios run without a player, so they call the functions as a mob. The
`tick` loops over `@a` in `01_gaze` and `05_wisp` compile but are not exercised
there, and neither is the damage of `06_bullets`.
