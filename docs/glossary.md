# Glossary

One entry per term the documentation uses in a fixed sense, with the page
that holds its rules. Words in parentheses are not used for the concept.

**action handler** — An `on <PlayerClass>.<event>` handler that the game runs
through a hidden advancement at the moment of a player's action, paid only
when the action occurs. [Events and Periodic Entries](language/events.md).

**budget** — A `cost <= N` clause: a static bound on a function's chain cost
that the compiler verifies. [Contracts and Cost](language/contracts.md).

**capture** — The outer executor reached from inside a fork over another
entity, through a name bound before the fork (`let me = this`).
[Entities](language/entities.md).

**chain**, **chain cost** — The number of operations the game counts against
`max_command_sequence_length` for one call of a function; what `seam cost`
prints (not "command count"). [Contracts and Cost](language/contracts.md),
[Command-Line Reference](cli.md#reading-seam-cost).

**change handler** — An `on change <field>` handler inside a class, run once
a tick for every instance whose score field differs from its value at the
previous tick. [Events and Periodic Entries](language/events.md).

**class**, **class tag** — An entity class names a vanilla entity type and the
tag `<ns>.<Name>` that marks its instances; a derived class carries its
ancestors' tags. [Entities](language/entities.md).

**the compiler** — `seam`, the program that reads `.seam` files and writes
a data pack (not "we", and not "Seam" as an actor).

**compiler-owned name** — A generated function, objective, tag, storage path
or score holder that may change between builds; not an interface.
[Programs and Files](language/program.md), [Security Considerations](security.md).

**constant position** — A place where an expression folds at compile time: a
`const` initializer, a `const for` bound, a `const if` condition, a splice of
constants, a selector argument, a field default.
[Values and Locations](language/values.md).

**context row**, **row** — The `this` / `at` / `in` requirement of a function
or block: who the executor is, whether a position is established, which
dimension (not "context signature").
[Functions and Context Rows](language/functions.md).

**coroutine** — An `async fn`: a function that `await`s across ticks and
resumes on its owner. [Coroutines](language/coroutines.md).

**entry point** — A path by which the game enters the program: `tick`,
`load`, `every`, an `on` handler, a coroutine's wake.
[Programs and Files](language/program.md).

**executor** — The entity `@s` stands for; `this` in Seam (not "sender",
"source"). [Functions and Context Rows](language/functions.md).

**fork** — An `execute as` or `execute at` over a selector, which runs the
rest of its line once per matched entity; `for b in q { ... }` in Seam (not
"loop" for this). [Functions and Context Rows](language/functions.md).

**fork guard** — A test of the forked entity's fields moved from a call or
an `if` into the fork's selector, so that a failing entity costs no chain.
[Functions and Context Rows](language/functions.md).

**the game**, **the server** — Minecraft Java Edition 26.3 (not "MC";
"vanilla" only to contrast with a mod).

**generation** — The count epoch of a `poll every` coroutine: a program
change starts a new one, and an instance is counted in the generation its
`start` ran in. [Coroutines](language/coroutines.md).

**grace** — The time an entity may be missing before the sweep deletes its
record. [Entities](language/entities.md).

**guard**, **call guard** — A `when <expr>` clause: a test of the executor's
fields that a selector can write, part of the program in every build.
[Functions and Context Rows](language/functions.md).

**instance** — One entity's (or the world's, for a global coroutine) run of a
coroutine; an owner has at most one per coroutine.
[Coroutines](language/coroutines.md).

**location** — Where a value lives: `score`, `nbt`, `const`, or, for a `bool`
on an entity, `tag`. [Values and Locations](language/values.md).

**multiplicity** — How many entities a name stands for: exactly one (`T`),
at most one (`T?`), any number (`Query<T>`). [Entities](language/entities.md),
[Selectors](language/selectors.md).

**per-tick code** — Code that can run on every tick: `tick`, an `every` of a
period under `20t`, an `await until` condition, change and `stat` handlers,
and what they call. NBT accesses there carry a price tag.
[Values and Locations](language/values.md).

**periodic entry** — An `every` block, the sweep, or the `.every` of a
`poll every` coroutine: a function that reschedules itself first and runs
its body after. [Events and Periodic Entries](language/events.md).

**physical name** — The objective, tag or score holder a field or global is
bound to with `in "..."`; the name every command the compiler writes for it
uses. [Entities](language/entities.md), [Values and Locations](language/values.md).

**price tag** — The diagnostic on an NBT access in per-tick code: an error
for a player's NBT, a warning for another entity's NBT or an `nbt` field.
[Values and Locations](language/values.md).

**record** — An entity's storage compound `<ns>:seam/e/<id>`, which holds its
`nbt` fields. [Entities](language/entities.md).

**relation** — One of the game's `execute on` targets, reached as a field of
an entity: `attacker`, `controller`, `leasher`, `origin`, `owner`,
`target`, `vehicle`, `passengers`. [Entities](language/entities.md).

**root file** — The file given to `seam check`, `seam build` or `seam cost`;
it declares the namespace and imports the rest.
[Programs and Files](language/program.md).

**scan** — One evaluation of a selector that walks every loaded entity;
`seam cost --tick` counts them per tick. [Contracts and Cost](language/contracts.md),
[Command-Line Reference](cli.md#reading-seam-cost---tick).

**scanned handler** — An `on <PlayerClass>.death`, `.join`, `.leave`,
`.stat` or `on trigger` handler, found by a scan of the players at the start
of every tick. [Events and Periodic Entries](language/events.md).

**segment** — The commands of a coroutine between two waits; each runs in a
chain of its own. [Coroutines](language/coroutines.md).

**splice** — `${expr}` inside a vanilla command, replaced by the compiled
form of `expr`; `dyn ${expr}` is a splice through a macro (not
"interpolation"). [Vanilla Commands](language/commands.md).

**stable public name** — A generated name that does not change between
builds: `<ns>:<fn>`, `<ns>:<class>/<method>`, `<ns>:tick`, `<ns>:load`,
`<ns>.<Class>`, and the names of fields and bound globals.
[Programs and Files](language/program.md).

**sweep** — The periodic deletion, declared with `sweep every`, of the
records of entities that are missing for longer than the grace.
[Entities](language/entities.md).

**unchecked command** — A backtick line or triple-backtick block, emitted as
written with no check (not "raw"; "inline assembly" only as a simile).
[Vanilla Commands](language/commands.md).

**world epoch** — The counter behind `join` and `leave`, advanced by a load
of the pack with no player online. [Events and Periodic Entries](language/events.md).
