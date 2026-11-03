# Coroutines

An `async fn` runs across ticks: `await` suspends it and the game resumes it
later, on the same entity or globally. This page covers the signature of a
coroutine, `await` in its three forms, `start`, `cancel`, what may live
across an `await`, `poll every`, and what death, unloading and `/reload` do
to an instance. The rows of functions are
[Functions and Context Rows](functions.md); the chain cost of a segment is
[Contracts and Cost](contracts.md).

```seam
entity Boss : minecraft:zombie {
    score hp: int = 500

    async fn phase2() at this poll every 5s {
        tellraw @a "The boss is enraged"
        await 40t
        for i in 0..3 {
            burst()
            await 10t
        }
        await until hp == 0
        kill @s
    }
}

fn enrage() as Boss {
    start phase2()
}
```

## Statements

| Statement | Form | Meaning |
|---|---|---|
| Wait for a time | `await 40t`, `await 2s`, `await 1d` | Suspends the instance for the time; it resumes on the tick the time is up. |
| Wait for a condition | `await until <expr>` | Suspends the instance; the condition is tested every tick and the instance resumes on the first tick it holds. |
| Wait for a coroutine | `await f(args)`, `await this.f(args)` | Runs `f` on the same owner as part of this instance and resumes when `f` finishes. |
| Start | `start f(args)`, `start b.f(args)` | Starts an instance of `f` on the executor (or on `b`) and returns at once. |
| Cancel | `cancel f`, `cancel b.f` | Ends the running instance of `f` on the executor (or on `b`). |

A time literal is an integer with `t` (ticks), `s` (seconds, 20 ticks) or `d`
(days, 24,000 ticks).

## Owners and instances

A coroutine is owned by an entity class (an entity coroutine, declared inside
`entity T { }` or with `as T`) or by nothing (a global coroutine, with no
`as`). An owner runs at most one instance of a coroutine at a time. The
instance's state (where it is, when it wakes, its live locals) lives in
scores of the owner, so only `score` values survive an `await`, and a
coroutine of another entity cannot be awaited: its state is on that entity.

## Context across `await`

An entity coroutine may declare `at this`; it may not declare `in`. Each
resume after an `await` re-enters with the owner as executor and the owner's
own position: `{ this: T, at: this, in: any }`. Without `at this` on the
signature, the first segment (before the first `await`) enters with the
caller's position requirement unmet, `{ this: T, at: none, in: any }`, and
only the resumed segments have `at: this`. A global coroutine always runs
with `{ this: none, at: none, in: any }`.

## `poll every`

```seam
async fn patrol() at this poll every 5s { ... }
```

An instance whose wake tick passes while its entity is unloaded (or its
player offline) misses the wake. With `poll every <time>` on the
declaration, the coroutine is polled every `<time>` while an instance may be
running, and a missed instance resumes within `<time>` of being loaded
again; an instance waiting on `await until` likewise. The clause stands
anywhere among the clauses after the row.

## Rules

