# Command-Line Reference

The `seam` binary has four subcommands. Each takes the root file of a
program; the files it `import`s are read relative to it. Diagnostics go to
standard error; a program with an error exits with status `1`, one with
warnings only exits with `0`.

| Command | Does |
|---|---|
| `seam check <file.seam>` | Parses, checks and lowers the program as a release build, verifies every `cost <= N` clause, and prints diagnostics and the chain cost of every function. Writes nothing. |
| `seam build <file.seam> -o <dir>` | Does what `check` does, then writes the data pack to `<dir>`. |
| `seam cost <file.seam>` | Prints the chain cost of every function; with `--tick`, the per-tick and per-event tables. |
| `seam example <name> -o <dir>` | Writes a built-in example program (`boss`) as a data pack. |

## `seam check`

```sh
seam check <file.seam>
```

Prints one `ok:` line when the whole program checked and lowered, with the
number of top-level items, the namespace, the number of files, classes
(the built-in `Entity` and `Player` included) and functions:

```text
ok: 2 items in namespace `hello` from 1 file, 2 classes, 1 functions
```

A failed `cost <= N` clause is an error, so the `ok:` line is withheld.

## `seam build`

```sh
seam build <file.seam> -o <dir> [--debug] [--merge <pack-dir>]... [--chain-limit <N>]
```

| Flag | Meaning |
|---|---|
| `-o <dir>`, `--out <dir>` | The output directory (required). |
| `--debug` | Emits the runtime checks of `requires`, `ensures`, `invariant` and `assume`, and watches integer arithmetic for overflow and division by zero and `float` results for `Infinity` and `NaN`; violations are reported to chat. A release build emits none of these. |
| `--merge <pack-dir>` | Copies a hand-written data pack directory (laid out as `<pack-dir>/data/...`) into the output, byte for byte; repeatable. A tag file at a generated path (`#minecraft:tick`, `#minecraft:load`) has its `values` merged with the generated one; `<pack-dir>/pack.mcmeta` is ignored with a warning; any other path that the compiler writes, or that an earlier `--merge` directory copied, is an error, checked before anything is written. See [Migrating a Data Pack](migration.md). |
| `--chain-limit <N>` | Adds `<ns>:_rt/chain_limit`, holding `gamerule max_command_sequence_length <N>`, first in `#minecraft:load`, so that every chain started after it, `<ns>:load` included, runs under the new limit. `N` is 1 to 2147483647. A higher limit is paid in time per command. |

### The output directory

`seam build` owns `<dir>/data/<ns>/function/` and
`<dir>/data/<ns>/advancement/on/` and clears both before writing, so that a
renamed function or a removed event handler leaves no stale file; it warns
when a file from an earlier build was removed. Do not edit files inside the
output directory; keep hand-written files in a `--merge` directory.

The compiler writes:

| Path | Holds |
|---|---|
| `pack.mcmeta` | `min_format` and `max_format` of `[121, 0]` |
| `data/<ns>/function/**/*.mcfunction` | Every function, each starting with a comment that names its context row |
| `data/<ns>/advancement/on/*.json` | One hidden advancement per `on <PlayerClass>.<event>` handler |
| `data/minecraft/tags/function/tick.json`, `load.json` | The entries of `<ns>:tick` and `<ns>:load`, and of `<ns>:_rt/chain_limit` with `--chain-limit` |

