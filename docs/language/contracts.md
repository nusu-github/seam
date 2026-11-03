# Contracts and Cost

A function's clauses state what must hold when it runs (`requires`,
`ensures`, `invariant`), what the checker may assume about the world
(`assume`), and how many commands it may cost (`cost <= N`). The first three
are checked at run time in `--debug` builds and absent from release builds;
`assume` and `cost` are checked at compile time against the chain cost model.
This page covers the clauses, the debug build, and the cost model: what
`chain` counts, what `seam cost` prints, and what the game leaves behind when
a chain is cut. Reading the printed tables is
[Command-Line Reference](../cli.md#reading-seam-cost).

```seam
entity Boss : minecraft:zombie {
    score hp: int = 500
    invariant hp >= 0

    fn hit(dmg: int)
        requires dmg > 0
        ensures  hp == old(hp) - dmg || hp == 0
        cost <= 8
    {
        hp = max(hp - dmg, 0)
    }
}

fn pulse() at
    assume count(@e[Boss, distance <= 10]) <= 8
    cost <= 160
{
    for b in @e[Boss, distance <= 10] { b.hit(5) }
}
```

## Clauses

Clauses follow the context row of a function, in any order.

| Clause | Allowed on | Meaning |
|---|---|---|
| `requires <expr>` | Synchronous and `async` functions | Precondition, checked on entry in `--debug` builds. `requires alive` checks that the executor `@s` still exists. |
| `ensures <expr>` | Synchronous functions | Postcondition, checked on exit in `--debug` builds. May name `result`, the return value, and `old(expr)`, the value of `expr` on entry. |
| `invariant <expr>` | Inside `entity T { ... }` | Class invariant, checked in `--debug` builds on entry to and exit from every method, after `summon` and `attach` blocks, and on every resume of an `async` method. |
| `assume count(<query>) <= <k>` | Synchronous and `async` functions | Bounds how many entities `<query>` matches, for the static cost check; verified at run time in `--debug` builds. |
| `cost <= <N>` | Synchronous, `async` and `extern` functions, `on` handlers | Static bound on the worst-case chain cost of the release build. On an `extern fn`, an assertion the compiler does not check. |

## The debug build

`seam build --debug` emits the checks of the clauses and, around every
arithmetic operation, a watch for integer overflow, division by zero and
non-finite `float` results. A failed check prints the clause and the current
values of the expressions it names to chat:

```text
[seam] buy: ensures result && gold == old(gold) - price || !result && gold == old(gold) failed: result = 1, gold = 69, old(gold) = 100, price = 30
```

What each check does on failure:

| Check | Synchronous function | `async fn` at `start` | `async fn` at resume |
|---|---|---|---|
| Unset `score` field or out-of-range `enum` field | Abandons the call | Abandons the `start` | Not checked |
| `requires` | Abandons the call | Abandons the `start` | Not checked |
| `invariant` on entry | Abandons the call | Abandons the `start` | Reports only |
| `assume` | Reports on entry and before each `for` over the query or a selector that narrows it | Same | Same |
| `ensures` and `invariant` on exit | Reports | Not allowed / not checked | Not checked |
| Arithmetic overflow, `/ 0`, non-finite `float` | Reports, stores `0` / `0.0` | Reports, stores `0` / `0.0` | Reports, stores `0` / `0.0` |
| `invariant` after `summon` or `attach` | Reports | Reports | Reports |

A release build emits none of these; a `when` guard, by contrast, is part of
the program in every build ([Functions and Context Rows](functions.md)).

## The cost model

The compiler counts two things for every function.

**`chain`** is the number of operations the game counts against
`max_command_sequence_length` for one call, in the worst case. It is exact:
`seam cost` prints it per function, symbolic in the number of entities each
selector matches and in loop bounds:

```text
cost ns:pulse = 3 + 5*|@e[type=zombie,tag=ns.Boss,distance=..10]|
cost ns:f = 2 + 4*|@e[type=zombie,tag=ns.Grunt,tag=!stunned,scores={hp=1..}]|
cost demo:legacy = 2 + ?
cost ex:run_double = 6 (declared: xl:double)
```

**`time`** is a relative weight from the measured cost of each kind of
command ([weight table](../internals.md#_5-lowering-cost-weights)); the
compiler uses it to choose between scoreboard operations and inline
providers and predicates, and does not print it.

Neither is a duration. A chain counts commands, and one command may cost one
score or, for a player's NBT, a thousand; the commands whose time the chain
hides are the ones with a price tag in per-tick code
([Values and Locations](values.md#rules)).

### Budgets

`cost <= N` is checked by `seam check` and `seam build` against the chain of
the release build, with every selector that an `assume count(q) <= k` clause
of the same function bounds replaced by `k`. `seam cost --tick` adds the
chains of every entry point into one tick and compares the sum with the
chain limit ([Command-Line Reference](../cli.md#reading-seam-cost---tick)).

### A cut chain

When a chain reaches `max_command_sequence_length`, the game drops the rest
of the chain and keeps every write made so far. The compiler puts the checks
it generates first and the commits it generates last, so that a cut leaves
either no trace of a call or a call with its state settled; the user's
statements keep their order ([below](#rules), rule 15).

## Rules

1. **`requires`.** `requires <expr>` is allowed on synchronous and `async` functions. In a `--debug` build it is tested on entry; a failure reports and abandons the call or the `start`. `requires alive` tests that the executor exists.
2. **`ensures`.** `ensures <expr>` is allowed on synchronous functions. In a `--debug` build it is tested on exit and a failure reports. `result` names the return value; `old(expr)` names the value of `expr` on entry.
3. **`invariant`.** `invariant <expr>` is declared inside `entity T { ... }`. In a `--debug` build it is tested on entry to and exit from every method of `T` and its subclasses, after a `summon` or `attach` block, and on every resume of an `async` method; a failure on entry abandons the call or the `start`, and reports elsewhere.
4. **`assume`.** `assume count(<query>) <= k` bounds the number of entities `<query>` matches for the static cost check of the same function. It also bounds every selector that narrows `<query>`: `<query>` with more `tag=` arguments, or with score tests inside its own, as a fork guard writes it ([Functions and Context Rows](functions.md#rules): fork guards). In a `--debug` build the bound is tested on entry and before each `for` over the query or a selector that narrows it; a failure reports.
5. **Entry checks.** In a `--debug` build, a method tests on entry that every `score` field of the class and its ancestors is set and that every `enum` field lies within the hull of its variants; a failure reports and abandons the call.
6. **Watched arithmetic.** In a `--debug` build, every integer operation that overflows or divides by zero, and every `float` result that is not finite, reports and stores `0` or `0.0` ([Values and Locations](values.md#rules)).
7. **Release builds.** A release build emits no check of rules 1 to 6. A chain cost is counted on the release build; `seam cost --debug` counts the debug build.
8. **`chain`.** The chain cost of one call of a function counts: `1` for the `function` call that starts the chain; `1` for every `execute` modifier on a line, once whatever the number of entities the prefix forks into, and even when an `if`/`unless` condition fails; `1` for the command after `run`, per context it runs in; for a `function` call of this program, `execute if/unless function` included, `1` plus the callee's chain per context; `0` for `return <value>`, and the inner command's cost alone for a top-level `return result of <command>`; for an action handler, `1` for the revoke that opens its reward function plus the body, the chain of one occurrence ([Events and Periodic Entries](events.md#rules)).
9. **Forks.** A modifier that can match several entities (`as`, `at`, `positioned as`, `rotated as`, `facing entity`, `on passengers`) multiplies the cost of the rest of its line by the number of entities its selector matches, written `|<selector>|`. A selector of at most one entity (`@s`, `@p`, `@n`, `@r`, `limit = 1`) does not fork. A fork whose tests moved into its selector is counted over the narrowed selector, whose variable counts only the entities that pass.
10. **Unknown cost.** A vanilla `function` line that calls another namespace or a `#tag`, an unchecked command that calls or forks, and a call of an `extern fn` declared without `cost <= N` have an unknown chain cost, printed `+ ?`. A function whose cost contains `?` cannot declare `cost <= N`; when an `extern fn` call is the reason, the error names the call and asks for `cost <= N` on the declaration.
11. **Declared cost.** A call of an `extern fn ... cost <= N` counts `1 + N`, and the function's cost names it: `(declared: <id>)`. The compiler does not measure the bound.
12. **`cost <= N`.** `cost <= N` is checked at compile time, by `seam check` and `seam build`, against the chain of the release build with `k` substituted for every selector that an `assume count(q) <= k` clause of the same function bounds. A remaining unbounded selector, a `while` loop, an unknown cost, or a total above `N` is an error. On an `async fn` the bound is the chain of one segment of one instance ([Coroutines](coroutines.md#rules)). On an `on` handler it is the chain of one occurrence. On an `extern fn` it is an assertion (rule 11).
13. **Per tick.** `seam cost --tick` sums the chain of every entry point that runs on a tick schedule, each periodic entry amortized as `(1 + body) / period`, counts the scans of every loaded entity that the tick makes, substitutes the largest `assume` bound of each selector named by one, and compares the total with the chain limit; a recursive row is `unbounded` and the totals are then a lower bound. It lists the chain of one occurrence of each handler, and a handler whose one occurrence, with the bounds substituted, is above the chain limit is a warning.
14. **`--chain-limit`.** `seam build --chain-limit <N>` makes the pack set `max_command_sequence_length` to `N` first in `#minecraft:load`; a chain reads the limit when it starts and each function of a tag is a chain of its own, so `<ns>:load` runs under the new limit. `seam cost --tick --chain-limit <N>` compares against `N`; the default is `65536`. `cost <= M` and `seam cost` are unchanged. Another pack that sets the rule wins by pack order, and the compiler does not see it.
15. **A cut chain.** When a chain exceeds `max_command_sequence_length`, the game stops it at once and keeps the writes made before the cut. A function tests its `when` guard and, in a `--debug` build, its entry checks before any user statement, and settles its generated state after the user's statements: a coroutine's position and wake time at the end of a segment, a record drop right before the `kill` it belongs to. A scanned event settles its score before its handlers run, so that a body that kills the player or is cut short does not run again on the next tick; an action handler revokes its advancement first. The order of the user's statements is never changed.