1. **Signature.** Only a function whose executor is an entity class `T` or `none` may be `async`. An entity coroutine may declare `at this`; no coroutine declares `in`. An `async fn` has no `when` guard and no `ensures` clause ([Contracts and Cost](contracts.md)); `requires`, `assume` and `cost <= N` are allowed.
2. **Rows of segments.** With `at this` on the signature, the first segment and every resumed segment run with `{ this: T, at: this, in: any }`, and `start` and direct calls establish the position. Without it, the first segment enters with `{ this: T, at: none, in: any }` and each resume after an `await` enters with `{ this: T, at: this, in: any }`. A global coroutine runs with `{ this: none, at: none, in: any }`. After an `if` of which only one branch awaits, the row is the weaker of the two branches ([Functions and Context Rows](functions.md#rules): transitions).
3. **Where `await` stands.** `await` is allowed at the top level of an `async fn` body and inside `if`/`else`, `while` and integer-range `for` blocks whose executor is the coroutine's owner. It is an error inside `for b in q`, `if let`, `match`, `summon`, `attach`, `at this`, `positioned`, `in` and `anchored` blocks, inside a `const for` or `const if`, and inside an `on` handler or an `every` block.
4. **`await <time>`.** The instance resumes on the tick `<time>` after the one it suspended on.
5. **`await until <expr>`.** The condition is tested every tick while the instance waits, and the instance resumes on the first tick it holds. The condition is per-tick code for the price tags of NBT ([Values and Locations](values.md#rules)).
6. **`await f(args)`.** Inside an `async fn`, `await f(args)` or `await this.f(args)` runs the coroutine `f` of the same owner as part of the calling instance and resumes the caller when `f` finishes. `await b.f()` on another entity's coroutine and a recursive chain of `await` calls are errors. `f`'s `return` continues the caller in the same chain.
7. **`start`.** `start f(args)` and `start b.f(args)` start an instance on the executor (or `b`) and return at once; the instance's first segment, up to its first wait, runs in the caller's chain. Starting a coroutine while the owner already runs an instance of it is a contract violation in `--debug` builds and restarts the instance from the beginning in release builds.
8. **`cancel`.** `cancel f` and `cancel b.f` end the running instance at once; an owner has at most one instance of a coroutine, so the name is enough. `cancel f()` is accepted, and an argument list in it is unused, with a warning.
9. **One instance per owner.** An entity runs at most one instance of each coroutine, and a global coroutine has at most one instance in the world.
10. **Live values.** Only `score` locals and `score`-backed parameters (`int`, `bool`, an `enum`) may be live across an `await`. An `nbt` local or an NBT-passed parameter (`float`, `string`) that is defined before an `await` and read after it, across a loop back-edge included, is an error. An `nbt` local that is declared and consumed between two waits without crossing one is allowed.
11. **`break` and `continue`.** Neither may stand in a loop whose body contains an `await` ([Statements and Expressions](statements.md#rules)).
12. **Death.** An entity that dies or is discarded while its instance waits ends the instance silently. A player's scores and tags survive death, so a player's instance continues across the respawn.
13. **Unloading.** An instance whose wake tick passes while its entity is unloaded, or its player offline, is skipped at that wake. It resumes, late, at the next wake or poll of the same coroutine, which another instance or a `start` causes, and never if none comes.
14. **`poll every`.** `poll every <time>` is allowed once on an entity coroutine that awaits, anywhere among its clauses; it is an error on a synchronous function, on a global coroutine, and on a coroutine that never awaits. While an instance may be running, the coroutine is polled every `<time>`, and an instance whose wake passed while it was unloaded, or that waits on `await until`, resumes within `<time>` of being loaded again. The pending wakes of other instances are unchanged. Polling applies to the instances `start` makes: a coroutine run through `await f()` is part of the caller's instance and is polled by the caller's own `poll every`; an `await` of a `poll every` coroutine from a coroutine without the clause is a warning.
15. **What polling costs.** The count of running instances that keeps the poll going is decreased by completion, `return`, `cancel` and a program `kill` of an owner that cannot be a player; an owner that dies outside a program `kill` (a player's attack, a vanilla `kill @e[...]`, another pack, a despawn), a `kill` of an instance whose owner may be a player, a `detach` while it runs, and a player who never returns leave it too high. The count is never too low. A count above zero costs one poll per period: a call, a game-time read and a scan of the class.
16. **`/reload`.** When `load` finds that the program changed since the pack was last loaded, every running instance of the old program is cancelled.
17. **Cost.** Each wake starts a new chain, so `cost <= N` on an `async fn` bounds the chain of one segment of one instance. `seam cost` reports the segment costs and the cost of the wake dispatcher over all running instances ([Command-Line Reference](../cli.md#reading-seam-cost---tick)).
18. **`extern fn`.** An `extern fn` is never a coroutine: `start`, `cancel` and `await` of one are errors ([Functions and Context Rows](functions.md#rules)).
