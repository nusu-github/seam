# Compiler Internals & Game Model

This document describes how the Seam compiler lowers a checked program to a
Minecraft Java Edition 26.3 data pack: the five-stage compilation pipeline, the
26.3 game mechanics it targets, the runtime naming and calling convention, the
state-machine and contract transformations, and the benchmark weights used for
lowering selection.

- For the language itself, see the [Language](language/program.md) section;
  for the commands and flags, [Command-Line Reference](cli.md).

## Design principles

Seam is a statically typed systems language for the Minecraft Java Edition
command VM. Rather than hiding `mcfunction` behind a general-purpose runtime,
it represents the execution model of data packs directly in its type system:

- **Execution contexts:** the implicit `@s` executor (`this`), execution
  position (`at`), and dimension (`in`) that `execute` establishes and that
  functions depend on ([Functions and Context Rows](language/functions.md));
- **Entity classes and selector multiplicity:** how many entities a selector or
  relation yields (`T`, `T?`, or `Query<T>`) and which fields and methods belong
  to each class ([Entities](language/entities.md));
- **Value locations:** where each datum lives (`score`, `nbt`, `const`, or
  entity `tag`), its physical scoreboard or tag name (`in "..."`), and what
  each location costs ([Values and Locations](language/values.md));
- **Multi-tick control flow:** how `async fn` coroutines suspend and resume
  across ticks via `await` ([Coroutines](language/coroutines.md));
- **Static command-chain budgets:** worst-case command counts per function
  (`cost <= N`) and per tick (`seam cost --tick`) verified against
  `max_command_sequence_length` ([Contracts and Cost](language/contracts.md));
- **Typed entry points and events:** the paths by which the game invokes the
  program (`tick`, `load`, `every`, coroutine wake-ups, and `on` event
  handlers), each with a fixed context row and static cost accounting
  ([Events and Periodic Entries](language/events.md)).

The compiler generates only the executable resources that wire a program into
the game's execution model: `.mcfunction` files under `data/<ns>/function/`,
hidden advancements for player action handlers under
`data/<ns>/advancement/on/`, the `tick` and `load` function tags, and
`pack.mcmeta`. Static data-driven assets (loot tables, predicates, item
modifiers, dialogs, enchantments, recipes, and structures) are authored as
standard JSON files and combined into the output pack via `seam build --merge`.
High-level game objects (items, dialogs, regions, NPCs, menus) are frameworks
written as Seam modules plus merged JSON, never syntax.

A construct enters the language when it passes three tests:

1. **Thinness.** Its lowering is what an expert writes by hand; every emitted
   command is attributable to a source construct and counted by `seam cost`.
2. **Proof.** It rejects at compile time a bug that hand-written mcfunction
   shows only at run time.
3. **Foundation.** It lets a mechanism be written as a Seam module without a
   compiler change.

### mcfunction as an instruction set

Seam targets Java Edition 26.3 (data pack format `121.0`), which provides
arithmetic number providers (`context_int_provider`,
`context_float_provider`), the `/compute` command, and `int_value_check` /
`float_value_check` predicates; these define the compiler's arithmetic and
comparison model.

