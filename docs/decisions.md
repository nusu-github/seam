# Decision log

One entry per design decision: context, decision, consequences, alternatives
considered. Dates are when the decision was taken.

## D1. Target Java Edition 26.3 only (2026-10-31)

Context. Java Edition 26.3 (2026-09-15) added arithmetic number providers in
two registries (`context_int_provider`, `context_float_provider`), the
`/compute` command, and the `compute` source of `/data modify`. Before 26.3,
commands could only compute 32-bit integers through scoreboard operations and
float arithmetic was impossible. The existing data pack languages (Debris,
JMC, Bolt, wasmcraft2) predate this.

Decision. The language targets 26.3; a later release is supported only once
the compiler has been moved to it (see the addendum). Earlier versions are
treated as a different instruction set and are not supported. (Amended
2026-11-01: the decision first read "26.3 and later".)

Consequences. Arithmetic has two lowering paths (scoreboard operations and
providers) whose relative cost must be measured. Conditions can lower to
predicates without temporaries. A `float` type exists and lives in NBT.
Integer semantics have to be fixed before lowering can choose freely (D3).
Users on older versions are out of scope.

Alternatives. Support 1.20.3 and later with a scoreboard-only backend and
treat providers as an optimization. Rejected: it doubles the expression
compiler and gives up `float`.

Addendum (2026-11-01): the pack format. `pack.mcmeta` carries
`min_format = max_format = [121, 0]`, the format of the 26.3 release
(design 2.2), so a world on a later release refuses the pack until the
compiler is updated. The compiler moves to a new game version only after
every scenario of `tools/scenarios/` has passed on it, and `max_format` is
raised in that same change; until then the documents say "26.3", not
"26.3 and later", because the pack would not load there. The facts of 2.2
are measured per version, and a new version may change them (D21, item 7).

## D2. Entity references: context, relation and query only; handles deferred (2026-10-31)

Context. mcfunction has no first-class entity values. An entity is reachable
as the executor (`@s`), through `execute on <relation>`, through a selector,
or through a stored UUID or ID, which needs a macro to turn back into a
target. Commands offer no direct way to turn the UUID int array into the
hyphenated string that a target argument needs, so a stored handle resolves
through an ID score and a selector scan.

