# Benchmark results

Procedure and case descriptions are in [README.md](README.md).

- Date: 2026-10-31
- Game version: Java Edition 26.3 dedicated server (`server.jar` from Mojang's manifest), flat world, no player online
- Machine (CPU, RAM, Java version): the development machine, Temurin JDK 25.0.4.1, server started with `-Xms1G -Xmx2G`
- Procedure (A `/debug` or B `/tick sprint`): B. `/debug stop` on 26.3 prints a summary and writes no file.
- Runs per case: three sprints of 200 ticks per case; the first is the warm-up and the value below is the mean of the other two, from `tools/scenarios/bench-sprint.txt` driven by `tools/mcserver.py`

The idle world ticks in 0.11 ms. `Per iteration` is `(ms(case) - ms(empty at the same N)) / N`, in microseconds.

| Case | N | ms per tick (case) | Per iteration minus empty loop (µs) | Notes |
|---|---|---|---|---|
| `empty` | 1000 | 0.78 |  | Baseline |
| `int_sb` | 1000 | 1.95 | 1.17 |  |
| `int_compute_id` | 1000 | 1.71 | 0.93 |  |
| `int_compute_inline` | 1000 | 1.41 | 0.63 | Cheaper than the registry id |
| `cond_sb` | 1000 | 2.53 | 1.75 |  |
| `cond_pred` | 1000 | 1.66 | 0.88 |  |
| `index_macro_hit` | 1000 | 3.21 | 2.43 |  |
| `index_macro_miss` | 1000 | 7.76 | 6.98 | Cache miss: +4.6 us over a hit |
| `index_tree` | 1000 | 3.99 | 3.21 |  |
| `fork_1` | 100 | 0.21 | 1.20 |  |
| `fork_10` | 100 | 0.43 | 3.40 |  |
| `fork_100` | 100 | 2.87 | 27.80 |  |
| `fork_scan_100` | 100 | 0.28 | 1.90 | 102 entities scanned, none matched |
| `write_entity` | 1000 | 13.46 | 12.68 | Two writes per iteration |
| `write_storage` | 1000 | 1.50 | 0.72 | Two writes per iteration |
| `write_score` | 1000 | 1.25 | 0.47 | Two writes per iteration |
| `float_data` | 1000 | 1.61 | 0.83 |  |
| `float_int_score` | 1000 | 1.42 | 0.64 |  |
| `float_scaled_score` | 1000 | 1.46 | 0.68 |  |

## Reading

Relative to one `scoreboard players operation` (`int_sb` runs three per
iteration, so one costs about 0.39 µs):

| Operation | µs | In scoreboard operations |
|---|---|---|
| `scoreboard players operation` | 0.39 | 1.0 |
| `scoreboard players set` | 0.24 | 0.6 |
| `execute store result score ... run compute` with a seven-node inline int provider | 0.63 | 1.6 |
| the same provider by registry id | 0.93 | 2.4 |
| `execute if predicate` with a three-node `int_value_check` (plus the `run`) | 0.88 | 2.3 |
| the same condition through two operations and `execute if score` (plus the `run`) | 1.75 | 4.5 |
| macro function call, argument set cached | 2.43 | 6.2 |
| macro function call, cache miss | 6.98 | 17.9 |
| four-level dispatch tree, 16 leaves | 3.21 | 8.2 |
| `data modify storage` of one int | 0.36 | 0.9 |
| `data modify entity` of one int | 6.34 | 16.3 |
| fork, per matched entity (`scoreboard players add` as each) | 0.26 | 0.7 |
| fork, per scanned entity | 0.02 | 0.05 |
| `data modify storage ... set compute default float` of a seven-node tree | 0.83 | 2.1 |
| `execute store result score ... run compute default float <tree> 100` | 0.68 | 1.7 |

What this decides for the compiler (design 6.1):

- An inline provider costs about 1.6 scoreboard operations whatever its
  size, so an integer expression that needs two or more scoreboard commands
  is cheaper as one inline `compute`; a single in-place operation stays a
  scoreboard operation. Registry ids cost more than inline providers and
  buy nothing.
- A condition that needs any temporary operation is cheaper as an inline
  `int_value_check` predicate; a bare comparison of two scores stays
  `execute if score`.
- A macro call with a cached argument set costs six operations, a miss
  eighteen; a 16-way dispatch tree eight. The macro wins below a miss
  rate of about 17%: what matters is how often an argument set repeats
  (design 3.9).
- An NBT write on an entity costs sixteen operations; on storage, one.
  Entity fields belong in scores, or in storage keyed by the entity.
- A fork costs about 0.7 operations per matched entity on top of the body,
  and next to nothing per entity scanned.