| mcfunction property | Consequence for Seam |
|---|---|
| Registers are unbounded (fake player × objective). There is no register allocation; the currency is command count and tick time. | The cost model counts commands (`chain`) and estimates execution time (`time`). Functions may declare static `cost <= N` budgets. |
| There is no indirect addressing. Dynamic indices and function values exist only through macro functions (`$(x)`), which re-parse on a cache miss. | `dyn` marks every macro splice requested at a use site; a macro required by storage layout (an entity's `nbt` field) is opted into at its field declaration. |
| The execution context (`@s`, position, rotation, dimension) is an implicit register set that `execute` modifies for a single command. A called function cannot change its caller's context. | Every named function declares an explicit context requirement row. |
| Scoreboard arithmetic is 32-bit two's complement with floor division and wraps on overflow. Number providers evaluate `int` and `float` expression trees in one command and cancel on `int` overflow. | `int` is `i32` with floor division; overflow is a contract violation. `float` lives in NBT storage and is computed with float providers. |
| Loops are recursive function calls bounded by the `max_command_sequence_length` game rule. `return` is early exit. `execute as` forks are bounded by `max_command_forks`. | `max_command_sequence_length` is the `chain` metric of the static cost model. |
| Command failure does not stop a function. A failing command (unset score read, division by zero, empty selector) is skipped and execution continues. Success and result are observable via `execute store`. | Contracts and watched arithmetic turn silent failures into chat diagnostics in `--debug` builds. |
| `schedule` runs a function on a future tick from the server command source with no entity context. | Multi-tick code (`async fn`) compiles to a state machine that re-establishes its own entity context on wake-up. |

## 1. Compilation pipeline

The compiler is structured as a five-stage pipeline across the Cargo workspace:

1. **Load and parse (`seam-syntax`):** Reads the root file and,
   through `import "<path>"`, the files it includes (each once, cycles allowed),
   parsing each into an AST ([Grammar](language/grammar.md)). All files share one
   byte-offset address space in `SourceMap` (`base_{k+1} = base_k + len_k + 1`),
   so a `Span` remains a pair of `u32` offsets, side tables in the checker stay
   keyed by `Span`, and diagnostics render in the file containing each span.
   Items from imported files are placed before the importing file's items under
   the root's namespace. A statement whose first token is a vanilla command name
   is recognized in the parser and kept as command text with its `${...}`
   splices parsed as expressions.
2. **Check (`seam-check`):** Verifies names, context requirement rows, types,
   locations, multiplicities, contracts, `when` guards, vanilla command
   arguments (against the embedded 26.3 command tree in `seam-mc`), per-tick NBT
   restrictions, and coroutine liveness rules. The checker outputs resolved
   symbol tables, expression types, call targets, folded constant values and
   the branch of every `const if` whose condition folds, so that lowering
   performs no second name or type resolution pass. Global `const` items are
   typed and folded after every declaration is collected, in whatever order
   they read each other. Constant positions (`const` initializers, `const for`
   bounds, `const if` conditions, constant splices, selector arguments, field
   defaults) are folded by the checker's evaluator, which follows the 26.3 number
   providers ([Values and Locations](language/values.md#rules)). The body of a
   `const for` is checked once, its variable a constant whose value is not
   known.
3. **Lower (`seam-lower` → `seam-mir`):** Unrolls `const for`: each copy of the
   body is lowered inline in a scope where the variable is that copy's
   constant, and the expressions the checker could not fold because they read
   it are evaluated again per copy by the same `eval`; each copy's vanilla
   lines are read against the command tree once their splices are filled.
   Keeps one branch of each `const if` (the checker's, or per copy). It
   hoists fork guards into selectors, and translates the checked module into the
   MIR command graph, whose nodes are commands carrying a structured `execute`
   modifier prefix and whose edges represent sequencing and calls. Function
   boundaries and generated resources are produced here: multi-command fork
   bodies, coroutine continuations (`coroutine`), constructors (`<class>/new`,
   `<class>/attach`, `<class>/drop`), event advancements and scanners (`on/*`,
   `_ev/*`), periodic tasks (`every/*`, `_rt/sweep`), debug contract wrappers
   (`contract`), and recursion frame saves/restores.
4. **Lowering selection (`seam-lower`):** Uses measured cost weights
   ([Section 5](#_5-lowering-cost-weights)) to choose between scoreboard
   operations and inline 26.3 number providers / value-check predicates:
   - An integer expression whose scoreboard lowering requires two or more
     commands becomes a single inline `/compute` command.
   - A comparison with arithmetic on either side becomes a single inline
     `int_value_check` predicate.
   - A single scoreboard operation (`+=`, `-=`, `=`, etc.) stays one scoreboard
     command in release builds.
   - Providers and predicates are emitted inline as SNBT rather than as
     registry JSON files (inline evaluation is faster and avoids emitting one
     file per expression).
5. **Emit (`seam-mir`, `seam-cli`):** Renders
   `data/<ns>/function/**/*.mcfunction`, `data/<ns>/advancement/on/*.json`,
   `data/minecraft/tags/function/{tick,load}.json`, and `pack.mcmeta` (pinned
   to format `121.0`). When `--merge <pack-dir>` is passed to `seam build`, the
   CLI clears `<out>/data/<ns>/function/` and `<out>/data/<ns>/advancement/on/`,
   writes the compiled pack, and merges hand-written files and tag `values`
   arrays ([Programs and Files](language/program.md#rules)).

## 2. Java Edition 26.3 game model

The compiler's lowering rules and static checks are grounded in the following
Java Edition 26.3 server mechanics:

- **`/compute` command:**
  `/compute <default | block <pos> | entity <target>> (float <provider> [<scale>] | integer <provider>)`.
  The provider is an inline SNBT definition or a registry ID. A float result is
  multiplied by `scale` and floored. The command fails if the provider cannot
  be evaluated in the given context.
- **`/data modify ... compute` and 32-bit float width:**
  `/data modify <target> <path> (set|append|insert|merge|prepend) compute (default | block <pos> | entity <target>) (float | integer) <provider>`
  writes `TAG_Int` or `TAG_Float`. Float providers compute in 32-bit IEEE 754
  single-precision floats node by node and write `TAG_Float`:
  - A non-finite intermediate result (overflow, division by zero, `sqrt` of a
    negative) propagates through the provider tree as IEEE `Infinity` or `NaN`
    (`min(3e38 * 10, 1.0)` evaluates to `1.0`), and `data modify ... compute float`
    then writes `0.0f` and succeeds.
  - `/compute ... float` on a non-finite result fails with
    `invalid value (Infinity)`, so `execute store` around it stores `0`;
    `from_float` fails the same way; `float_value_check` compares a non-finite
    result as `0.0`.
  - `/compute ... float <p> 0` (with scale `0`) fails on every non-finite
    result and succeeds on every finite one, however large (`-3.4E38` rounds to
    `0`), distinguishing finite from non-finite in a single command.
  - A bare number where a provider compound is expected inside `data modify ... compute`
    is parsed as a registry ID rather than a constant. Both context and mode
    are mandatory, and `data modify ... compute` has no scale argument.
- **Value-check predicates:**
  Predicates compare numbers with `int_value_check` and `float_value_check`:
  fields `value` and `test`, each an inline value or provider; `test` is a
  closed range (`min`, `max`) or a single value. `execute if predicate` accepts
  a registry ID or an inline SNBT definition. Providers work inside `test` both
  as a single value and as `min`/`max` bounds. A predicate names its kind with
  `"type"`, a bare array is not an `all_of`, and a single malformed predicate,
  provider, or advancement JSON file prevents the data pack from loading.
- **Command and fork limits:**
  `max_command_sequence_length` (commands per chain) and `max_command_forks`
  (forks per command), both defaulting to `65536`. Game rules use `snake_case`
  names in 26.3 (with `minecraft:` aliases): `advance_time`, `advance_weather`,
  `spawn_mobs`, `spawn_monsters`, `send_command_feedback`,
  `max_command_sequence_length`, `max_command_forks`. Updating
  `gamerule max_command_sequence_length <N>` inside a function takes effect for
  subsequent command chains.
- **Chain cost accounting (`max_command_sequence_length`):**
  - Per command line, the game counts `1` for every `execute` modifier (once,
    regardless of how many contexts the line forks into, and even when an `if`
    condition fails) plus `1` for the command after `run` per context it runs
    in.
  - A `function` call counts `1` plus the callee's executed lines (even for an
    empty function); the top-level entry call counts `1` as well.
  - `return run <command>` counts as the inner command alone and, over a
    forking command, runs only the first context.
  - `return <value>` counts `0`.
  - `execute if/unless function <fn>` is a call per context (`1` plus the
    callee's lines) and counts `0` for the modifier itself.
  - A fork exceeding `max_command_forks` fails completely (zero contexts run).
  - When a command chain reaches `max_command_sequence_length`, remaining
    commands in the chain are dropped without rolling back prior state changes.
  - `execute store result` over a forking command stores the last context's
    result (`1..5` stores `5`), and `store success` stores `1` if any context
    succeeded.
- **Data pack format and reload:**
  Java Edition 26.3 uses pack format `121.0`, written as `min_format: [121, 0]`
  and `max_format: [121, 0]` in `pack.mcmeta`. `/reload` reloads the provider
  registries without reopening the world.
- **Embedded command tree and registries (`seam-mc`):**
  Generated from the official server jar (`java -DbundlerMainClass=net.minecraft.data.Main -jar server.jar --reports`)
  via `tools/gamedata.py` into `crates/seam-mc/data/<version>/`. Brigadier
  cannot serialize a redirect to the root node, so `execute run` and
  `return run` appear as literals with neither children nor a redirect. The
  embedded code-defined registries are `attribute`, `block`, `entity_type`,
  `item`, `mob_effect`, `particle_type`, and `point_of_interest_type`;
  data-driven registries (enchantments, damage types, biomes, etc.) are not in
  the generator report.
- **Number provider registries:**
  `context_int_provider` and `context_float_provider`.
  - Operations in both: `add`, `mul`, `sub`, `div`, `mod`, `pow`, `min`, `max`,
    `avg`, `abs`, `negate`.
  - Int only: `floor_div`, `floor_mod`, `from_float`.
  - Float only: `ceil`, `floor`, `round`, `truncate`, `sin`, `cos`, `sqrt`,
    `length`, `from_int`.
  - Leaves: `constant`, `uniform`, `binomial` (int only), `score` (int only;
    target is a fixed holder name/UUID or a context entity: `this`, `attacker`,
    `direct_attacker`, `attacking_player`, `target_entity`,
    `interacting_entity`), `storage`, `enchantment_level` (float only),
    `environment_attribute`, `conditional`, `number_dispatcher`,
    `weighted_list`.
  - `sin` and `cos` read the game's table of 65536 sines of one turn
    (`Mth.sin`), indexed by `x * 10430.378` truncated to a `long`: the
    result is within `1e-4` of the sine while `|x|` is below about `8.8e14`
    and unrelated to it beyond, where the index saturates. The compiler's
    constant folding reads the same table.
  - Int `div`, `mod`, and `avg` round toward zero; `floor_div` and `floor_mod`
    round toward `−∞`. An integer result outside 32 bits or a division by
    zero cancels the calculation (`invalid value`), causing an enclosing
    `execute store` to write `0`.
  - Because `score` exists only in the integer provider registry, float
    expressions read scores via `from_int`. An unset `score` leaf yields its
    `fallback` (`0` by default).
- **Scoreboard and storage properties:**
  - Scoreboard `/=` and `%=` use `Math.floorDiv` and `floorMod`; `*=` wraps in
    32-bit two's complement.
  - `data get ... <scale>` multiplies and then floors (`Math.floor`).
  - Score holder names and NBT path keys accept `$`; objective names and entity
    tags do not (`[0-9A-Za-z_.+-]`); dots (`.`) are accepted in both.
  - Objective names, score holder names, and team names support up to 32,767
    characters.
  - A command storage whose root tags are all removed is omitted from
    `world/data/<ns>/command_storage.dat` on save, so entity records emptied by
    `<class>/drop` or `_rt/sweep` cost zero bytes on disk.
- **Advancement triggers, rewards, and scoreboard criteria:**
  - An advancement reward function runs synchronously when the trigger fires,
    with `@s`, position, rotation, and dimension set to the player
    (`{ this: Player, at: this, in: <player's dimension> }`), starting an
    independent command chain (`1 + lines`). Executing
    `advancement revoke @s only <id>` inside the reward allows the trigger to
    fire again within the same tick.
  - In 26.3, entity conditions in advancement criteria (`player`, `entity`,
    `damage.source_entity`) accept a loot condition compound keyed by `"type"`:
    `{"type": "minecraft:entity_properties", "entity": "this", "predicate": {"entity_type": "...", "entity_tags": {"all_of": ["..."]}}}`.
    `entity_tags` checks entity `/tag` strings directly without serializing
    entity NBT. Block conditions on `placed_block` and `item_used_on_block` use
    `{"type": "minecraft:location_check", "predicate": {"block": {"blocks": "..."}}}`.
  - Scoreboard criteria (`deathCount`, `minecraft.custom:*`, `trigger`) update
    synchronously on the action. While `minecraft.custom:minecraft.leave_game`
    increments when a client disconnects from a running server, stopping the
    server (or closing a singleplayer world) while players are connected does
    not increment `leave_game`. At initial world startup, `#minecraft:load` runs
    before any player joins (`@a` is empty), whereas `/reload` on a populated
    world sees online players in `@a`.
- **Selector scan scaling and entity NBT serialization:**
  - `@e` selector scans without `limit=1` or a spatial chunk filter (`x, y, z`
    with `distance` or `dx, dy, dz`) iterate over every loaded entity in the
    world, at a cost proportional to the entity count
    ([Section 5](#_5-lowering-cost-weights)). `@a` scans only the player list.
  - Testing or reading a player's entity NBT (`@a[nbt={...}]`,
    `data get entity @s`, or an advancement `nbt` condition) serializes the
    full player NBT including all unlocked recipes: tens of scoreboard
    operations' worth of time, plus one per unlocked recipe, over a thousand
    with every vanilla recipe unlocked ([Section 5](#_5-lowering-cost-weights)).
    Testing equipment or inventory items via `execute if items` or an
    `items`/`equipment` predicate avoids NBT serialization and costs about
    one scoreboard operation.
- **Macros, `return`, `schedule`, and spatial selectors:**
  - Macro functions cache the 8 most recent argument sets per function
    (`MacroFunction.MAX_CACHE_ENTRIES`). Re-parsing occurs only on a cache
    miss.
  - A function that executes no `return` produces no result:
    `execute store result ... run function` and `execute store success ... run function`
    around it leave the target score untouched. A function exited via
    `return run function <report>`, where `<report>` ends in `return fail`,
    reports `returned 0` and stores `success = 0`.
  - `#minecraft:load` and `#minecraft:tick` functions, and `schedule function`
    after `#minecraft:tick` completes, run from the server command source: no
    `@s`, at the world spawn position, in the world spawn's dimension. That
    dimension is the Overworld unless `/setworldspawn` was run in another one
    (`MinecraftServer.createCommandSourceStack` reads the dimension from the
    spawn's respawn data; read from the 26.3 server code).
  - Dedicated servers with no players online keep zero chunks loaded unless
    `forceload add` is active. When a non-player entity dies, it immediately
    becomes invisible to selectors and its scoreboard entries are removed ~20
    ticks later when the death animation finishes; when an entity's chunk is
    unloaded, it becomes invisible to selectors while its scoreboard entries
    persist.
  - Selector ranges (`distance=..10`) are closed intervals; `x`, `y`, `z`, `dx`,
    `dy`, `dz` take single floating-point numbers rather than ranges.
  - A selector takes each of `distance`, `level`, `x_rotation`, `y_rotation`
    and `scores` once ("Option 'distance' isn't applicable here"), and
    `scores={...}` keeps the last range of an objective written twice.
    `distance` and `level` refuse a negative end. The rotation keys read their
    ends as `float`, an open low end as 0 and an open high end as 359, and wrap
    both ends and the entity's angle with `Mth.wrapDegrees` into -180..180; a
    low end above the high end is the arc across ±180, so `x_rotation=..0`
    matches a pitch of 0 only and `y_rotation=-180..180` a yaw of -180 only
    (`EntitySelectorParser.createRotationPredicate`). The pitch itself stays in
    -90..90 (`Entity.setXRot`).
  - Selectors with `distance`, `dx`/`dy`/`dz`, or `x`/`y`/`z` match only
    entities in the current execution dimension. `@n`, `sort`, `limit`, and
    rotation keys do not filter by dimension, comparing raw coordinates across
    dimensions. `execute at` sets the dimension to the target entity's;
    `execute as` leaves the dimension unchanged.
  - Execution position is a value captured by `execute at`, not a live
    reference to `@s`: `tp @s ~ ~5 ~` moves the entity while leaving `~`
    anchored at the old position until a new `execute at @s`.

## 3. Lowering and runtime ABI

### 3.1 Naming and runtime layout

Every compiler-owned scoreboard objective, holder, tag, storage, and helper
function is scoped to the program's namespace `<ns>` and separated from
user-declared names:

| Kind | Naming convention | Purpose |
|---|---|---|
| Primary objective | `<ns>.seam` | Globals, parameters, locals, temporaries, constants, and control flags |
| Entity ID objective | `<ns>.id` | Per-entity unique integer ID (allocated from `#$id` in `<ns>.seam`) |
| Coroutine objectives | `<ns>.co.<fn>.pc`, `.wake`, `.<local>` | Per-entity coroutine program counter, wake timestamp, and persistent locals |
| Poll generation objective | `<ns>.co.<fn>-gen` | Per entity, the generation (`#<fn>.$gen`) in which its instance of a `poll every` coroutine was counted; the `-` is in no identifier, so no local's objective `<ns>.co.<fn>.<name>` can be it |
| Event objectives | `<ns>.ev.death`, `.leave`, `.epoch`, `.<criterion with : as + and / as ->` | Scoreboard criteria and world-epoch tracking for player event handlers |
| Trigger objectives | `<ns>.t.<name>` | `trigger` objectives for `on trigger <name>` handlers |
| Shadow objectives | `<ns>.prev.<objective>` | Previous-tick score snapshots for `on change <field>` handlers, by the field's objective (its name, or its `in "..."` name) |
| Field objectives | `<field>` (or `<obj>` from `in "<obj>"`) | User `score` fields on entity classes |
| Class tags | `<ns>.<Class>` | Marks membership in `entity <Class>` |
| Coroutine tags | `<ns>.co.<fn>` | Marks entities currently running coroutine `<fn>` |
| Capture target tags | `<ns>.sel<n>` | Temporary tag used for one command when splicing a captured entity `${me}` |
| Field tags | `<field>` (or `<tag>` from `in "<tag>"`) | User `tag` fields on entity classes |
| Value storage | `<ns>:seam` | Globals at `g.<name>`, locals/params at `f.<fn>.<name>`, float temps at `f.<fn>.$f<n>`, return values at `f.<fn>.$ret`, `old()` snapshots at `f.<fn>.$old.<name>`, record ids indexed for `sweep every` at `ids` (entries `{id: n}`, with a game-time stamp `miss` while the entity is missing), the entry `_rt/sweep` is moving at `$sweep`, build hash at `$build` |
| Macro arg storage | `<ns>:seam/args` | Per-macro argument compound at `<fn>.m<n>` |
| Recursion stack | `<ns>:seam/stack` | List `frames` (`frames[-1]` is the top frame) |
| Entity records | `<ns>:seam/e/<id>` | Per-entity NBT storage record, one storage ID per entity ID |

Inside the `<ns>.seam` objective, compiler-owned score holders contain a `$`
segment (which cannot appear in a Seam identifier):

- `#$now` — current game time read by coroutine wake/poll dispatchers and
  `_rt/sweep`.
- `#$sweep.n`, `#$sweep.here`, `#$sweep.age` — the ids left in a `_rt/sweep`
  run, whether the current id's entity was found, and the age of its stamp
  (negated).
- `#$epoch` — monotonic world-load epoch incremented in `load` when `@a` is
  empty, used to detect `join`/`leave` across server stops and singleplayer
  world restarts.
- `#$c<val>` — constant integer operands initialized in `load` for scoreboard
  `*=` and `/=`.
- `#$id` — monotonic counter for assigning `<ns>.id` to entities (`<ns>:_rt/id`).
- `#<name>` — user `score` global (unless bound via `in "<holder> <obj>"`,
  which puts it in that holder and objective, or `in "<obj>"`, holder
  `#<name>` in `<obj>`). A bound holder may not contain `"` or `\`: the game
  takes any holder without a space, but the compiler writes the holder
  unescaped into the SNBT of a `compute` provider.
- `#<fn>.<name>` — function parameter or `score` local variable.
- `#<fn>.$t<n>` — integer/boolean temporary register.
- `#<fn>.$f<n>` — (in storage `<ns>:seam`) float temporary.
- `#<fn>.$ret` — return value register for block returns and debug wrappers.
- `#<fn>.$returned`, `#<fn>.$continued`, `#<fn>.$broke` — control-flow exit
  flags across sub-function blocks.
- `#<fn>.$ok` — success flag for watched arithmetic in debug builds.
- `#<fn>.$old.<name>` — entry snapshot for `old(expr)` in `ensures`.
- `#<fn>.$cap<n>` — captured entity's `<ns>.id` value.
- `#<fn>.$active`, `#<fn>.$gen` — counted instances and generation of an
  entity coroutine declaring `poll every <time>`.
- `#<fn>.$pc`, `#<fn>.$wake`, `#<fn>.$running`, `#<fn>.$bound.<name>` — state
  registers for global coroutines (`this: none`).

`<ns>:load` sets `gamerule max_command_sequence_length <N>` (when built with
`--chain-limit <N>`, as a function of its own first in `#minecraft:load`),
creates all objectives (including those bound with
`in "..."`, as `dummy`; a pack that created one first keeps it with its
criterion, and its own `add` fails when the Seam pack loads first, leaving
the objective `dummy`), initializes `#$c<val>` constants,
advances `#$epoch` (`scoreboard players add #$epoch <ns>.seam 0` followed by
`execute unless entity @a run scoreboard players add #$epoch <ns>.seam 1`),
schedules the periodic entries with staggered phases (`1 + (k mod period)`
ticks, `k` counting the `every` blocks of the period first, then `_rt/sweep`,
then the `.every` of each `poll every` coroutine in source order),
clears `<ns>:seam/stack frames` if the program has recursive cycles, runs
`<ns>:_rt/rebuild` when `<ns>:seam $build` changes, initializes globals, and
runs user `load` blocks. The periodic entries come before the user's `load`,
which may return early or run out of chain.

### 3.2 Entities, constructors, captures and records

- **Bindings and `if let ... else`:**
  - `for b in @e[Boss] { ... }` lowers to `execute as @e[type=zombie,tag=<ns>.Boss] run ...`.
  - `if let p = this.attacker[Player] { ... }` lowers to
    `execute on attacker if entity @s[type=player] run ...`.
  - When an `else` branch is present on `if let`, the compiler clears a flag
    `scoreboard players set #<fn>.$t<n> <ns>.seam 0`, sets it to `1` as the
    first command of the `then` sub-function, and guards the `else` branch with
    `execute if score #<fn>.$t<n> <ns>.seam matches 0 run ...`.
- **Constructors (`summon T`) and `attach T`:**
  - `summon Boss { ... }` lowers to `execute summon zombie run function <body-or-boss/new>`.
    `<ns>:boss/new` adds `<ns>.Boss` and all ancestor class tags, sets every
    `score` field to its default, and—if the class has `nbt` fields—calls `<ns>:_rt/id` and
    `<ns>:boss/new.m0` to write initial `nbt` field values into
    `<ns>:seam/e/$(id0)`. With `sweep every`, on a class whose instance cannot
    be a player, every macro that writes a record (`new.m0`, `attach.m0`, and
    the macro of any statement that assigns an `nbt` field) starts with
    `$execute unless data storage <ns>:seam/e/$(k) $ix store success storage <ns>:seam/e/$(k) $ix byte 1 run data modify storage <ns>:seam ids append value {id:$(k)}`,
    before any write, so that a chain cut after a write leaves no record
    outside the index: the record's `$ix` says its id is in the index, and the
    sweep and the drop remove it with the fields, then the entry.
  - `attach Boss { ... }` lowers to
    `execute if entity @s[type=zombie] unless entity @s[tag=<ns>.Boss] run ...`,
    calling `<ns>:boss/attach`, which adds the class tags, initializes only
    unset fields (`execute unless score @s f = @s f run scoreboard players set @s f <default>`)
    and initializes unset `nbt` fields in `<ns>:boss/attach.m0`. The statement copies
    each watched field to its shadow `<ns>.prev.<obj>` (`<obj>` the field's objective) after `new` and any block (only when the
    shadow is unset, for `attach`), with the block in its own function so that leaving
    it early does not skip the copy.
  - `detach Boss` removes `<ns>.Boss` and the tags of any declared subclasses
    while leaving scores and `<ns>:seam/e/<id>` untouched.
- **Record cleanup (`<class>/drop` and `_rt/sweep`):**
  - A whole-statement `kill` of the executor on a non-player class with `nbt`
    fields first calls `<ns>:<class>/drop`: if `@s` has an `<ns>.id` score, it
    copies the ID into `<ns>:seam/args <class>/drop.m0.id0` and invokes
    `<ns>:<class>/drop.m0`, which executes
    `$data remove storage <ns>:seam/e/$(id0) <field>` for every `nbt` field in
    the class hierarchy. With `sweep every`, it removes every `nbt` field of
    every class whose instance cannot be a player, `$ix`, and the index entry
    (`$data remove storage <ns>:seam ids[{id:$(id0)}]`).
  - When `sweep every <period> [grace <grace>]` is declared, `<ns>:_rt/sweep`
    reschedules itself, puts a leftover `$sweep` back through the macro
    `_rt/sweep.heal` (`$execute unless data storage <ns>:seam ids[{id:$(id)}] run ... append from storage <ns>:seam $sweep`,
    then removes `$sweep`), reads `#$now` and the length of `ids` into
    `#$sweep.n`, and calls `_rt/sweep.one` 32 times (unrolled, so the cost of a
    run is a constant), each guarded by `#$sweep.n matches 1..`. A call takes
    the first entry: the macro `_rt/sweep.test` stores into `#$sweep.here`
    whether `@e[scores={<ns>.id=$(id)},limit=1]` finds it. Found, the entry
    loses its `miss` stamp; missing (`_rt/sweep.miss`), it gets `miss = #$now`
    if it has none; `#$sweep.age = miss - #$now`, less 2147483647 when positive
    (a stamp from before the game time wrapped), and when it is `..-grace`,
    the macro `_rt/sweep.drop` removes every `nbt` field of every class whose
    instance cannot be a player, and `$ix`, from `<ns>:seam/e/$(id)`, and the
    entry. An entry that stays moves to the back of `ids` in four commands,
    `$sweep` set from `ids[0]`, `ids[0]` removed, `$sweep` appended, `$sweep`
    removed, so the next run takes the next 32; a cut at any point between
    them leaves the entry in `ids`, in `$sweep`, or both, and the heal at the
    start of the next run keeps one.
- **Captures:**
  When `let me = this` is used inside an inner entity binding:
  1. Before entering the fork, the outer executor is assigned an ID if needed
     (`execute unless score @s <ns>.id = @s <ns>.id run function <ns>:_rt/id`)
     and copied to `#<fn>.$cap<n> <ns>.seam`.
  2. Inside the fork, accessing `me` forks over the captured class filtered by
     ID: `execute as @e[type=zombie,tag=<ns>.Boss] if score @s <ns>.id = #<fn>.$cap<n> <ns>.seam run ...`
     (`@a` for `Player`, `@e` for `Entity`).
  3. When `${me}` is spliced as a command target, the compiler runs the ID fork
     to `tag @s add <ns>.sel<n>`, runs the command with
     `@e[tag=<ns>.sel<n>,limit=1]`, and immediately runs
     `tag @e[tag=<ns>.sel<n>] remove <ns>.sel<n>`.
- **Entity `nbt` field macros:**
  Every statement that accesses one or more entity `nbt` fields lowers to a
  macro function `<fn>.m<n>` whose lines address `<ns>:seam/e/$(id0)` (for
  `this`) and `<ns>:seam/e/$(cap<k>)` (for captured entities), invoked via
  `function <ns>:<fn>.m<n> with storage <ns>:seam/args <fn>.m<n>`.

### 3.3 Expressions, providers, `match` and `dyn`

- **Integer expressions:**
  A single binary operation (`a += b`, `a = b + c`) lowers to scoreboard
  operations in release builds. An expression requiring two or more scoreboard
  commands (such as `max(hp - dmg, 0)` or `a * b + c`) lowers to a single
  inline `/compute default integer <provider>` under `execute store result score`.
  Comparisons with arithmetic on either side lower to an inline
  `execute if predicate {condition:"minecraft:int_value_check",...}`.
- **Float expressions:**
  Assignments lower to `data modify storage <id> <path> set compute default float <provider>`,
  using `storage` leaves for `nbt` variables and `from_int` leaves for `score`
  variables. Float comparisons lower to `float_value_check` predicates (`>=` as
  `min`, `<=` as `max`, `==` as exact value, strict `<` / `>` and `!=` via
  `unless predicate`).
- **`match` statements:**
  If any arm can mutate the scrutinee (via an assignment, call, or vanilla
  command), the scrutinee is copied to `#<fn>.$t<n>` first. Each contiguous
  value range of an arm lowers to
  `execute if score <scrutinee> matches <min>..<max> run <arm>`, and `_` lowers
  to an `execute unless score ... matches ...` chain covering all preceding
  ranges.
- **`dyn` splices:**
  A command containing `dyn ${expr}` lowers to a macro function `<fn>.m<n>`
  with `$(a<i>)` placeholders. Before calling the macro, each splice value is
  written into `<ns>:seam/args <fn>.m<n>.a<i>` (`execute store result storage ... int 1 run scoreboard players get`
  for scores, `data modify ... set from storage` for `nbt`, `set value` for
  constants).

### 3.4 Calling convention, `when` guards, recursion and control-flow flags

- **Parameter and return passing:**
  - `int`, `bool`, and `enum` parameters pass in `#<callee>.<param> <ns>.seam`;
    return values are produced with `return <int>` and captured by the caller
    with `execute store result score <dest> run function <ns>:<callee>`.
  - `float` and `string` parameters pass in storage `<ns>:seam` at
    `f.<callee>.<param>`, and results are written to `f.<callee>.$ret` before
    ending the function with `return 1`.
  - When a call's argument list contains another function call or is a
    self-recursive call reading the caller's own parameters, all arguments are
    evaluated into caller temporaries first and then copied into the callee's
    parameter registers.
- **`extern fn` calls ([Functions and Context Rows](language/functions.md#rules)):**
  - `ns:path()` and `#ns:path()` lower to `function <id>`, with no parameter
    registers and no guard. A call used as a value is
    `scoreboard players set <r> 0` and
    `execute store result score <r> run function <id>`, where `<r>` is the
    destination itself when that is a register of the calling function
    (`#<fn>.<local>`, `#<fn>.$t<n>`) and otherwise a temporary copied into the
    destination after the call; `result of` a line that calls a `function`
    does the same. The lowering treats a call of an extern or of a declared
    function as a read of every score except the function's own registers,
    and a name as a read of its place (a local by its scope, `@s <ns>.co.*`
    for one kept on a coroutine's instance, a global by its holder), so an
    expression never writes its destination before such a call.
  - The cost counts the line `1 + N` when the declaration has `cost <= N` and
    records the id, which `seam cost` prints as `(declared: <id>, ...)`;
    without a bound it counts `1` and marks the cost unknown. The scans of a
    foreign call are unknown either way.
  - A field or global bound with `in "..."` keeps its Seam name in the checker,
    which carries the objective, tag or holder beside it; every lowering site
    that writes one (global and field reads and writes, providers, the
    selector and guard tests, `new`/`attach`, the contract checks and
    `on change`) reads the physical name there.
- **`when` guards ([Functions and Context Rows](language/functions.md#rules)):**
  - The checker records a guard as selector tests of the executor: a score
    test, with the tests of one field intersected into one range, and a tag
    test, each under the field's objective or tag (its `in "..."` name when it
    has one).
  - The callee's first line, ahead of the `--debug` entry checks and the
    block-return flag, is `execute unless score @s hp matches 1.. run return 0`
    for one score test, `execute unless entity @s[tag=x]` (or `if entity` for
    `!x`) for one tag, and `execute unless entity @s[tag=!x,scores={hp=1..}] run return 0`
    for several, which fails when any test does.
  - A call whose result is not used carries the tests as subcommands,
    `execute if score @s hp matches 1.. unless entity @s[tag=x] run function <ns>:<callee>`,
    after the call's own `as`/`on` hops, so `@s` is the callee's executor. A
    call used as a value carries none: the callee's `return 0` is the result
    (an `execute store` on a failed `if` would leave the target stale).
- **Fork guards:**
  - A fork `execute as <selector> [at @s] run <one command>` tests every selected
    entity against the command's leading `if`/`unless` subcommands before it
    runs the command for any (the game's `BuildContexts` applies each stage
    to all sources), so the lowering moves those that test the executor and a
    selector can write (`if score @s <obj> matches <range>`, `if|unless entity @s[tag=x]`)
    into the selector, intersecting each score test with the selector's own
    and appending the tags. The scan keeps other pure tests in place and
    stops at `if function` and raw tests, which may have an effect. A
    selector with `limit` or `sort`, or of `@p`, `@n`, `@r` or `@s`, is left
    alone.
  - This covers a guarded call with constant arguments (whose argument sets
    move in front of the fork first), an `if` without `else` over the entity's
    fields, and `attach`'s tag test. A per-entity argument or a second
    statement makes the body a function, and the test stays inside it.
  - `assume count(q) <= k` bounds every selector `q'` that narrows `q` (`q`'s
    arguments, more `tag=` arguments, score tests inside `q`'s). A selector's
    bound is its own, else the smallest bound of a selector it narrows, in the
    `cost <= N` check, in the tick report's substitution, and for the
    `--debug` recheck in front of a fork.
- **Recursion stack:**
  The compiler computes the strongly connected components (SCCs) of the call
  graph. Around any call edge that stays within an SCC, the *caller* pushes a
  compound onto `<ns>:seam/stack frames` (`data modify storage <ns>:seam/stack frames append value {}`),
  saves its parameters, live locals, and active temporaries into `frames[-1]`,
  invokes the callee, restores its state from `frames[-1]`, and pops the frame
  (`data remove storage <ns>:seam/stack frames[-1]`). Because the callee never
  touches the stack, every exit path of the callee leaves the stack balanced
  when the chain completes. A chain cut short by `max_command_sequence_length`
  never reaches the pops, so its frames stay until `load` clears the list
  ([3.1](#_3-1-naming-and-runtime-layout), `tools/scenarios/frames-reload.txt`).
- **Constant argument hoisting:**
  When a `for b in q` fork body consists solely of a single method/function
  call whose arguments are loop-invariant constants, the parameter writes are
  hoisted before the `execute as` fork so the fork body remains a single
  command.
- **Block-exit flags (`return`, `break`, `continue`):**
  When `return`, `break`, or `continue` appears inside a multi-command block
  (such as `while`, integer `for`, `if`, `if let`, `match`, or context blocks)
  that compiles to a sub-function:
  - `return` stores the return value in `#<fn>.$ret`, sets `#<fn>.$returned = 1`,
    and exits the sub-function; enclosing blocks check `#<fn>.$returned` and
    propagate the return.
  - `continue` sets `#<fn>.$continued = 1` and exits the sub-function; the
    enclosing loop clears `#<fn>.$continued` before the next iteration.
  - `break` sets `#<fn>.$broke = 1` and exits the sub-function; the enclosing
    `while` or range `for` loop checks `#<fn>.$broke`, clears it, and returns
    from the loop function.

### 3.5 Events and periodic entry points

- **Player action handlers (`on <PlayerClass>.<event>`):**
  Lower to `data/<ns>/advancement/on/<event>_<n>.json` (no `display` or
  `parent`, criteria trigger and conditions from the preset or backtick JSON)
  with reward `<ns>:on/<event>_<n>`, whose first line is
  `advancement revoke @s only <ns>:on/<event>_<n>` followed by the lowered
  handler body.
- **Criteria and `/trigger` scanner (`<ns>:_ev/scan`):**
  Invoked at the start of `<ns>:tick`. Emits two lines over `#$epoch` and
  `<ns>.ev.leave` for `join`/`leave`, which call `<ns>:_ev/back`, then one
  `execute as @e[type=player,scores=...] at @s run function ...` line per counted
  score (`death`, then each `stat` over its `<ns>.ev.<criterion>`), and for each
  `trigger` its scan lines and `scoreboard players enable @a <ns>.t.<name>`.
  `@e[type=player]` walks the player list as `@a` does
  (`EntitySelectorOptions` clears `includesEntities`, `findEntities` then calls
  `findPlayers`), and it skips a player on the death screen. A counted score's
  single handler on `Player` is called directly and resets the score in its first
  line; several handlers, or a class handler, go through `<ns>:_ev/death` or
  `<ns>:_ev/stat_<n>`, which resets first and calls in declaration order with
  `execute if entity @s[tag=<ns>.<Class>]`. Parameterless triggers match
  `scores={<ns>.t.<name>=1..}`; parameterized triggers (`on trigger menu(choice: int)`)
  add a line for `scores={<ns>.t.menu=..-1}` and copy the score into the
  parameter's register. Both return the score to `0`, its value at rest: `enable`
  makes an unset score `0`, so unset cannot mean "nothing happened".
- **Field change scanners (`on change <field>`):**
  Invoked in `<ns>:tick` immediately after `_ev/scan`. One line per watched
  objective and watched class; `<obj>` below is the field's objective, its name
  unless `in "..."` binds another, so two classes whose fields share a name but
  not an objective are scanned apart
  (`execute as @e[...,tag=<ns>.<Class>,scores={<obj>=-2147483648..}] unless score @s <obj> = @s <ns>.prev.<obj> at @s run function ...`).
  An instance that fired runs `scoreboard players operation #$old.<obj> <ns>.seam = @s <ns>.prev.<obj>`
  and `scoreboard players operation @s <ns>.prev.<obj> = @s <obj>`, then the
  handlers. The single handler of a field and class holds these two lines and is
  what the line calls (`<ns>:<class>/change_<field>_<n>`); otherwise
  `<ns>:_ev/change_<class>_<field>` holds them and calls the handlers, a subclass's
  behind its tag. `old(<field>)` reads the register.
- **Periodic entry points (`every <time>`):**
  Lower to `<ns>:every/<n>`, beginning with
  `schedule function <ns>:every/<n> <time> replace` followed by the body.

### 3.6 Debug builds and contract wrappers

In debug builds (`seam build --debug`):

- **Wrapper structure:** A function with postconditions (`ensures` or exit
  `invariant`) moves its implementation to `<fn>.body` and turns `<fn>` into a
  wrapper that executes:
  1. Unset `score` field checks (`execute unless score @s f = @s f run return run function <ns>:_dbg/<class>.unset`)
     and `enum` hull checks (`execute unless score @s phase matches <min>..<max> run return run function <ns>:_dbg/<class>.enum`).
  2. `requires` clauses (`execute unless <cond> run return run function <ns>:_dbg/<fn>.requires`).
  3. Entry `invariant` clauses (`execute unless <cond> run return run function <ns>:_dbg/<class>.invariant`).
  4. `assume` clauses (counted via `execute store result score #<fn>.$t0 <ns>.seam if entity <selector>`
     and checked on entry and immediately before each `for` over that query).
  5. `old(expr)` snapshots into `#<fn>.$old.<name>` (or `f.<fn>.$old.<name>`).
  6. Call to `<fn>.body` (capturing any return value into `#<fn>.$ret`).
  7. `ensures` clauses.
  8. Exit `invariant` clauses, guarded by `execute if score @s f = @s f` for
     every field read so that a marker entity discarded (`kill @s`) during the
     method does not trigger a false invariant failure after its scores vanish.
  9. `return run scoreboard players get #<fn>.$ret <ns>.seam` (when returning a
     value).
- **Report functions:** Live under `_dbg/` (`_dbg/<fn>.<clause>[.<n>]`,
  `_dbg/<class>.invariant`), print the violated clause and current operand
  values via `tellraw @a`, and end with `return fail` so that an abandoned
  entry check also causes `execute store success` at the caller to observe `0`.
- **Watched arithmetic:**
  - Every integer arithmetic operation (even `+= 1`) is evaluated via
    `execute store success score #<fn>.$ok <ns>.seam store result score <dest> run compute default integer <provider>`.
    If `#<fn>.$ok` is `0`, `<ns>:_dbg/<fn>.arith` reports the overflow or
    division by zero.
  - Every computed `float` assignment runs `data modify ... set compute default float <p>`
    followed by `execute store success score #<fn>.$ok <ns>.seam run compute default float <p> 0`
    (scale `0`), calling `<ns>:_dbg/<fn>.arith` when `#<fn>.$ok` is `0`.

### 3.7 Coroutine state machines

An `async fn` compiles to a game-time-driven state machine. The model is that
of Protothreads (Dunkels, Schmidt, Voigt and Ali, 2006): a stackless state
machine whose program counter, wake time and live locals are scores of the
owner (`<ns>.co.<fn>.pc`, `.wake`, `.<local>`), each resume dispatching on the
program counter; `await f()` inlines the callee into the caller's automaton as
`PT_SPAWN` runs a child protothread inside its parent. A stackful design with
frames on an NBT stack was rejected: a frame outlives its entity as a record
does, and every resume would search storage for the owner's frame.

- **Clock and scheduling:** When an instance suspends at `await <delay>`, it
  records the current game time (`time query gametime`) plus `<delay>` into its
  `wake` score and schedules `<fn>.wake` with `schedule function <ns>:<fn>.wake <delay> append`.
  For `await until <cond>`, it sets `wake` to `gametime + 1` and schedules
  `<fn>.poll` with `1t replace` (so a single poll per tick serves all polling
  instances). Both `.wake` and `.poll` read `time query gametime` into `#$now`
  and resume every active instance whose `wake <= #$now`.
- **`poll every <period>`:** The start adds one to `#<fn>.$active` unless
  `@s <ns>.co.<fn>-gen` equals `#<fn>.$gen`, then copies the generation into it.
  The end of the instance becomes `function <fn>.end`, which removes one when
  the two are equal, resets `@s <ns>.co.<fn>-gen` and removes the tag. `cancel`
  calls `<fn>.end`; a whole-statement `kill` of the executor calls it for
  every `poll every` coroutine whose owner cannot be a player and whose
  vanilla type is the executor class's, or the executor class has none.
  `_rt/rebuild` sets the count to 0 and adds one to `#<fn>.$gen` (the first
  load of a build runs it, so the generation is set before any start). An
  instance is counted in the generation its `start` ran in, so a restart is
  not counted twice, and the restart of an instance from before a program
  change, which the change could not cancel because the entity was unloaded
  or offline, is counted again. An entity of another class attached to the
  owner's class is counted out of a `kill`; an instance whose owner may be a
  player (a class under `Player`, of the type `minecraft:player`, or
  `Entity`) is never ended by a `kill`, since a player's scores and tags
  survive death. The count can only be too high: an owner that dies outside
  a program `kill`, a `kill` of an instance whose owner may be a player, a
  `detach` while it runs, and a player who never returns leave it above 0,
  at the price of one wake call, `#$now` and a scan of the class per period.
  Counting the running instances with `@e` instead would miss exactly the
  unloaded instances `poll every` exists for, and a count too low would stop
  the poll. The
  periodic entry `<fn>.every` is
  `schedule function <ns>:<fn>.every <period> replace` followed by
  `execute if score #<fn>.$active <ns>.seam matches 1.. run function <ns>:<fn>.wake`.
  `.wake` is never rescheduled with `replace`: the game keys a pending
  `schedule` by function and tick, and `replace` drops every tick pending for
  the function, which would delay the other instances' wakes
  (`tools/scenarios/sweep.txt`).
- **Continuations:** An `await` inside `if`, `while`, or integer `for` cuts the
  enclosing block: statements following the `await` become a continuation
  function `<fn>.k<n>` that chains into the enclosing block's continuation up
  to the end of the coroutine, which removes the `<ns>.co.<fn>` tag (or clears
  `#<fn>.$running`).
- **Inlined `await f()`:** Calling another coroutine with `await callee()`
  inlines `callee`'s state-machine states into the caller's automaton, with
  `callee`'s persistent locals namespaced under `<ns>.co.<caller>.<callee>.<name>`
  so they never collide with standalone instances of `callee`.

Generated shape for an entity coroutine (`Boss.phase2`):

```mcfunction
# ns:boss/phase2         { this: Boss }   start
tag @s add enraged
scoreboard players set @s ns.co.boss.phase2.pc 1
execute store result score @s ns.co.boss.phase2.wake run time query gametime
scoreboard players add @s ns.co.boss.phase2.wake 40
tag @s add ns.co.boss.phase2
schedule function ns:boss/phase2.wake 40t append

# ns:boss/phase2.wake    scheduled, empty row
execute store result score #$now ns.seam run time query gametime
execute as @e[type=zombie,tag=ns.Boss,tag=ns.co.boss.phase2] at @s if score @s ns.co.boss.phase2.wake <= #$now ns.seam run function ns:boss/phase2.resume

# ns:boss/phase2.poll    scheduled, empty row, same body as wake
execute store result score #$now ns.seam run time query gametime
execute as @e[type=zombie,tag=ns.Boss,tag=ns.co.boss.phase2] at @s if score @s ns.co.boss.phase2.wake <= #$now ns.seam run function ns:boss/phase2.resume

# ns:boss/phase2.resume  { this: Boss, at: this }
execute if score @s ns.co.boss.phase2.pc matches 1 run return run function ns:boss/phase2.s1
execute if score @s ns.co.boss.phase2.pc matches 2 run return run function ns:boss/phase2.s2

# ns:boss/phase2.s1
function ns:boss/summon_minions
scoreboard players set @s ns.co.boss.phase2.pc 2
execute store result score @s ns.co.boss.phase2.wake run time query gametime
scoreboard players add @s ns.co.boss.phase2.wake 1
schedule function ns:boss/phase2.poll 1t replace

# ns:boss/phase2.s2      await until hp < 100
execute unless score @s hp matches ..99 run return run function ns:boss/phase2.s2_wait
tag @s remove ns.co.boss.phase2
function ns:boss/die

# ns:boss/phase2.s2_wait
execute store result score @s ns.co.boss.phase2.wake run time query gametime
scoreboard players add @s ns.co.boss.phase2.wake 1
schedule function ns:boss/phase2.poll 1t replace
```

### 3.8 Emission order

When a chain reaches `max_command_sequence_length`, the game stops it at once
and keeps the writes made before the cut. To leave either no trace of a call
or a call with its state settled, the compiler emits the checks it generates
first and the commits it generates last, and never reorders the user's
statements:

- A function's `when` guard is its first line, and in a `--debug` build the
  entry checks (unset fields, `requires`, entry `invariant`, `assume`) follow
  it before any user statement ([3.4](#_3-4-calling-convention-when-guards-recursion-and-control-flow-flags),
  [3.6](#_3-6-debug-builds-and-contract-wrappers)).
- A coroutine writes its program counter and wake time at the end of each
  segment ([3.7](#_3-7-coroutine-state-machines)); a `<class>/drop` stands
  right before the `kill` it belongs to ([3.2](#_3-2-entities-constructors-captures-and-records)).
- A scanned event settles its score before its handlers run (the reset of a
  counted score, the generation and `leave` of `_ev/back`, the `on change`
  shadow), so that a body that kills the player or is cut short does not run
  again on the next tick; an action handler revokes its advancement first and
  has no generated commit to move ([3.5](#_3-5-events-and-periodic-entry-points)).

## 4. Worked example

Source:

```seam
entity Boss : minecraft:zombie {
    score hp: int
    tag   enraged
    invariant hp >= 0

    fn hit(dmg: int)
        requires dmg > 0
        ensures  hp == old(hp) - dmg || hp == 0
    {
        hp = max(hp - dmg, 0)
        if hp < 100 { enraged = true }
    }
}

fn pulse() at {
    for b in @e[Boss, distance <= 10] { b.hit(5) }
}
```

### Release build

The constant argument `5` is loop-invariant and hoisted out of the fork, and
`max(hp - dmg, 0)` lowers to a single inline `compute` (its scoreboard
lowering—`hp -= dmg` followed by a clamp to `0`—would take two commands, and
the benchmark in [Section 5](#_5-lowering-cost-weights) prices an inline
provider at `1.6` scoreboard operations):

```mcfunction
# ns:pulse           { at }
scoreboard players set #boss.hit.dmg ns.seam 5
execute as @e[type=zombie,tag=ns.Boss,distance=..10] run function ns:boss/hit

# ns:boss/hit        { this: Boss }
execute store result score @s hp run compute default integer {type:"minecraft:max",inputs:[{type:"minecraft:sub",left:{type:"minecraft:score",target:"this",score:"hp"},right:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#boss.hit.dmg"},score:"ns.seam"}},0]}
execute if score @s hp matches ..99 run tag @s add enraged
```

Chain cost: `cost(pulse) = 3 + 5*n` where `n = |@e[Boss, distance <= 10]|`
(1 for the call of `pulse`, 1 for `set`, 1 for `as`, and 5 per matched boss:
the call of `hit`, its `store` + `compute`, and its `if` + `tag`).

### Debug build (`seam build --debug`)

The implementation moves to `boss/hit.body` with its `compute` watched for
overflow, while `boss/hit` becomes the contract wrapper:

```mcfunction
# ns:boss/hit        { this: Boss }
execute unless score @s hp = @s hp run return run function ns:_dbg/boss.unset
execute unless score #boss.hit.dmg ns.seam matches 1.. run return run function ns:_dbg/boss.hit.requires
execute unless score @s hp matches 0.. run return run function ns:_dbg/boss.invariant
scoreboard players operation #boss.hit.$old.hp ns.seam = @s hp
function ns:boss/hit.body
execute store success score #boss.hit.$ok ns.seam store result score #boss.hit.$t0 ns.seam run compute default integer {type:"minecraft:sub",left:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#boss.hit.$old.hp"},score:"ns.seam"},right:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#boss.hit.dmg"},score:"ns.seam"}}
execute if score #boss.hit.$ok ns.seam matches 0 run function ns:_dbg/boss.hit.arith.1
execute unless score @s hp = #boss.hit.$t0 ns.seam unless score @s hp matches 0 run function ns:_dbg/boss.hit.ensures
execute if score @s hp = @s hp unless score @s hp matches 0.. run function ns:_dbg/boss.invariant

# ns:boss/hit.body   { this: Boss }
execute store success score #boss.hit.$ok ns.seam store result score @s hp run compute default integer {type:"minecraft:max",inputs:[{type:"minecraft:sub",left:{type:"minecraft:score",target:"this",score:"hp"},right:{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#boss.hit.dmg"},score:"ns.seam"}},0]}
execute if score #boss.hit.$ok ns.seam matches 0 run function ns:_dbg/boss.hit.arith
execute if score @s hp matches ..99 run tag @s add enraged

# ns:_dbg/boss.unset
tellraw @a ["",{"color":"red","text":"[seam] "},{"text":"Boss: a score field of this entity is unset; `summon Boss` sets them"},{"text":": hp = "},{"score":{"name":"@s","objective":"hp"}}]
return fail

# ns:_dbg/boss.hit.arith
tellraw @a ["",{"color":"red","text":"[seam] "},{"text":"boss/hit.body: max(hp - dmg, 0) overflowed or divided by zero; the result is 0"}]

# ns:_dbg/boss.hit.requires
tellraw @a ["",{"color":"red","text":"[seam] "},{"text":"boss/hit: requires dmg > 0 failed"},{"text":": dmg = "},{"score":{"name":"#boss.hit.dmg","objective":"ns.seam"}}]
return fail
```

## 5. Lowering cost weights

Two measurements feed the compiler's choice of lowering and the price tags of
the language pages. Every time in this document comes from one of them; the
other sections, and every other page, quote ratios and link here.

### Weights

Measured on 2026-10-31 on a vanilla 26.3 dedicated server with the `bench/`
data pack (procedure B of `bench/README.md`, `tick sprint`; the raw numbers
are in `bench/results.md`). Normalized to one scoreboard operation, 0.27 µs:

| Operation | Relative time weight | Lowering consequence |
|---|---|---|
| 1 scoreboard operation (`+=`, `=`, `if score`) | `1.0` | Keep single-operation integer expressions on the scoreboard |
| Inline `/compute` (small provider tree) | `1.6` | Any integer expression requiring `≥ 2` scoreboard commands lowers to one inline `/compute` |
| Provider by registry ID | `2.4` | Always emit providers inline as SNBT, never as registry files |
| Inline `int_value_check` predicate | `2.3` | Use for comparisons with arithmetic on either side (vs `4.5` via scoreboard temporaries) |
| Storage write (`data modify storage`) | `0.9` | Store `nbt` globals, locals, and entity records in command storage |
| Mob entity NBT read / write (`data get/modify entity`) | `11.0–16.3` | Never store entity fields in entity NBT; warn on per-tick mob NBT reads |
| Player entity NBT check (`@a[nbt={...}]`, `if data entity`) | `33.0` + `1.1` per unlocked recipe (~1,850 with all recipes) | Reject player entity NBT checks in per-tick contexts; use `score`/`tag` or `if items` |
| Macro call (argument set among the 8 cached) | `6.2` | Cheap when argument sets repeat |
| Macro call (cache miss, re-parse) | `17.9` | Expected cost at miss rate `p` is `6.2(1 − p) + 17.9p`; warn on per-tick entity `nbt` field access |
| `execute as @e[...]` fork | `0.7` per matched entity + `0.1` per loaded world entity (unless chunk-filtered by `x,y,z,distance` or `limit=1`) | Hoist `when` and `if` guards into selectors and report `scans per tick` in `seam cost --tick` |

### Times

Measured on 2026-11-02 on the Carpet test server with the `facts-opt`
scenarios over the generated `seam-test-opt` packs (`tick sprint`, one
player, the second of two runs). The price tags of
[Values and Locations](language/values.md#rules) quote these:

| Measurement | Time |
|---|---|
| One chain unit (a plain command) | 0.2 to 0.5 µs |
| A scoreboard operation | 0.3 µs |
| A selector scan | 27 ns per loaded entity (150 µs at 5,305 entities); `limit=1` and `x`, `y`, `z` with `distance` are the only forms that do not scan |
| A mob's NBT read or write (`data get/modify entity`) | about 3 µs |
| A player's NBT test (`@a[nbt=...]`, `if data entity`) | 9 µs plus 0.3 µs per unlocked recipe (over 500 µs with all 1,746 vanilla recipes unlocked) |
| `execute if items`, an `items` or `equipment` predicate | under 1 µs |
| A macro call, argument set among the 8 cached | about 2 µs |
| A macro call, cache miss | 3.8 µs (a short line) to 6 µs (a long line) |
| A statement on an `nbt` field reached by 9 or more entities in a tick | 6 µs per entity: a record macro declares only `$(id0)`, and a function keeps its 8 most recent argument sets, so every call misses |
| A self-rescheduling `schedule` | cheaper than a counter tested in `tick` |

Loading a record once per method and saving it once at the end costs a chain
of `7 + 2S` for `S` statements, against `2 + 3S` for one macro per
statement. The macro of the bench pack (2.43 and 6.98 µs) and the record
macro of this table are different lines; the weights above come from the
bench pack.

## References

- Number provider: <https://minecraft.wiki/w/Number_provider>
- Commands/compute: <https://minecraft.wiki/w/Commands/compute>
- Commands/data: <https://minecraft.wiki/w/Commands/data>
- Predicate: <https://minecraft.wiki/w/Predicate>
- 26.3 command tree: <https://raw.githubusercontent.com/misode/mcmeta/26.3-summary/commands/data.json>
- Minecraft 26.3 Pre-Release 1 notes: <https://www.minecraft.net/article/minecraft-26-3-pre-release-1>
- `MacroFunction` mappings: <https://mappings.dev/25w10a/net/minecraft/commands/functions/MacroFunction.html>
- 21w37a, "Removed length limits for scoreboards, score holders and team names": <https://minecraft.wiki/w/Java_Edition_21w37a>
- Carpet mod: <https://modrinth.com/mod/carpet>
- Related work: wasmcraft2 (<https://github.com/SuperTails/wasmcraft2>),
  Debris (<https://github.com/Inky-developer/debris>),
  JMC (<https://pypi.org/project/jmcfunction>),
  Bolt (<https://github.com/mcbeet/bolt>),
  Kore (`Ayfri/Kore`), CommandCrafter (`Papierkorb2292/CommandCrafter`),
  CBScript (`SethBling/cbscript`), ObjD (`Stevertus/objD`),
  mc-build (`mc-build/mcb`), Spyglass (`vanilla-mcdoc`).