Decision. Version 1 has three tiers only: the executor (`T`, exactly one,
context only), relations (`T?`), and lazy queries (`T[]`). Handles (`ref T`)
are deferred ([#8](https://github.com/nusu-github/seam/issues/8)).

Consequences. Binding is entering a context (`for`, `if let`). Capturing the
outer executor across a fork compiles to a scoped temporary tag
(revised by D18: captures go through the id score). Per-entity
structured data has no cheap home, which leaves `nbt` fields on entities open.
The multi-tick design (D6) has to re-find its entity through a tag instead of
a handle.

Alternatives. Include `ref T` from the start as an ID score plus
`$execute as @e[scores={id=$(id)},limit=1]`, marked `dyn`. Deferred: the range
of programs that need no handle should be understood first, so that the `dyn`
boundary is drawn in the right place.

## D3. Integer semantics (2026-10-31, accepted by default)

Context. Scoreboard operations are 32-bit two's complement: `/=` and `%=` are
floor-based, `*=` wraps. Providers offer both `div` (toward zero) and
`floor_div`, and cancel the calculation when an int result does not fit in 32
bits. If the compiler may choose either lowering, the language must define one
meaning.

Decision. `int` is i32. Division and modulo are floor-based. Overflow and
division by zero are contract violations: debug builds detect them (overflow
through `/compute` failure), release builds leave the result unspecified.
`wrapping_add`, `wrapping_mul` and friends give two's-complement wrap and
lower to scoreboard operations.

Consequences. Both lowerings agree on every program without a contract
violation. Floor semantics match the cheap scoreboard path and give a
non-negative modulus for positive divisors, which is what game logic usually
wants.

Alternatives. Truncating division as in C and Rust; wrapping overflow as the
defined meaning. Rejected for the reasons above; both remain available as
library operations.

## D4. Calling convention inferred from the call graph (2026-10-31, accepted by default)

Context. mcfunction functions have no parameters. Arguments go through fixed
registers (cheapest, not reentrant), an NBT-list stack (reentrant, a few
commands per call), or macro parameters (literals in the callee, re-parsed on
a cache miss). Since the 1.20.3 execution rework, recursion no longer consumes
the Java stack, so recursion itself is safe.

Decision. The compiler chooses per function: registers outside recursive
cycles, the NBT stack inside a strongly connected component of the call graph,
macro parameters only where `dyn` requires literals. Recursion through `dyn`
calls is forbidden.

Consequences. Recursion is allowed. Function values cannot close a cycle,
which keeps the call graph complete. Loop-invariant arguments can be hoisted
out of forks.

Alternatives. Forbid recursion entirely; always use the stack. Rejected: the
first is unnecessary after 1.20.3, the second pays the stack cost everywhere.

## D5. Context requirement rows are explicit on every named function (2026-10-31)

Context. Context requirements (`this`, `at`, `in`) could be inferred by
dataflow and demanded only at module boundaries, or written on every named
function.

Decision. Explicit on every named function. Inside an `entity` block
`this: Self` is implicit; `tick` and `load` have the fixed empty row; blocks
and closures are inferred.

Consequences. In practice the only slot written by hand is `at` or `at this`.
Errors are local: a missing `at` is reported at the call, not traced from
`tick` through three functions to a `~`. Signatures document the seam, which
is the thesis.

Alternatives. Inference with boundary annotations and a tool that prints the
inferred rows. Rejected: rows have three slots and are cheap to write; the
loss of error locality is not worth the saved keystrokes.

## D6. Flat async in version 1 (2026-10-31)

Context. Multi-tick sequences (boss phases, cutscenes) are hand-written state
machines over `schedule` and storage today. `schedule` runs the function
without context, so a coroutine must re-establish its own entity on wake-up.
Without handles (D2) the only way to do that is a tag plus a scan, with the
frame kept in per-entity scores.

Decision. `async fn` with `await ticks(n)` and `await until(cond)` is in
version 1, in the flat form: async calls are inlined into the caller's
automaton, async recursion is forbidden, `await` is allowed only where `this`
is the coroutine's owner, only `score` locals survive an await, sync code
starts a coroutine with `start`, one instance per entity per coroutine, death
cancels silently, contracts are `requires` at start and `invariant` at each
resume with no `ensures` or `old()`.

Consequences. The IR represents locals with a location from the start,
because an async frame lives in per-entity objectives. The row after an await
resets to `{ this: T, at: this }`, which the type checker enforces. The
compiler owns a small runtime (`#now`, objectives). Wake-ups are
`schedule`-driven: timed waits use `append`, polling uses `1t replace`, both
guarded by `wake <= #now`. (Revised by D13: the clock is the game
time; D16 renames it `#$now`.)

Alternatives. Defer async and keep the IR's location-aware locals as a hook;
per-tick polling instead of `schedule`; coroutine frames in storage lists.
Rejected: deferring risks an IR rewrite, polling costs every tick, storage
frames need a dynamic index to find the entity's frame.

## D7. Surface syntax (2026-10-31)

Context. The initial design document used sketch spellings. The surface syntax
was settled with three criteria, applied in this order: does it look like
vanilla Minecraft, is it a programming-language convention, is it natural
English.

Decision. The syntax in [syntax.md](syntax.md). In particular: `requires`,
`ensures`, `invariant` and `old()` rather than C++26's `pre` and `post`;
`entity Name : parent` with vanilla types written as resource locations; the
row written with the `execute` words `as`, `at`, `at this` and `in`;
`async`, `await <time>`, `await until`, `start` and `cancel`; `const` rather
than `comptime`; `dyn` as in Rust; `//` comments.

Judgement calls where the criteria disagreed:

- Statements end at line breaks and `;` is optional, as in Go and Swift and
  as one command per line in mcfunction, rather than a mandatory `;`.
- Selector arguments use comparisons (`distance <= 10`,
  `5 <= distance <= 10`) instead of vanilla ranges (`distance=..10`): ranges
  are closed intervals and `..` would read as half-open next to `for i in
  0..10`. Vanilla `key = value` is passed through for everything else, and
  class and field names may be written directly.
- `cost <= n` and `assume expr` are clauses beside `requires` and `ensures`,
  not attributes: `@` is the selector sigil, and `[[ ]]` or `#[ ]` are
  nobody's English.
- A raw command is a backtick line that the compiler does not read
  (revised by D8: vanilla commands are statements, backticks are unchecked).
- `Query<T>` instead of `T[]`, which every programmer reads as an array.
- `start` instead of `spawn`, which means "an entity appears" in Minecraft.

Consequences. The lexer and the AST follow syntax.md; the parser is the next
piece of work. The words `on`, `event`, `break`, `continue`, `match`,
`import`, `pub`, `self`, `struct`, `enum`, `type`, `item` and `yield` are
reserved for later versions. (`continue` and `break` were adopted in D17
and D18.)

Alternatives. C++26 spellings throughout (`pre`, `post`, mandatory `;`),
attributes for cost, vanilla range syntax inside selectors. Rejected for the
reasons above.

## D8. Vanilla commands are statements; backticks are inline assembly (2026-10-31)

Status (2026-11-01): the decision stands; the argument parsers that its
consequences describe are not written yet. The compiler checks the first
word and scans the text for what needs a context (design 3.11); the parse
against the tree is [#13](https://github.com/nusu-github/seam/issues/13),
whose first phase is in v0.2.0. (Since revised: D23 reads the `execute`
prefix, and D24 parses command arguments against the embedded tree.)

Context. Under D7 as first written, every vanilla command had to be put
between backticks and was invisible to the compiler. Most lines of a data
pack are vanilla commands, so the compiler would have checked almost nothing
of the code that matters, and the most vanilla-looking part of a program
would have been the one wrapped in foreign punctuation.

Decision. A statement whose first token is a vanilla command name is a
vanilla command, parsed against the 26.3 command tree: syntax is checked, a
row requirement is inferred from the arguments, objective, tag and function
arguments are resolved against the program, `${NAME}` splices a constant
and `dyn ${x}` a run-time value. The second token decides between a command
and a language statement (`kill @s` versus `kill(this)`, `time set day`
versus `time = 5`). Backticks keep their meaning as inline assembly: one
line between single backticks, several between triple backticks, handed to
the game unread.

Consequences. The compiler embeds the 26.3 command tree and needs an
argument parser per argument kind; the first version covers selectors,
coordinates, resource locations, numbers, strings, balanced JSON and NBT,
and greedy messages, and tells the user to use an unchecked command for the
rest. `execute` is accepted but its modifiers are not modelled yet. The
lexer still tokenizes a command line, but the parser takes the line's
source text instead, so a command may not contain `/*` or a backtick.
`return run` and `return fail` are shadowed by the language's `return`.

Alternatives. Backticks only (rejected: the compiler checks nothing on most
lines). A built-in function per vanilla command, as Sandstone does
(rejected: it duplicates the command tree by hand and loses the vanilla
look).

## D9. Corrections from an external review (2026-10-31)

Context. A review of the three documents, made from the documents alone,
found inconsistencies and two lowering bugs. The findings that were correct
are recorded here with their resolution. The review's proposals for new
features (`summon` with field defaults, `result of` and `success of`,
`if let ... at`, `result` in `ensures`, `anchored` blocks) were open
questions 10 and 11 of design.md until D10 adopted them.

Decisions.

- `this` always names the current executor. Inside `for b in q` and
  `if let b = r`, `b` is another name for `this`; the enclosing executor is
  reachable only through a name bound before the fork with `let me = this`,
  and using that name inside the fork is the scoped-tag capture of design
  3.3 (the id-score capture since D18), paid where the `let` stands. `at this` therefore always means the
  innermost executor. The alternative, a lexical `this` that keeps naming
  the method receiver with an implicit capture, was rejected: the `this`
  slot of a row would then mean something other than the executor, and the
  capture cost would be hidden.
- `if let ... else` lowers through a flag score set by the `then` body, not
  through a second evaluation of the selector: relations have no `unless`
  form, and a `then` branch that kills the entity would otherwise trigger
  `else` as well.
- A coroutine that enters polling sets `wake` to the next tick instead of
  0, so that another scan in the same tick cannot resume it twice.
- A vanilla command ends at `;` or an unmatched `}` only outside `{ }` and
  `[ ]`, so SNBT arrays such as `[I; 1, 2]` survive. `(`, `.` and `[` after
  a command name make it a language statement only when written directly
  after the name, so `say [a]` stays a command and `kill(this)` a call.
- `return` is an error inside `for b in q`; inside `while` and an integer
  `for` it propagates through a flag. The `ensures` wrapper preserves a
  return value with `execute store result` and `return run`.
- `float` is 32-bit, as the game's float providers and `TAG_Float`; to be
  verified in-game.
- The built-ins gain the float functions of the providers and the
  conversions `float()` and `int()`.
- The design document's list of context-providing constructs follows the
  syntax: `for`, `if let`, `at this`, `positioned`, `in`. There are no `as`
  or `on` blocks.

## D10. The name is Seam; constructors, command results, `if let ... at`, `result`, `anchored` (2026-10-31)

Context. The working name MCFunctionPP was a placeholder, and the feature
proposals of the external review (D9) were waiting for a decision.

Decision. The language is Seam, after its thesis: the seam between the
world side and the computation side is explicit in the source. Source files
use `.seam`; the crates are `seam` and `seam-cli`, the binary is `seam`, and
the compiler's objective and tag prefix are `seam` (scoped to the pack
since D18: `<ns>.seam`, `<ns>.<Class>`). The repository folder
keeps its old name until the user renames it. The proposals are adopted:

- `score hp: int = 500` gives a field a default; a field without one is 0
  or `false`. `summon Boss { ... }` is the constructor, lowered to
  `execute summon <type> run function <new>`, which adds the class tag,
  sets every field to its default, and runs the block as the new entity
  with row `{ this: Boss, at: this }`; the statement requires `at`.
  `summon` followed by the name of a class declared in the file is the
  constructor; any other `summon` is the vanilla command, so a class named
  after a vanilla entity type shadows that type's summon. `new Boss` was
  considered and rejected: `summon` is the vanilla word.
- `score y = result of <command>` and `success of <command>` take a
  command's result or success into a score. They are allowed only as the
  right side of an assignment or of a `score` declaration, the command runs
  to the end of the line as in syntax 6.1, and they lower to
  `execute store result score` and `execute store success score`.
- `if let b = r at b { }` takes the bound entity's position, as `for` does.
- `result` names the return value inside `ensures`.
- `anchored eyes { }` and `anchored feet { }` are context blocks that change
  only the anchor of `^` coordinates; the row is unchanged.

Consequences. The parser pre-scans the file for entity declarations to tell
the constructor from the vanilla command. Invariants hold from birth for
summoned entities; entities tagged by hand stay outside the guarantees.

## D11. Facts from a second external review (2026-10-31)

Context. A second review checked the documents against the game's own
sources for 26.3 and 1.20.3. Most of its findings concerned the version of
the documents before D9 (the `if let ... else` lowering, the polling `wake`,
the `ensures` wrapper's return value, the register names); those were
already resolved. The rest is adopted here.

Decisions.

- A float expression reads a score through `from_int`; `score` and
  `binomial` are int-only providers. A `score` leaf whose score is unset
  yields its `fallback`, so the provider lowering cannot observe an unset
  read the way the scoreboard lowering does; a debug build points every
  `fallback` at a provider that cancels.
- Predicates use `"type"` for their kind, and a malformed registry file
  keeps the whole pack from loading, so every emitted JSON file is treated
  as fatal on error.
- A function that executes no `return` has no result. The checker now
  rejects a function with a return type unless every path ends in
  `return`, and report functions of `requires` end in `return fail`.
- `execute as @e run return` ends the whole function at the first entity,
  which is one more reason for the rule that `return` cannot appear in a
  fork body.
- Score holder names have no practical length limit; the mangling of open
  question 6.2 no longer has to fit 40 characters. `/reload` reloads the
  provider registries.
- The NBT stack of a recursive function is popped on every exit path,
  because `data modify` re-scans the storage on each write.

Alternatives. None of these were choices; they are the game's behaviour.

## D12. Debug builds: contract wrappers (2026-10-31)

Context. Design 3.7 describes the checks of a debug build; the lowering had
to fix their order, their naming, what abandons a call and what only
reports, and what async functions and constructors get.

Decisions.

- A function with contracts becomes a wrapper around `<function>.body`; a
  function with entry checks only keeps its body in place. The order is
  `requires`, invariants, `assume`, `old()` snapshots, body, `ensures`,
  invariants.
- `requires` and the entry invariants abandon the call with
  `return run function <report>`; `ensures`, the exit invariants and
  `assume` only report. Every report function ends with `return fail`.
- Report functions are `_dbg/<function>.<clause>` and
  `_dbg/<class>.invariant`, with `.<n>` when a function has several clauses
  of one kind; the invariant report is shared by the methods of the class.
  A report prints `[seam] <function>: <clause> failed: <name> = <value>, ...`
  to every player with `tellraw @a`, recomputing calls such as `count(...)`.
- A clause is refuted directly, `a || b` as `unless a unless b`, rather
  than stored and tested, so that the common checks stay one command.
- Async methods: `requires`, invariants and `assume` at the start, where a
  violation abandons the start (D18: a violated `assume` only reports);
  the invariants at every resume, reported
  only. No check at the end of a coroutine, none in constructors.
- Known limitation: a method that removes `this` trips its exit invariant.

Alternatives. Checking invariants before preconditions: a precondition
names the arguments, which are the caller's mistake, so it comes first.
Abandoning a resume on a violated invariant: the coroutine would stay
scheduled for nothing. A failure counter in a score: not yet; the messages
are the deliverable.

## D13. Coroutine clocks come from the game time (2026-10-31)

Context. In the first manual test a boss whose `phase2` was waiting did not
die at hp 0. Two causes, both in the `#now` clock that `tick` counted:

- `/reload` and reopening the world run `load`, which reset `#now` to 0
  while every waiting entity kept its `wake`, so `wake <= #now` never held
  again.
- A wait started from the tick function, as a player's `pulse` does, read
  `#now` after `tick` had counted the current tick, while its `schedule`
  fired right after the game time advanced, when `#now` was one behind: the
  guard failed by one tick, once, and the instance slept for good. The
  dedicated server hid it, because console commands run before the tick
  function; a tick-function pulse reproduced it.

Decisions.

- The clock is the game time at both ends: an instance stamps its `wake`
  with `time query gametime` plus the delay, and the scheduled wake and
  poll functions read the game time into `#now` right before they compare.
  The `schedule` queue runs on that clock and it persists with the world,
  so the phase of the tick and reloads no longer matter. `tick` and `load`
  no longer touch `#now`.
- A global without an initializer is set to 0 only when it is unset, so
  that its state survives a reload; a global with an initializer is set on
  every load, which is what writing the initializer means.

Alternatives. Reading the game time into `#now` on load and every tick:
survives reloads, still one behind for a wait started from the tick
function. A margin, `wake = #now + N - 1`: wakes a wait started elsewhere a
tick early. Resetting every global on load: a kill counter would be lost at
every `/reload`.

## D14. Providers and predicates by the measured weights (2026-10-31)

Context. The benchmark (`bench/results.md`) priced an inline `compute` at
about 1.6 scoreboard operations whatever the size of its provider, a
registry id at 2.4, and an inline `int_value_check` at 2.3 against 4.5 for
the same condition through temporaries.

Decisions.

- An integer expression whose scoreboard lowering would take two or more
  commands is emitted as one `execute store result score <target> run
  compute default integer <provider>`; one command stays a scoreboard
  command. The lowering tries the scoreboard form first and counts.
- A comparison with arithmetic on either side is one inline
  `int_value_check`: the left side is the `value`, the right side the bound
  of the `test` (`min` for `>=`, `max` for `<=`, the value itself for `==`
  and `!=`, with `+ 1` or `- 1` for the strict forms). A bare comparison of
  two scores stays `execute if score`.
- Providers are inline SNBT, never registry files.
- Only pure integer arithmetic qualifies: constants, scores of registers,
  globals, fields of the executor (`target: "this"`), `old()` snapshots and
  `result`; `+ - * / %` as `add`, `sub`, `mul`, `floor_div`, `floor_mod`;
  unary minus; `min`, `max`, `abs`. Fields of other entities, calls and
  command results keep the scoreboard lowering.
- A debug build gives every score leaf `fallback: {div 1 by 0}`, so that an
  unset score fails the command (3.7). Superseded by D17: inside a
  predicate a failing leaf turns the predicate false silently, so unset
  scores are caught at method entry instead and the leaves carry no
  `fallback`.
- Division by zero and overflow are contract violations; a failed `compute`
  stores 0 where a scoreboard operation would wrap or leave the target
  unchanged. Neither result is promised.

Alternatives. A threshold of three commands, to keep the common two-command
clamp readable: the benchmark says two already pays. Registry files per
expression: slower and noisier. A separate pass choosing per function: the
decision is local to each expression, so the count at the expression is
enough.

## D15. Recursion: the caller saves itself on the NBT stack (2026-10-31)

Context. D4 chose fixed registers per function and an NBT stack for
functions inside a cycle of the call graph; the lowering had to decide who
saves what, and when.

Decisions.

- The caller saves, around every call that stays inside one strongly
  connected component: push a frame, store the parameters, the locals in
  scope and the temporaries used so far (except the register that receives
  the result), call, restore, pop. Calls out of the component and into
  functions outside any cycle stay plain.
- A function that uses the block-return flag clears it after such a call,
  because the callee is the same function and may have raised it.
- The storage is `<namespace>:seam`, path `stack`, one compound per frame,
  keyed by the register names (D18 moves it to `<ns>:seam/stack`, list
  `frames`).

Alternatives. The callee saving its own registers on entry: every exit
path would have to pop, and a `return` inside a block has several. Saving
only the registers live across the call: a liveness pass for a saving of a
few commands per recursive call; later, if recursion turns out common.

## D16. The remaining values: storage, floats, strings, `dyn`, global coroutines, names (2026-10-31)

Status: decided on 2026-10-31 together with D17 and D18, which revise
points 1, 3, 4 and 6 (the storage ids, strings, the names).

Context. What is left after the first in-game runs: `nbt` and `float`
values, strings, `dyn`, global coroutines, and the name collisions of 6.2.
Three facts drive the design: mobs cannot carry custom NBT and players'
NBT is read-only, so a field in NBT must live in storage; an entity NBT
write costs sixteen scoreboard operations against one for storage; and a
macro call costs six with a cached argument set, eighteen without.

Decisions.

1. `nbt` values live in the storage `<namespace>:seam`: globals at
   `g.<name>`, locals at `f.<function>.<name>`, entity fields at
   `e.<id>.<name>`, keyed by an id score (`seam.id`) that the entity gets
   from the counter `#$id` the first time it needs one. A statement on an
   entity field is one macro function, called `with storage` after the
   ids it needs are stored into its compound. The use site needs no
   `dyn`: the declaration on the entity is the visible choice, and
   `seam cost` charges the macro.
2. `float` arithmetic is float providers: one `data modify ... set compute
   default float` per assignment, `storage` and `from_int` leaves,
   `float_value_check` comparisons, `from_int` and `from_float`
   conversions, a scale into a score for fixed-point.
3. Strings: literal assignment, copy, `len`, equality with a literal and
   display are plain commands; concatenation and splicing are `dyn`.
4. `dyn` lowers a statement to a macro function with its own argument
   compound `$args.<function>.m<n>`, called `with storage`. The first
   version has the splice `dyn ${x}` in commands and `dyn a + b` on
   strings. (D18 drops string concatenation, here and in item 3, from
   the first version: [#10](https://github.com/nusu-github/seam/issues/10).)
5. A global coroutine is a singleton in registers, without forks.
6. Compiler-owned names carry a `$` segment: `#$now`, `#<function>.$t<n>`,
   `#<function>.$ret`, `$args`, `$stack`. The objective and field name
   `seam` are reserved.

Alternatives. `dyn` at every use of an entity `nbt` field: honest about the
cost but noisy, and the declaration already says `nbt`. Forbidding entity
`nbt` fields (6.7): leaves floats on entities with no home. The UUID as the
key through `with entity @s` (the first draft): the game serializes the
whole entity for `with entity`, a player's inventory included, one
statement cannot name two entities, and the key reads as an int array;
the id costs one guard command and a counter, and serves handles (6.8)
later, so the third review's objection stands. Entity NBT for markers: a write
costs as much as a macro miss, and only markers have the compound. A
loaded "current record" slot per method to amortize the macro: a real
saving when a method touches several fields, but it needs a save around
nested calls; later, as an optimization. A different objective for
temporaries instead of the `$` segment: holder-based mangling covers
registers, storage paths and functions alike.

## D17. Third review: corrections, and two proposals (2026-10-31)

Context. A third external review read the three documents with D16. Its
findings on the lowering were right on three points and are applied; its
editorial findings are applied; two of its ergonomic proposals are adopted
as proposals, pending the decision.

Applied.

- The debug `fallback` of D14 was wrong inside predicates: a failing leaf
  turns the predicate false without a trace, so an `ensures` with an unset
  score reported the wrong clause and a branch on one skipped silently.
  Debug builds now check on entry to every method that each score field
  of the class chain is set (`_dbg/<class>.unset` reports), and the leaves
  carry no `fallback`.
- An invariant check after the body is guarded by `if score @s f = @s f`
  for the fields it reads. On the server, a mob killed inside a method
  keeps its scores through its death animation, so `kill` is checked
  normally; a marker is discarded at once and its scores vanish while
  `@s` still resolves, which the guard covers.
- The `old()` snapshot registers of a debug wrapper are saved and restored
  around recursive calls like every other register (D15).
- D16 keys entity records by an id score instead of the UUID (see D16).
- The locals of an `await f()` inlined callee are namespaced under the
  caller (3.8); `Zombie` in the design examples is `minecraft:zombie`; the
  grammar's `summon`, `old`, `swap` and keyword selector keys are fixed;
  the name is recorded as settled.

Decided (2026-10-31, with D18).

- `${name}` in a vanilla command splices the place of a `score` or `nbt`
  variable, and `${expr}` evaluates into a temporary first (3.11), so that
  a computed value reaches the world without a macro.
- `continue` in loops and forks (3.5).

Alternatives. A `store` statement for the reverse direction: `${}` already
marks a splice, and the command tree will say where a place may land.

## D18. Fourth review: the chain accounting, watched arithmetic, dimensions, defaults; proposals (2026-10-31)

Context. A fourth external review read the three documents. Its findings
were checked against the checker and the lowering and, where they concern
the game, on the 26.3 server (`tools/scenarios/chain-limit.txt`,
`chain-limit-2.txt`, `overflow.txt`).

Applied.

- `chain` counts what the game counts (3.9, 2.2): one per `execute`
  modifier of a line, once however many contexts the line forks into and
  whether or not a condition holds; one per context for the command after
  `run`; one plus the callee for a `function` call; one for the call that
  starts the chain. Conditions were counted free before; they cost one
  each. `cost <= n` is also an error over a vanilla command that calls a
  `function` or forks through `execute`, whose cost the compiler cannot
  know.
- Debug builds watch every arithmetic operation (3.4): the operation runs
  in one `compute` under `execute store success score #<function>.ok seam`,
  a failure runs `_dbg/<function>.arith` and the result stored is 0. A
  comparison with arithmetic evaluates its sides first, because a leaf
  that fails inside a predicate reads as false. Single scoreboard
  operations wrapped silently before, and a division by zero inside a
  predicate skipped the branch.
- `assume count(q) <= k` is rechecked right before every fork over `q`
  (3.7): a body that summons breaks a count taken at entry.
- A debug build checks the class invariants right after a constructor,
  reporting only (3.3); "invariants hold from birth" was unchecked.
- `execute at` moves the dimension too: `for b in q at b` and `at this`
  forget a known `in` (3.2); the rows had kept it. The transition table of
  3.2 records every rule.
- The commands that act on the executor or at its position when their
  target or position is left out (`kill`, `tp <destination>`,
  `summon <type>`, ...) are inferred to need `this` or `at` (3.11).
- `result of function ...` zeroes its target first (3.11): a function
  without a result leaves `execute store` untouched.
- A `return` in the `else` of an `if let` now leaves the function; the
  lowering did not propagate the flag.
- The relation types in 3.3 and syntax 7, 8 and 9 are `Entity?` (and
  `Query<Entity>` for `passengers`), as the checker has them; a filtered
  `@s[...]` is `T?`. The grammar's `coord` takes a sign, `NL` includes the
  position before `}`, `dyn` applies to a whole expression (parser
  included), the `await f()` call is listed as designed and not parsed,
  and the constructor adds every ancestor's tag. The worked example
  explains that `for p in @a at p { pulse() }` hits a boss once per nearby
  player, and section 7 says which output ran in-game.
- Measured on the server, against the D16 proposal: `$` is accepted in
  score holder names and NBT path keys, not in objective names or tags.
- D12's "a violated `assume` abandons the start" was wrong: it reports, as
  the table in 3.7 now says.

Not applied, with the reason.

- "Each resume is a new command chain" (3.8) was true per instance and
  misleading for the wake as a whole; 3.8 now says that a wake's chain is
  the dispatcher plus every instance's segment. The per-instance `cost`
  stays, with the bound through `assume count`.
- The `f(1, f(2, 3))` clobbering: the lowering already evaluates every
  argument into a temporary when any argument contains a call; 3.5 says so
  now.
- The "rescan on every storage write" (3.5) stands: `data modify` copies
  the compound of the storage id and compares it to the result, so the
  cost grows with that compound; the storage layout of D16 is revised
  below to keep temporaries and entity records apart.
- Row merging after an `await` in one branch: the checker already meets
  the branches' rows; 3.8 says so now.

Decided on 2026-10-31, together with D16 and D17 as revised here.

- Names scoped to the pack (3.10): objectives `<ns>.seam`, `<ns>.id`,
  `<ns>.co.<function>.*`, class tags `<ns>.<Class>`, `$` segments in
  compiler-owned holders. Field objectives stay the user's bare names.
- Captures through the id score instead of scoped tags (3.3): recursion
  safe, no cleanup, one scan of the class per use.
- Storage ids (revising D16): `<ns>:seam` for globals and locals,
  `<ns>:seam/args` for macro arguments, `<ns>:seam/stack` for recursion
  frames, and one id per entity record, `<ns>:seam/e/<id>`, so that a
  write to a record copies that record only and a growing population does
  not slow every temporary.
- Strings (revising D16): concatenation is dropped from the first
  version ([#10](https://github.com/nusu-github/seam/issues/10)). A macro inserts a value verbatim, so a `"` or `\` in a value
  breaks the `set value "$(a)$(b)"` line, and a broken macro line aborts
  the whole function call. `dyn ${s}` keeps that contract, stated: the
  value lands verbatim, and the author keeps it valid where it lands.
- `attach T { ... }` (3.3): the executor becomes a `T` when its vanilla
  type matches and it is not one yet (`execute if entity @s[type=...]
  unless entity @s[tag=<ns>.T]`): the class and ancestor tags, the
  defaults of the unset fields, an id, then the block as the new `T`;
  idempotent, so a `tick` can attach every player. `detach T` removes the
  tag. The way to give players and spawned mobs a class.
- A relation filtered by a class, `this.attacker[Player]` (3.3): one
  `if entity @s[...]` after the `on`; today the narrowing takes a second
  `if let` on `@s[Player]`.
- The ABI of `float` and `string` across calls (3.5): storage at static
  paths, saved in recursion frames like registers; entities never cross.
- Coroutines and unloading (3.8): late resumption, no catch-up for a lone
  instance, a build id in storage that cancels every instance when the
  program changed.
- `return` inside the bound body of an `if let` (one executor, like the
  `else`), `break` in range and `while` loops, next to the `continue` of
  D17; `return` and `break` in query forks stay out, since no iteration
  can stop the others without a guard per iteration.
- A `${me}` splice of a captured or bound entity as a command target
  (D17's splices): the selector of the capture.

Alternatives. Counting conditions as free, as before: the server says
otherwise. Keeping overflow unwatched in debug builds for speed: a debug
build exists to find exactly this. A per-depth capture tag instead of the
id: still a cleanup on every exit path. One `seam` objective shared by
every pack: two packs with a global `kills` would share it.

## D19. Optimization before the heavier phase: measure, fuse macros, a region IR (2026-10-31)

Status: proposed on 2026-10-31. Nothing in the code depends on it yet; it
is the plan for the work after version 1, to be decided item by item as
each lands. Each item is tracked as a GitHub issue, which holds its full
description and its progress; this entry keeps the reasoning.

Context. Version 1 is nearly complete, and the next phase (user
interfaces, motion with real arithmetic, entities built from several
parts) raises the load per tick by an order of magnitude. The aim is that
the fastest pack never needs hand-written mcfunction, so the compiler
needs room to optimize before that phase, not after. An external review
proposed five mechanisms from the compiler literature: SSA with def-use
chains for expression fusion across statements, an e-graph driven by the
measured weights for the choice between scoreboard operations, providers
and predicates, interval analysis (SSI) to drop the watched arithmetic of
debug builds where a contract proves it safe, a block-argument or CPS
intermediate form that unifies block splitting with the async
continuations, and MemorySSA-style dependency tracking to fuse adjacent
entity `nbt` statements into one macro. Measured against the lowering as
it stands (one pass from the checked AST to the command graph, choices
made per expression by D14, block cutting in `lower/stmt` by flags and in
`lower/coroutine` by continuations), the proposals reduce to a smaller
set, in a different order.

Proposed, in the order of cost.

1. Measure first: the provider cost against its node count, the macro
   cost against its body and its argument sets, a record write against
   the record's size. The results replace the constants of 6.1 with
   functions of the shape and decide how far items 2 and 4 may go
   ([#1](https://github.com/nusu-github/seam/issues/1); the provider
   part alone, which the rule of D14 depends on, is
   [#15](https://github.com/nusu-github/seam/issues/15)).
2. Macro fusion: adjacent `nbt` statements of one block that need the
   same argument compound become one macro function `<function>.m<n>`;
   the compound is block-invariant, so no dependency analysis is needed
   ([#2](https://github.com/nusu-github/seam/issues/2)).
3. A region IR between the checker and the command graph, structured,
   with the exits of each region named, so that inlining into an
   `execute` chain, cutting into a function and cutting at an `await`
   become one decision; block arguments and CPS are not adopted, since
   the target has calls and `return run` only
   ([#3](https://github.com/nusu-github/seam/issues/3)).
4. Forward substitution and liveness in release builds, as passes over
   the region tree, without SSA: a def-use count inside a region, and a
   backward pass that replaces the saving rule of D15 and the name scan
   of 3.8 ([#4](https://github.com/nusu-github/seam/issues/4)).
5. Deferred: interval facts to drop the watched arithmetic of debug
   builds where local facts prove an operation safe; no full SSI
   ([#5](https://github.com/nusu-github/seam/issues/5)).
6. Not adopted: an e-graph for the lowering choice. With the weights as
   measured, the choice per expression is binary (one scoreboard command,
   or one `compute`) and the review's example is mistaken: `x * 2` as
   `*= #$c2` and as `+= x` both cost one operation, since the constant is
   set at load. Only if item 1 shows the provider cost growing with the
   tree does "materialize a shared subexpression or not" become a real
   choice, and then a dynamic program over the expression tree with the
   measured cost function decides it; expressions are too small for
   rewrite interactions to matter.

The programs of the next phase themselves are
[#6](https://github.com/nusu-github/seam/issues/6).

Consequences. Optimizations are release-only and reported: the thesis
that the generated commands read like the source (3.4) holds for debug
builds unchanged, and in release builds `seam cost` prints what was fused
and what it saved, so that a reader can still account for every command.
Section 4 of the design gains the region IR as a step between the
lowering and the selection when item 3 lands; D15's saving rule and the
name scan of 3.8 are revised when item 4 does. The order is the order of
cost: a day for the measurements, days for the macro grouping inside the
current lowering if the IR is not ready, weeks for the IR.

Alternatives. SSA throughout, as proposed: phi nodes on a target without
jumps lower to the same copies the flags make today, and the two uses
that need it (substitution, liveness) need less. An e-graph (`egg`) now:
cheap to add, but it would decide what D14 already decides, and its
choices are hard to explain in `seam cost`. SSI with full interval
propagation: the loops need widening and every vanilla command breaks the
facts; the local version catches the common cases. Fusing macros across
blocks by loading a "current record" per method (the D16 alternative):
needs a save around nested calls; the block-level grouping needs none.
Doing none of this until the heavier programs exist: the lowering would
then be rewritten under features that depend on its current shape, and
the golden tests are complete now.

## D20. Fifth review: the proposals for the phase after version 1, filed as issues (2026-10-31)

Status: recorded on 2026-10-31. Nothing is decided here: each proposal is
an issue, to be decided when it is taken up, as the items of D19 are.

Context. A fifth external review proposed what the language should offer
so that no data pack author needs another tool: expression without
macros, the world-side features of a game engine, refinements of the
checker, and tooling. The proposals were checked against the three
documents, the fifteen open issues and the compiler at `92293c7`.

Already tracked, not filed again. Events through advancement triggers
([#7](https://github.com/nusu-github/seam/issues/7)), handles ([#8](https://github.com/nusu-github/seam/issues/8)), several files and `import` ([#9](https://github.com/nusu-github/seam/issues/9)),
string concatenation ([#10](https://github.com/nusu-github/seam/issues/10)), lists with dynamic indices and function
values ([#11](https://github.com/nusu-github/seam/issues/11)), `test` blocks and a `seam test` command ([#12](https://github.com/nusu-github/seam/issues/12)),
parsing command arguments ([#13](https://github.com/nusu-github/seam/issues/13)), and the multi-part programs
themselves ([#6](https://github.com/nusu-github/seam/issues/6)).

Filed as issues.

- Expression without macros: text component interpolation ([#16](https://github.com/nusu-github/seam/issues/16)),
  `enum` and `match` ([#17](https://github.com/nusu-github/seam/issues/17)), compile-time loops and the folding of
  float built-ins ([#18](https://github.com/nusu-github/seam/issues/18)), fixed-length `score` arrays indexed by a
  dispatch tree ([#23](https://github.com/nusu-github/seam/issues/23)).
- World side: a `raycast` statement with a static cost bound ([#19](https://github.com/nusu-github/seam/issues/19)),
  `vec3` and `rot` ([#24](https://github.com/nusu-github/seam/issues/24)), `item` declarations over data components
  ([#25](https://github.com/nusu-github/seam/issues/25)), owned parts ([#26](https://github.com/nusu-github/seam/issues/26)), a sweep of the records of
  entities that no longer exist ([#22](https://github.com/nusu-github/seam/issues/22)), a standard library
  ([#27](https://github.com/nusu-github/seam/issues/27)).
- Checker: a warning when `tp` moves the executor under `at: this`
  ([#20](https://github.com/nusu-github/seam/issues/20)); keeping the dimension across `at b` for a query bounded by
  `distance` ([#21](https://github.com/nusu-github/seam/issues/21)).
- Tools: an in-game inspector for debug builds ([#28](https://github.com/nusu-github/seam/issues/28)), a language
  server ([#29](https://github.com/nusu-github/seam/issues/29)), the migration path from an existing data pack
  ([#30](https://github.com/nusu-github/seam/issues/30)).

Found while checking, recorded in the issues. `tellraw @a "HP: ${hp}"`
compiles without a diagnostic to `tellraw @a "HP: @s hp"`, because the
splice of 3.11 does not know it is inside quotes ([#16](https://github.com/nusu-github/seam/issues/16)). Syntax 6.1
says a vanilla command may not contain `//`, and the compiler accepts a
`tellraw` with `https://` inside its JSON ([#30](https://github.com/nusu-github/seam/issues/30)). A `#` comment
line of an old function is a lexer error ([#30](https://github.com/nusu-github/seam/issues/30)). Syntax 3 still
said that `nbt` fields were not lowered; they are (the `mages` probe of
design 7), and the note is removed. Design 6 gains entries 11 to 19 and
design 7 the facts the new issues need from the server.

Alternatives. Deciding the proposals in this entry: each needs its own
measurement or design, as the items of D19 did, so they go the same way,
one issue each, and this entry keeps the map.

## D21. Sixth review: the difficulties the thesis forces, with a stance each (2026-10-31)

Status: recorded on 2026-10-31. The four alternatives are filed as issues
and are decided when they are taken up, as the items of D19 and D20 are.
The three "keep" positions are recorded with their reason and can be
reopened.

Context. A sixth review asked a different question from the fifth: which
difficulties does the thesis itself force the language to carry, and for
each one, does the constraint stay as a strength or does the language owe
an alternative. Two answers were given on 2026-10-31. The first named six
points, all tracked already: entity as context (D2, [#8](https://github.com/nusu-github/seam/issues/8)), record GC
([#22](https://github.com/nusu-github/seam/issues/22)), closed-world checking against an open world (3.11, [#20](https://github.com/nusu-github/seam/issues/20)), cost
contracts that leak the lowering (`assume` propagation), the cleanup and
unloading of flat async (D18, [#26](https://github.com/nusu-github/seam/issues/26)), and single inheritance against ECS
(`attach` and `detach`, D18). The second added seven. Each is stated here
with the stance taken.

1. Schema evolution of the persistent world. Alternative needed. The world
is a long-lived database: entities created by build N survive into build
N+1 carrying their class tags, score fields and `nbt` records. Renaming a
field, changing a default or splitting a class leaves the old state
behind. A renamed field reads as unset on every existing entity, so a
debug build reports `_dbg/<class>.unset` on every method call (3.7), and
since field objectives are the user's bare names (3.10) the rename also
orphans an objective. The build id of 3.8 only cancels coroutines.
Proposal: treat the layout as a versioned schema. A per-class layout hash
is stored in `<ns>:seam $layout` next to `$build`; when `load` finds it
changed, a generated `_rt/migrate` runs. The minimal migration is an
`attach`-like pass over every tagged entity of each class that fills the
unset fields with their defaults, which `attach` already does per entity,
idempotently (3.3). A selector reaches loaded entities only (2.2), so the
pass cannot run once from `load`: it has to repeat, or the per-entity fill
has to run on entry to the class's methods, until every entity made by
the old build has been seen. Renames and removals come from `seam build
--from <old-pack>`, which diffs two layouts, and from a `migrate Boss {
hp = old.hp }` block the author writes. [#32](https://github.com/nusu-github/seam/issues/32).

2. Vanilla entity type conversions break the class filter. Alternative
needed. A class is `type=<vanilla>,tag=<ns>.T` and the type is trusted
because the compiler is the only writer of the tag (3.3). But the game
converts mob types on its own: a zombie to a drowned under water, a
villager to a zombie villager, a skeleton to a stray in powder snow, a
piglin or a hoglin to its zombified form outside the Nether, and others
(the list of convertible types is a fact of 2.2 once the warning exists,
and is to be checked against 26.3). After a conversion `@e[Boss]` no
longer matches the entity even if the tag was carried over; it drops out
of every wake and poll scan of 3.8 and its record becomes a leak of
[#22](https://github.com/nusu-github/seam/issues/22). A conversion makes a new entity, so what crosses it is (verify):
the tags, the team, the UUID, and the scores, which are keyed by the UUID
and go with it if it changes. If the scores do not survive, a
multi-type class only brings back an entity whose fields are all unset,
`<ns>.id` among them, and the migration pass of 1 is what fills them.
This is not the open-world point of 3.11: the author did nothing wrong,
ordinary mechanics did it. Proposal: keep class = type + tag, which is
cheap and honest; let a class name several vanilla types, `entity Boss :
minecraft:zombie | minecraft:drowned`, lowered to an entity type tag
`data/<ns>/tags/entity_type/<class>.json` and `type=#<ns>:<class>` in
selectors, still one selector argument; warn for a class over a
convertible type; recommend tag-only classes, which syntax 3 already
allows, where conversion matters. [#33](https://github.com/nusu-github/seam/issues/33).

3. Cost contracts are local, the server dies globally. Kept: `cost` stays
the chain metric (3.9) and time does not become a contract. A `cost`
clause bounds one function's chain, while the server's tick budget is the
sum over every entry point, and a fork's scan cost, 0.05 per scanned
entity (6.1), is proportional to the loaded population, a property of the
world and not of the program. Alternative for visibility only: a `seam
cost --tick` roll-up that sums every entry point (`tick`, each wake and
poll of 3.8, advancements later) symbolically, with `|loaded entities|`
as an explicit variable, and a sampling profiler in debug builds as an
extension of [#28](https://github.com/nusu-github/seam/issues/28). Not filed; recorded here.

4. Debug and release are two different programs. Alternative needed.
Contracts exist only in debug builds (3.7). `requires` abandons the call
in debug and the body runs in release: a difference in control flow, not
in diagnostics. An arithmetic violation stores 0 in debug; in release it
wraps on the scoreboard path, stores 0 on the provider path and reads as
a false condition on the predicate path (3.4), and which path is taken is
the threshold of D14 (two or more scoreboard commands become one
`compute`), so rewriting `hp - dmg` as `max(hp - dmg, 0)` changes the
release overflow behaviour: unspecified behaviour chosen by a heuristic.
A debug chain is longer than release's, so `cost` is not checked on debug
builds (3.7) and a program can fit one limit and not the other. Proposal:
separate checks from reports. The abandon of `requires` and of the entry
invariants is one command each, `execute unless <clause> run return
fail`, with no `tellraw` and no `_dbg/` function; keep it in release as a
"checked" profile, make that profile the default, and offer `--unchecked`
for the final build. A `requires` violation is then defined in every
build: the call fails and `result of` reads 0. Document in 3.4 that the
release result of an arithmetic violation depends on the lowering chosen.
[#34](https://github.com/nusu-github/seam/issues/34).

5. The object model pulls, the world pushes. Kept: polling stays visible
as it is. Nothing calls a method except `tick`, coroutines and, for
players, advancement triggers ([#7](https://github.com/nusu-github/seam/issues/7)); mob events do not exist, only per-tick
differences, so programs converge on `tick { for e in @e[...] }` scans
whose cost is proportional to the loaded population. Alternative as a
bounded primitive: `on change hp { }`, lowered to a shadow objective
`<ns>.prev.hp` and one comparison, costed as two commands per entity, with
every handler of a class bundled into one fork per class per tick. Not
filed; recorded here as a direction for [#7](https://github.com/nusu-github/seam/issues/7).

6. The boundary to foreign functions has no type. Alternative needed,
small. `function ns:other` passes through with an unknown row and an
unknown cost (3.11); a `cost` clause over it is an error and its row is
not checked. The language's name says the seam is explicit, and the
external call is the widest seam that is not. Proposal: `extern fn
ns:other() at this cost <= 12` declarations, author-asserted like
`assume`, with the cost claim checked against the server by a scenario
that lowers `max_command_sequence_length` until the chain breaks, as the
chain accounting of 2.2 was measured, since no command reads the chain
counter from inside a build; the row claim is used by the checker as
`assume` is; `extern` also covers the objectives and tags of other packs
if that proves useful. [#35](https://github.com/nusu-github/seam/issues/35).

7. Correctness depends on an embedded model of unpublished, unstable game
semantics. Kept: D1, 26.3 only, is the strength; the facts of 2.2 are the
model, and section 7 says which of them ran on the server. Alternative:
promote `tools/scenarios` and `tools/programs` into a conformance suite
keyed by game version, with a table from each fact of 2.2 to the scenario
that verifies it, so that a `--target <version>` can refuse a lowering
whose facts have not passed on that version. Not filed; recorded here.

Refinements of the first answer's six points, recorded under their issues.
(a) For [#22](https://github.com/nusu-github/seam/issues/22), the scoreboard may tell a destroyed entity from an unloaded
one: the game removes an entity's scores when it is removed with a reason
that destroys it, killed or discarded, which 3.7 already relies on, and
is believed to keep them when a chunk unloads (verify, a scenario with a
scored mob in a chunk that unloads and loads again); players are exempt
in both cases. So a sweep could test the `<ns>.id` score of the entity's
UUID holder name instead of a selector, which turns "impossible" into
"needs the UUID string in the record". (b) Death cancels a coroutine
silently (3.8) and `@s` is gone, so no cleanup can run as the owner:
cleanup after death needs an owner-less place, [#26](https://github.com/nusu-github/seam/issues/26) or a global
coroutine, and an "on cancel" block alone is not enough. (c) `detach`
removes tags and keeps scores while `attach` fills only unset fields
(3.3), so `detach` then `attach` resurrects stale state; whether `detach`
resets fields or `attach` gets a fresh mode has to be decided before
roles are considered (D18). (d) The review's handle proposal matches D2's
deferred alternative and [#8](https://github.com/nusu-github/seam/issues/8); `let me = this` already pays the O(N) scan of
a handle (3.3).

Consequences. Four issues: [#32](https://github.com/nusu-github/seam/issues/32), [#33](https://github.com/nusu-github/seam/issues/33), [#34](https://github.com/nusu-github/seam/issues/34), [#35](https://github.com/nusu-github/seam/issues/35). The
checked profile of 4 is the one that changes the documents most when it
lands: 3.7's "release builds emit none of them" becomes a statement about
`--unchecked`, and 3.4 gains the note on the lowering-dependent result.
The multi-type class of 2 changes the lowering of every selector over the
class and the type test of `attach` in 3.3; the migration of 1 adds a
second hash next to `$build` in 3.8 and a runtime function to 3.10.
Items 3, 5 and 7 change nothing until someone reopens them: 3 and 7 are
tooling over what exists, and 5 waits for [#7](https://github.com/nusu-github/seam/issues/7). The two (verify) items,
type conversion and score removal, belong in section 7 until a scenario
settles them.

Alternatives. Making time a contract (3): the weights of 6.1 are one
machine's and the loaded population is not the program's, so the clause
could not be checked statically and would be false on another server.
Mob events as a first-class mechanism (5): the game offers no hook for a
mob's state, so every event is a poll under another name, and hiding the
poll would hide its cost. Supporting several game versions (7): D1's
reason stands, it is a second backend. Deciding the four alternatives in
this entry: each needs a design or a measurement of its own, so they go
the way of D19 and D20, one issue each.

## D22. Binaries with every release; the scope of v0.2.0 (2026-11-01)

Context. An internal survey of 2026-11-01 compared Seam with the data pack
tools in use: Spyglass with the vanilla schemas, Bookshelf, beet with
mecha and bolt, Kore, Sandstone, mc-build, JMC, MCFPP, CBScript,
wasmcraft2, and the two in-game debuggers, CommandCrafter and Sniffer. Its
findings for this version: the reasons an author would not adopt Seam
are, in order, no binary to install, command arguments unchecked beyond
the first word, no editor support, no tutorial; the row inference rejects
correct `execute` lines whose prefix provides the context; and the
milestone v0.2.0 as filed spent its largest item on `const for`
([#18](https://github.com/nusu-github/seam/issues/18)), which none of
those reasons needs. The survey also recorded what Seam leaves to other
tools: ready-made helper libraries and interfaces (Bookshelf), build-time
scripting in a host language (bolt, mc-build), typed JSON builders and
resource generation (Kore, Sandstone, StewBeet), a live debugger, and
versions before 26.3.

Decisions.

- Every release carries prebuilt binaries for Windows x64, Linux x64 and
  macOS on Apple silicon and on Intel, with a `sha256sums.txt`, built by a
  workflow on the tag, and a `cargo binstall` path through the repository
  ([#54](https://github.com/nusu-github/seam/issues/54)). The binaries are
  not signed. v0.1.2 is this alone, so that the first binaries carry the
  hoisting fix of v0.1.1 and nothing untested.
- The minimum supported Rust version is what the code needs, 1.88 for the
  `let` chains, and CI checks it.
- v0.2.0 keeps [#16](https://github.com/nusu-github/seam/issues/16)
  (values only), [#17](https://github.com/nusu-github/seam/issues/17) (one
  lowering), [#20](https://github.com/nusu-github/seam/issues/20),
  [#22](https://github.com/nusu-github/seam/issues/22) (the eager removal
  only), [#30](https://github.com/nusu-github/seam/issues/30) and
  [#40](https://github.com/nusu-github/seam/issues/40); adds the first
  phase of [#13](https://github.com/nusu-github/seam/issues/13),
  time-boxed to two weeks, the row inference through `execute` prefixes
  ([#45](https://github.com/nusu-github/seam/issues/45)), the `+ ?` of the
  cost display ([#47](https://github.com/nusu-github/seam/issues/47)), the
  frame clear on `load` ([#46](https://github.com/nusu-github/seam/issues/46)),
  four diagnostics ([#48](https://github.com/nusu-github/seam/issues/48)),
  a grammar-only editor extension
  ([#49](https://github.com/nusu-github/seam/issues/49)), `--merge` for
  coexistence with a hand-written pack
  ([#50](https://github.com/nusu-github/seam/issues/50)), a tutorial
  ([#51](https://github.com/nusu-github/seam/issues/51)) and two
  measurements ([#52](https://github.com/nusu-github/seam/issues/52),
  [#53](https://github.com/nusu-github/seam/issues/53)); and moves #18 to
  v0.3.0, to be designed with the `const` rules of
  [#9](https://github.com/nusu-github/seam/issues/9).
- The documents describe the check that exists (design 3.11, syntax 6.1):
  the first word and a text scan; the parse against the tree is #13.
  (Superseded by D23 and D24, whose checks the documents now describe.)

Consequences. Each item's design is in its issue, and each lands with its
own entry here when it changes a document. The pack format rule is the
addendum to D1. The list of what is left to other tools becomes the
README's "Skip Seam when" section with #51.

Alternatives. Shipping v0.2.0 without binaries and letting the Cargo path
stand: every competitor installs without a toolchain, and nothing else in
the release reaches a user who cannot install it. Keeping #18 in v0.2.0:
compile-time loops need the mutability rules of `const` across files (#9),
and the authors who need them most are the ones bolt already serves.

## D23. Row inference reads an `execute` prefix and skips quoted text (2026-11-01)

Context. The row requirement of a vanilla command was read from every
word of the line (3.11), so `execute as @e run kill @s` needed an executor
from the function, `execute positioned 0 0 0 run setblock ~ ~ ~ stone`
needed a position, and `tellraw @a "~ @s"` needed both: three correct
programs rejected, with a help that told the author to declare `as Class`.
A pasted `execute` line is the commonest shape in a migrated pack
([#30](https://github.com/nusu-github/seam/issues/30)), and the survey of
D22 named this the most visible false positive
([#45](https://github.com/nusu-github/seam/issues/45)).

Decision. The scan walks the line from the left with what the prefix has
provided so far: `as` provides the executor, `at` and `positioned` a
position, `on` the executor of the relation, `summon` the new entity;
`if`, `unless`, `store`, `facing` and `rotated` are scanned for what their
arguments need and provide nothing; `align` and `positioned over` need
the position. A word raises a requirement on the row only when nothing
before it has provided what it needs. Quoted text is not read, except the
string values of the component keys the game resolves against the
executor (`selector`, the `name` of a `score`, `entity`, `block`), in the
JSON or the SNBT spelling. The diagnostic points at the word that raised
the requirement. Once [#13](https://github.com/nusu-github/seam/issues/13)
resolves the `run` target to a function of the program, an executor
provided by a vanilla `as` satisfies any class requirement, since a
vanilla line is outside the class guarantees anyway (3.11).

Consequences. The four programs of #45 compile; no generated pack changes.
The quote rule is an approximation until #13 parses components: a `@s`
inside a `text` value is not read, and a selector under another key is
not either. Single-quoted strings are still read as text, as before.

Alternatives. Modelling the `execute` modifiers with their arities from
the command tree: that is #13, and the scan has to be right before it
lands. Treating every quoted string as opaque: `tellraw @a
{"selector":"@s"}` would then pass without an executor and fail in the
game.

## D24. Command arguments are read against the embedded tree, by shape and by kind (2026-11-01)

Context. D8 promised a parse against the command tree, and the compiler
knew only the root names; every misspelled subcommand, wrong argument
count, bad number, unknown registry id or multi-entity selector in a
single-entity slot passed `seam check` and failed in the game. The survey
of D22 put this first among the checks a free editor already does. The
tree and the registries are now embedded from the server jar's data
generator (2.2), so the parse can be written against first-party data.

Decisions.

- The line is split into words outside quotes and balanced `{}`/`[]`,
  and walked from the root: literals by exact match, arguments by the
  shape of their parser (one word; two for a rotation or a column; three
  for a position; the rest of the line for a message or a greedy
  string), with backtracking over a node's argument children, since
  Brigadier allows several. The error that got furthest is reported, and
  a position's words are read before a shortage is declared, so that
  `tp @a @a` reports the second `@a` and `tp @s ~ ~1` the missing
  coordinate. `execute run` and `return run` continue with a whole
  command, since Brigadier records their redirect to the root as nothing.
- The content of these kinds is checked: Brigadier numbers and bools
  with their bounds, `int_range`, `float_range`, `time`, selectors (the
  variable, the keys with the nearest suggested, `limit`, `sort`,
  `gamemode`, the ranges, `type` against the entity types, and the
  `single` and `players` demands of the argument), resource locations,
  the ids of `resource` and `resource_or_tag` arguments whose registry is
  code-defined, the id part of an item stack, an item predicate, a block
  state, a block predicate and a particle, objective names, scoreboard
  operations, anchors, game modes, heightmaps, template rotations and
  mirrors, swizzles, hex colours, and coordinates (world and local not
  mixed in one position). Everything else is consumed by shape and not
  read.
- False positives are kept out by rule: a registry is checked only when
  it is code-defined (in the generator's `registries.json`) and the id's
  namespace is `minecraft`; other namespaces, `#tags`, the data-driven
  registries, undeclared objectives and foreign functions pass.
- A `${...}` splice stands in as a placeholder shaped like what it lowers
  to: a constant's text, `@s` for one entity and `@e` for a query, a
  `holder objective` pair for a score place or a computed value, a
  `storage id path` triple for an `nbt` place, one unread word for `dyn`.
  Arity and multiplicity are thereby checked and the placeholder's own
  content is not; a diagnostic names the splice as the source writes it.
  Three existing tests had spliced a place where the game wants a value
  (`scoreboard players set ... ${x + hp}`, `tellraw @a ... ${x}`,
  `tp ${b} ${q}`) and are now rejected, which is what the game did.
- Not in this phase: resolving a `function` argument to a function of
  the program, the rows of `execute` modifiers from the parsed tree, and
  the cost of a vanilla `execute` line's forks (#13, second phase).

Consequences. Design 3.11 and syntax 6.1 list the checked kinds and the
pass-through rule; `seam_mc::parse` holds the walk and is tested against
the acceptance list of #13; the row inference still reads the text (D23)
until it moves onto the parsed arguments. Every example and probe program
parses unchanged. A new game version is a regeneration of the data and a
run of the scenarios (D1), not a rewrite of parsers, except where Mojang
adds a parser kind, which then comes in as "consumed by shape".

Alternatives. A hand-written parser per command, as the first version of
D8 planned: the tree has 2,475 nodes and 59 kinds, and Mojang's data
report keeps them current for free. Checking data-driven registries
against the vanilla data pack as well: a pack may legitimately add to
them, so a miss there is not an error. Reporting the first failed
alternative rather than the furthest: `tp @a @a` would then complain
about coordinates.

## D25. A vanilla line is taken apart: its `function` resolved, its `execute` structured, its row read from the arguments (2026-11-01)

Context. After D24 a vanilla line parsed, but the compiler still read
its row requirement from the raw words (D23), treated every `execute`
that forks as a cost it could not count (`+ ?`, #47), and let
`function <ns>:<path>` name anything: a misspelled function of the
program, or a method whose `as Boss` row the line did not provide,
passed `seam check` and failed in the game. The parse now carries the
literals and the arguments of the line in order, which is enough to do
all three.

Decisions.

- The parsed line is a sequence of parts, literals and arguments, each
  literal marked when it is a direct child of the `execute` node, so
  that `seam_mc::execute` can take a chain apart into its subcommands
  without mistaking the `as` of `positioned as` for a fork, and can take
  apart a nested `execute` after `run` the same way.
- The row inference reads the arguments by kind instead of scanning
  words: selectors (`entity`, `score_holder`, `game_profile`), positions
  and rotations, messages, and components and NBT. The table of commands
  that act on the executor or at its position when an argument is left
  out is keyed by the absent argument's name in the tree (`kill` without
  `targets`, `summon` without `pos`), not by a word count. Quoted text
  is read where the game reads it: a `message` resolves its selectors
  wherever they stand, since its parser has no quoting, so
  `say "@s"` needs the executor where D23 said it did not; a component
  resolves only the strings of its `selector`, `name`, `entity` and
  `block` keys, as before. A placeholder that stands for a `${...}`
  splice raises nothing, but an `as` whose argument is a placeholder
  still provides the executor.
- A `function` argument in the program's own namespace is a function of
  the program. It must be declared: the compiler owns
  `data/<ns>/function/` (D22), and its generated names (`boss/new`,
  `f.1`, `g.x`) are not for calling, so an unknown path is an error with
  the nearest declared path suggested. A method is `<class>/<method>`
  with the class in lower case, as the pack names it. The callee's row
  must be provided where it runs, by the calling function's row or by
  the line's `execute` prefix (the walk records what the prefix had
  provided at every `function` argument, `if function` included); the
  class of a raw selector is not checked, since vanilla is outside the
  type guarantees, and a splice provides what its type says.
  `schedule function` and `debug function` provide nothing, since they
  run the function as the server. Other namespaces and `#tags` pass.
- The lowering parses the line again after its splices and gives it the
  shape of every other command: the subcommands of an `execute` are
  modifiers (`as`, `at`, `on`, `in`, `anchored`, `summon`, `positioned
  x y z`, `if`, `unless`, `store ... score` as their variants, the rest
  as a `Vanilla` modifier kept as written with its fork, if any), a
  nested `execute` after `run` is a command of its own
  (`Body::Execute`), a `function` of the program is a call (`Body::Call`,
  `Body::CallArgs` with what follows the id, `Cond::Call` under `if`),
  and a `function` of another pack is the one line that stays opaque. A
  `result of` over a chain wraps the chain in a `store` rather than
  appending to it, so that the output is unchanged. The call graph sees
  the vanilla calls too, so that a recursion through one gets its
  frames. A line the tree rejects, which is a macro line whose `$(...)`
  stands where a number goes, is kept whole and marked opaque by the
  old word rule, as an unchecked line is.
- The cost model counts what the game counts (2.2): every fork
  multiplies what follows it, `at` and `positioned as` and `rotated as`
  and `facing entity` as much as `as`, and `on passengers` by a variable
  written `|on passengers|`; a selector that matches at most one entity
  (`@s`, `@p`, `@n`, `@r`, `limit=1`) forks nothing; an `if function` is
  a call per context, one plus the callee's lines, and counts nothing
  per line; a `return <value>` counts nothing. The last two were
  measured for this decision (`tools/scenarios/facts-parse.txt`, with
  `tools/packs/seam-test-chain`): fifteen pairs of an add and a call of
  `return 1` gave 10 adds under a limit of 20, and thirty lines of
  `execute if function add1 run add` gave 6 and 6, 10 and 4 with a
  two-add callee, 6 and 5 under a fork over five markers, which only the
  per-context call fits. `+ ?` and the `cost` clause error are now for a
  `function` of another pack and for an unchecked line that calls or
  forks.
- Measured on the same run: an absolute coordinate of a `block_pos`
  with a fraction is rejected by the game ("Invalid integer '1.5'"),
  while `~1.5` and `^1.5` are read, so the parser rejects it too; a
  selector that may match several entities in a single-entity slot
  fails in the game as "Incorrect argument for command", and non-players
  in a players slot as "Only players may be affected by this command",
  so the compiler's messages, which name the slot and the fix, are the
  better ones to keep.

Consequences. Design 3.9, 3.11 and 4, syntax 6.1 and the README describe
the structure, the resolution and the counting; `seam cost` prints a
selector variable where it printed `+ ?` for a forking vanilla line, and
a vanilla `execute if` line costs one more than before, as the game
counts it; a `cost` clause over a forking vanilla line now needs an
`assume count(...)` bound like any fork. Every example and probe program
checks and builds the same pack. Left for later: the content of text
components (#16), NBT, item components and block states, and the class
of the executor a raw selector provides.

Alternatives. Keeping the row inference on the words: it could not tell
a message from a component or a selector from a coordinate, and had to
count words to know that a target was left out. Flattening a nested
`execute` into the outer modifiers: the game accepts it, but the line
would no longer be emitted as written. Resolving `function` in the
lowering only: the checker is where the row is known and where the
unknown path is an error worth a suggestion. Checking the class of a raw
`execute as` selector against the callee's `as Class`: a selector names
no class, and guessing from `tag=ns.Boss` would hold one spelling of a
query to a rule the language does not state.

## D26. A splice in a text component displays its value, as a component (2026-11-01)

Context. `${expr}` splices a place and `dyn ${expr}` a value through a
macro; neither fits text, where most authors want a value shown
(`tellraw`, `title`, a boss bar's name). `tellraw @a "HP: ${hp}"` used to
compile to `"HP: @s hp"` for the player to read, then became an error
(D18's note, #16). The command parse (D24) now knows which argument is a
`minecraft:component`, and the game's components reference scores,
storage and selectors on their own, so the value can be displayed
without a macro and at the cost of one command.

Decisions.

- Values only, no formatting syntax: a style is written as the author
  writes it in a component, with the splice in component position
  (`["",{"text":"HP: ","color":"red"},${hp}]`).
- Two forms, one mechanism. In an argument the tree types as a
  component, a double-quoted string with a splice that needs a component
  becomes a component array: the text cut at the splices, each piece
  decoded as a JSON string and written back by serde_json, the constants
  folded into the text next to them, the values as components,
  `"HP: ${hp} / ${MAX}"` into
  `["HP: ",{"score":{"name":"@s","objective":"hp"}}," / 500"]`. A splice
  in component position becomes the component object; the author's own
  text around it is not re-serialised. Only a string in component
  position becomes an array (#127): 26.3 reads `text`, `color` and the
  other plain fields with a string codec, and refuses
  `{"text":["x ",{...}]}`, so a run-time value there is an error.
- The component by type: a `score` place is `score`; a computed value a
  temporary, then `score`; an `nbt` global or local is `storage` on its
  path; an `nbt` field of an entity `storage` on `<ns>:seam/e/$(id0)`,
  the statement a macro line as in design 3.4; `this`, a bound name, a
  query or a capture is `selector`, the capture with its tagging fork
  before and the removal after (3.11); a constant is text, or a `text`
  component in component position; `dyn ${x}` stays the macro's `$(a0)`,
  as text or in a `text` component. A string whose splices are all
  constants or `dyn` stays a string, so no earlier output changes.
- The checker records where each splice stands (`Checked.text_splices`)
  from the placeholder text of the parse, tracking the quotes with the
  placeholders skipped; the lowering reads it and resolves nothing
  twice. A splice inside a single-quoted (SNBT) string is an error asking
  for double quotes, since only JSON text is decoded; a run-time value
  inside quoted text of any other argument (`say`, an item component's
  `custom_name`) stays an error, whose help now names the text component
  arguments, `dyn` and unchecked lines.
- The words of a line now treat a single quote as opening a string where
  SNBT would have one, at the start of a word or after `[`, `{`, `,`,
  `:` or `=`, so that `tellraw @a 'a b'` is one word and the apostrophe
  of a message is text.
- Verified on a 26.3 server (`tools/programs/text.seam`,
  `tools/scenarios/text.txt`): every form loads (a malformed component
  keeps the function file from loading), and the resolved text was read
  back from `scoreboard objectives list` after
  `scoreboard objectives modify ... displayname` with the same splices.
  A `storage` component shows the tag as SNBT writes it: a float as
  `1.5f`, so `${int(f * 100.0)}` is the fixed-point way to show a float
  plainly (design 3.4), and a string with its quotes, `"Steve"`; with
  `interpret` set the string shows plainly, `Steve`, `Steve Rogers` and
  `a {b [c "d` alike (a string that is no component is shown as written),
  so a `string` value lowers with `interpret`. A boss bar's name resolved
  the same way (`[Boss 42]`).

Consequences. Design 3.4 and 3.11, syntax 6.1 and the README describe the
forms; `#16` is done for values; the probe is under `tools/programs/`
with a snapshot. Not done: formatting syntax (`${hp:red}` and the like,
rejected by the survey of D22), string concatenation (#10), and a chat
display seen by a player, which the scenario cannot show.

Alternatives. A table of the component positions instead of the parsed
kind: the parse was there first (D24) and covers every command. SNBT
output instead of JSON: the `_dbg` reports already write JSON through
serde_json, and 26.3 reads both. Re-serialising the author's component
around a splice in component position: it would normalise their text
for no gain.

## D27. `enum` and `match`, with one lowering (2026-11-01)

Context. A state was `score phase: int` next to `const IDLE = 0`,
`const CHARGE = 1`, compared by hand in an `if`/`else if` chain, and
nothing stopped `phase = 7`. `enum` and `match` were reserved for this
(#17); the survey of D22 asked for them without a formatting or dispatch
machinery of their own.

Decisions.

- Syntax: `enum Phase { Idle, Charge = 5, Laser, Exhausted }` at the top
  level, the values explicit or counting on from the previous one, the
  first 0, every value distinct; `match phase { Idle => { } Charge, Laser
  => { } _ => { } }` as a statement, with variant, integer, half-open
  range (`0..10`, as `for` writes it) and `_` patterns, several per arm.
  `enum` and `match` become keywords and `=>` a token.
- Types: an enum is a type of its own that lives wherever an `int` does
  (`score`, `nbt`, `const`). Its operations are assignment, `==`/`!=`
  with a variant or a value of the same enum, `match`, the selector
  comparison (`phase == Idle` lowers to `scores={phase=0}`) and `int(e)`;
  arithmetic, ordering and `Phase(n)` are errors. A variant is written
  `Phase.Idle`; the bare name is accepted only where the enum is known,
  in `match` arms and on the right of a selector comparison, and
  `phase = Idle` is an error whose help gives the full name. A place
  without an initialiser starts at the first variant, whatever its value.
  An enum has no `?` or `Query<...>` form.
- Rules: the arms are pairwise disjoint in enum and `int` matches alike
  (an overlap is an error), so the order carries no meaning; an enum
  `match` without `_` names every variant; an `int` `match` may omit `_`
  and then does nothing when no arm holds; `_` appears at most once; a
  `bool` is not matched (`if` is). `await` inside an arm is an error in
  this version: the coroutine cutter is extended with the region IR
  (#3).
- Lowering, one: the value as a score (an `nbt` value through a
  temporary, a computed one too), then one `execute if score <value>
  matches <range> run <body>` per contiguous run of an arm's values, the
  body inlined when it is one command (written once per run) and a
  sub-function otherwise, called once per run; `_` is the `unless` chain
  over every listed range. A constant value is folded: only the arm it
  selects is lowered, in place. The value is read once: when an arm could
  change it (an assignment to that name through any entity, a `swap` of
  it, a call of a declared function, a vanilla line that names it as a
  word or calls a `function`, a constructor, a class change), it is
  copied to a temporary first, so that the later arms still test the
  original; a `match` whose arms only read, or write other names, costs
  no copy. No `return run`, no dispatch tree: the chain cost is static
  and `seam cost` prints it as it does any chain; the tree waits for the
  benchmark of #1.
- Debug builds: on method entry an enum field is checked against the
  hull of its variants (`matches <min>..<max>`, `_dbg/<class>.enum`; a
  non-contiguous enum is checked against the hull only), and a report
  that prints an enum value prints its number and then one line per
  variant that matches, naming it.
- Verified on a 26.3 server (`tools/programs/enums.seam`,
  `tools/scenarios/enums.txt`, a debug build): each arm runs once as the
  state advances `Idle`, `Charge`, `Exhausted`, `Idle`; `@e[Mob, phase ==
  Idle]` finds the state; `0..10` excludes 10; a field set to 9 from
  outside makes the method abandon before its body.

Consequences. Syntax 1, 3, 5, 6, 8, 9 and 10, design 3.4, 3.7 and 6
describe it; `Ty::Enum` joins the type language and `Classes` keeps the
enum names so that a type renders from one table. Every existing
snapshot is unchanged. Left for later: `match` as an expression, a
dispatch tree above a threshold, `await` inside an arm, and a conversion
from an `int` if migration asks for it.

Alternatives. Variants as plain constants (`const IDLE = 0`): nothing
would stop `phase = 7` or `phase + 1`, and `match` could not be checked
for coverage. A dispatch tree now: the benchmark that decides the
threshold (#1) has not run, and the chain is right for the small enums
a state machine has. Allowing `phase = Idle` by inference from the left
side: the language has no bidirectional inference anywhere else, and
one spelling keeps the diagnostics simple.
## D28. A position used after the executor moved is a warning, not a fourth `at` state (2026-11-01)

Context. `at: this` takes the executor's position when its block is
entered (3.2), and the game agrees: `tp @s ~ ~5 ~` inside a function
moves the entity and leaves the execution position where `execute at`
took it, so the `~` on the next line measures from the old place
(`tools/scenarios/moved.txt`). Experienced authors still write the
`particle ~ ~1 ~` after the `tp` meaning the new place (#20).

Decisions.

- A warning, once per move, on the first statement that uses the
  position after a vanilla line moved the executor under `at: this`:
  `` `@s` was moved by `tp`, so the position is no longer the
  executor's ``, with the move and the use labelled and the help to wrap
  the statements after the move in `at this { ... }`. Not an error and
  not a fourth `at` state: the program is valid mcfunction and acting at
  the old position may be meant, which `positioned ~ ~ ~ { ... }` now
  says explicitly (its row has `at: some`, a position that is not the
  executor's, so nothing in it is stale).
- What moves: `tp` and `teleport` whose target is `@s` or left out
  (`tp <destination>`, `tp <x> <y> <z>`), `ride @s mount`, and
  `spreadplayers` on `@s`, read by the walk of D25 under the line's own
  `execute` prefix, so `execute at @s run tp @s ~ ~5 ~` moves and
  `execute as @e[tag=x] run tp @s ...` does not. A selector that may
  include the executor without naming it (`tp @e[...]`) and a spliced
  target are not read: membership is not known statically, and a
  placeholder says nothing about which entity it is.
- What is stale: the position of every enclosing block of the same
  executor whose row is `at: this`, through `if`, `while`, `for` over a
  range, `match`, `anchored`, `in`, `at this` and `positioned` (a move
  inside those reaches the statements after them), not past `for b in
  q`, `if let` or `summon`, which run as another entity. What uses it: a
  `~`/`^`, `@p`, `@n` or a distance selector, in a vanilla line or a
  Seam selector, a `summon`, a relative `positioned`, a call of a
  function declared `at`, a `function` line whose callee declares `at`.
  Not stale: the statements of `at this { }`, `positioned`, `for b in q
  at b`, `if let b = r at b`, `summon { }` and the continuation after an
  `await`, which take their position afresh, and a line whose own
  prefix provides the position.
- The checker keeps the move per scope (`Scope.moved`, set by the line
  and cleared when reported or when a position is taken afresh), with
  the scope's own `at: this` recorded at entry so that a move inside a
  `positioned` block still reaches the `at: this` block around it.

Consequences. Design 2.2, 3.2, 3.11 and 6, syntax 6.1 describe it;
`Needs` gains `moves`. No lowering changes: every existing snapshot is
unchanged, and the new probe `tools/programs/moved.seam` adds one. The
examples and probe programs raise no warning.

Alternatives. A fourth `at` state (`stale`) that makes the later `~` an
error until `at this` is re-entered: stronger, but it would reject
intentional code, and the language has no way to silence an error.
Following the move in the row (`tp @s` makes `at: this` mean the new
position): the game does not, and the row would lie about the emitted
`execute`. Reading `tp @e[...]` for membership: undecidable in general;
the common case is `@s` and the omitted target.

## D29. A debug build watches float results that are not finite (2026-11-01)

Context. A float result that is not finite (an overflow, a division by
zero, `sqrt` of a negative) lands as `0.0f` and the `data modify`
succeeds; `int(f)` of one fails and stores 0 (2.2, measured for #14).
Design 3.4 left float arithmetic unwatched because it does not fail, but
a program cannot tell `0.0` from an overflow afterwards, while int
arithmetic in a debug build is watched (D19). #40 asked for the same
for floats.

Decisions.

- Before each `data modify ... set compute float` of an expression that
  computes, a debug build evaluates the same provider an extra time with
  `execute store success score <fn>.$ok run compute default float <p>
  0` and calls `_dbg/<fn>.arith[.<n>]` when the flag is 0; the report
  says "`<expr>` is not a finite number; 0.0 was stored", which the
  store that follows makes true. The two evaluations give the same value
  only while the provider has no side effects, has no random leaf (#27,
  #101), and reads nothing the store writes: the watch first came after
  the store, and so checked `f * 4` for `f = f * 2.0` (#245). Measured first
  (`tools/scenarios/facts-nonfinite.txt`): `/compute float <p> 0` fails
  on Infinity and NaN and succeeds on every finite value, `-3.4E38`
  included ("rounded to 0"), so the scale 0 keeps a large finite value
  from failing the int store. Without a scale the command rounds the
  value itself, and a finite value beyond the int range was not measured
  with it; the scale 0 makes the question moot.
- `int(f)` carries `store success` on its own `compute`, since
  `from_float` fails for a value that is not finite or outside 32 bits;
  its report says "`int(<expr>)` has no int value (not finite, or
  outside 32 bits); the result is 0".
- A float comparison whose side computes evaluates that side into a
  temporary first, where it is watched, and the predicate reads the
  `storage` leaf: the predicate would compare the result as `0.0`
  without a trace. The int rule of 3.4 does the same.
- What computes: an operator, `sqrt`, `pow`, `avg`, and a negation or
  another built-in applied to one of those. A copy, a literal, `-f`,
  `float(i)` (always finite from an int), `floor`, `ceil`, `round`,
  `truncate`, `abs`, `min`, `max`, `sin` and `cos` of stored values add
  nothing: they cannot produce a result that is not finite from finite
  inputs.
- Release builds are unchanged. The debug cost per watched assignment is
  one more provider evaluation and one `execute if`.
- The reports of int and float arithmetic share the `_dbg/<fn>.arith`
  numbering; a float constant in a report renders as it is written
  (`2.0`, not `2`).
- Verified on a 26.3 server (`tools/programs/overflow.seam`,
  `tools/scenarios/overflow.txt`, a debug build): an overflow, `sqrt`
  of a negative and a division by zero store `0.0f` with the flag at 0;
  `int` of an infinite value stores 0 with the flag at 0; a comparison
  against an infinite side does not take the branch and sets the flag to
  0; finite results store their value with the flag at 1.

Consequences. Design 2.2 (the scale-0 fact), 3.4 and 7 describe it. The
release sections of every snapshot are unchanged; the debug sections of
the programs with float arithmetic gain the watch lines and the report
functions.

Alternatives. A guard before the store (`execute if predicate` with a
`float_value_check` that the result is finite): not expressible, the
predicate compares a result that is not finite as `0.0`. Leaving floats
unwatched: the int watch exists for the same reason, and `0.0` from an
overflow is the silent failure the debug build is for. Watching every
float assignment, `-f` and `float(i)` included: the extra commands buy
nothing, since those cannot produce a result that is not finite.

## D30. A `kill` of the executor drops its record; the sweep waits for v0.3.0 (2026-11-01)

Context. Every entity with `nbt` fields owns a record, the storage
`<ns>:seam/e/<id>` (D18), and 3.4 said that the records of entities that
no longer exist stay until a sweep exists (#22). A server that summons
and kills such entities for weeks grows `command_storage.dat` without
bound. The sweep for deaths the program does not see needs facts that
are not measured (whether a dead mob's scores vanish and an unloaded
one's stay, D21) and a mark-and-delete design with a grace period.

Decisions.

- Eager removal where the program sees the death: a `kill` of the
  executor as a whole statement (`kill`, `kill @s`, `kill ${this}`,
  `kill ${b}` where `b` is the executor, inside a fork or at the end of
  a coroutine), when the executor's class or an ancestor has `nbt`
  fields and the class is not a player's, first calls `<class>/drop`:
  it writes the executor's id into the macro arguments and, when the
  entity has an id, calls `<class>/drop.m0 with storage`, whose lines
  are `$data remove storage <ns>:seam/e/$(id0) <field>`, one per field.
  The record layout (one storage per record, the fields at its root)
  does not change: a change would make the state of existing worlds
  unreadable before the migration of #32 exists.
- What drops nothing: a `kill` under an `execute` prefix (it may be
  conditional, or run as another entity), a filtered `kill @s[...]` (it
  may not match), and a `kill` of a query (`kill @e[Boss]`); the
  documented form is `for b in @e[Boss] { kill @s }`. A player's record
  is never dropped: a player's death is not its end. `detach` keeps the
  record, as D21 (c) kept the scores, so that `attach` finds the state
  again.
- The runtime sweep is v0.3.0 (#22 stays open for it): its facts are
  listed in section 7, and its design, a mark with a game-time stamp and
  a delete after a grace period, is not for this version.
- Verified on a 26.3 server (`tools/programs/mages.seam`,
  `tools/scenarios/mages.txt`): `kill @s`, `kill ${this}` and a `kill
  @s` inside `for m in @e[Mage]` leave `data get storage <ns>:seam/e/<id>`
  at `{}`, while a vanilla `kill @e[...]` leaves the record; after the
  server saved, the emptied storages were gone from
  `world/data/<ns>/command_storage.dat` and the kept ones were there, so
  a record whose fields are all removed costs nothing on disk.

Consequences. Design 3.3, 3.4, 6 and 7 and syntax 6.1 describe it;
`Lowerer` keeps `<class>/drop` per class, made the first time a `kill`
needs it; `seam cost` counts the call. The `mages` snapshot gains
`mage/drop`, `mage/drop.m0` and the new functions; every other snapshot
is unchanged.

Alternatives. A root key per record so that removal is one command: the
layout change would strand the state of existing worlds, and the macro
already removes every field in one call. Dropping on `kill @e[...]`:
the query's members are not the executor, and their records would need
a fork of their own; the `for` form says that. Dropping a player's
record on death or `detach`: a player comes back, and D21 chose to keep
scores across `detach` for the same reason. The sweep now: unmeasured
facts and a grace-period design the version does not need.

## D31. The output directory belongs to the compiler; `--merge` brings a hand-written pack (2026-11-01)

Context. `seam build` wrote its files and nothing else: a function
renamed between two builds kept its old `.mcfunction` in the output,
callable and stale, and an author with an existing pack (predicates,
loot tables, advancements, hand-written functions) had to copy files
after every build to ship one pack (#50). The migration path of #30
needs one subsystem in Seam next to the rest as it was.

Decisions.

- `seam build <file> -o <out> --merge <pack-dir>`, repeatable. The
  directory is laid out as a data pack root (`data/...`); its files are
  copied into `<out>` byte for byte, structures and other binary files
  included. Its `pack.mcmeta` is ignored with a warning: the generated
  one wins. A path the compiler also writes is an error, except a tag
  file (`data/*/tags/**/*.json`), whose `values` are appended to the
  generated ones, each once. Two merged directories may not write one
  path either. Everything is read and checked before anything is
  written, so a collision leaves the output untouched.
- `<out>/data/<ns>/function/` is cleared before the build writes it, and
  the files of an earlier build that this build does not write again are
  listed in a warning. Nothing else under `<out>` is touched: the rest
  of the output (another namespace, a predicate directory) is the
  author's or a merged pack's. Hand-written functions in the program's
  namespace go in a `--merge` directory, which the clearing precedes and
  the copy follows.
- `seam check` does not read `--merge` directories: a `function <ns>:x`
  that names a merged function passes as any undeclared name does (D25
  resolves only the program's own functions), with cost `?` (D22).
- `Datapack` stays the generated text files; the CLI copies and checks.

Consequences. README (the `build` row), design 3.11, `docs/migration.md`
(#30). A CLI test builds `examples/boss.seam` with
`tools/packs/seam-test-tick`, merges the `tick` and `load` tags,
rejects a collision and a doubly merged path, and clears a stale
function while keeping a predicate.

Alternatives. Leaving the output as it was (write only), documented:
the stale-function trap stays open for every rename. Clearing the whole
`<out>`: it would delete an author's files put there by hand, which the
`--merge` rule makes unnecessary but a first build on an old layout
would still meet. A `seam import` of a pack into Seam source: not asked
for yet; `--merge` keeps the pack as it is, which is the cheaper path in.

## D32. Editor support starts with a grammar-only VS Code extension in the repository (2026-11-01)

Context. Nobody edits a language without highlighting, and the language
server (#29) comes after v0.3.0. A TextMate grammar costs a day and
serves every editor that reads one (#49).

Decisions.

- `editors/vscode/` holds the extension: `package.json` (language id
  `seam`, extension `.seam`, scope `source.seam`),
  `syntaxes/seam.tmLanguage.json`, `language-configuration.json` (`//`
  and `/* */` comments, brackets, auto-closing pairs), a README, a
  LICENSE copy and `.vscodeignore`. Its version follows the workspace
  version.
- The grammar colours comments, strings, numbers, time literals,
  coordinates, the keyword groups (control, declarations, contracts, the
  row words), `enum` and `match`, selectors with their arguments,
  `${...}` splices as embedded expressions, and vanilla command lines:
  a line whose first word is a command name not followed by an
  assignment operator or directly by `(`, `.` or `[` is `meta.command`
  to the end of the line with the name as `support.function.command`;
  `result of` and `success of` take a command the same way; backtick
  lines and blocks are raw text. The two command patterns are written by
  `tools/gamedata.py grammar` from the embedded command tree, and CI
  checks that they are in step (`--check`), so the editor and the
  compiler never disagree on what a command is.
- Distribution: the release workflow runs the snapshot test
  (`vscode-tmgrammar-snap` over `test/sample.seam`), packages the
  extension with `vsce` and attaches `seam-language-<version>.vsix` to
  the release next to the binaries. CI stays Rust and Python; Node runs
  in the release workflow only. The Marketplace waits for a publisher
  account (the author's call).
- Semantic tokens, diagnostics in the editor and completion are the
  language server's (#29).

Consequences. README (Install), `.gitignore` (the extension's build
files), the release workflow (a `vsix` job, the checksums include the
`.vsix`), the CI workflow (the grammar check).

Alternatives. Waiting for the language server: a year without
highlighting. A grammar outside the repository: the command list would
drift from the compiler's tree. Hand-listing the command names in the
grammar: the same drift, which the generator avoids.

## D33. `return result of <command>` is the game's `return run`; the migration page (2026-11-01)

Context. `return` is the language's keyword, so a pasted
`return run <command>` had no spelling: `result of` was allowed only on the
right of an assignment, and the two-line `score r = result of ...; return r`
cost a register and a command (#30). The migration path needed a page of its
own, and the Modrinth survey (#52) gave the order of what a pasted pack
meets.

Decisions.

- `return` takes the right-side forms: `return result of <command>` and
  `return success of <command>`, typed `int` and `bool`. At the top of a
  function, `return result of <command>` lowers to one
  `return run <command>`, the game's own form, with the command's cost.
  `return success of`, a `function` command (whose missing `return` would leave
  the result unset where `result of` presets 0), a command that needs
  commands after it (a capture's untagging), and a return inside a block
  (which sets the flag of 3.5) store the result in a register first, as
  `return expr` does. `return fail` keeps no spelling: a function that
  ends with no result is not a value the language has.
- `docs/migration.md`: one pack from two directories (`--merge`, D31),
  the stable names (`<ns>:x`, `<ns>:<class>/<method>`, the generated
  names that are not for calling, the row in each function's header
  line), calling Seam from vanilla (provide the row with `execute`, wrap
  arguments), calling vanilla from Seam (another namespace passes with
  cost `?`), lifting one function at a time (a fence first, then `#` to
  `//`, `$` to `${}`/`dyn`, `return run` to `return result of`, forks to
  `for`/`if let`, scores to fields, tags to blocks, `schedule` to
  `await`), what does not lift, and what a pasted pack meets first, with
  the survey's numbers. No `seam import`: `--merge` keeps the pack as it
  is, which is the cheaper path in; an importer waits for a request.

Consequences. Syntax 6 and 6.1, spec 3.5, README (the documents list),
`docs/migration.md`. The parser's `return` reads `rhs`; the lowering's
`Stmt::Return` gains the fast path. No existing snapshot changes.

Alternatives. `return run` as a statement form: two spellings of one
thing, and a vanilla `return` inside a Seam body would read as a
statement that the checker cannot type. A `#` line comment inside
function bodies: `#` starts score holder names and function tags in the
commands the body is made of, and the lexer's help already says `//`.

## D34. Split `design.md` into `spec.md` and `internals.md`; VitePress site and LLM bundles (2026-11-01)

Context. `docs/design.md` had grown to 1,570 lines mixing normative
language rules, concrete register and macro lowering shapes, server
verification notes, benchmark weights, and open proposals already tracked
in GitHub Issues. Reading the documentation as raw monolithic Markdown
files was also difficult for users. Before v0.2.0, the documentation
needed a clear separation of concerns and a static site generator that
publishes a rich web site, ships an offline-browsable HTML archive in
releases, and produces standardized Markdown bundles for LLMs.

Decisions.

- `docs/design.md` is split into two documents:
  - `docs/spec.md` (Language specification): what a program can write in
    the current compiler and what it means (sections 1, 2, and 3.1 to
    3.11), stripped of register/macro ABI details, scenario paths, and
    speculative future-version notes.
  - `docs/internals.md` (Compiler internals and game model): the five-stage
    compilation pipeline, the Java Edition 26.3 game facts and server
    measurements, the runtime naming and ABI, the lowering of entities,
    providers, recursion, debug wrappers and coroutine state machines,
    the worked example, the benchmark cost weights, and the server
    verification table.
  - The old section 6 (Open questions) of `design.md` is retired except
    for the benchmark weights moved to `internals.md`: open proposals live
    in GitHub Issues, and decided items live in `spec.md`, `internals.md`
    and `decisions.md`. `docs/tutorial.md`, `docs/migration.md`, and
    `docs/syntax.md` are likewise rewritten into user-facing guides and
    scannable tables (retiring D33's Modrinth survey statistics from
    `docs/migration.md`, which remain on record in #52).
- The documentation site is built with VitePress (`docs/.vitepress/config.mts`,
  landing page at `docs/index.md`):
  - Syntax highlighting loads `editors/vscode/syntaxes/seam.tmLanguage.json`
    directly through Shiki, alongside grammars for `mcfunction` and `ebnf`,
    so the web site and the VS Code extension share one grammar definition.
  - Every build emits `llms.txt` (an index following `llmstxt.org`),
    `llms-full.txt` (the concatenated Markdown of `tutorial.md`,
    `migration.md`, `syntax.md`, `spec.md` and `internals.md`), and raw
    `.md` copies into the output directory.
  - A GitHub Pages workflow (`docs.yml`) deploys the web site on pushes to
    `main`, and the release workflow (`release.yml`) builds an offline-ready
    MPA bundle (`npm run build:offline`) packaged as `seam-docs-<tag>.zip`
    next to the platform binaries and `.vsix`.

Consequences. `docs/spec.md`, `docs/internals.md`, `docs/index.md`,
`docs/.vitepress/`, `README.md`, `bench/README.md`, crate doc comments,
`.github/workflows/docs.yml`, `.github/workflows/release.yml`.

Alternatives. `mdBook`: zero Node dependencies and native offline HTML,
but its visual identity makes the project look like a Rust library rather
than a standalone language, and its `highlight.js` engine cannot consume
`seam.tmLanguage.json` directly. Keeping one `design.md`: lowering
optimizations (such as D19's region IR or macro fusion) would continue to
churn the language specification, and unimplemented discussions in prose
drift from the issue tracker.

## D35. Seam is a systems language for the Minecraft VM; game objects are frameworks above it (2026-11-02)

Status: decided on 2026-11-02 by the author. The six primitives it asks
for are design items of v0.3 and v0.4 (tracked as issues where one
exists) and are decided in detail when each lands, as the items of D19
to D21 are.

Context. The roadmap toward version 1.0 (an adventure or minigame map
shipped with all of its logic in Seam) had placed, after the events of
[#7](https://github.com/nusu-github/seam/issues/7), a row of game-object
declarations: `item` over data components
([#25](https://github.com/nusu-github/seam/issues/25)), `dialog`,
`region` with `on enter` and `on leave`, and an NPC class with
`on interact`. The measurements of 2026-11-02 made the price of each
such declaration concrete: a player's NBT read costs 9 µs plus 0.3 µs
per unlocked recipe (over 500 µs with every recipe unlocked), in a tick
function and in a `tick` advancement alike; a selector scan is
proportional to the entity count of the whole world (27 ns per entity,
150 µs per scan at 5,305 entities), with `limit=1` and `x,y,z,distance`
the only forms that are not; a chain unit costs 0.2 to 0.5 µs. A review
of the roadmap against those numbers asked which declarations the
compiler must carry and which a library written in Seam could carry as
well.

Decisions.

- Seam is a systems language for the virtual machine that Java Edition
  exposes through data packs: instructions as thin as C, checks as hard
  as Rust or SPARK. The language carries the primitives of that machine
  (context rows, value locations, entity classes and multiplicities,
  entry points, contracts, the cost model) and nothing above them.
  Spec 1 states the thesis. Spec 1.2 states the three tests a construct
  must pass to enter the language (thinness: the lowering is what an
  expert writes by hand and every command is attributable and counted;
  proof: it rejects at compile time a bug that hand-written mcfunction
  shows only at run time; foundation: it lets a mechanism be written as
  a Seam module without changing the compiler) and lists what stays out.
- Game-object declarations are withdrawn from the language: `item`
  ([#25](https://github.com/nusu-github/seam/issues/25)) is no longer a
  planned feature, and `dialog`, `region`, `on enter`, `on leave` and
  `on interact` are not filed. Each is a framework, a Seam module plus
  `--merge` JSON. A region is six constants and a shadow tag over a
  selector with `x`, `y`, `z`, `dx`, `dy`, `dz`. A dialog is JSON whose
  buttons run `/trigger`, received by a trigger handler. An item with
  charges is an advancement trigger with an item predicate, received by
  an event handler, with its state in a score.
- The compiler generates only resources that wire the program into the
  execution model: `function/` and the `tick`/`load` tags today; an
  advancement or predicate directory when an event handler needs one to
  receive the game's call; an entity type tag when a class spans vanilla
  types ([#33](https://github.com/nusu-github/seam/issues/33)).
  Data-driven resources (loot tables, item modifiers, dialogs,
  enchantments, recipes, structures) are never generated from language
  constructs; they come in through `--merge` (D31).
- Six primitives are what frameworks need and the language lacks. They
  go to v0.3 (1 to 4 and 6) and v0.4 (5):
  1. The spatial selector keys `x`, `y`, `z`, `dx`, `dy`, `dz` take a
     single value, which may be a compile-time constant expression, and
     a selector that gives all three of `x`, `y`, `z` does not require
     `at` (it measures from its own origin, in the execution dimension).
     Today the checker reads these keys as ranges, which the game
     rejects, demands `at` for `dx`/`dy`/`dz` even with `x`, `y`, `z`
     present, and the lowering emits a `const` on the right side as its
     name.
  2. A file read through `import`
     ([#9](https://github.com/nusu-github/seam/issues/9)) may omit its
     `namespace` and inherits the root file's, so a library file is
     reusable across packs unchanged.
  3. A physical name on `score` and `tag` fields and on globals,
     `score hp: int in "boss_hp"`, `score x: int in "$sin.x bs.in"`
     ([#85](https://github.com/nusu-github/seam/issues/85)), which with
     `extern fn` ([#35](https://github.com/nusu-github/seam/issues/35))
     types the register interface of an external pack.
  4. An escape hatch on event handlers that takes any advancement
     trigger and its conditions JSON, so a framework reaches every
     trigger of 26.3, and of later versions, without a compiler change
     ([#7](https://github.com/nusu-github/seam/issues/7)).
  5. The entity's ID score read as an `int` (`e.id`) and a selector key
     `id == <expr>` that scans for it, in place of a reference type
     ([#8](https://github.com/nusu-github/seam/issues/8)): the scan and
     the possible absence stay visible in the source and in `seam cost`.
  6. `const for` loop constants folded inside selector arguments and
     command splices ([#18](https://github.com/nusu-github/seam/issues/18)).

Consequences. `docs/spec.md` 1, 1.1, 1.2 and 3.10. The private roadmap
and the v0.3.0 design are realigned to this decision.
[#25](https://github.com/nusu-github/seam/issues/25) is to be closed as
withdrawn; items 1, 2 and 4 get issues when v0.3 is filed.

Alternatives. Game-engine-style declarations
(`item Name { score charges: int; on use { } }`), as the earlier roadmap
had them: one syntax for a 0.3 µs score and a 500 µs NBT write fails the
thinness test, and the compiler would have to track the item component
schema of every game version. A reference type `ref T` with
`b.owner.hp` ([#8](https://github.com/nusu-github/seam/issues/8) as
filed): the scan behind the dot is hidden, whereas the ID and an
explicit selector keep it in view. A standard library inside the
compiler ([#27](https://github.com/nusu-github/seam/issues/27)): once
`import` lands, a library is a Seam module and needs no compiler change.

## D36. A second test server, Fabric + Carpet, for the facts that need players (2026-11-02)

Context. The facts behind the entry points of v0.3.0 are about players:
what context an advancement reward runs in, how criteria objectives and
`/trigger` behave, whether `leave_game` survives a server stop, what a
player's NBT costs to read every tick. A vanilla dedicated server has no
players without a client, so none of this could be measured on the server
of Section 6 of the internals. On 2026-11-02 the measurements were taken on
a 26.3 dedicated server running the Fabric loader and the Carpet mod, whose
`/player <name> spawn` creates server-side fake players, built by hand in
`server-carpet/` and ignored by git. The generators of the probe packs and
the scenarios landed in 77da15d; the server itself had no recipe, and the
internals did not mention it.

Decisions.

- `tools/mcserver.py setup-carpet <server-dir>` builds the second server:
  the Fabric server launcher (loader 0.20.1, installer 1.1.2, as constants)
  from `meta.fabricmc.net` as `server.jar`, checked against the versions the
  jar declares in its `install.properties`; the newest Carpet release for
  the target version from Modrinth into `mods/`, checked against the
  SHA-512 the Modrinth API gives; the EULA; and `server.properties` from
  the same template as the vanilla server, on port 25598 with twelve
  players. `run` drives either directory. The launcher fetches the vanilla
  server jar on its first start.
- The shipped pack is unchanged: the second server observes vanilla
  behaviour with the mod present only to create players. D1 stands.
- Internals 6 documents the server, what a fake player cannot do
  (interaction clicks, dialog clicks, `any_block_use`, some statistics;
  `kill` disconnects rather than kills), the facts measured on it with
  their scenarios, and three pitfalls of measuring: a macro syntax error
  fails silently at expansion, `tick sprint` is cut short by the next
  command, and `advancement grant everything` unlocks 1,746 recipes and
  grows a player's NBT to 138 KB.
- Every `facts-events-*`, `facts-leave-*` and `facts-opt-*` scenario names
  its server and the generator of its pack in its header, so a report can
  be reproduced from the scenario alone.

Consequences. `tools/mcserver.py`, `docs/internals.md` 2 and 6, `README.md`,
the headers of 24 scenarios. Verified by building the server in a scratch
directory and running `facts-events-1.txt` on it.

Alternatives. A scripted client speaking the protocol: it would also cover
dialog clicks and interaction entities, but no maintained 26.3 client
library was at hand, and Carpet covers every fact v0.3 needs. Committing
the server directory: 60 MB of game jars under a license that forbids
redistribution. A `--carpet` flag on `setup` instead of a subcommand: the
two servers differ in jar, mods, port and player count, and a separate
subcommand keeps the vanilla path untouched.

## D37. Preparatory fixes for v0.3.0: spatial selector keys, `at this` on entity coroutines, storage across `await`, trailing comments (2026-11-02)

Context. Four defects found by writing programs against v0.2 and by the
framework test of D35, fixed ahead of the entry-point work of v0.3.0 (design item A2).
The spatial selector keys `x`, `y`, `z`, `dx`, `dy`, `dz` were read as
ranges (the game takes a single number), demanded `at` even when the
selector gave its own origin, and emitted a `const` on the right side as
its name, so a zone could not be written as a selector (#88); an entity
`async fn` could not declare `at this`, so every positional command
before its first `await` needed an `at this { }` block (#80, the shape of
`examples/02_rocket.seam`); the checker did not enforce spec 3.8's rule
that `nbt` locals and `float`/`string` parameters cannot be live across an
`await`, and the lowering rebound such parameters as scores (#79);
and a `//` comment could not follow a vanilla command on its line (#84).
The #52 survey counted whole-line `#` comments, which migration Step 1
turns into `//` lines: 17 of the 28 packs with functions have them (61%;
17 of all 50 packs). Vanilla has no end-of-line comments, so the survey
cannot show how often authors would write them.

Decisions.

- The six spatial keys take one number: a literal, or any compile-time
  constant expression (`x = X0 + 16`, `dx = SIZE - 1`), folded by the
  checker and written as a number. `FLOAT_KEYS` keeps the range keys
  (`distance`, `x_rotation`, `y_rotation`); `POINT_KEYS` holds the six.
  A selector that gives all three of `x`, `y`, `z` measures from that
  point and does not require `at`; `distance` or `dx`/`dy`/`dz` without
  the full origin still do. The dimension rule is unchanged: such a
  selector searches the execution dimension, so a box in another
  dimension is written inside `in <dimension> { }`. Spec 3.2, 3.11;
  syntax 8, 10.
- An entity coroutine may declare `at this` and nothing else in its row
  (a bare `at` or an `in` names a position no resume can restore; a global
  coroutine has no executor). Its body starts with
  `{ this: T, at: this }`, the row of every resume. The caller needs only
  the executor: the lowering adds `at @s` to a `start` and to a direct
  call of such a coroutine, as the wake dispatch already does; an
  `await f()` inlines the body and must have the position itself.
  `examples/02_rocket.seam` and the tutorial drop their `at this { }`
  blocks. Spec 3.8; syntax 4.
- Spec 3.8's rule is enforced by a liveness walk, and its wording is
  sharpened: a storage-backed name (an `nbt` local, a `float` or `string`
  parameter) is rejected when an `await` lies between its definition and
  a use. That covers a parameter read after the first `await`, a local
  declared before a loop that awaits and read inside it, and a `while`
  condition or range bound read after the body's await. A local declared
  and consumed between two awaits is allowed even inside a loop that
  awaits (nothing of it survives a suspension), which is what
  `examples/09_raytrace.seam` does; the earlier wording ("or inside a
  loop that awaits") would have rejected it. The name scan the lowering
  used for per-entity scores moves to `seam_syntax::names` and is shared.
- A ` //` preceded by whitespace, outside quotes (`"` and `'`) and
  outside `{ }` and `[ ]`, ends a vanilla command and starts a comment.
  The `//` of a URL sits inside quoted text or a JSON component and is
  never preceded by whitespace at depth zero. Syntax 6.1.

Consequences. `seam-mc` (`selector.rs`), `seam-syntax` (`parser.rs`,
`names.rs`), `seam-check` (`expr.rs`, `symbols.rs`, `lib.rs`),
`seam-lower` (`selector.rs`, `expr.rs`, `coroutine.rs`, `stmt.rs`); the
probe `tools/programs/zone.seam` with `tools/scenarios/zone.txt`;
`examples/02_rocket.seam` (its golden output changes: the start function
no longer wraps its commands); `docs/spec.md`, `docs/syntax.md`,
`docs/tutorial.md`. Output of every other program is unchanged.

Alternatives. A `region` declaration (the earlier roadmap): rejected by
D35; a zone is six constants over these keys. Requiring `at this` from
the caller of a coroutine declared `at this`: correct but the friction the
issue describes, and the wake dispatch already supplies the position, so
the start does the same. Keeping the blanket "inside a loop that awaits"
rule: rejects a correct program (the raytrace example), against the v0.2
rule that correct programs are not refused.

## D38. Several files: `import "<path>"`, one namespace per pack, `namespace` optional in imported files (2026-11-02)

Context. A program was one file ([#9](https://github.com/nusu-github/seam/issues/9),
reserved since the first syntax document). The wave arena of v0.3.0 is three
files, and the frameworks of D35 are library files (`zone.seam`,
`bs_math.seam`) that a pack imports unchanged. The design questions of #9
were the unit of a namespace, what an import brings in and how names are
scoped, and how the checker and the CLI take several files
([#95](https://github.com/nusu-github/seam/issues/95)).

Decisions.

- One pack, one namespace; files are modules. The root file (the one given
  to `seam build`) must declare `namespace`; a file read through `import`
  may omit it and inherits the root's, or declare the same one (another is
  an error). Public names (3.10) are unchanged. There is no second
  namespace in a pack: another pack is reached through `extern`.
- `import "<path>"` stands at the top of a file after `namespace`, names a
  file relative to the importing one with `.seam` optional, is transitive,
  reads each file once and allows cycles (names resolve after every file
  is read). An `import` after an item is an error, as is a file importing
  itself or naming a file that cannot be read; each is reported at the
  import.
- One name space for the pack: every declaration is visible from every
  file, a duplicate across files is the same error as within one, and
  there is no `pub` or file-private declaration (a shipped map does not
  need it, and public names are bare, so hiding would not hide from other
  packs; a `static` qualifier can be added if a framework needs working
  names that do not collide).
- `tick`, `load` and the later entries may appear in any file; bodies are
  concatenated in file order, an imported file's before the importer's
  (the `import` reads as if replaced by the file's text), and the
  documents advise not to depend on it.
- One address space for all files. `SourceMap` (`seam-base`) places file
  `k` at `base_k`, with `base_{k+1} = base_k + len_k + 1`; `parse_at(file,
  base)` offsets every span and keeps its text indices local; `Span` stays
  two `u32`s and `Copy`, so the `HashMap<Span, _>` side tables of the
  checker and the lowering are untouched. `diag::render_map` draws each
  label in the file its span lies in. The loader (`seam::load`) reads
  through a closure, so the library does no I/O and tests feed files from
  memory; it joins the items of every file into one `Module` under the
  root's namespace, which the checker and the lowering take as before.
  `Module.namespace` is optional at the AST level; the checker rejects a
  module without one.

Consequences. `seam-base` (`source.rs`, `diag.rs`), `seam-syntax`
(`import` keyword, `Item::Import`, `parse_at`), `seam-check` and
`seam-lower` (optional namespace), `seam::load`, the CLI (`check`,
`build` and `cost` take the root), `tools/programs/multi/` with its golden
test and `crates/seam/tests/load_rules.rs`; spec 3.10, syntax 2, 10 and
11, tutorial 7, internals 1. Output of every existing program is
unchanged.

Alternatives. One namespace per file, mangled across files: a second
namespace needs a rule for objectives and tags scoped by `<ns>.`, and no
program has asked for one. A module name form (`import waves`) or a
directory import: the relative path is what the author knows, and a
directory read makes the file set implicit. Spans with a file id: every
span-keyed table and every span construction changes for the same result.
Shifting spans after parsing: a visitor over every AST node, easy to miss a
field; offsetting at the thirteen construction sites is smaller and the
parser's text indices stay local.

## D39. Event handlers: `on Player.<event>` through advancement rewards, with an escape hatch to any trigger (2026-11-02)

Context. A program's only entry points were `tick`, `load` and the wake-ups
of coroutines, so a map's reaction to a player's action was a poll in
`tick` ([#7](https://github.com/nusu-github/seam/issues/7), the first gap
the v1.0 roadmap named). The game pushes a player's actions through
advancement triggers, whose reward function runs as the player; measured on
2026-11-02, a reward runs with `{ this: Player, at: this, in: the
player's dimension }`, as its own chain of `1 + lines`, any number of times
per tick once revoked. The condition shapes of 26.3 were read off the
server the same day (`facts-events-9.txt`): a condition is one loot
condition object keyed by `type`; the entity predicate's `type` now names a
sub-predicate, so the entity type filter is `entity_type`; `entity_tags`
exists and fires for a scoreboard tag alone; `block_state_property` is
gone and a block filter is `location_check`; one unparsable advancement
aborts the server start. The firing order of two advancements on one action
is neither declaration nor alphabetical order. A number in a `custom_data`
item predicate is read into the smallest NBT type (`1` becomes a byte) and
compared by type, so the probe's item carries `1b`.
[#89](https://github.com/nusu-github/seam/issues/89) holds the design.

Decisions.

- `on <Class>.<event> [filter] [at this] [cost <= N] { }` is a top-level
  item; `Class` is `Player` or a class derived from it, and a mob class is
  refused (the game pushes nothing for a mob; its state is polled). The row
  is fixed, `{ this: Class, at: this, in: any }`; `cost` is the only
  clause; `await` is an error; `return` leaves the handler. `on`, `of`,
  `by` and `advancement` are words, not keywords: a parameter named `on`
  (`08_hanoi.seam`) still parses, and a handler is the word `on` followed
  by a class name and `.` at the start of an item.
- Eleven presets, chosen because they fire on an action, fire again after
  a `revoke`, and their filter maps onto the trigger's conditions: `kill of
  T`, `killed by T`, `hurt by T`, `consume <item>`, `place <block>`,
  `use_on <block>`, `inventory`, `dimension <dim>`, `sleep`, `tame`,
  `trade`. Not presets: `player_hurt_entity` (the victim is unreachable
  from the reward), `using_item` and `enter_block` (fire every tick while
  they hold), `location` (a 20-tick poll).
- The escape hatch `on Player.advancement <trigger> [`<conditions>`]`
  takes any trigger id and its conditions as JSON in backticks, emitted
  verbatim after a JSON syntax check, so that a framework reaches every
  trigger of the version without a compiler change (D35's foundation test).
  A per-tick trigger through it is a poll and is documented as one.
- Each handler is its own hidden advancement
  (`data/<ns>/advancement/on/<event>_<n>.json`, no `display` or `parent`)
  with the reward `<ns>:on/<event>_<n>`, whose first line revokes it, so the
  next action fires again whatever the body does (including an abandoned
  entry check in a debug build). Bodies are not merged into one advancement:
  the game does not promise an order, so Seam does not either. The class
  filters are `entity_properties` over `entity_type` and
  `entity_tags.all_of = ["<ns>.<Class>"]`: the class tag the selectors use,
  with no NBT read. `hurt by T` puts the attacker's predicate in
  `damage.source_entity`.
- In the compiler a handler is a function: the symbol table makes a
  `FnDecl` of it (no parameters, the fixed row, at most `cost`) and refers to
  it as `FnRef::Handler`, so the checker, the call graph, the recursion
  frames, the debug entry checks and the cost budget treat it as one. The
  lowering adds the `revoke` line and the advancement JSON; `Program`
  gains `resources` (files the compiler owns besides functions), the
  emitter writes them, and `seam build` owns and clears
  `data/<ns>/advancement/on/` as it does `function/` (D31).
- `seam cost` prints a handler's chain as `1 + body`, the cost of one
  occurrence; the per-tick table that separates occurrence-paid entries from
  per-tick ones is the `--tick` work of
  [#94](https://github.com/nusu-github/seam/issues/94).

Consequences. `seam-syntax` (`Item::Handler`, `HandlerDecl`, the `#`
token with its comment hint moved into the parser), `seam-check`
(`FnRef::Handler`, `EVENTS`, `HandlerMeta`), `seam-lower`
(`handler_resources`, the `revoke`), `seam-mir` (`Program.resources`),
the CLI (`OWNED_DIRS`); `tools/programs/events.seam` with
`tools/scenarios/events.txt`, `tools/gen_events2_pack.py` with
`facts-events-9.txt`; spec 3.2, 3.9, 3.10, 3.12; syntax 1, 2, 10;
internals 3.1, 6. Output of every existing program is unchanged.

Alternatives. `on player.use_item(victim: Zombie)` with the conditions as
parameters (#7's sketch): the reward cannot reach the other party for
`player_killed_entity`, so a filter is a condition, not a value. One
advancement per event with the handlers' bodies in order: the game's
firing order is not declaration order, so the order would be a lie.
Filtering the class in the reward (`execute if entity @s[tag=...]`)
instead of the condition: the reward would run and revoke for every
player, paying `2` per non-matching occurrence; the condition is evaluated
by the game and costs nothing measurable. A class filter through `nbt`
(`{Tags:[...]}`): serializes the player on every evaluation (9 µs and up);
`entity_tags` is free.

## D40. Scanned events: `death`, `join`, `leave`, `stat`, `on trigger`, and a client that can die (2026-11-02)

Context. [#90](https://github.com/nusu-github/seam/issues/90) is the second
layer of the events: the game keeps a score up to date and Seam reads it once
per tick. The design assumed three things that a real client shows to be false
or undecided. `tools/scenarios/facts-events-10.txt` and `-11.txt` measured them;
a Carpet bot disconnects when it dies, so `tools/mcclient.py` was written, a
client of protocol 777 that stays connected on the vanilla server, dies, waits on
the death screen and clicks Respawn.

Decision.

- **Every scanned handler runs for a live player.** `@a` selects a player on the
  death screen and `deathCount` is written at the death, so a scan with `@a` runs
  on the next tick for a dead player, where a `tp` or an `effect` is lost with the
  body. `@e` skips a dead player, and `@e[type=player,...]` costs what `@a` costs:
  the `type` option clears `includesEntities` and the selector walks the player
  list. The scan uses it for every event, not just `death`, because a fatal stat,
  a `/trigger` typed on the death screen and a return of a player who quit there
  would lose their effects the same way. They wait in their scores for the respawn;
  a player who never clicks Respawn runs none of them.
- **A trigger rests at `0`.** `scoreboard players enable` makes an unset score `0`,
  which a selector `=-2147483648..` matches, so the design's "rest unset, match
  every value" fires every tick. The score rests at `0` and `set 0` is the one
  value that cannot be told from nothing: choices count from `1`. Without a
  parameter the scan is `1..`; with one a second line takes `..-1` too, which
  costs one command per tick while nobody is negative. `/trigger` is player input:
  a non-op may send any value, which the handler has to treat as input.
- **One reader per score.** The design's one line per handler with the reset in
  the handler would run only the first of two handlers, because the first reset
  hides the score from the second line. A single `Player` handler resets the score
  itself and is called directly, which is what an expert writes;
  anything else goes through `_ev/death` or `_ev/stat_<n>`, which resets for every
  player and calls in declaration order. Filtering the scan by class would leave a player's
  old death in the score, to fire the tick they become a `Hero`.
- **One handler per trigger name.** The name is a declaration, as a function's is.
  A handler that wants several effects calls them. Allowing several is a later,
  compatible change.
- **A criterion is checked against the release.** A wrong criterion makes the
  whole `load` function fail to load, silently. `seam_mc::parse::criterion_problem`
  checks the shape, the stat type and the name against `minecraft:stat_type`,
  `minecraft:custom_stat` and the block, item and entity registries, and the
  `objective_criteria` argument of a vanilla `scoreboard` line goes through it too.
  `stat` refuses the criteria it could never reset. Its objective is named after the
  criterion, not numbered, because an objective stays in the world with the
  criterion it was created with.
- **A function's path.** A capital in a name makes a path the game cannot load, and
  a line that calls it fails to parse, which takes the whole caller away: `fn fooBar`
  is now an error, as is `on trigger Menu`. Two functions on one path, as with a
  class `On` and the handler `on/death_0`, are an error too, where one file used to
  replace the other.
- **A score is settled before its handlers.** The reset comes first, and in
  `_ev/back` the generation and `leave` too, with the old generation kept in a
  register for `leave`. A handler that kills the player, or a chain cut short, must
  not run the handlers again on the next tick.
- **`join` and `leave`** are as designed: a generation in `#$epoch`, advanced by a
  `load` that sees nobody, and `leave_game`. `leave_game` counts a closed
  connection, a kick and a keep-alive timeout, and not a server stop with a player
  online. `MinecraftServer.runServer` sets `isReady` only after its first tick,
  which is when `#minecraft:load` runs, and a single-player client waits for it to
  connect; that integrated-server order is read from the code, not measured.

Consequences. `HandlerFilter::{Criterion, Trigger}`, `HandlerMeta::scanned`,
`crates/seam-lower/src/events.rs`; registries `custom_stat` and `stat_type` in
the embedded data; `mcserver.py` runs `!client` lines;
`tools/programs/events2.seam` with `tools/scenarios/events2*.txt`; spec 3.12;
syntax 9, 11; internals 3. Output of every existing program is unchanged, except
that a vanilla `scoreboard objectives add` with an unknown criterion, and a
function name with a capital, are now refused.

Alternatives. `@a` with a second score that tells a live player:
`time_since_death` is exact, but it is an objective more, for `death` alone; the
`health` criterion is written in the player's tick, so a kill from an earlier
pack's tick function would see the old health. A sentinel rest value
(`-2147483648`) so that `set 0` could fire: a new player's `enable` still makes `0`,
so every player would need a third line per tick to be set to the sentinel, and
`/trigger <name>` (add 1) would hand the handler a value near the sentinel.

## D41. `on change <score field>`: a poll against a shadow score (2026-11-02)

Context. [#91](https://github.com/nusu-github/seam/issues/91) is the third layer
of the events. The game pushes nothing for a mob's state, so a change of a `score`
field is found by comparing with last tick's value. D21 item 5 asks that the poll
not be hidden.

Decision.

- `on change <field> [at this] [cost <= N] { }` is a member of an `entity`; the
  field is a `score` field of the class or an ancestor. The row is
  `{ this: Class, at: this, in: any }`, as for every handler.
- Per field and watched class, in `<ns>:tick` after `_ev/scan`, one line:
  `execute as @e[<class>,scores={f=-2147483648..}] unless score @s f = @s <ns>.prev.f at @s run function ...`.
  An unchanged instance pays one command. What fires first keeps the shadow's value
  in a register and copies the field into the shadow, then runs the handlers in
  declaration order: the single handler of a field and class holds these lines
  itself, and otherwise `_ev/change_<class>_<field>` holds them and calls the
  handlers, a subclass's behind its tag.
- **The shadow is settled per instance and first**, not in a copy line after the
  handlers as the issue had it, which a review found wrong in four ways: the copy
  absorbs a handler's write to the field, on this instance or another; it does not
  select a player a handler killed, who then fires again on every respawn; and a
  chain cut short before it repeats every handler of every instance on every tick,
  starving the rest of the tick. Settled first, a write is a change on the next
  tick, and a firing happens once.
- **An unset field does not fire.** The `scores` key leaves it out: `operation`
  creates a missing source as 0, which would lose its declared default and silence
  the debug report of an unset field.
- `old(<field>)` reads the register, and in this body nothing else: only that field
  is kept. Not inside `for` or `if let`, where the name means another entity's field,
  and not when a local hides the field. Edges are written with it
  (`if hp < old(hp)`), so there is no `R_TRIG` construct.
- `summon` copies after its block, and `attach` does so only if the shadow is unset,
  because an instance watched through another class still has a change to report.
  The block is in a function of its own when there is a shadow, so that leaving it
  early does not skip the copy.
- In the compiler the parser makes each `on change` an item after its entity, a
  handler like the others (`FnRef::Handler`). `EntityDecl` does not change, so a
  program without the construct keeps its output and its build id.

Consequences. `HandlerFilter::Change`, `HandlerTarget::Change`,
`Lowerer::change_scan`, `shadow_copies`; `tools/programs/changes.seam` with
`tools/scenarios/changes.txt`; spec 3.12. Output of every existing program is
unchanged.

Alternatives. A copy line after the handlers (the issue): see above. Copying in
each handler: the second handler would see no change. A second shadow that holds
the value before the scan, to keep a copy line: one more objective and one more
command per instance per tick for what settling first gets free. An `nbt` field: it
has no shadow score, and a per-tick read of its storage is what the price tags warn
about (#96).

## D42. `every <time> { }`: a periodic entry point over `schedule` (2026-11-03)

Context. [#92](https://github.com/nusu-github/seam/issues/92). A watch that does not
need every tick is the usual case in a distributed world, and a `schedule` costs
little: 100 self-rescheduling functions took 0.03 ms per tick (measured 2026-11-02),
a counter in the tick function 0.05 ms.

Decision.

- `every <time> { }` is a top-level entry with `tick`'s row and `tick`'s limits.
  Each block is `<ns>:every/<k>`, in file order, and several of one period stay
  separate functions. `every` is a word, not a keyword, as `on` is, so a name
  `every` still parses; the entry is the word followed by a time.
- The function's first line is `schedule function <ns>:every/<k> <time> replace`,
  so that a body cut short by the chain limit does not stop the period, and the
  rest is the body. `cost` prints one firing, `1 + body`.
- `load` has `schedule function <ns>:every/<k> <1 + k mod period>t replace`, with `k`
  counted among the blocks of that period, before the user's `load` blocks, which
  may return early or run out of chain. The phases spread blocks of one period over
  its ticks; coprime periods still coincide, which is arithmetic. `replace` keeps a
  `/reload` from doubling them.
- **Every `load` restarts the period, and this is documented, not hidden.** A block
  fires within its phase of each `/reload` and server start, with no player online
  at a start; a period longer than the time between restarts never completes. To
  hold a period across them, the compiler would stamp the game time on every firing
  (3 commands) for a check in `load`, a price every block pays for what a few need;
  a marker without the stamp would leave a block stopped for good once its pack is
  disabled across its due tick. The admission test asks for what an expert writes,
  which is this; a body that needs the long period keeps it with `time query`.
- No `schedule clear` for a block that was removed, against the design:
  `FunctionCallback` looks the function up and does nothing if it is gone, so the
  pending entry fires once to no effect and does not come back. The storage entry
  for the old count that the design proposed would be a cost for nothing.

Consequences. `Item::Every`, `Lowerer::every_functions`;
`tools/programs/every.seam` with `tools/scenarios/every.txt`; spec 3.12; syntax 1.
Output of every existing program is unchanged.

Alternatives. A counter in the tick function: pays every tick and shows in the
tick's chain. `every 1s as Grunt`: decided against on 2026-11-02, a `for` in the
body says the same and shows its scan.

## D43. `seam cost --tick` and `seam build --chain-limit` (2026-11-03)

Context. D21 item 3 and [#94](https://github.com/nusu-github/seam/issues/94). With
the entries of v0.3 the question is no longer the chain of one function but what
one tick costs in total, and where the time that no chain shows goes.

Decision.

- `seam cost --tick` adds `chain_cost` up by entry point, from what the lowering
  records (`Program::periodic`, `events`, `tick_generated`, `assumes`). `<ns>:tick`
  is split into `_ev/scan`, `on change` and the user's blocks, whose sum is the
  function's chain. Coroutine `.wake` and `.poll` rows count as if due on this tick:
  a worst case, as every chain here is. `every` is printed as `(cost) / period`, and
  the total keeps those fractions apart, exactly, instead of rounding them.
- **`scans per tick`** counts the evaluations of selectors that walk every loaded
  entity: `seam_mc::selector::scans_world`, over modifiers, entity conditions and
  the text of raw commands, multiplied by the forks around them. Not a scan:
  `type=player` (the player list), `limit=1` on `@e`, a bound `distance` and a box
  (the chunk index). A bound `distance` is new against the design, which named only
  `x,y,z,distance`: `EntitySelectorParser` makes an `AABB` from any upper bound. A
  `limit=1` with a `sort` order is a scan: `getResultLimit` stops early only in
  arbitrary order.
- Rows show the selector as generated, not a shorthand `|Grunt|`, so that a term
  can be pasted into `assume count(...)`. With `assume` clauses, a `with assume` row
  substitutes the largest bound of each selector they name, for the whole program,
  because a clause holds only for its own function and the report is a worst case.
  There is no `--assume` flag: the clauses are already in the source. A row that
  recurses makes the totals say `+ unbounded`, since they are then lower bounds.
- `per event` lists every handler, not only the action handlers as the first text
  said: what one firing costs is the question for all of them. Only an action
  handler is paid there alone.
- No time column: time is not a contract (D21), and the scan count is what points
  at it.
- `--chain-limit N` adds a function `_rt/chain_limit` with the gamerule, first in
  `#minecraft:load`, after the lowering, so `cost` clauses are untouched. Not a line
  of `load`: a chain reads the limit when it starts, so the running `load` would stay
  under the old one on the first load, and each function of a tag is its own chain.
  The value is limited to 32 bits. `seam cost --tick` warns when the constant total
  with the `assume` bounds is above the limit.

Consequences. `seam_mir::tick::tick_report`, `Cost::substitute`, `world_scans`,
`Program::set_chain_limit`; `tools/programs/long_chain.seam` with
`tools/scenarios/chain-limit-flag.txt`; `--tick` snapshots of `examples/` and the
event probes; spec 3.9, syntax 12. Output of every build without the flag is
unchanged.

Alternatives. A `Grunt.change (hp)` row per class and field: the lines are one
run in the tick, and their chain is one number. A rounded decimal for `every`:
`4 / 5` is exact and says the period.

## D44. `when` guards, and a fork's tests in its selector (2026-11-03)

Context. [#93](https://github.com/nusu-github/seam/issues/93). The chain
measurements of 2026-11-02 (`facts-opt-1.txt`) put a fork's test on the fork line
or in the selector far below the same test inside the body: 100 entities with 10
passing cost 241 with the test in the body, 42 on the fork line, 41 in
`scores={}`. A guard should be written once, on the function, and a fork should
not pay for the entities it skips.

Decision.

- `when <expr>` sits between the return type and the row of a synchronous method
  or `as <Class>` function. The guard is what a selector can test of `this`,
  joined by `&&`: a score field against a constant, a `bool` score field, a tag
  field, `!` on a tag. An unset score fails every test, as in a selector, so `!`
  on a score test, `!=` and `||` are errors with an `if` as the help, and the guard
  means the same in a selector, on the call and on the callee's first line.
  Tests of one field intersect, and a guard no entity passes is an error.
- A failed guard skips the body and yields 0. A `float` or `string` result has no
  0 to yield, so those functions take no guard; nor does an `async fn` (its guard
  would have to hold at every resume, which waits for v0.4).
- The callee starts with `execute unless <guard> run return 0`, before the debug
  entry checks (a function that is not called breaks no contract), so another
  pack's `function` line meets it. A call whose result is not used also tests it
  at the call; a call used as a value does not, since the callee's `return 0` is
  its result and a failed `if` under `execute store` would leave the target as it
  was.
- **The hoisting is a rule of the fork, not of `when`.** `execute` applies each
  subcommand to every source before the next (`BuildContexts.execute`, read off the
  26.3 jar), so `execute as Q if score @s f matches 1 run X` tests all of Q before
  X runs for any, as `@e[...,scores={f=1}]` does. `Lowerer::fork` therefore moves
  the executor's tests that a selector can write from a body of one command into
  the selector. That covers the guarded call of the design, the `if` of the
  design, and `attach`'s test, with one rule, and changes the meaning of none:
  the tests were already made before any body ran. The design restricted the
  call to side-effect-free arguments; a per-entity argument makes the body a
  function, and the test stays inside, so the rule needs no list of pure forms.
  The scan stops at `if function` and raw tests, which may have an effect.
- A selector with `limit` or `sort` keeps its tests outside, since it picks among
  the entities that pass them; so do `@p`, `@n`, `@r` and `@s`.
- `assume count(q) <= k` bounds any selector that narrows `q`: `q`'s arguments
  with more `tag=` arguments and score tests inside `q`'s
  (`seam_mc::selector::narrows`). The design asked only for the narrowed fork to
  keep its base's bound; comparing the selectors instead of recording the base
  also covers a narrower query the user writes. The cost check, the tick report
  and the debug recheck use the same lookup, and the recheck is chosen by the
  fork's selector after its tests moved, the one the cost check bounded. A
  `scores={...}` written out with an objective twice is read as vanilla reads it,
  by its last range.
- A selector writes each objective once. Vanilla reads `scores={...}` into a
  `HashMap`, so `scores={hp=5..,hp=..10}` tested only `..10`: tests of one field
  now intersect, which hoisting needs and which fixes selectors written with two
  comparisons. Tests that leave no value are an error, `5 < hp < 6` among them,
  which used to write `hp=6..5`, a range vanilla refuses to read; so are a score
  test beyond 32 bits (`hp > 2147483647`) and a range of another key with no
  value in it (`0.6 <= distance <= 0.5`). A rotation's range is exempt: vanilla
  reads `y_rotation=170..-170` as the arc across 180.
- `FnDecl`'s `Debug` prints `guard` only when there is one, so the build id of
  every existing program is unchanged.

Consequences. `seam_check::GuardTest` and `Checked::guards`; `seam-lower`'s
`guard.rs` (`guard_conds`, `guard_return`, `narrow_fork`);
`seam_mc::selector::{narrow, narrows, scores_arg}`, `seam_mc::range::{int_range,
parse_int_range}`, `seam_mir::cost::bound_of`. Output changes where a fork's one
command tested its executor: `changes.seam` (`scores={pass_on=0}`) and the
`attach` of `loops.seam`; no example changes, against the design, which expected
`10_boids.seam` to (its forks assign or call without a guard). Probe
`tools/programs/when.seam` with `tools/scenarios/when.txt`: on the vanilla server,
with 100 markers, 10 passing and 2 of those tagged, each form runs the body for
the entities that pass, a failed guard's value is 0, and under a limit of 100 the
hoisted fork finishes where the same test inside the body is cut short. Spec 3.5,
3.7, 3.9; syntax 4, 8; internals 3.4.

Alternatives. A predicate file for the guard: `predicate=` costs 0.5 µs per
entity more than `scores=` (measured), and inline predicates cannot go in a
selector. Hoisting only the forms the design listed: the rule over MIR is smaller
and its condition, one command under the fork, is what makes it exact. Recording
the base selector of each narrowed fork in `Program`: it serves only the forks
the compiler narrows.

## D45. Selector range keys: one argument a key, no negative end, both rotation ends (2026-11-03)

Context. The review of D44 found four older defects in how a selector's range
keys and score tests reach vanilla, each read off the 26.3 jar and confirmed on
the server (`tools/scenarios/ranges.txt`). `EntitySelectorOptions` refuses an
option already set ("Option 'distance' isn't applicable here"), so
`distance <= 5, distance >= 1` wrote a function that does not load, and so did a
`scores = {...}` next to a score field's test, which wrote two `scores`.
`distance` and `level` refuse a negative end ("Distance cannot be negative",
"Level shouldn't be negative"), and `level < 0` wrote `level=..-1`. The rotation
keys read their ends with `MinMaxBounds$FloatDegrees`, and
`EntitySelectorParser.createRotationPredicate` takes an open low end as 0 and an
open high end as 359, wraps both and the entity's angle into -180..180 with
`Mth.wrapDegrees`, and reads a low end above the high end as the arc across
±180: `x_rotation <= 0` wrote `x_rotation=..0`, which matched a pitch of 0 only,
`x_rotation >= 0` (`0..359`, wrapped to `0..-1`) every pitch but those between -1
and 0, and `-180 <= y_rotation <= 180` matched a
yaw of -180 only. And `if hp > 2147483647` in a body wrote
`matches 2147483648..`, which vanilla refuses ("Invalid integer").

Decision.

- Tests of one key intersect into one argument, as D44 made the tests of one
  score field do: `distance` and `level` keep the greatest low end and the least
  high end, and a `scores = {...}` written out joins the score fields' tests,
  read as vanilla reads it (blanks and an optional comma between entries, the
  last range of an objective written twice; an end beyond the 32 bits is written
  as the 32-bit end). An intersection with no value is the error "this selector
  matches no entity".
- `distance` and `level` are never negative: a negative high end matches no
  entity, and a negative low end is raised to 0. The key stays even when its
  range becomes `0..`, since `distance` keeps the selector in the execution
  dimension (`setWorldLimited`) and `level` keeps it to players
  (`setIncludesEntities(false)`).
- A rotation is an angle inside the key's extent: the pitch in -90..90, where
  `Entity.setXRot` clamps it, and the yaw in -180..180, where the predicate wraps
  it, 180 and -180 being one direction. Its ends are taken as vanilla reads them,
  as `float`, and written as that `float`, so that `10.0000001 <= y_rotation <= 10`
  is one direction (`y_rotation=10`) and vanilla compares the very ends the
  compiler did. An end beyond the extent is an error. Both ends are written,
  an open one as the end of the extent, so the ends vanilla puts in for an open
  one never apply; a range over the whole extent leaves the key out, since
  `y_rotation=-180..180` wraps to one direction. A range from a higher to a
  lower end keeps D44's reading, the arc across 180, for both keys: the only way
  one selector can test the yaw's arc across 180, or the pitch's two steep ends
  (`45 <= x_rotation <= -45`). A second test of a rotation key is an error: an
  arc and a second range can leave two arcs, which one vanilla range cannot
  write.
- In a body, a score test that no 32-bit score passes (`hp > 2147483647`,
  `hp < -2147483648`) lowers as the constant false does, and its negation as the
  constant true. In a selector and in a `when` guard the same test stays an
  error: a selector or a guard that no entity passes is a mistake, while an
  expression may be constant like any other.

Consequences. `seam_mc::range::key_range` replaces `bound` and `between`;
`seam_mc::selector::score_tests` reads a `scores` value for the lowering and for
`narrow`. `Lowerer::selector` gathers each range key's tests and writes the key
once, where its first test stood; the score tests still go last. Only the forms
above change: no example's or probe program's output does. Probe
`tools/programs/ranges.seam` with `tools/scenarios/ranges.txt`: on the vanilla
server the old forms are refused, or match 1, 6 and 1 of six markers at known
rotations; the compiled ones match 3, 4 and 6 as the source reads, the arcs
across 180, the distance ranges and the joined `scores` included, and
`level=0..10` loads. Syntax 8; internals 2. Left for later: a `for` loop whose
constant bound is -2147483648 writes `matches ..-2147483649`, and a repeated
point key (`x = 0, x = 5`) or `limit` is passed through, both refused by
vanilla too.

Alternatives. An error for a repeated range key: the score fields already
intersect, and two tests mean both. Clamping a rotation end beyond the extent:
`0 <= y_rotation <= 360` reads as the whole circle to one reader and, clamped, is
half of it, so it is refused. A reversed rotation range as no value: the arcs
across 180 could not be written, and "matches no entity" would be false of a
range vanilla matches. Intersecting rotation ranges as arcs, or the pitch's
plain ranges only: the result can be two arcs, and one test of each rotation
key costs a user nothing.

## D46. Price tags on NBT in per-tick code (2026-11-03)

Context. [#96](https://github.com/nusu-github/seam/issues/96). Measured on
2026-11-02 (`tools/scenarios/facts-opt-*`): one NBT test on a player costs 9 µs
plus 0.3 µs per unlocked recipe, over 500 µs with every recipe unlocked, the
same in a tick function and in a `tick`-trigger predicate; another entity's NBT
about 3 µs; a statement on an `nbt` field 2 to 6 µs per entity through the
macro of its record, more above 8 entities; a score 0.3 µs. The chain cost of
3.9 counts each of these as one command, so the thinness test of D35 needs
another way to make them visible where they repeat.

Decision.

- The checker records, during its walk, every access of NBT and every call
  with the unit it runs in (a function, `tick`, an `every` block by its period,
  the condition of an `await until`), then follows the calls from the units
  that run every tick: `tick`, `every` under `20t`, every `await until`
  condition (the `.poll` tests it each tick), and the handlers that can fire on
  consecutive ticks, `on change`, `on Player.stat`, and the action handlers on
  triggers the game tests every tick (`minecraft:tick`, `location`,
  `using_item`, `enter_block`, `slide_down_block`, `levitation`,
  `ride_entity_in_lava`), which revoke themselves and fire again. A call, an
  `await f()` and a `function` line (with `schedule function`) are edges. A
  `start f()` and `await f()` are edges to the coroutine's first segment,
  which runs in the caller's chain, and so is a `function` line naming a
  coroutine: every statement reachable without a wait, since `coroutine.rs`
  leaves the chain only where a wait runs. The checker reads each statement
  for whether some path reaches the next one without a wait and whether some
  path returns without one; a `return` in an awaited coroutine continues the
  caller, a `for` whose constant bounds give at least one iteration and
  whose body waits on every path ends it, a `match` needs a `_` arm to, and
  a callee the
  walk has not reached yet is found by its name. `every`
  of `20t` or more is a root
  of its own, which runs at most once a second.
- An access is a selector with `nbt = ...`, the entity target of `data
  get|merge|modify|remove entity`, `data modify ... from entity`, `execute
  if|unless data entity`, `execute store result|success entity` and
  `function <id> with entity`, and a read or write of an `nbt` field. The scan
  follows `execute ... run` and `return run`, and reads a selector whose `nbt=`
  value holds a `${...}` splice or that a constant splice spells, and the
  selectors of a message or a text component; selector strings in single
  quotes and in escaped quotes are read as
  vanilla reads them (`StringReader.readString`). `execute store ... entity` is included because
  `ExecuteCommand.storeData` calls `DataAccessor.getData` and `setData`, a
  serialization and a load of the whole entity, like `data modify`.
- Whose NBT it is: `@a`, `@p`, `@r` and `type=player` (or a class derived from
  `Player`) are players; another `type` or class is not; `@s` is the executor's
  class, or the selector of the `execute as` it follows; `@e` with no `type`,
  the root `Entity` class and the executor after `execute on` may be either;
  the entity of `execute summon` is not a player.
- A player's NBT in per-tick code is an error; reached only from an `every` of
  `20t` or more it is a warning. Any other access is a warning, with a note when
  the entity may be a player. The accesses of one `nbt` field in one unit make
  one warning, with the other sites as labels. Each diagnostic ends with the
  chain of calls from its root, ``this runs every tick: `tick` → `update` →
  `Bird.fly` ``.
- An unchecked line is not parsed, so it has no price tag: the escape hatch the
  design asked for. No syntax, AST node or lowering changes, so no build id
  and no pack does.
- An `nbt` field in a selector comparison (`@e[Mage, mana > 1]`) is an error.
  It used to compile to a score test of an objective that does not exist,
  which matches no entity, and it was the one read of a field the price tags
  could not see.

Consequences. `seam_mc::command::Needs` gains `nbt: Vec<NbtAccess>`, read by a
walk that follows `execute as`, `on` and `summon`; `seam_mc::selector` gains
`has_nbt` and `selects_players`. The pass is `seam-check`'s `price.rs`
(`per_tick_nbt`), after `async_cycles`; `FnCtx` carries the `Unit`. Three
examples now warn, as they should: `03_slime_king` reads a slime's `Health`
and merges its `Size` from `tick`, `05_wisp` turns its `nbt` angle every tick
(one warning, five sites), and `10_boids` writes `Pos` with `execute store` per
bird per tick. Spec 3.4, 3.9, 3.12; syntax 6.1. Left for later: a coroutine
whose loop awaits `1t` runs a later segment every tick, which no root covers,
nor a function that reschedules itself every tick; a text component that
reads NBT; `for p in @e[type = player]` binds the root `Entity` class, so its
NBT gets the warning and not the error; a `let` of an `nbt=` selector is priced
where it is written, used or not; a write to a player's NBT, which vanilla
refuses in any context ("Unable to modify player data"), could be an error
everywhere.

Alternatives. The check in the lowering, whose call graph exists: it has no
warnings channel, lowers each program twice in the tests, and has no node for
`tick` or `every`. The literal "handlers of `_ev/scan`" of the design as roots:
`death`, `join`, `leave` and `on trigger` fire once per occurrence, and only
`on change` and `stat` can fire on consecutive ticks. `start f()` as no edge:
the start function runs the first segment in the caller's chain, which the
review of this item showed with a player's NBT read on every tick unflagged.
`stat` roots by criterion (a death count fires once per death): a criterion
that counts kills or deaths can still count on consecutive ticks, and the
rule stays one line. Leaving out `execute
store ... entity` to keep `10_boids` quiet: the store serializes the bird three
times a tick, which is what the warning is for. One warning per site: `05_wisp`
would print five for one field.

## D47. `extern fn` and physical names `in "..."` (2026-11-03)

Context. [#35](https://github.com/nusu-github/seam/issues/35),
[#85](https://github.com/nusu-github/seam/issues/85). A call `function ns:x`
of another pack loses the row check of 3.2 and the cost of 3.9 at once: the
compiler cannot read the other pack, which may not be on disk, may be another
version on the server, and runs `execute` chains 3.11 does not model. The
other pack's objectives and tags are pass-through names, and a field could
only live in an objective or tag of its own name, so a library's registers
(`$x lib.in`) and a pack's dotted objectives could not be typed Seam values.
The Bookshelf scenario of #53 showed that the entry points of a real library
are function tags, and that many take macro arguments.

Decision.

- One spelling, `extern fn [#]ns:path() [-> int] [row] [cost <= N]`, the
  clauses in the order of `fn`; the `= ns:other` form of the issue is not
  added. No parameters, no body, no other clause (a parse error each). The id
  is read as one run of adjacent tokens from the source text, as a criterion
  is, and checked with `seam_mc::parse::resource_syntax` with a `:` required,
  so namespaces with dots and hyphens and paths with keywords read; a call is
  `ns:path(` or `#ns:path(` at the start of a statement or a primary. A `/`
  or `..` before the `:` cannot be in a namespace and ends the run there
  (`a/ns:f()`, `0..ns:f()`); a `-` can, so `a-ns:f()` is the id `a-ns:f`.
  `extern` becomes a reserved keyword.
- The checker rejects an id in the program's namespace, a second declaration
  of an id, `-> T` other than `int`, and a call of an undeclared id (with the
  `extern fn` to write, or the vanilla line). A call is checked against the
  declared row by `check_call`, as a Seam callee is; each error gets a second
  label at the declaration. `start`, `cancel` and `await` of an extern are
  errors: it is never async, and a `schedule` inside it is invisible to 3.8.
- A call lowers to `function <id>` (`Body::Foreign`). A value is stored in a
  register zeroed first, since a function that does not `return` leaves the
  store untouched (confirmed by the scenario). The register is the
  destination only when the destination is a local or a temporary of the
  calling function; a field or a global, which the other pack's function may
  read, is written from a temporary after the call, one command more, and an
  expression does not write its destination before a call on its right, of
  an extern or of a function of the program, which may reach one or read the
  destination (`Lowerer::reads`, which also matches an unbound global and a
  local by the place its scope gives it, such as a coroutine local kept on
  the instance: `g = h() - g` and `k = m() - k` stored 0 in release). `result of` a line that calls a `function` follows
  the same rule, and an `int` into an `nbt` place lowers its expression once
  (it ran a call twice). With `cost <= N` the line costs `1 + N` and
  `Cost::declared` holds the id, printed once as `(declared: <id>, ...)` after
  the formula, in `seam cost` and in every row and total of `--tick`; without it
  the line costs `1` and `?`, and the error of a budget over it names the call
  and asks for `cost <= N` on the declaration. The scans of a foreign call are
  unknown either way. Nothing measures the bound: asserted like a C prototype.
- A vanilla `function <id>` line that names a declared extern still passes
  unchecked with `+ ?`. Only the statement `function <id>` alone warns, since
  `<id>()` is that command with the checks; under `execute`, as `if
  function`, in `result of`, with macro arguments or under `schedule`, the
  call would mean something else and no line warns.
- `score f: T in "<obj>"`, `tag t in "<tag>"`, and on globals
  `score g: T in "<holder> <obj>"` or `in "<obj>"` (holder `#g`) bind the
  physical name; `nbt` takes none. The name must be one the game takes
  (letters, digits, `_ . + -`), not `<ns>.`-prefixed (the compiler's space,
  including `<ns>.seam` and `<ns>.id`); the holder of a global is not a
  selector or `*` and holds no `"` or `\`, which the SNBT of a `compute`
  provider would need escaped; two fields of one class chain, or two globals,
  cannot share a name, and a field redeclared in a subclass keeps the kind,
  the type and the physical name of the inherited one. Every lowering site that turns a field or a global into an
  objective, holder or tag reads `FieldInfo::physical` or `VarInfo::physical`;
  diagnostics keep the Seam name. `load` creates a bound objective as any
  other, as `dummy`; an objective another pack creates with a criterion must
  come from a pack ordered first, or it stays `dummy` (an installed pack is
  reordered by `datapack disable`, `scoreboard objectives remove`, then
  `datapack enable ... before ...`, verified on the server).
- `on change` keys its scan, its shadow `<ns>.prev.<obj>` and `#$old.<obj>` by
  the objective, not the field name, so two classes with a field `hp` in
  different objectives are scanned apart.
- `FieldDecl` and `GlobalDecl` print `binding` only when there is one, and the
  new constructs are new variants (`Item::Extern`, `Expr::Extern`), so the
  build id of every existing program is unchanged.

Consequences. `seam_syntax::ast::ExternDecl`; `seam_check::ExternInfo`,
`Symbols::externs`, `CallTarget::Extern`, `Checked::extern_at`;
`symbols::collect` takes the namespace; `GuardTest` carries the physical name.
`seam_mir::mir::Body::Foreign` and `Cost::declared`. In `seam-lower`,
`Lowerer::global_score`, `Lowerer::reads` (a bound place is read by its
objective), `block_may_write` with the bound objective, and
`events::watched_objective`. No example's output changes; of the probe
programs, `bookshelf.seam`'s `hit = result of function #bs.raycast:run ...`
goes through a register (`bsx:probe/cast` 8 + ? to 9 + ?).
Probe `tools/programs/extern.seam` with the hand-written pack
`tools/packs/seam-extlib` and `tools/scenarios/extern.txt`: a plain function
through bound registers, a function tag, a returned value, a function without
`return` read as 0, a function that needs `@s` and `~` called from a method
`at this`, the other pack's objective and tag through the constructor, a
guard, a selector and `on change` (also fired by a vanilla write), a function
that reads the register its result is assigned to (alone and twice in a
product, through a function of the program, through `result of`), one call
into an `nbt` global, `g = four() - g`, a coroutine local on the instance,
the bare line, and the reordering of the packs that lets the other pack
create its `trigger` objective; 33 of 33
expectations pass on the vanilla 26.3 server. Spec 3.3, 3.4,
3.9, 3.10, 3.11, 3.12; syntax 1, 2, 3, 4, 5, 6, 11, 12; internals 3.1, 3.4,
3.5; migration 4. Left for later: macro arguments and output bindings for an
extern (#35's comment on Bookshelf), `extern score`/`extern tag` and
`--strict-names` (#109), an explicit `cost unknown`, a warning on an extern
called from `load`.

Alternatives. Measuring the bound in a debug build by lowering
`max_command_sequence_length` around the call: whether the rule applies to a
running chain is unverified, and it would change a rule of the world. Reading
`ns:path` with the `resource` rule of the grammar: it reads neither `bs.math`
nor `my-pack`. Warning on every `function` line naming an extern: a line with
macro arguments has no checked spelling to move to. Keying `on change` by the
field name as before: two classes with `hp` in different objectives would
share one shadow. Leaving the binding off the `Debug` derive by a separate
side table: the hand-written `Debug` of D44 is the existing way.
## D48. `const for`, `const if`, and constants folded as the game computes them (2026-11-03)

Context. [#18](https://github.com/nusu-github/seam/issues/18). Authors keep
Bolt or Sandstone for compile-time generation: a ring of particles, a table of
angles, a block repeated with other constants. `const` folded only `int`
arithmetic, names and the negation of a literal; a `float` constant built from
`sin` or `2.0 * PI` had no value, and nothing unrolled. The design took the
issue's proposal and assumed the providers use `Math.sin`, within an ulp of
`f32::sin`. Read off the 26.3 jar
(`net.minecraft.world.level.storage.loot.providers.number.floats`), they do
not: `Sine` and `Cosine` call `Mth.sin` and `Mth.cos`, which index a table of
65536 `(float) Math.sin(i / 10430.378...)` by `(long)(x * 10430.378...) &
65535` (plus 16384 for the cosine): within 1e-4 of the sine while the
index fits in a `long` (`|x|` below about 8.8e14), saturated beyond. `Round` is
`Math.round(float)`, half up and saturating; `Ceiling` goes through
`Mth.ceil(float)`, an `int`; `Modulus` is `frem`, truncating, and NaN for a
zero divisor; `Power` is `Math.pow` on doubles, NaN for `0^0`; `Sum` starts
from `0.0f`; `Minimum` and `Maximum` are `Math.min` and `Math.max`.

Decision.

- New statements `Stmt::ConstFor` and `Stmt::ConstIf`, each with a span.
  `const` before `if` applies to the whole `else if` chain. A derived `Debug`
  prints only the variant used, so the build id of every existing program is
  unchanged.
- The checker reads a `const for` body once, `i` a `const int` whose value is
  not known; the lowering unrolls it, each copy inline in a scope where `i` is
  the copy's constant. The checker's span-keyed tables then hold only what is
  the same in every copy, and a diagnostic in the body is reported once. An
  error that depends on `i` is found while lowering a copy: the unrolling stops
  there, and the error gets the note `in the copy where i = k`. In a copy, any
  expression of constants that has no value there (an overflow, a division by
  zero, a result that is not finite) is that error, in whatever position it
  stands: it is never lowered as a run-time value, and the rest of the copy is
  not lowered, so nothing reports the same failure again. Each copy's spliced
  vanilla lines (statements, `result of`, `success of`) are read against the
  command tree again, since the checker read them with a number standing for
  each per-copy splice, by shape only; a macro's `$(...)` arguments are read by
  shape there too. A `function` id that holds a per-copy constant is refused:
  the callee, its row and the call graph must be known when the body is
  checked.
- At most 4096 copies: per loop in the checker when its bounds fold there; in
  the lowering, the copies of each body across its nest, counted as they are
  made, so a bound that reads an outer variable counts what it makes. `await` is an error in a `const for` and in
  a `const if` in this version; so are `break` and `continue` whose innermost
  loop is a `const for`. `return` is allowed.
- `const if`: when the condition folds in the checker, only the kept branch is
  checked and lowered, and `Checked.const_branches` records it; when it reads a
  `const for` variable, both branches are checked and each copy lowers its own.
- One evaluator, `seam_check::eval`, folds every constant position: global and
  local `const` initializers, `const for` bounds, `const if` conditions,
  constant splices, selector arguments and field defaults. The lowering calls
  it again inside a copy, with the copy's constants. `int` is 32-bit with floor
  `/` and `%`; `float` is `f32` at every step; each built-in follows its
  provider as read above, the table included. An overflow, a division by zero,
  a result that is not finite or an `int(f)` outside `int` is an error. The
  checker's general folding (`fold`) is unchanged, so an expression outside a
  constant position folds as before: `int(2.5 * 2.0)` in `overflow.seam` still
  runs.
- Global constants are typed and folded after every item is collected,
  repeatedly until none is left that reads an unfinished one; what is left
  reads itself and is an error. They read each other in any order and across
  files, as spec 3.4 says.
- A folded `float` splice prints the shortest digits of its `f32` with Rust's
  `Display`, never an exponent, which Brigadier's number reader refuses:
  `cos(π / 2) * 3` is a coordinate only as `0.00000000000000036739406`.
  `data modify ... set value` keeps the old printer, in a copy too, so that the
  game rounds the same digits to the same `f32` inside a `const for` and
  outside. A splice the checker folded is its value outside a copy as well
  (`~${PI / 2.0}`), where the lowering used to compute it at run time. A
  `float` literal beyond the `f32` range is an error in a constant.
- `limit = N` and `limit = i` take the constant's value, at least 1; before,
  the name was written into the selector as it stood; the value is at most
  2147483647, as the game reads it with `readInt`, in a vanilla line too.
- A field of any class and a global `const` may not share a name: the later
  declaration is an error that points at both. Before, a bare name read the
  field when typed or assigned and the constant when folded, so moving a
  statement into a `const for` or into a splice changed what it read. With one
  name per meaning, a name means the same in a copy as outside. No example or
  probe declared such a pair.
- In a copy, a constant part of a run-time `float` expression is its value in
  the provider (`g * (10.0 / float(i))`), and one with no value there is the
  copy's error; a literal beyond the `f32` range in a copy is one too.
- A splice of a string constant inside the quoted text of a text component is
  escaped as JSON (`"` as `\"`), as it already was in component position.

Consequences. `seam-check`'s `eval.rs` (`eval`, `EvalError`, `game_sin`,
`game_cos`, `game_round`, `int_op`), `Checker::const_eval`, the fixpoint
`global_consts` in `symbols.rs`, `MAX_COPIES`; `seam-lower`'s `fold_in`,
`fold_raw`, `const_here`, `const_for` and `recheck_copy`, with
`FnLower.unrolling` and `copies` and `Lowerer.fold_errors`, which `block`
reports; `seam_mc::snbt::float32`. Every statement walker visits the new
variants (`names_after_await`, `returns`, `StorageWalk`, `callees_in_stmt`,
`returns_inside_blocks`, `opaque_in_block`, `block_may_write`). The checker's
old `fold` now computes `int` `/` and `%` through `int_op`: before, `7 % -2`
folded to `1` instead of `-1`, and `-2147483648 / -1` overflowed in the
compiler. No example's or probe program's output changes. Probe
`tools/programs/consts.seam` with `tools/scenarios/consts.txt`: on the vanilla
server the folded `sin`, `cos`, `sqrt` and `pow` at 16 points of a turn, and
`sin` and `cos` at 16 points off the table's grid, equal what the providers
compute at run time after scaling by 10⁶ and truncating to a score (with
`f32::sin`, computed off line, the off-grid points would differ by up to 81); `round` gives -2, 3
and 1 for -2.5, 2.5 and 0.5 both ways; `-7.5 % 2.0` is -1.5 both ways; a
selector's `x` per copy finds four markers; the ring's function loads. Spec 3.4;
syntax 5, 6, 6.1, 7, 10; internals 1. Left for later: `await` in a `const for`
(each copy would split the coroutine), and `const fn`.

Alternatives. Unrolling in the parser or the checker: every copy would be
checked, each diagnostic reported N times, and one copy's folded value would
overwrite another's in the span-keyed tables. A flag on `If` and `ForRange`:
it would change every build id, unless `Debug` were written by hand. Folding
`sin` and `cos` with `f32::sin` as the design planned: within an ulp of the
sine, but up to 1e-4 from what the game computes for the same expression at
run time, so a folded constant compared with a run-time result would differ.
Folding through `eval` in every expression rather than in constant positions:
`overflow.seam`'s run-time `int()` test would become a constant, and the run
time would no longer be tested. Numbers in the checker's placeholders for
per-copy splices read in full: a bound of the argument (a duration of at least
1) may hold for every copy but not for the number put there.

## D49. `sweep every` for records, `poll every` for coroutines, one periodic lowering (2026-11-03)

Context. [#22](https://github.com/nusu-github/seam/issues/22) and
[#56](https://github.com/nusu-github/seam/issues/56). D30 drops a record when the
program kills its entity; a mob killed by a player, by a vanilla `kill @e[...]`,
by another pack or by a despawn leaves `<ns>:seam/e/<id>` in storage for good.
Storage ids cannot be listed by a command, and an unloaded mob is invisible to
`@e` but alive, so a sweep needs its own index and a grace before it deletes. A
coroutine instance whose entity is unloaded when its wake comes is skipped and
resumes only at a later wake or poll of the same coroutine (#56, reproduced on
26.3). The design of 2026-11-02 (sections 6.2 and 12) put both on the periodic
entry of `every` (D42). Reading the code and the 26.3 server changed it in five
places:

- The design re-armed `.wake` with `schedule ... replace`. `replace` drops every
  tick pending for the function, not one (`tools/scenarios/sweep.txt`: two
  `append`s at 10t and 20t run twice; the same two and a `replace` at 30t run
  once), so the re-arm would delay the exact wakes of the other instances by up
  to a period.
- A lookup with `limit=1` stops at the first match (measured), but a missing id
  has no match: each miss is a full scan, about 240 µs at 5,305 loaded entities
  with `scores=`. The design called the lookup independent of the entity count.
- A run of K ids reclaims at most K records a period, which the design did not
  say.
- The design decremented the count in `<class>/drop`, which exists only for a
  non-player class with `nbt` fields; most coroutine owners have none.
- `every` had been written for itself (`every_functions`), not on the shared
  periodic entry of design 6.2.

Decision.

- **One periodic lowering.** `seam-lower`'s `periodic.rs` makes a function that
  reschedules itself first and then runs its body, records it in
  `Program::periodic`, and gives `load` its start at `1 + (k mod period)` ticks.
  `every` blocks are numbered first, then the sweep, then the `poll every`
  coroutines in source order, so no existing phase moves.
- **`sweep every <time> [grace <time>]`** is an item, at most one a program,
  its period `1t` to `2147483647t`, its grace `1t` to `2147483646t`, three
  periods by default and capped there: `time query gametime` is the game time
  modulo 2147483647 (`TimeCommand.wrapTime`), so a stamp is at most 2147483646
  ticks old, and an age taken across the wrap is corrected by 2147483647.
- **A player's record is never indexed.** "Can be a player" is read off the
  vanilla type, own or inherited: `minecraft:player` (a class under `Player`,
  or `entity X : minecraft:player`), or none (`Entity`), which any entity can
  be. The sweep, `swept_fields`, the build note and the `kill` rule of
  `poll every` use this one test.
- **The index is kept by the record.** With a sweep, every macro that writes
  the record of a class whose instance cannot be a player, `new.m0`,
  `attach.m0` and the macro of any statement that assigns an `nbt` field,
  starts with `execute unless data storage <record> $ix store success storage
  <record> $ix byte 1 run data modify storage <ns>:seam ids append value
  {id:<id>}`: one command per writing statement, a lookup of one key in the
  record. The sweep and the drop remove `$ix` with the fields, so a record
  written again after the sweep deleted it (its entity came back from a long
  unload), or first written by a method that gave the entity its id (a build
  before had no `nbt` fields), is indexed again. A tag on the entity, the
  first form, could not do that: the sweep cannot reach an unloaded entity's
  tags. A read indexes nothing; a capture's id without a record is not
  indexed. Ids are never reused.
- `_rt/sweep` reads `#$now` and the length of `ids`, then calls `_rt/sweep.one`
  32 times, unrolled so that a run has a constant cost. Each call takes the
  first entry: the macro `_rt/sweep.test` stores whether
  `@e[scores={<ns>.id=$(id)},limit=1]` finds it (`execute store success ... if
  entity`, a `#$` holder in a macro line, which loads and runs on 26.3). Found,
  the entry loses its stamp `miss`. Missing, it gets `miss = #$now` if it has
  none, and once `now - miss >= grace` the macro `_rt/sweep.drop` removes every
  `nbt` field of every class whose instance cannot be a player, and `$ix`,
  from the record and the entry. An entry that stays moves to the back. K is
  fixed at 32.
- The move is four commands through `<ns>:seam $sweep`: set from `ids[0]`,
  remove `ids[0]`, append `$sweep`, remove `$sweep`. The chain limit may cut a
  run anywhere (`seam build --chain-limit` below a run's cost is allowed, and
  `cost --tick` amortizes the run); `_rt/sweep` starts by putting a leftover
  `$sweep` back unless its id is already in `ids` (`_rt/sweep.heal`), so a cut
  of the move loses no entry and doubles none. A two-command move doubled the
  entry at every cut between its commands, every period. A drop (`_rt/sweep.drop`,
  `<class>/drop.m0`) removes the fields, then `$ix`, then the entry: a cut
  before `$ix` leaves both for the next visit, and a cut between the last two
  leaves an entry without `$ix`, so a write before the next visit appends a
  second entry for the id. The two stay until the entity is missing for the
  grace, each a lookup per visit; nothing is deleted that should stay, and
  nothing is left that the sweep does not reach. The other order would leave
  `$ix` without an entry, a record the sweep never reaches.
- Every macro that writes a record has the index line first, `new.m0` and
  `attach.m0` included, so that a cut after a write leaves no record outside
  the index.
- With a sweep, `<class>/drop` removes every `nbt` field the sweep knows, not
  only the class's own, `$ix` and the id's entry
  (`data remove storage <ns>:seam ids[{id:$(id0)}]`). An entity attached to a
  second class keeps that class's fields in the same record; once the entry is
  gone, nothing else would delete them.
- Without a sweep, `seam build` prints one line, ``note: Grunt, Mage have nbt
  fields and no `sweep every`; records of mobs that die outside `kill` stay in
  storage``, from `Program::unswept`. It is not a checker warning: `check` and
  `cost` do not print it, and a program whose mobs die only through its own
  `kill` needs no sweep.
- `seam cost --tick` counts the 32 lookups of a `_rt/sweep` run as world scans
  and says so in the row's note, since `scans_world` passes over `limit=1`.
- **`poll every <time>`** stands among the clauses of an entity `async fn`
  that awaits, in any order, once. It is an error on a synchronous function, on
  a global coroutine (it runs without an entity and never misses a wake), on a
  coroutine without `await`, and with a period outside `1t` to `2147483647t`.
  `await f()` inlines `f` into the caller's instance, so `f`'s poll does not
  apply there: an `await` of a `poll every` coroutine from one without it is a
  warning. `FnDecl`'s `Debug` prints `poll` only when there is one, so the
  build id of every existing program is unchanged.
- `#<fn>.$active` counts the running instances by generation. `_rt/rebuild`
  sets it to 0 and adds one to `#<fn>.$gen`; the per-entity score
  `<ns>.co.<fn>-gen` holds the generation the instance was counted in. A
  local's objective is `<ns>.co.<fn>.<name>` for some coroutine, and the `-`,
  allowed in an objective name (`[0-9A-Za-z_.+-]`,
  `StringReader.isAllowedInUnquotedString`; `ObjectiveArgument` sets no
  length), is in no identifier or path, so no local can share it. The first
  name, `<ns>.co.<fn>`, was the objective of a free coroutine's local: `fn
  boss(watch: int) as Boss` keeps `watch` in `<ns>.co.boss.watch`, the
  generation of `Boss.watch`. The start adds one
  unless that score equals `#<fn>.$gen`, then copies the generation: a restart
  of a running instance is not a second one, and the restart of an instance
  that a rebuild could not cancel (an offline player, a mob in an unloaded
  chunk, which keep their tag) is counted. The first form tested the tag, and
  such a restart left the count at 0 while the instance ran, which stopped the
  poll. The end of an instance is `<fn>.end`, which removes one if the scores
  are equal, resets the entity's score and removes the tag: completion,
  `return`, `cancel`, and a whole-statement `kill` of the executor call it, so
  an instance is counted out once, and an old instance that ends is not.
- A `kill` calls the `.end` of every `poll every` coroutine whose owner cannot
  be a player and whose vanilla type is the executor class's, or the executor
  class has none: an entity of that type may carry the owner's class by
  `attach`, and `.end` tests the instance itself. An owner that can be a player
  (under `Player`, of the type `minecraft:player`, or `Entity`) is never ended
  by a `kill`: a player's scores and tags survive death. The first form ended a
  player's instance from a `kill` in an `Entity` row (a fork over `@e`, a
  function `as Entity`).
- The periodic `<fn>.every` calls `<fn>.wake` while `$active >= 1`. `.wake`
  resumes only the instances whose wake has passed, so calling it early resumes
  nobody, and `.wake` keeps its `append` schedules. The poll also reaches an
  instance waiting on `await until` whose `.poll` chain broke while unloaded.
- Drift goes one way and is accepted. An owner that dies outside a program
  `kill`, a `kill` of an instance whose owner can be a player, a `detach` while
  running and a player who never returns keep `$active` above 0, which costs
  one `.wake` (a game-time read and a scan of the class) per period. Counting
  again with `@e[tag=...]` is the failure of #56 itself: it misses the unloaded
  instances. A count too low would stop the poll; with the generation it cannot
  happen.

Consequences. `seam_syntax::ast::{Item::Sweep, SweepDecl}` and `FnDecl::poll`;
`seam_check::FnInfo::poll`; `seam-lower`'s `periodic.rs` (`periodic`,
`periodic_entries`, `sweep_function`, `may_be_player`, `sweep_index`,
`swept_fields`, `poll_scores`, `coroutine_end`, `kill_ends`, `unswept`), which replaces `events.rs`'s
`every_functions`; `seam_mir::Program::unswept` and `seam_mir::tick::SWEEP_BATCH`.
No example's or probe program's output changes; the new probe is
`tools/programs/sweep.seam` with `tools/scenarios/sweep.txt`. On the vanilla
26.3 server (58 of 58 expectations): a record outlived a vanilla `kill` for the
grace (`sweep every 5t grace 40t`) and was gone, with its entry, 90 ticks after;
a mob in a chunk unloaded with `forceload remove` was stamped and kept its
record, and the stamp went the first run after the chunk loaded again;
unloaded past the grace, it lost its record and entry, and a method's write
after its return indexed the record again; an attach to an indexed mob added
no entry, and a program `kill` left `{}` and no entry; a `poll every 20t`
coroutine whose `await 50t` passed while unloaded resumed within a period of
the reload, and a plain one with `await 40t` on the same entity did not; two
instances started together resumed 30 and 50 ticks after their start;
`$active` followed start, restart, completion, `cancel` and `kill`. With a
client (`tools/mcclient.py`): a player's instance kept its tag and count
through a `kill` in a function `as Entity` and resumed after the respawn; after
a rebuild (forced by changing the stored `$build` and `reload`), the player,
offline during it, came back with the old tag, the restart counted, and a wake
missed while offline was caught by the poll. With the tick frozen, a chunk
unloads only while ticks are stepped, and `tick step N` takes N ticks of real
time; the scenario steps to unload and waits for each step. Spec 3.3, 3.8,
3.9, 3.10, 3.12; syntax 2, 4, 9, 11; internals 3.1, 3.2, 3.7. Left for later:
the stale program counter of an unloaded instance after a rebuild (its tag
survives `cancel_all`, and a later wake of another instance resumes it at the
old `pc`); and K or the scan cost under many missing ids measured on a large
world. `<class>/drop` now tests the vanilla type, as the sweep does: a class
of the type `minecraft:player` not under `Player` no longer drops a player's
record at a program `kill` (D30); no example's or probe program's output
changes with it.

Alternatives. Re-arming `.wake` with `replace`, as designed: shown above to
drop the other instances' wakes. A conditional re-arm of `<fn>.every` from
`start`: it needs restart logic and gains nothing over an always-running
function whose idle cost is one command a period. Recounting `$active` from
the loaded instances: misses the unloaded ones. A configurable K, or a loop
until `ids` is done: the first is a knob without a measurement behind it, the
second makes the run's cost depend on the index. A default grace fixed in
time (`3d`) or a required `grace`: the author chose three periods and the
documentation of the risk. Indexing in `_rt/id`: it would index ids of
captures without records, and an entity whose record the sweep deleted keeps
its id. A lookup of `ids[{id: n}]` before each write: a scan of the whole
index per write. A tombstone entry kept after a grace drop: a dead entity's
tombstone would stay for good. Leaving the id in `ids` at a program `kill`: the
entry would cost a full scan at every visit until the grace runs out. Calling
the `.end` of an owner that can be a player behind `unless entity
@s[type=player]`: it would count out the non-player instances of an
`Entity`-owned coroutine, at the price of a test in every such `kill`, for an
overcount the drift rule already accepts. Warning at `seam build --chain-limit` below
the sweep's cost instead of a safe move: the limit is the author's, and a cut
elsewhere in a run is harmless.

## D50. Freeze and archive Seam at v0.3.0 (2026-12-02)

Context. Following the completion of v0.3.0 (multi-file programs, all three
event layers, `every`, `when` guard hoisting, `seam cost --tick`, `extern fn`,
`const for`/`const if`, per-tick NBT price tags, `sweep every`, `poll every`,
and `examples/11_arena/`), a strategic audit re-examined both the project's
internal roadmap and the 2026 Minecraft ecosystem before starting v0.4.0.

Two structural problems surfaced:

- **Internal roadmap contradiction.** D35 reframed Seam as a thin systems
  language for the Minecraft command VM and cut game-object syntax
  (`item`/`dialog`/`region`/`NPC`), yet kept the v0.4.0 framework-module and
  v0.8.0 distribution-world goals on the roadmap while deferring the optimizing
  region IR, liveness analysis, macro fusion, and static interval proofs to
  v0.6.0. Meanwhile, managed runtime features (`sweep every`, coroutines,
  `on change` polling) and unoptimized lowering (`05_wisp`, `09_raytrace`)
  pulled the implementation away from the "thin as C" premise.
- **External 2026 four-way squeeze on Java `mcfunction`.** (1) Large Modrinth
  data packs (10M–25M+ downloads) are overwhelmingly declarative JSON
  (worldgen, structures, advancements, predicates); an earlier audit of top-50
  Modrinth 26.3 packs found 22 with zero `.mcfunction` files and only 7 with
  heavy periodic entity fan-out. (2) Java Edition 26.1 removed code
  obfuscation, making unobfuscated Paper plugins and server-side Fabric +
  Polymer mods—both serving unmodded vanilla clients zero-install at native
  JVM speed—easier to write and maintain than ever. (3) For official,
  sandboxed Realms scripting without `.jar` mods, Bedrock Edition already
  ships the first-party TypeScript `@minecraft/server` API. (4) Mojang's
  quarterly `26.x` release cadence (`26.1` → `26.2` → `26.3`, pack formats
  `101` → `107.1` → `121.0`) imposes a perpetual breaking-change maintenance
  tax on a single-author compiler tightly coupled to one command tree and its
  empirical runtime quirks.

Decision.

- Release **v0.3.0** as the final version of Seam (targeting Minecraft Java
  Edition 26.3, pack format `121.0`) and archive the repository as a completed
  reference compiler and engineering showcase.
- Replace the multi-page user documentation site (`docs/*.md`,
  `docs/language/*.md`) with a single long-form technical post-mortem blog
  article at `docs/index.md`, deployed to GitHub Pages. Keep `docs/decisions.md`
  in the repository as the complete ADR archive (`D1`–`D50`), excluded from the
  site build.
- Update `README.md` with an explicit archived status banner, a link to the
  post-mortem, and clean links to the remaining repository artifacts
  (`examples/`, `bench/results.md`, `docs/decisions.md`, `CHANGELOG.md`).

Consequences. No v0.4.0–v1.0.0 milestones will be pursued. The compiler
workspace (36,288 LOC across 8 crates, 84 golden snapshots, 84 server-verified
scenarios, VS Code grammar, and benchmarks) stays intact, passing CI and
reproducible at `v0.3.0`. All dead links to removed documentation pages across
the repository are cleaned up so both `cargo test --workspace` and VitePress
builds (`npm --prefix docs run build` and `build:offline`) remain green.

Alternatives.

- **Pivot to a zero-lock-in static verifier/linter for raw `.mcfunction`.**
  Rejected: without Seam's entity classes, declared context rows, and `assume`
  bounds, precision degrades sharply on untyped `.mcfunction` (requiring custom
  doc-comment annotations that re-introduce adoption friction), while the
  addressable base of heavy hand-written `.mcfunction` authors is small and
  shrinking.
- **Pivot to an AI-verified compiler targeting Java Realms/vanilla packs.**
  Rejected: LLMs already have vast training coverage in unobfuscated Java,
  Kotlin, and Bedrock TypeScript versus zero in a bespoke DSL, and the
  intersection of "Java Edition only + no `.jar` allowed + heavy imperative
  tick logic + willing to track quarterly `26.x` compiler drops" is too narrow
  to justify multi-month maintenance.
- **Continue to v1.0.0 as a compiler-craft/demoscene project.** Rejected: the
  core PL and compiler hypotheses (ambient context rows, explicit storage-tier
  typing, empirical 26.3 lowering calibration, symbolic chain-cost verification,
  and zero-cost release contracts) are already proven end-to-end at v0.3.0;
  the remaining roadmap items are mostly incremental maintenance on a shrinking
  target VM rather than new research value.
