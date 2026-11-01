# mcppbench: lowering cost benchmark

A data pack for Java Edition 26.3 that measures the lowering alternatives of
[`docs/internals.md`](../docs/internals.md) section 5, which records the results. The results fill the weight
table that the compiler uses to choose a lowering (section 1, step 4). Record them in [`results.md`](results.md).

The pack ran on 2026-10-31 on a 26.3 dedicated server, driven by
`tools/mcserver.py` with `tools/scenarios/bench-profile.txt` (smoke test and
procedure A) and `tools/scenarios/bench-sprint.txt` (procedure B). Every case
passed the smoke test. Procedure A produced no file: `/debug stop` prints a
summary only. The numbers in [`results.md`](results.md) come from procedure B.

## Install

Use a throwaway world, because `setup` changes game rules and force-loads a chunk.

1. Create a Superflat world in Java Edition 26.3 with cheats on. The pack pins
   data pack format 121.0 (`data_pack_version` 121, minor 0, in the 26.3
   `version.json`). A later game version may refuse or warn about it.
2. Copy the contents of `bench/` to `<world>/datapacks/mcppbench/`, so that
   `pack.mcmeta` sits directly in that folder.
3. Run `/reload`. A later review reports that the provider registries are
   reloadable; if the pack still does not show up, quit the world and open
   it again.
4. Check that `/datapack list` shows the pack, and look in `logs/latest.log` for
   errors that mention `mcppbench`.

A malformed registry file can stop the world from opening. In that case the game
offers Safe Mode, and the log names the file. A function with a syntax error only
drops that function: the error is in the log, and the case reports 0 iterations.

Run these once, from chat. `setup` places the fixture marker at your position and
force-loads that chunk:

```
/gamerule spawn_mobs false
/kill @e[type=!player]
/function mcppbench:setup
```

`setup` prints `setup done`. A red message means the fixture marker was not
created, and `write_entity` and the fork cases cannot run.

## Smoke test

```
/scoreboard players set #n mcppbench 100
/function mcppbench:run_all
```

