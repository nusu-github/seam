# Compiler Internals & Game Model

This document describes how the Seam compiler lowers a checked program to a
Minecraft Java Edition 26.3 data pack: the five-stage compilation pipeline, the
measured 26.3 game mechanics it relies on, the runtime naming and calling
convention, the state-machine and contract transformations, and the benchmark
weights used for lowering selection.

- For language semantics, see [Language Specification](spec.md).
- For surface syntax, built-ins, and the CLI, see [Syntax, Built-ins & CLI Reference](syntax.md).

## 1. Compilation pipeline

The compiler is structured as a five-stage pipeline across the Cargo workspace:

1. **Load and parse (`seam::load`, `seam-syntax`):** Reads the root file and,
   through `import "<path>"`, the files it names (each once, cycles allowed),
   and parses each into an AST ([Syntax Reference](syntax.md)). The files share
   one address space: a `SourceMap` places file `k` at a base offset
   `base_{k+1} = base_k + len_k + 1`, and `parse_at(file, base)` offsets every
   span, so a `Span` stays two integers, the checker's side tables stay keyed
   by span, and a diagnostic is rendered in the file its span lies in. The
   items of every file are joined into one module under the root's namespace,
   an imported file's items before the importer's. A statement whose first
   token is a vanilla command name is recognized in the lexer/parser and kept
   as command text with its `${...}` splices parsed as expressions.
2. **Check (`seam-check`):** Verifies names, context requirement rows, types,
   locations, multiplicities, contracts, vanilla command arguments (against the
   embedded 26.3 command tree in `seam-mc`), and async rules. Every compile-time
   error and warning is reported here. The checker outputs the resolved symbol
   tables, expression types, call targets, and folded constant values so that
   lowering performs no name or type resolution a second time.
3. **Lower (`seam-lower` → `seam-mir`):** Translates the checked
   module into the MIR command graph, whose nodes are commands carrying a
   structured `execute` modifier prefix and whose edges represent sequencing and
   calls. Function boundaries are determined here: multi-command fork bodies,
   async continuations (`coroutine`), constructors (`<class>/new`,
   `<class>/attach`, `<class>/drop`), debug contract wrappers (`contract`), and
   recursion frame saves/restores.