The public names of generated functions, objectives and tags are listed in
[Language Specification 3.10](spec.md#_3-10-entry-points-and-pack-boundaries);
the compiler-owned ones in
[Compiler Internals 3.1](internals.md#_3-1-naming-and-runtime-layout).

## `seam cost`

```sh
seam cost <file.seam> [--debug] [--tick] [--chain-limit <N>]
```

| Flag | Meaning |
|---|---|
| `--debug` | Costs the debug build, contract checks included. |
| `--tick` | Prints the per-tick and per-event tables ([below](#reading-seam-cost---tick)) instead of the per-function list. |
| `--chain-limit <N>` | The limit `--tick` compares against, as `build --chain-limit`; the default is the game's `65536`. |

### Reading `seam cost`

Each line is the worst-case number of commands the game counts against
`max_command_sequence_length` when the function runs
([Language Specification 3.9](spec.md#_3-9-cost-model)):

```text
cost bullets:bullet/step = 6
cost bullets:update_all = 3 + 6*|@e[type=armor_stand,tag=bullets.Bullet]|
cost demo:legacy = 2 + ?
cost ex:run_double = 6 (declared: xl:double)
```

- **`|<selector>|`** is the number of entities the selector matches at run
  time, forks of a vanilla `execute as @a ...` included. In source, an
  `assume count(<selector>) <= k` clause bounds it for a `cost <= N` check.
- **`+ ?`** marks a cost the compiler cannot count: a vanilla `function` line
  or `#tag` of another pack, a call of an `extern fn` declared without
  `cost <= N`, or an unchecked line that calls or forks. A function whose
  cost contains `?` cannot declare `cost <= N`.
- **`(declared: <id>, ...)`** names the `extern fn`s whose asserted
  `cost <= N` the formula counts as `1 + N` per call; the compiler does not
  measure them.

### Reading `seam cost --tick`

The per-tick table adds up every entry point that runs on a tick schedule;
the per-event table lists the chain of one occurrence of each handler:

```text
per tick
  _ev/scan                 4 + 3*|@e[type=player,scores={ar.t.ready=1..}]|
  on change                3 + 14*|@e[type=zombie,tag=ar.Grunt,scores={hp=-2147483648..}]|
  tick                     4 + |@e[type=zombie,tag=ar.Grunt]|
  grunt/attack.wake        5 + 5*|@e[type=zombie,tag=ar.Grunt,tag=ar.co.grunt.attack]|   (coroutine, when a wake is due)
  grunt/attack.poll        5 + 5*|@e[type=zombie,tag=ar.Grunt,tag=ar.co.grunt.attack]|   (coroutine, while one waits on a condition)
  every/0 (20t)            3 / 20
  total                    21 + 3*|@e[type=player,scores={ar.t.ready=1..}]| + 14*|@e[type=zombie,tag=ar.Grunt,scores={hp=-2147483648..}]| + 10*|@e[type=zombie,tag=ar.Grunt,tag=ar.co.grunt.attack]| + |@e[type=zombie,tag=ar.Grunt]| + 3 / 20
  scans per tick           4
  with `assume`            1271 + 3*|@e[type=player,scores={ar.t.ready=1..}]| + 3 / 20
  chain limit              65536 (the default)
per event
  on change hp (Grunt)     14
  on Player.kill of Grunt  3
  on trigger ready         3
```

- **`_ev/scan`:** the scan over the players for `death`, `join`, `leave`,
  `stat` and `on trigger` handlers.
- **`on change`:** the comparison of every watched field against its
  previous value, over every instance of the class.
- **`tick`:** the user's `tick` blocks.
- **Coroutine rows:** `<fn>.wake` is the chain of a wake dispatcher on a
  tick when a wake is due, `<fn>.poll` that of the poll on a tick when an
  instance waits on `await until`; each is counted as if due on every tick.
- **`every/<n> (<period>)`:** one firing of the block, amortized over its
  period; `_rt/sweep` and the `.every` of a `poll every` coroutine appear
  the same way.
- **`scans per tick`:** the selector evaluations that walk every loaded
  entity. `@e` with `type=player`, with `limit = 1`, with a bound
  `distance`, or with a box does not count.
- **`with `assume``:** the `total` with every selector that an `assume`
  clause bounds replaced by its bound; selectors no clause bounds stay
  symbolic.
- **`chain limit`:** the value `--chain-limit` compares against. A row that
  recurses is `unbounded`, and the totals say `+ unbounded`.
- **`per event`:** an action handler (`on Player.kill`, ...) is paid only
  here. An `on change` row here is one firing; its scan is already in
  `per tick`. A handler whose one occurrence passes the chain limit gets a
  warning.

## `seam example`

```sh
seam example boss -o <dir>
```

Writes the built-in boss-fight program as a data pack and prints its costs.