After about 3 seconds `report` prints one line per case, in the form
`case: iterations / result (expected)`. Every case must show `iterations` equal to
N and `result` equal to the expected value, evaluated with N = 100. The expected
values are in the [case table](#cases). Do not measure until all of them match.

Then restore the default:

```
/scoreboard players set #n mcppbench 10000
```

`N` is the score `#n mcppbench`. If a tick takes too long, lower it, and use the
same N for every case in a group.

## Measure

There are two procedures. Try A first. The wiki's `/debug` page marks the
`profile-results` file as removed, although `debug start` and `debug stop` are still
in the 26.3 command tree. If A produces no usable file, use B.

The first run after opening a world is slower because the JVM has not warmed up.
Run `/function mcppbench:run_all` once and discard it, then measure at least three
times and record the median (the 2026-10-31 run recorded the mean of two
measured sprints after a warm-up; see `results.md`).

### A. `/debug` profile

```
/debug start
/function mcppbench:run_all
```

Wait for `run finished` in chat, then:

```
/debug stop
```

Open `debug/profile-results-*.txt` in the game directory (`.minecraft/debug/` on the
default client). Look for a line per case:

```
[NN] function mcppbench:case/int_sb(<count>/<avg>) - <parent %>/<global %>
```

`run_all` schedules each case because the profiler is expected to label function
entries that the server starts (scheduled and tagged functions), and not calls made
inside a command chain. So `loop/*` has no line of its own, and the case line
includes its loop. This expectation and the line format are recalled from earlier
versions and are not verified for 26.3.

Convert a line to time with the header at the top of the file:

```
total time (ms) = Time span (ms) * global % / 100
```

If the file does not exist or has no `function mcppbench:case/*` lines, use B.

### B. `/tick sprint`

`sustain/start` runs one case every tick. `/tick sprint` then reports the average
milliseconds per tick. This does not depend on the profiler. Measure the idle world
first:

```
/function mcppbench:sustain/stop
/tick sprint 200
```

Then measure each case:

```
/function mcppbench:sustain/start {case:"int_sb"}
/tick sprint 200
/function mcppbench:sustain/stop
```

Before a fork case, set its population. `fork_scan_100` uses the same population as
`fork_100`:

```
/function mcppbench:fork/prep_10
/function mcppbench:sustain/start {case:"fork_10"}
/tick sprint 200
/function mcppbench:sustain/stop
```

Then:

```
total time (ms) = ms per tick (case) - ms per tick (idle)
```

Discard the first sprint of each case as warm-up.

### Compute the table

```
time per iteration = (total(case) - total(empty)) / N
```

Divide further to get a weight per operation:

- `fork_*`: subtract `fork_scan_100` from `fork_100` and divide by 100 to get the
  cost per match. Divide `fork_scan_100` by the entities scanned to get the cost per
  scanned entity. The scan covers the markers, the fixture and the player, so
  `k + 2` entities.
- `write_*`: divide by 2, because each iteration writes twice.
- `index_macro_miss` minus `index_macro_hit` is the cost of a cache miss.

Results are only comparable within one machine and one session. The weight table
needs the ratios, not the absolute times.

## Cases

`Expected` is what `report` must show for `result`. The `%` is integer modulo.
The inputs are a = 7, b = 6, c = 5, and `list[i]` = 100 + i.

### Baseline

| Case | Body per iteration | Expected |
|---|---|---|
| `empty` | counter and recursion only | -1 |

Every loop ends with the same two commands: `scoreboard players remove` on `#i`
and `execute if score ... run function`. `empty` measures only those.

### Case 1: integer expression `x = a*b + c`

Lowering: `score` versus provider arithmetic (`docs/spec.md` 3.4, `docs/internals.md` 5).

| Case | Body per iteration | Expected |
|---|---|---|
| `int_sb` | three `scoreboard players operation` | 47 |
| `int_compute_id` | `execute store result score ... run compute default integer mcppbench:a_mul_b_add_c` | 47 |
| `int_compute_inline` | the same with the provider inline | 47 |

### Case 2: condition `a*b > c`

Lowering: `execute if score` versus `execute if predicate` (`docs/spec.md` 3.1, 3.4, 3.9). The condition is always true here. A false condition may
cost less, because the `run` part is skipped.

| Case | Body per iteration | Expected |
|---|---|---|
| `cond_sb` | two operations into `#t`, then `execute if score #t > #c run ...` | N |
| `cond_pred` | `execute if predicate mcppbench:a_mul_b_gt_c run ...` | N |

The predicate tests `a*b - c` with `int_value_check` and `test: {min: 1}`.

### Case 3: dynamic index into a 16-element storage list

Lowering: `dyn` macro versus dispatch tree (`docs/spec.md` 2.1, 3.6). Each case reads with
`execute store result score #x ... run data get`, so the read itself is the same
and no case depends on whether a write changes a value.

| Case | Body per iteration | Expected |
|---|---|---|
| `index_macro_hit` | advance `#j`, store the constant 3 in `args.i`, call the macro | 103 |
| `index_macro_miss` | advance `#j`, store `#j` in `args.i`, call the macro | 100 + N % 16 |
| `index_tree` | advance `#j`, call the 4-level tree `tree/n0_15` | 100 + N % 16 |

The miss case rotates through 16 arguments against an 8-entry cache, so no argument
set is still cached when it comes round again. The hit and miss cases use separate
macro functions so that they do not share a cache. `index_macro_hit` advances `#j`
without using it, to keep the same command count as `index_macro_miss`.

### Case 4: fork scan

Lowering: `for b in <query>`, cost per entity (`docs/spec.md` 3.5, 3.9). Each case has
`execute as @e[tag=...] run scoreboard players add #sink mcppbench 1` as its body.

| Case | Markers | Selector matches | Expected |
|---|---|---|---|
| `fork_1` | 1 | 1 | N |
| `fork_10` | 10 | 10 | N * 10 |
| `fork_100` | 100 | 100 | N * 100 |
| `fork_scan_100` | 100 | 0 | 0 |

`run_all` calls `fork/prep_<k>` on the tick before each case. These cases do the
most work at the default N: `fork_100` runs a million forks.

### Case 5: writes

Lowering: value locations (`docs/spec.md` 3.3, 3.4).

| Case | Body per iteration, two writes | Expected |
|---|---|---|
| `write_entity` | `data modify entity <fixture> data.v set value 0`, then `1` | 1 |
| `write_storage` | `data modify storage mcppbench:s v set value 0`, then `1` | 1 |
| `write_score` | `scoreboard players set #v mcppbench 0`, then `1` | 1 |

The values alternate because `data modify` is expected to skip the write and fail
when the value does not change. The fixture is addressed by UUID so that no selector
scan is included in the measurement.

### Case 6: float

Lowering: `float` in NBT, and fixed-point through a scale (`docs/spec.md` 3.4).

| Case | Body per iteration | Expected |
|---|---|---|
| `float_data` | `data modify storage mcppbench:s f set compute default float mcppbench:tree_float` | 720 (`f` * 1000, floored) |
| `float_int_score` | `execute store result score #x ... run compute default integer mcppbench:tree_int` | -5 |
| `float_scaled_score` | `execute store result score #x ... run compute default float mcppbench:tree_float 100` | 72 |

The trees have seven nodes each:

- `tree_float`: `add[sqrt(from_int(#i)), sin(from_int(#b))]`
- `tree_int`: `add[abs(negate(#i)), negate(abs(#b))]`

`float_int_score` versus `float_scaled_score` shows the cost of the float tree with
the same destination. `float_data` versus `float_scaled_score` shows the cost of the
destination with the same tree. The leaf `#i` makes the value change on every
iteration, so `float_data` always writes. The expected values come from the last
iteration, where `#i` = 1.

## Differences from the original brief

| Brief | Pack | Reason |
|---|---|---|
| `value_check` with a range | `int_value_check` with `test: {min: 1}` | `value_check` was removed in 26.3-pre1 and split into int and float variants. |
| `set compute <provider>` | `set compute default float <provider>` | The 26.3 command tree requires a context and a mode. |
| All cases in one tick | One scheduled tick per case | Each case gets its own profiler entry and its own command chain. Each loop still runs N times in a single tick. |
| Not mentioned | `setup` raises `max_command_sequence_length` and `max_command_forks`, `teardown` restores the defaults of 65536 | At N = 10000 the index and fork cases exceed the default chain limit of 65536 commands, and the fork cases may also exceed the fork limit. A truncated chain drops the rest of the case without an error, and `report` then shows -1 iterations. |
| Fork cases only | `fork_scan_100` added | It separates the scan cost from the cost per match. |
| Not mentioned | Procedure B and `sustain/*`, `tick` | The profile file may no longer exist. `tick` does nothing unless sustain mode is on. |

## Unverified details

Sources checked on 2026-10-31. Where `report` can detect a problem, the row says how. The run of 2026-10-31 (`results.md`) and the external review recorded in `docs/internals.md` section 2 and section 6 settled the rows marked *Settled*.

| Detail | Status | Affects | How a problem shows |
|---|---|---|---|
| `/debug stop` writes `profile-results-*.txt` with `function` lines | *Settled*: on 26.3 `/debug stop` prints a summary and writes no file (`results.md`). | Procedure A | No file or no lines. Use B. |
| Inline provider as SNBT in `/compute` | *Settled* by server verification (`docs/internals.md` section 6) and the smoke test. | `int_compute_inline` | 0 iterations, and a log error. |
| `int_value_check` JSON shape | *Settled* by server verification (`docs/internals.md` section 6) and the smoke test. | `cond_pred` | Iterations or result 0, and a log error. |
| `fixed` score target with a fake player name such as `#a` | *Settled* by server verification (`docs/internals.md` section 6) and the smoke test. | `int_compute_*`, `cond_pred`, `float_*` | Wrong results: leaves fall back to 0, so `int_compute_id` shows 0. |
| `UUID` set at `/summon`, and the marker `data` field | Neither is on the wiki's Marker page. Recalled from earlier versions. | Fixture, `write_entity`, `fork_*` | Red message from `setup`, or a wrong `write_entity` result. |
| `data modify` skips an unchanged write | Recalled, not confirmed. The bodies avoid relying on it. | Interpretation of cases 3, 5, 6 | Not detected; the pack gives the same results either way. |
| `/tick sprint` output wording | The wiki says it shows performance data. "ms per tick" is recalled. | Procedure B | Read whichever figure it prints. |
| Provider registries need a world reopen | *Settled*: server verification confirms they are reloadable (`docs/internals.md` section 2); reopening is still safe. | Install step 3 | Reopening is always safe. |
| Macro cache eviction order | The size of 8 comes from `MacroFunction.MAX_CACHE_ENTRIES` (`docs/internals.md` section 2). A rotation of 16 misses under FIFO or LRU. | `index_macro_miss` | Miss and hit times are about equal. |
| `min_format` and `max_format` as `[121, 0]` | The Data pack page shows this form, and the Pack format page shows a plain integer. | `pack.mcmeta` | The pack is rejected. Try `121`. |

Confirmed against the 26.3 command tree: `compute`, `data modify ... set compute`,
`execute if predicate`, `function ... with storage`, `schedule function ... replace`,
`forceload`, `gamerule max_command_sequence_length`, `gamerule max_command_forks`,
`tick sprint`, and `debug start` and `stop`.

## Remove

```
/function mcppbench:teardown
```

This kills the markers, removes the forced chunk, the objective and the storage
keys, and sets the two game rules back to 65536. Then delete the pack folder or the
world.

## Sources

- [Commands/compute](https://minecraft.wiki/w/Commands/compute)
- [Number provider](https://minecraft.wiki/w/Number_provider)
- [Predicate](https://minecraft.wiki/w/Predicate)
- [Commands/data](https://minecraft.wiki/w/Commands/data)
- [Commands/debug](https://minecraft.wiki/w/Commands/debug)
- [Commands/tick](https://minecraft.wiki/w/Commands/tick)
- [Game rule](https://minecraft.wiki/w/Game_rule)
- [Data pack](https://minecraft.wiki/w/Data_pack)
- [Pack format](https://minecraft.wiki/w/Pack_format)
- [Java Edition 26.3 Pre-Release 1](https://minecraft.wiki/w/Java_Edition_26.3_Pre-Release_1)
- [Java Edition 26.3 Snapshot 10](https://minecraft.wiki/w/Java_Edition_26.3_Snapshot_10)
- [26.3 command tree](https://raw.githubusercontent.com/misode/mcmeta/26.3-summary/commands/data.json)
  and [`version.json`](https://raw.githubusercontent.com/misode/mcmeta/26.3-summary/version.json)
  from `misode/mcmeta`