4. **Lowering selection (`seam-lower::provider`):** Uses the measured cost
   weights ([Section 5](#_5-lowering-cost-weights)) to choose between scoreboard
   operations and inline 26.3 number providers / value-check predicates:
   - An integer expression whose scoreboard lowering requires two or more
     commands becomes a single inline `/compute` command.
   - A comparison with arithmetic on either side becomes a single inline
     `int_value_check` predicate.
   - A single scoreboard operation (`+=`, `-=`, `=`, etc.) stays one scoreboard
     command in release builds.
   - Providers and predicates are emitted inline as SNBT rather than as
     registry JSON files (inline evaluation is faster and avoids cluttering the
     pack with one file per expression).
5. **Emit (`seam-mir::emit`, `seam-cli`):** Renders `data/<ns>/function/**/*.mcfunction`,
   `data/minecraft/tags/function/{tick,load}.json`, and `pack.mcmeta` (pinned
   to format `121.0`). When `--merge <pack-dir>` is passed to `seam build`, the
   CLI clears `<out>/data/<ns>/function/`, writes the compiled pack, and merges
   hand-written files and tag `values` arrays ([spec 3.10](spec.md#_3-10-entry-points-and-pack-boundaries)).

## 2. Java Edition 26.3 game model

Verified against the Minecraft Wiki, the 26.3 server data generator
(`tools/gamedata.py`), and two headless 26.3 dedicated servers driven by
`tools/mcserver.py`: a vanilla one, and a Fabric + Carpet one whose fake
players stand in for a client ([Section 6](#_6-server-verification)).

- **`/compute` command:**
  `/compute <default | block <pos> | entity <target>> (float <provider> [<scale>] | integer <provider>)`.
  The provider is an inline SNBT definition or a registry ID. A float result is
  multiplied by `scale` and floored. The command fails if the provider cannot
  be evaluated in the given context.
- **`/data modify ... compute` and 32-bit float width:**
  `/data modify <target> <path> (set|append|insert|merge|prepend) compute (default | block <pos> | entity <target>) (float | integer) <provider>`
  writes `TAG_Int` or `TAG_Float`. Float providers compute in 32-bit IEEE 754
  floats node by node and write `TAG_Float` (verified in
  `tools/scenarios/facts-width.txt`: `16777216 + 1`, and a `16777217.0d` or
  `16777217` tag read by a `storage` leaf, yield `1.6777216E7f`; `0.1 + 0.2`
  yields `0.3f`; `3e38 * 10 / 10` yields `0.0f`).
  - A non-finite intermediate result (overflow, division by zero, `sqrt` of a
    negative) propagates through the provider tree as IEEE `Infinity` or `NaN`
    (`min(3e38 * 10, 1.0)` evaluates to `1.0`), and `data modify ... compute float`
    then writes `0.0f` and succeeds.
  - `/compute ... float` on a non-finite result fails with
    `invalid value (Infinity)`, so `execute store` around it stores `0`;
    `from_float` fails the same way; `float_value_check` compares a non-finite
    result as `0.0`.
  - `/compute ... float <p> 0` (with scale `0`) fails on every non-finite
    result and succeeds on every finite one, however large (`-3.4E38` is
    rounded to `0`), distinguishing finite from non-finite in a single command
    (`tools/scenarios/facts-nonfinite.txt`).
  - A bare number where a provider compound is expected inside `data modify ... compute`
    is parsed as a registry ID rather than a constant. Both context and mode
    are mandatory, and `data modify ... compute` has no scale argument.
- **Value-check predicates:**
  Predicates compare numbers with `int_value_check` and `float_value_check`:
  fields `value` and `test`, each an inline value or provider; `test` is a
  closed range (`min`, `max`) or a single value. (The older `value_check` was
  removed in 26.3 Pre-Release 1.) `execute if predicate` accepts a registry ID
  or an inline SNBT definition. Providers work inside `test` both as a single
  value and as `min`/`max` bounds. A predicate names its kind with `"type"`, a
  bare array is not an `all_of`, and a single malformed predicate or provider
  JSON file prevents the entire pack from loading (MC-310325).
- **Command and fork limits:**
  `max_command_sequence_length` (commands per chain) and `max_command_forks`
  (forks per command), both defaulting to `65536`. Game rules use `snake_case`
  names in 26.3 (with `minecraft:` aliases): `advance_time`, `advance_weather`,
  `spawn_mobs`, `spawn_monsters`, `send_command_feedback`,
  `max_command_sequence_length`, `max_command_forks`.
- **Chain cost accounting (`max_command_sequence_length`):**
  Verified in `tools/scenarios/chain-limit.txt`, `chain-limit-2.txt`, and
  `facts-parse.txt`:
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
  the generator report. A weekly workflow (`gamedata-drift.yml`) checks
  Mojang's version manifest for newer releases.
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
  - Scoreboard `/=` and `%=` use `Math.floorDiv` and `floorMod` (since 18w32a);
    `*=` wraps in 32-bit two's complement.
  - `data get ... <scale>` multiplies and then floors (`Math.floor`).
  - Score holder names and NBT path keys accept `$`; objective names and entity
    tags do not (`[0-9A-Za-z_.+-]`); dots (`.`) are accepted in both.
  - Length limits on objective names, score holder names, and team names were
    removed in 21w37a (limit is 32,767 characters).
  - A command storage whose root tags are all removed is omitted from
    `world/data/<ns>/command_storage.dat` on save (`tools/scenarios/mages.txt`),
    so entity records emptied by `<class>/drop` cost zero bytes on disk.
- **Macros, `return`, `schedule`, and selectors:**
  - Macro functions cache the 8 most recent argument sets per function
    (`MacroFunction.MAX_CACHE_ENTRIES`). Re-parsing occurs only on a cache
    miss.
  - Since 1.20.3, a function that executes no `return` produces no result:
    `execute store result ... run function` and `execute store success ... run function`
    around it leave the target score untouched. A function exited via
    `return run function <report>`, where `<report>` ends in `return fail`,
    reports `returned 0` and stores `success = 0`.
  - `schedule function` runs from the server command source: no `@s`, world
    spawn position, Overworld dimension.
  - Dedicated servers with no players online keep zero chunks loaded (not even
    spawn chunks) unless `forceload add` is active.
  - Selector ranges (`distance=..10`) are closed intervals.
  - Selectors with `distance`, `dx`/`dy`/`dz`, or `x`/`y`/`z` match only
    entities in the current execution dimension. `@n`, `sort`, `limit`, and
    rotation keys do not filter by dimension, comparing raw coordinates across
    dimensions (`tools/scenarios/facts-dimension.txt`). `execute at` sets the
    dimension to the target entity's; `execute as` leaves the dimension
    unchanged.
  - Execution position is a value captured by `execute at`, not a live
    reference to `@s`: `tp @s ~ ~5 ~` moves the entity while leaving `~` anchored
    at the old position until a new `execute at @s` (`tools/scenarios/moved.txt`).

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
| Field objectives | `<field>` (bare name) | User `score` fields on entity classes (shared across classes and with vanilla) |
| Class tags | `<ns>.<Class>` | Marks membership in `entity <Class>` |
| Coroutine tags | `<ns>.co.<fn>` | Marks entities currently running coroutine `<fn>` |
| Capture target tags | `<ns>.sel<n>` | Temporary tag used for one command when splicing a captured entity `${me}` |
| Field tags | `<field>` (bare name) | User `tag` fields on entity classes |
| Value storage | `<ns>:seam` | Globals at `g.<name>`, locals/params at `f.<fn>.<name>`, float temps at `f.<fn>.$f<n>`, return values at `f.<fn>.$ret`, `old()` snapshots at `f.<fn>.$old.<name>`, build hash at `$build` |
| Macro arg storage | `<ns>:seam/args` | Per-macro argument compound at `<fn>.m<n>` |
| Recursion stack | `<ns>:seam/stack` | List `frames` (`frames[-1]` is the top frame) |
| Entity records | `<ns>:seam/e/<id>` | Per-entity NBT storage record, one storage ID per entity ID |

Inside the `<ns>.seam` objective, compiler-owned score holders contain a `$`
segment (which cannot appear in a Seam identifier):

- `#$now` — current game time read by coroutine wake/poll dispatchers.
- `#$c<val>` — constant integer operands initialized in `load` for scoreboard
  `*=` and `/=`.
- `#$id` — monotonic counter for assigning `<ns>.id` to entities (`<ns>:_rt/id`).
- `#<name>` — user `score` global.
- `#<fn>.<name>` — function parameter or `score` local variable.
- `#<fn>.$t<n>` — integer/boolean temporary register.
- `#<fn>.$f<n>` — (in storage `<ns>:seam`) float temporary.
- `#<fn>.$ret` — return value register for block returns and debug wrappers.
- `#<fn>.$returned`, `#<fn>.$continued`, `#<fn>.$broke` — control-flow exit
  flags across sub-function blocks.
- `#<fn>.$ok` — success flag for watched arithmetic in debug builds.
- `#<fn>.$old.<name>` — entry snapshot for `old(expr)` in `ensures`.
- `#<fn>.$cap<n>` — captured entity's `<ns>.id` value.
- `#<fn>.$pc`, `#<fn>.$wake`, `#<fn>.$running`, `#<fn>.$bound.<name>` — state
  registers for global coroutines (`this: none`).

`<ns>:load` creates all objectives, initializes `#$c<val>` constants, clears
`<ns>:seam/stack frames` if the program has recursive cycles, initializes
globals (`execute unless score #g <ns>.seam = #g <ns>.seam run scoreboard players set #g <ns>.seam 0`
for uninitialized globals so values survive `/reload`, or unconditional set for
initialized globals), runs `<ns>:_rt/rebuild` when `<ns>:seam $build` changes,
and then runs user `load` blocks.

- **Event handlers:** `on/<event>_<n>` is both the reward function and the
  advancement (`data/<ns>/advancement/on/<event>_<n>.json`), numbered per
  event in declaration order; the compiler owns `advancement/on/` as it owns
  `function/`. The reward's first line is
  `advancement revoke @s only <ns>:on/<event>_<n>`; a class filter is
  `entity_properties` over `entity_type` and
  `entity_tags.all_of = ["<ns>.<Class>"]`, the class tag the selectors use.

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
    `score` field to its default, and—if the class has `nbt` fields—calls
    `<ns>:_rt/id` and `<ns>:boss/new.m0` to write initial `nbt` field values
    into `<ns>:seam/e/$(id0)`.
  - `attach Boss { ... }` lowers to
    `execute if entity @s[type=zombie] unless entity @s[tag=<ns>.Boss] run ...`,
    calling `<ns>:boss/attach`, which adds the class tags and initializes only
    unset fields (`execute unless score @s f = @s f run scoreboard players set @s f <default>`,
    and `execute unless data storage <ns>:seam/e/$(id0) <field> run ...` in
    `<ns>:boss/attach.m0`).
  - `detach Boss` removes `<ns>.Boss` and the tags of any declared subclasses
    while leaving scores and `<ns>:seam/e/<id>` untouched.
- **Record cleanup (`<class>/drop`):**
  A whole-statement `kill` of the executor on a non-player class with `nbt`
  fields first calls `<ns>:<class>/drop`: if `@s` has an `<ns>.id` score, it
  copies the ID into `<ns>:seam/args <class>/drop.m0.id0` and invokes
  `<ns>:<class>/drop.m0`, which executes
  `$data remove storage <ns>:seam/e/$(id0) <field>` for every `nbt` field in
  the class hierarchy.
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

### 3.4 Calling convention, recursion and control-flow flags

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
- **Recursion stack:**
  The compiler computes the strongly connected components (SCCs) of the call
  graph. Around any call edge that stays within an SCC, the *caller* pushes a
  compound onto `<ns>:seam/stack frames` (`data modify storage <ns>:seam/stack frames append value {}`),
  saves its parameters, live locals, and active temporaries into `frames[-1]`,
  invokes the callee, restores its state from `frames[-1]`, and pops the frame
  (`data remove storage <ns>:seam/stack frames[-1]`). Because the callee never
  touches the stack, every exit path of the callee leaves the stack balanced.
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

### 3.5 Debug builds and contract wrappers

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

### 3.6 Coroutine state machines

An `async fn` compiles to a game-time-driven state machine:

- **Clock and scheduling:** When an instance suspends at `await <delay>`, it
  records the current game time (`time query gametime`) plus `<delay>` into its
  `wake` score and schedules `<fn>.wake` with `schedule function <ns>:<fn>.wake <delay> append`.
  For `await until <cond>`, it sets `wake` to `gametime + 1` and schedules
  `<fn>.poll` with `1t replace` (so a single poll per tick serves all polling
  instances). Both `.wake` and `.poll` read `time query gametime` into `#$now`
  and resume every active instance whose `wake <= #$now`.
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
(`bench/results.md`). All weights are normalized to 1 scoreboard operation:

| Operation | Relative time weight | Lowering consequence |
|---|---|---|
| 1 scoreboard operation (`+=`, `=`, `if score`) | `1.0` | Keep single-operation integer expressions on the scoreboard |
| Inline `/compute` (small provider tree) | `1.6` | Any integer expression requiring `≥ 2` scoreboard commands lowers to one inline `/compute` |
| Provider by registry ID | `2.4` | Always emit providers inline as SNBT, never as registry files |
| Inline `int_value_check` predicate | `2.3` | Use for comparisons with arithmetic on either side (vs `4.5` via scoreboard temporaries) |
| Storage write (`data modify storage`) | `0.9` | Store `nbt` globals, locals, and entity records in command storage |
| Entity NBT write (`data modify entity`) | `16.3` | Never store entity fields in entity NBT |
| Macro call (cache hit, `≤ 8` args) | `6.2` | Cheap when argument sets repeat |
| Macro call (cache miss, re-parse) | `17.9` | Expected cost at miss rate `p` is `6.2(1 − p) + 17.9p`; beats a 16-way dispatch tree (`8.2`) below `p ≈ 17%` |
| `execute as @e[...]` fork | `0.7` per matched entity + `0.05` per scanned entity | Hoist invariant work out of forks whenever possible |

## 6. Server verification

The compiler's 26.3 model and lowering output are verified against two headless
26.3 dedicated servers driven by `tools/mcserver.py` (a vanilla server, and the
Fabric + Carpet server of [6.1](#_6-1-the-second-test-server-fabric-carpet)
for facts that need players) by the probe programs in `tools/programs/*.seam`,
the probe packs in `tools/packs/*` (hand-written, or generated by
`tools/gen_*.py`), and the automated scenarios in `tools/scenarios/*.txt`:

| Scenario / Program | Verified behavior |
|---|---|
| `boss-release.txt`, `boss-debug.txt`, `boss-player.txt`, `boss-reload.txt` | Full worked example (`examples/boss.seam`): argument hoisting, inline `compute` and predicates, contract wrappers (`requires`, entry/exit `invariant`, `old()`, `assume`, unset-field check), coroutine `schedule` wake/poll and `kill` |
| `chain-limit.txt`, `chain-limit-2.txt` | Exact `max_command_sequence_length` and `max_command_forks` accounting rules ([Section 2](#_2-java-edition-263-game-model)) |
| `facts-parse.txt` | Coordinate fraction rejection on block positions vs `~1.5`/`^1.5`, single-entity and player-only selector errors, chain cost of `return` and `if function` |
| `facts-compute.txt`, `facts-predicate.txt`, `facts-float.txt` | Inline integer/float providers, unset score fallback, overflow/div-by-zero cancellation, inline value-check predicates |
| `facts-width.txt`, `facts-nonfinite.txt`, `overflow.txt` | 32-bit float evaluation width, IEEE `Infinity`/`NaN` propagation, scale-0 `/compute default float <p> 0` non-finite detection, debug watched arithmetic |
| `facts-dimension.txt` | Selector dimension filtering (`distance`, `dx`/`dy`/`dz`, `x`/`y`/`z` stay in execution dimension; `@n` and `sort=nearest` cross dimensions; `execute at` vs `execute as`) |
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
| `bookshelf.txt` | `#minecraft:load` ordering and interop with Bookshelf v4.2.1 (`#bs.raycast:run` and `bs.schedule`) |
| `zone.txt` | Spatial selector keys as single numbers with folded constants (`x=116`, `dx=7`); a box or ball that gives `x`, `y`, `z` is counted from `tick` without a position; the per-entity fork over a box |
| `facts-events-1..8.txt` (Carpet, `seam-test-events`) | The paths by which the game calls code: an advancement reward runs as `{ this: Player, at: this, in: the player's dimension }` in a chain of its own (`1 + lines`), any number of times per tick once revoked; `entity_hurt_player` and `entity_killed_player` reach the other party through `on attacker`, `player_hurt_entity` and `player_killed_entity` do not; a `tick` trigger with a `player` predicate costs nothing measurable to evaluate; `location` fires every 20 ticks; `using_item` and `enter_block` fire every tick while they hold; criteria objectives update synchronously and are read by a scan; `/trigger` needs `enable` each time; enchantment `run_function` effects (`tick`, `location_changed`, `post_attack`, `hit_block`) work; a dialog action reaches code only through `/trigger`; a dead mob is not selectable and loses its scores about 20 ticks later, an unloaded one keeps them, a converted one is a new entity with new UUID and no scores |
| `facts-leave-1..5.txt` (Carpet; `-4`, `-5` with `seam-test-epoch`) | `leave_game` is not awarded when the server stops with the player online (the single-player quit path); `load` at a server start sees no players while a `/reload` with players online sees them, which the generation counter of the join and leave handlers relies on |
| `facts-opt-1..11.txt` (Carpet, `seam-test-opt` and `seam-test-opt2`) | Chain and time of lowering variants ([Section 5](#_5-lowering-cost-weights)): one chain unit 0.2 to 0.5 µs; a macro cache miss about 6 µs; a selector scan proportional to the entity count of the world (27 ns per entity, 150 µs at 5,305), with `limit=1` and `x,y,z,distance` the only forms that are not; a player's NBT test 9 µs plus 0.3 µs per unlocked recipe; `if items` about 1 µs; a self-rescheduling `schedule` cheaper than a counter in `tick`; record load/save at `7 + 2S` chain against `2 + 3S` for one macro per statement |
| `facts-events-9.txt` (Carpet, `seam-test-events2`) | The advancement condition shapes of 26.3: a condition is one loot condition object keyed by `type` (a bare predicate, a list, or the `condition` key fail to parse, and one unparsable advancement aborts the server start); an entity is filtered by `entity_properties` over `entity_type` (the predicate's `type` now names a sub-predicate) and `entity_tags.all_of`, which fire for the class tag alone; a block by `location_check` over `block.blocks` (`block_state_property` is gone); `to` for `changed_dimension`; the advancements of one action fire in neither declaration nor alphabetical order; `using_item` fires every tick while a food is eaten and takes the same `item` condition as `consume_item`; a number in a `custom_data` predicate becomes the smallest NBT type (`1` is a byte) and is compared by type, so it matches `{grapnel:1b}` and not `{grapnel:1}` |
| `events.txt` (Carpet, `tools/programs/events.seam`) | The layer-1 presets fired by a fake player's actions through the compiled handlers: a kill of a tagged mob fires `kill of Grunt` and fires again after the reward's `revoke`, an untagged mob does not; `hurt by`/`killed by` through the damage command's `by`; consume, place with a `#tag`, dimension, and the escape hatch with an item predicate |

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
`mods/` with its SHA-512 checked, the EULA, and `server.properties` on port
25598 with room for twelve players. The launcher fetches the vanilla server jar
on its first start, so the first `run` takes longer. `run` drives either
directory the same way, and `run --fresh-world` deletes `world/` first, which
the facts about a player's first join and a world's first load need (a bot's
advancement progress and scores persist in the world between runs). The
`facts-events-*`, `facts-leave-*` and `facts-opt-*` scenarios name their
server, the generator of their pack and that flag in their header.

The pack that `seam build` writes is unchanged by this: the server only
observes vanilla behaviour, and the target of D1 (vanilla Java Edition 26.3)
stands.

What a fake player cannot do, and therefore what remains unverified until a
real client is scripted:

- It logs in two to four seconds after `spawn` (`!wait 5`, then `list`), with
  an empty inventory and an empty recipe book. `give` does not fill the
  selected slot; `item replace entity <bot> hotbar.0` plus `player <bot>
  hotbar 1` does, and placing and eating then work.
- `kill <bot>` disconnects it rather than killing it (`deathCount` does not
  move); `damage <bot> 100 minecraft:mob_attack by <mob>` is a real death.
- The `walk_one_cm` and `mined` statistics do not increase.
- `player_interacted_with_entity`, `any_block_use` and dialog button clicks do
  not fire. These need a real client.

Three pitfalls of measuring on this server:

1. **A syntax error in a macro line fails silently.** The function stops at
   expansion with nothing on the console; a variant whose chain count comes
   out lower than the sum of its parts has a broken macro (the first record
   save measurement of 2026-11-02 did).
2. **`tick sprint` is interrupted by the next command.** A sprint that has
   not finished when the scenario sends its next line is cut short, and the
   `ms per tick` it prints is the average of a different workload. Give each
   sprint a `!wait` longer than it takes, and read the second of two runs
   (the first warms the JIT).
3. **`advancement grant <player> everything` unlocks 1,746 recipes.** The
   player's NBT grows to 138 KB and every NBT test on that player costs over
   500 µs instead of 9 µs. `recipe take <player> *` empties the recipe book
   again.

## References

- Number provider: <https://minecraft.wiki/w/Number_provider>
- Commands/compute: <https://minecraft.wiki/w/Commands/compute>
- Commands/data: <https://minecraft.wiki/w/Commands/data>
- Predicate: <https://minecraft.wiki/w/Predicate>
- 26.3 command tree: <https://raw.githubusercontent.com/misode/mcmeta/26.3-summary/commands/data.json>
- Minecraft 26.3 Pre-Release 1 notes: <https://www.minecraft.net/article/minecraft-26-3-pre-release-1>
- `MacroFunction` mappings: <https://mappings.dev/25w10a/net/minecraft/commands/functions/MacroFunction.html>
- 21w37a, "Removed length limits for scoreboards, score holders and team names": <https://minecraft.wiki/w/Java_Edition_21w37a>
- Related work: wasmcraft2 (<https://github.com/SuperTails/wasmcraft2>),
  Debris (<https://github.com/Inky-developer/debris>),
  JMC (<https://pypi.org/project/jmcfunction>),
  Bolt (<https://github.com/mcbeet/bolt>),
  Kore (`Ayfri/Kore`), CommandCrafter (`Papierkorb2292/CommandCrafter`),
  CBScript (`SethBling/cbscript`), ObjD (`Stevertus/objD`),
  mc-build (`mc-build/mcb`), Spyglass (`vanilla-mcdoc`).
