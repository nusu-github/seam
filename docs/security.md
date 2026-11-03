# Security Considerations

A compiled pack runs with the server's full command permission, in a world
that players act on and that other data packs share. The compiler checks
what it can see at compile time: the shape of every command, the context row
of every call, the chain cost of every function. It cannot see what a player
types, what another pack writes, or what the game does when a chain is cut.
This page lists where those limits are and what to do about them. The rules
it rests on are in the [Language](language/program.md) pages.

## What is checked, and what is not

A checked vanilla command parses against the 26.3 command tree, satisfies its
inferred context row, resolves calls into the program's own namespace, and
counts correctly toward the chain cost. The compiler does not prevent a
command from changing class tags (`tag @s remove <ns>.Boss`), resetting
compiler-owned scores, or running a method under an `execute as <selector>`
of its own ([Vanilla Commands](language/commands.md#rules): boundary of
guarantees). An unchecked command (a backtick line or block) bypasses every
check: it is emitted as written, its cost is counted as one line, and a
`function` or `execute` fork inside it makes the function's cost unknown
([Vanilla Commands](language/commands.md#unchecked-commands)).

## Player input

- **`/trigger` is input.** Any player may run
  `/trigger <ns>.t.<name> set <v>`; the handler sees whatever value they
  chose. Treat `v` as untrusted:
  range-check it before it indexes anything, and count choices from 1, since
  `0` is the value at rest and runs nothing
  ([Events and Periodic Entries](language/events.md#rules): `trigger`).
- **Action handlers fire for any player's action.** `on Player.consume`,
  `on Player.place` and the other action handlers run for every player on the
  server, operators and not. A handler that grants something checks the
  player first.
- **Nothing else reaches the program from a player.** A chat link or a
  dialog button reaches code only through `/trigger`. Running a function
  (`/function <ns>:f`) needs operator permission, so a generated function is
  not a player-reachable entry point.

## Other data packs

- **Pack order decides shared state.** `load` sees another pack's state only
  when that pack is ordered before the Seam pack, and an objective that the
  other pack counts with a criterion keeps that criterion only if the other
  pack created it first ([Programs and Files](language/program.md#rules): load
  order, shared objectives; [Migrating a Data Pack](migration.md#_4-calling-external-mcfunction-files-and-libraries-from-seam)
  for the steps).
- **The chain limit is a game rule any pack can set.** `--chain-limit <N>`
  sets `max_command_sequence_length` on load; another pack that sets the
  rule later wins, and the compiler does not see it
  ([Contracts and Cost](language/contracts.md#rules): `--chain-limit`).
- **Compiler-owned names are not an interface.** The objectives `<ns>.seam`,
  `<ns>.id`, `<ns>.co.*`, `<ns>.ev.*`, `<ns>.t.*` and `<ns>.prev.*`, the
  storage `<ns>:seam` and `<ns>:seam/e/<id>`, and the helper functions under
  `_rt/`, `_ev/`, `_dbg/` and the `.k<n>`, `.m<n>`, `.body` suffixes may change
  between builds ([Programs and Files](language/program.md#rules): compiler-
  owned names). A pack that reads them depends on one build; a pack that
  writes them can break the program. In particular, a `dyn ${s}` splice
  places the text of an `nbt` string into a command line before the game
  parses it: a pack that writes that storage path writes command text.
- **`extern fn` bounds are asserted.** The `cost <= N` of an `extern fn` is
  the declaration's claim; no build measures it. A wrong bound is a wrong
  budget at run time ([Functions and Context Rows](language/functions.md#rules):
  declared cost).
- **`--merge` copies files, it does not check them.** A merged function is
  emitted byte for byte. A path written by both sides is an error, so a merged
  file cannot replace a generated one; it can still call any public function
  of the program ([Command-Line Reference](cli.md#seam-build)).

## Debug builds

- **A debug build reports to every player.** Contract violations and watched
  arithmetic print to chat with `tellraw @a`, with the values of the
  expressions they name. A shipped pack is a release build; a debug build is
  for a world whose players are the developers.
- **A release build checks nothing at run time.** `requires`, `ensures`,
  `invariant` and `assume` compile away; a violated `requires` runs the body,
  an integer overflow gives an unspecified result, a non-finite `float` is
  stored as `0.0` or skipped. What must hold in production is written as code
  (`if`, a `when` guard), not as a contract
  ([Contracts and Cost](language/contracts.md#rules): release builds).

## Chains cut by the limit

- **A cut keeps every write before it.** When a chain reaches
  `max_command_sequence_length`, the game drops the rest of the chain and
  rolls nothing back. The compiler orders its own checks first and its own
  commits last, so a cut leaves either no trace of a call or a settled one,
  but the user's statements run in order and stop where the cut falls
  ([Contracts and Cost](language/contracts.md#rules): a cut chain). A body
  that must be all or nothing stays under a `cost <= N` budget.
- **A budget covers what the compiler can count.** `cost <= N` is an error
  on a function whose chain contains a `while` loop, a `function` line into
  another pack, an unchecked line that calls or forks, or an `extern fn`
  without a bound. `seam cost --tick` adds up one tick under the `assume`
  bounds; an `assume` is verified only in a debug build.
- **A raised limit is paid in time.** Each command costs time whatever the
  limit; `--chain-limit` lets a tick run longer, it does not make it cheaper.

## What the world keeps

- **Scores and storage outlive a build.** Globals keep their values across
  `/reload`; a field renamed or removed in a new build leaves its old
  objective in the world, and the compiler does not migrate it. Records in
  `<ns>:seam/e/<id>` outlive the entity unless a `kill` in the program drops
  them or a `sweep every` deletes them
  ([Entities](language/entities.md#rules): lifetime, sweep).
- **A program change cancels running coroutines.** On `/reload` of a changed
  program, every running instance is cancelled
  ([Coroutines](language/coroutines.md#rules): `/reload`).
- **Entry points run in the spawn's dimension.** `tick`, `load`, `every` and
  scheduled bodies run from the server at the world spawn; a selector with a
  box or a sphere matches only that dimension unless wrapped in
  `in <dimension> { ... }` ([Selectors](language/selectors.md#rules):
  dimension).
