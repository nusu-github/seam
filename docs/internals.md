# Compiler Internals & Game Model

This document describes how the Seam compiler lowers a checked program to a
Minecraft Java Edition 26.3 data pack: the five-stage compilation pipeline, the
26.3 game mechanics it targets, the runtime naming and calling convention, the
state-machine and contract transformations, and the benchmark weights used for
lowering selection.

- For language semantics, see [Language Specification](spec.md).
- For surface syntax, built-ins, and the CLI, see [Syntax, Built-ins & CLI Reference](syntax.md).

## 1. Compilation pipeline

The compiler is structured as a five-stage pipeline across the Cargo workspace:

1. **Load and parse (`seam::load`, `seam-syntax`):** Reads the root file and,
   through `import "<path>"`, the files it includes (each once, cycles allowed),
   parsing each into an AST ([Syntax Reference](syntax.md)). All files share one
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
   defaults) are folded by `seam_check::eval`, which follows the 26.3 number
   providers ([spec 3.4](spec.md#_3-4-values-and-locations)). The body of a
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
4. **Lowering selection (`seam-lower::provider`):** Uses measured cost weights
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
5. **Emit (`seam-mir::emit`, `seam-cli`):** Renders
   `data/<ns>/function/**/*.mcfunction`, `data/<ns>/advancement/on/*.json`,
   `data/minecraft/tags/function/{tick,load}.json`, and `pack.mcmeta` (pinned
   to format `121.0`). When `--merge <pack-dir>` is passed to `seam build`, the
   CLI clears `<out>/data/<ns>/function/` and `<out>/data/<ns>/advancement/on/`,
   writes the compiled pack, and merges hand-written files and tag `values`
   arrays ([spec 3.10](spec.md#_3-10-entry-points-and-pack-boundaries)).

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
    world (~27 ns per loaded entity). `@a` scans only the player list.
  - Testing or reading a player's entity NBT (`@a[nbt={...}]`,
    `data get entity @s`, or an advancement `nbt` condition) serializes the
    full player NBT including all unlocked recipes (~9 µs base + ~0.3 µs per
    unlocked recipe, exceeding 500 µs per check when all 1,746 vanilla recipes
    are unlocked). Testing equipment or inventory items via `execute if items`
    or an `items`/`equipment` predicate avoids NBT serialization (< 1 µs).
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
  `#<name>` in `<obj>`).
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
- **`extern fn` calls (spec 3.11, D47):**
  - `ns:path()` and `#ns:path()` lower to `function <id>` (MIR
    `Body::Foreign { id, declared }`), with no parameter registers and no
    guard. A call used as a value is `scoreboard players set <r> 0` and
    `execute store result score <r> run function <id>`, where `<r>` is the
    destination when it is a register of the function (`#<fn>.<local>`,
    `#<fn>.$t<n>`, `Lowerer::own_register`) and otherwise a temporary copied
    into the destination after the call; `result of` a line that calls a
    `function` does the same. `Lowerer::reads` counts a call of an extern or of
    a declared function as reading every score but those registers, and a
    name as reading its place (a local by its scope, `@s <ns>.co.*` for one
    kept on a coroutine's instance; a global by `Lowerer::global_score`), so an
    expression does not write its destination before such a call.
  - `seam_mir::cost` counts the line `1 + N` when the declaration has
    `cost <= N` and adds the id to `Cost::declared`, which `Display` prints as
    `(declared: <id>, ...)`; without a bound it counts `1` and `unknown`. The
    scans of a foreign call are unknown either way.
  - A field or global bound with `in "..."` keeps its Seam name in the checker;
    `FieldInfo::physical` and `VarInfo::physical` carry the objective, tag or
    holder, and every lowering site that writes one (`Lowerer::global_score`,
    the field arms of `value`, `place`, `provider`, the selector and guard
    tests, `new`/`attach`, the contract checks and `on change`) reads it there.
- **`when` guards (spec 3.5):**
  - The checker records a guard as selector tests of the executor
    (`seam_check::GuardTest`): `Score { field, low, high }` with the tests of
    one field intersected, and `Tag { field, set }`, where `field` is the
    field's objective or tag (its `in "..."` name when it has one).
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
- **Fork guards (`guard::narrow_fork`):**
  - A fork `execute as <selector> [at @s] run <one command>` tests every selected
    entity against the command's leading `if`/`unless` subcommands before it
    runs the command for any (vanilla's `BuildContexts` applies each stage to
    all sources), so `Lowerer::fork` moves those that test the executor and a
    selector can write (`if score @s <obj> matches <range>`, `if|unless entity @s[tag=x]`)
    into the selector: `seam_mc::selector::narrow` intersects each score test
    with the selector's own and appends the tags. The scan keeps other pure
    tests in place and stops at `if function` and raw tests, which may have an
    effect. A selector with `limit` or `sort`, or of `@p`, `@n`, `@r` or `@s`,
    is left alone.
  - This covers a guarded call with constant arguments (whose argument sets
    move in front of the fork first), an `if` without `else` over the entity's
    fields, and `attach`'s tag test. A per-entity argument or a second
    statement makes the body a function, and the test stays inside it.
  - `assume count(q) <= k` bounds every selector `q'` that narrows `q`
    (`seam_mc::selector::narrows`: `q`'s arguments, more `tag=` arguments, score
    tests inside `q`'s). `seam_mir::cost::bound_of` takes a selector's own bound,
    else the smallest bound of a selector it narrows, in `cost_check`, in
    `Cost::substitute` for the tick report, and for the `--debug` recheck in
    front of a fork.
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

An `async fn` compiles to a game-time-driven state machine:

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
  load of a build runs it, so the generation is set before any start). The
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

## 4. Worked example

Source ([Syntax Reference](syntax.md)):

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

Measured on a 26.3 dedicated server using the `bench/` data pack
(`bench/results.md`). All weights are normalized to 1 scoreboard operation
(~0.27 µs):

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

The price tags of [spec 3.4](spec.md#_3-4-values-and-locations) quote times
measured on the Carpet server with `tools/scenarios/facts-opt-*.txt`
(2026-11-02), not these weights. A macro function keeps up to 8
instantiations (`MacroFunction.MAX_CACHE_ENTRIES`), keyed by the values of
its declared arguments; a record macro declares only `$(id0)`, so each
statement's macro misses once more than 8 entities pass through it.
The timing runs (`facts-opt-2.txt`, `-3.txt`; the record variants of
`tools/gen_opt_pack.py` over 100 and 5 markers) put a macro call at about
2 µs with its argument set cached and 3.8 µs (a short line) to 6 µs (a long
line) on a miss, and a statement on an `nbt` field that 9 or more entities
reach in a tick at 6 µs per entity, which is the "6 µs above 8 entities" of
the price tag.
The bench macro above is another function (2.43 and 6.98 µs in
`bench/results.md`).

## 6. Server verification

The compiler's 26.3 model and lowering output are verified against two headless
26.3 dedicated servers driven by `tools/mcserver.py` (a vanilla server, and the
Fabric + Carpet server of [6.1](#_6-1-the-second-test-server-fabric-carpet)
for facts that need players), with the client of
[6.2](#_6-2-a-real-client-tools-mcclient-py) for what a fake player cannot
do. The probe programs are in `tools/programs/*.seam`, the probe packs in
`tools/packs/*` (hand-written, or generated by `tools/gen_*.py`), and the
automated scenarios in `tools/scenarios/*.txt`; each scenario's header names
its server, its pack and whether it needs `--fresh-world`. A run fails on a
failed `!expect` and on a console error or warning outside the driver's
baseline (a function that does not load, say).

| Scenario / Program | Verified behavior |
|---|---|
| `boss-release.txt`, `boss-debug.txt`, `boss-player.txt`, `boss-reload.txt` | Full worked example (`examples/boss.seam`): argument hoisting, inline `compute` and predicates, contract wrappers (`requires`, entry/exit `invariant`, `old()`, `assume`, unset-field check), coroutine `schedule` wake/poll and `kill` |
| `chain-limit.txt`, `chain-limit-2.txt` | Exact `max_command_sequence_length` and `max_command_forks` accounting rules ([Section 2](#_2-java-edition-26-3-game-model)) |
| `chain-limit-flag.txt` | `seam build --chain-limit` (#94, D43): `_rt/chain_limit` first in `#minecraft:load` raises the limit for the `load` after it, which the default cuts short |
| `facts-parse.txt` | Coordinate fraction rejection on block positions vs `~1.5`/`^1.5`, single-entity and player-only selector errors, chain cost of `return` and `if function` |
| `facts-compute.txt`, `facts-predicate.txt`, `facts-float.txt` | Inline integer/float providers, unset score fallback, overflow/div-by-zero cancellation, inline value-check predicates |
| `facts-width.txt`, `facts-nonfinite.txt`, `overflow.txt` | 32-bit float evaluation width, IEEE `Infinity`/`NaN` propagation, scale-0 `/compute default float <p> 0` non-finite detection, debug watched arithmetic |
| `facts-dimension.txt` | Selector dimension filtering (`distance`, `dx`/`dy`/`dz`, `x`/`y`/`z` stay in execution dimension; `@n` and `sort=nearest` cross dimensions; `execute at` vs `execute as`) |
| `facts-removed.txt` | Whether `@s` still matches an entity its own function removed: a marker (discarded at once) and a zombie (a death animation) |
| `moved.txt` | `tp @s` leaves execution position unchanged until a new `execute at @s` |
| `frames-reload.txt`, `selfcall.txt`, `fact.txt` | NBT recursion stack behavior when cut short by chain limit, `/reload` stack cleanup, self-recursive parameter staging |
| `hoist.txt` | Constant argument hoisting criteria on forks |
| `loops.txt` | `continue`, `break`, `attach`, relation class filters, `return` inside `if let` |
| `captures.txt` | Captured outer executors (`let me = this`), field reads/writes, method calls, and `${me}` command targets |
| `floats.txt`, `text.txt` | `nbt` globals/locals, float providers, string operations, text component splices (`score`, `storage`, `selector`) |
| `mages.txt` | Entity `nbt` records (`<ns>:seam/e/<id>`), `<class>/drop` on `kill @s`, and omission of emptied storages from `command_storage.dat` |
| `dyns.txt` | `dyn ${expr}` macro generation and argument caching |
| `abi.txt` | `float` and `string` parameters/returns, recursion with `float` parameters, `old()` of `float` |
| `enums.txt` | `enum` declarations, `match` lowering, and debug enum-hull entry checks |
| `global.txt`, `awaits.txt` | Global coroutines (`this: none`), `/reload` build-id cancellation (`_rt/rebuild`), and inlined `await f()` coroutines |
| `bookshelf.txt` | `#minecraft:load` ordering, the order in which the server enables new packs, and interop with Bookshelf v4.2.1 (`#bs.raycast:run` and `bs.schedule`) |
| `zone.txt` | Spatial selector keys as single numbers with folded constants (`x=116`, `dx=7`); a box or ball that gives `x`, `y`, `z` is counted from `tick` without a position; the per-entity fork over a box |
| `ranges.txt` | Selector range keys (D45): the forms vanilla refuses or reads otherwise, and the ones the compiler writes, against markers at known rotations and distances |
| `events.txt` (Carpet) | Layer-1 presets (#89) fired by a fake player's actions rather than by `advancement grant`; each reward revokes its advancement, so a second action fires again |
| `events2.txt`, `events2-restart.txt`, `events2-restart-2.txt` (vanilla, real client) | Scanned events (#90, D40): `/trigger` through handlers, a death that fires only after the respawn, `join` and `leave` over each way of leaving and over a server stop with the player online, `stat` on a score a command bumps |
| `changes.txt` | `on change` (#91, D41): one firing per change, the same old value for two handlers and a subclass's, a summon is not a change, a player class waits for the respawn, the cost of 100 instances |
| `every.txt` | `every` (#92, D42): exact periods with the tick frozen and stepped, the phases of three blocks of one period, no doubling after `/reload`, a body cut short that keeps its period |
| `when.txt` | `when` guards and fork guard hoisting (#93, D44): the hoisted fork finishes under a limit of 100 where the same fork with its test in the body is cut short |
| `extern.txt` (with `tools/packs/seam-extlib`) | `extern fn` and `in "..."` (#35, #85, D47): bound registers, a function tag, a returned value and the zeroed result, the other pack's objective and tag through Seam's constructor, guard, selector and `on change` |
| `consts.txt` | `const for`, `const if` and folded `float` built-ins (#18, D48) against the game's providers at run time |
| `sweep.txt` (vanilla, real client) | `sweep every` and `poll every` (#22, #56, D49): a record deleted after the grace and not before, an unloaded mob's record kept, a `poll every` coroutine resumed after a wake it missed while unloaded, `$active` counted down, a player's instance kept across a `kill` |
| `facts-events-1..8.txt` (Carpet, `seam-test-events`) | The paths by which the game calls code: an advancement reward runs as `{ this: Player, at: this, in: the player's dimension }` in a chain of its own (`1 + lines`), any number of times per tick once revoked; `entity_hurt_player` and `entity_killed_player` reach the other party through `on attacker`, `player_hurt_entity` and `player_killed_entity` do not; a `tick` trigger with a `player` predicate costs nothing measurable to evaluate; `location` fires every 20 ticks; `using_item` and `enter_block` fire every tick while they hold; criteria objectives update synchronously and are read by a scan; `/trigger` needs `enable` each time; enchantment `run_function` effects (`tick`, `location_changed`, `post_attack`, `hit_block`) work; a dialog action reaches code only through `/trigger`; a dead mob is not selectable and loses its scores about 20 ticks later, an unloaded one keeps them, a converted one is a new entity with new UUID and no scores |
| `facts-events-9.txt` (Carpet, `seam-test-events2` from `tools/gen_events2_pack.py`) | Which spellings of the layer-1 advancement conditions (class filter, victim filter, block and dimension conditions) parse on 26.3 and which fire; the firing order of two advancements on one action |
| `facts-events-10.txt` (Carpet, no pack) | `scoreboard players enable` sets an unset score to 0, so a resting trigger matches `scores={o=-2147483648..}`; `/trigger` ignores a score after `reset`; `time_since_death` around a death |
| `facts-events-11.txt` (vanilla, real client, no pack) | Between a death and the respawn `@a` matches the player, `@e[type=player]` does not, and `health` is 0; `/trigger` from a non-operator; `leave_game` counts a disconnect, a kick and a timeout |
| `facts-leave-1..5.txt` (Carpet; `-4`, `-5` with `seam-test-epoch`) | `leave_game` is not awarded when the server stops with the player online (the single-player quit path); `load` at a server start sees no players while a `/reload` with players online sees them, which the generation counter of the join and leave handlers relies on |
| `facts-opt-1..11.txt` (Carpet, `seam-test-opt` and `seam-test-opt2`) | Chain and time of lowering variants ([Section 5](#_5-lowering-cost-weights)): one chain unit 0.2 to 0.5 µs; a macro cache miss about 6 µs; a selector scan proportional to the entity count of the world (27 ns per entity, 150 µs at 5,305), with `limit=1` and `x,y,z,distance` the only forms that are not; a player's NBT test 9 µs plus 0.3 µs per unlocked recipe; `if items` about 1 µs; a self-rescheduling `schedule` cheaper than a counter in `tick`; record load/save at `7 + 2S` chain against `2 + 3S` for one macro per statement |
| `bench-profile.txt`, `bench-sprint.txt` | The two procedures of the `bench/` data pack behind the weights of [Section 5](#_5-lowering-cost-weights) (`bench/README.md`) |

Every example in `examples/01_gaze.seam` through `examples/10_boids.seam` also
has a corresponding server scenario in `tools/scenarios/ex-*.txt`.

### 6.1 The second test server: Fabric + Carpet

Facts about players (advancement rewards, criteria objectives, `leave_game`,
`/trigger`, the cost of reading a player's NBT) cannot be measured on a vanilla
dedicated server, which has no players without a client. The second server,
`server-carpet/` (ignored by git), is the 26.3 dedicated server under the
Fabric loader with the [Carpet](https://modrinth.com/mod/carpet) mod, whose
`/player <name> spawn ...` creates fake players on the server side.
`python tools/mcserver.py setup-carpet server-carpet` builds it: the Fabric
server launcher from `meta.fabricmc.net` (loader and installer versions are
constants in the script) as `server.jar`, Carpet for 26.3 from Modrinth into
`mods/` with its SHA-512 checked, the EULA, and `server.properties` from the
vanilla server's template on port 25598 with room for twelve players. The
launcher fetches the vanilla server jar on its first start, so the first `run`
takes longer. `run` drives either directory the same way, and
`run --fresh-world` deletes `world/` first, which the facts about a player's
first join and a world's first load need (a bot's advancement progress and
scores persist in the world between runs).

The pack that `seam build` writes is unchanged by this: the server only
observes vanilla behaviour, and the target of D1 (vanilla Java Edition 26.3)
stands.

What a fake player cannot do:

- It logs in two to four seconds after `spawn` (`!wait 5`, then `list`), with
  an empty inventory and an empty recipe book. `give` does not fill the
  selected slot; `item replace entity <bot> hotbar.0` plus `player <bot>
  hotbar 1` does, and placing and eating then work.
- `kill <bot>` disconnects it rather than killing it (`deathCount` does not
  move); `damage <bot> 100 minecraft:mob_attack by <mob>` is a real death,
  after which the bot disconnects, so it never sees the death screen or
  respawns. Those, a kick and a timeout need the client of
  [6.2](#_6-2-a-real-client-tools-mcclient-py).
- The `walk_one_cm` and `mined` statistics do not increase.
- `player_interacted_with_entity`, `any_block_use` and dialog button clicks do
  not fire. These need a real client that interacts, which `mcclient.py` does
  not do yet (#176, #177).

### 6.2 A real client: `tools/mcclient.py`

`tools/mcclient.py` speaks just enough of protocol 777 (26.3, offline mode)
to stay connected to the vanilla test server as a player: it logs in, passes
the configuration phase, answers keep-alives and teleports, and sends
commands and respawn requests. It reads nothing of the world and does not
move. A scenario drives it with `!client <name> join`, `quit`, `respawn`
(Respawn on the death screen), `cmd <command>` (an unsigned `/<command>`),
`mute` (stop answering keep-alives, so the server times the client out after
30 seconds) and `state` (the client's view: dead or alive, the last health
the server sent, the kick reason, for `!expect`). The packet ids come from
the server's data generator (`reports/packets.json`). `events2*.txt`,
`facts-events-11.txt` and `sweep.txt` use it.

### 6.3 Pitfalls of measuring

1. **A syntax error in a macro line fails silently.** The function stops at
   expansion with nothing on the console; a variant whose chain count comes
   out lower than the sum of its parts has a broken macro (the first record
   save measurement of 2026-11-02 did).
2. **`tick sprint` averages whatever runs during it, and the first runs are
   slow.** A sprint cut short by the next command reports the average of a
   different workload; `mcserver.py run` therefore waits for "Sprint
   completed" before the next step, but it does not see a sprint that a
   function started. The JIT warms up during the first one or two sprints,
   so run the same condition twice and take the second run.
3. **`advancement grant <player> everything` unlocks 1,746 recipes.** The
   player's NBT grows to 138 KB and every NBT test on that player costs over
   500 µs instead of 9 µs. `recipe take <player> *` empties the recipe book
   again.
4. **Scenario steps are wall-clock time apart.** Each command waits for 0.4 s
   of quiet output, so consecutive commands land at least 8 ticks apart. A
   `schedule`, `every` or `await` shorter than that can run before the next
   line arrives, and the report shows a plausible wrong value (the Bookshelf
   schedule check read `cb_at_entity` 1 with a 5-tick delay). A scenario that
   counts ticks starts with `tick freeze` and advances with `tick step <n>`
   followed by a `!wait` longer than n / 20 s (`every.txt`, `sweep.txt`).
5. **Carpet sometimes lower-cases a bot's name.** `B31` becomes the score
   holder `b31`; check with `scoreboard players list` before reading a score
   by name.
6. **A player cannot be hurt for about 3 s after a join or a respawn**
   (`spawnInvulnerableTime`). Put `!wait 4` before damaging a bot or a
   client.
7. **State survives between runs of one world.** Objectives and their scores,
   storage, and the order of enabled packs in level.dat outlive a server
   restart: the Bookshelf scenario's first load-order detector read a constant
   left by the previous run and always gave the same answer. Reset the scores a scenario reads at its start, or use
   `--fresh-world`.
8. **An empty server stops ticking.** 26.3 pauses a server with no player
   online after `pause-when-empty-seconds` (60 by default), which stops
   `schedule`, `every`, coroutines and sprints in a long scenario without a
   player. The measurements ran with `pause-when-empty-seconds=-1`, which
   `setup` and `setup-carpet` do not write yet (#277); set it in
   `server.properties` by hand.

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
