# Roadmap

The milestones planned toward `v1.0.0`, each as the problem it solves and the
issues that track it. What each release contained is in the
[changelog](https://github.com/nusu-github/seam/blob/main/CHANGELOG.md). The
order is a plan, not a promise: a milestone ships when its gate holds, and
every construct it adds passes the three admission tests of
[Compiler Internals](internals.md#design-principles).

## v0.4.0 — Entity identity, framework modules, world migration

Frameworks written as Seam modules (zones, dialogs, items) need a few
primitives the language does not have yet, and a world that was built with an
older program needs its state carried over.
[All v0.4.0 issues](https://github.com/nusu-github/seam/issues?q=milestone%3Av0.4.0).

- **Entity identity as a value.** An entity's id readable as an `int` and a
  selector key that finds it again, so that a module can keep a reference
  without a scan it cannot see ([#98](https://github.com/nusu-github/seam/issues/98));
  child entities whose lifetime follows their owner
  ([#26](https://github.com/nusu-github/seam/issues/26)); a handler for mobs
  that disappear ([#99](https://github.com/nusu-github/seam/issues/99));
  classes over several vanilla types
  ([#33](https://github.com/nusu-github/seam/issues/33)).
- **World migration.** A renamed or retyped field keeps the state of an
  existing world ([#32](https://github.com/nusu-github/seam/issues/32)).
- **Framework modules as dogfood.** Zones, dialogs over `/trigger`, items
  over advancement triggers and Bookshelf wrappers written as ordinary Seam
  modules plus merged JSON, and one minigame built on them
  ([#100](https://github.com/nusu-github/seam/issues/100)); random providers
  ([#101](https://github.com/nusu-github/seam/issues/101)); file-private
  declarations for a module's own globals
  ([#203](https://github.com/nusu-github/seam/issues/203)); another pack's
  storage and functions with arguments
  ([#149](https://github.com/nusu-github/seam/issues/149),
  [#140](https://github.com/nusu-github/seam/issues/140)).
- **Ergonomics.** Coordinates on `summon`
  ([#81](https://github.com/nusu-github/seam/issues/81)), enum variants
  inferred from context ([#83](https://github.com/nusu-github/seam/issues/83)),
  an `else` on an empty query ([#86](https://github.com/nusu-github/seam/issues/86)),
  `await` inside `match` and `const for`
  ([#243](https://github.com/nusu-github/seam/issues/243),
  [#257](https://github.com/nusu-github/seam/issues/257)).
- **Follow-ups of v0.3.0.** A build id that a whitespace edit does not
  change ([#273](https://github.com/nusu-github/seam/issues/273)), a stale
  coroutine after a program change
  ([#130](https://github.com/nusu-github/seam/issues/130)), the price tags
  that per-tick code still escapes
  ([#133](https://github.com/nusu-github/seam/issues/133),
  [#136](https://github.com/nusu-github/seam/issues/136)).

## v0.5.0 — Tooling: see the program while writing it, test it without a server

Writing Seam today means switching between an editor, the CLI and a running
server. [All v0.5.0 issues](https://github.com/nusu-github/seam/issues?q=milestone%3Av0.5.0).

- A language server with rows, costs and completion in the editor
  ([#29](https://github.com/nusu-github/seam/issues/29)).
- Tests written in the language and run in the game's test framework
  ([#12](https://github.com/nusu-github/seam/issues/12)), and a way to check
  arithmetic and costs without a server
  ([#232](https://github.com/nusu-github/seam/issues/232)).
- An in-game view of a debug build's state
  ([#28](https://github.com/nusu-github/seam/issues/28)), and a build profile
  that keeps the abandon of a failed precondition in production
  ([#34](https://github.com/nusu-github/seam/issues/34)).
- What a pack creates in a world, and one archive to distribute it
  ([#163](https://github.com/nusu-github/seam/issues/163),
  [#164](https://github.com/nusu-github/seam/issues/164)).
- Rebuild on save, source maps into the emitted functions, a browser
  playground ([#229](https://github.com/nusu-github/seam/issues/229),
  [#227](https://github.com/nusu-github/seam/issues/227),
  [#233](https://github.com/nusu-github/seam/issues/233)).

## v0.6.0 — Backend: fewer commands for the same program

The lowering is one command per source construct; the measurements of v0.3
show where several constructs can share one.
[All v0.6.0 issues](https://github.com/nusu-github/seam/issues?q=milestone%3Av0.6.0).

- The measured savings: branches, `match` dispatch, counted loops, combined
  conditions, records read once per method, aggregate forks
  ([#102](https://github.com/nusu-github/seam/issues/102) to
  [#108](https://github.com/nusu-github/seam/issues/108)).
- A region IR with liveness, so temporaries are reused and loop-invariant
  reads hoisted ([#3](https://github.com/nusu-github/seam/issues/3),
  [#4](https://github.com/nusu-github/seam/issues/4),
  [#82](https://github.com/nusu-github/seam/issues/82)), and adjacent record
  statements fused into one macro
  ([#2](https://github.com/nusu-github/seam/issues/2)).
- Contracts that prove a watched operation safe and drop its watch
  ([#5](https://github.com/nusu-github/seam/issues/5)).
- The measurements behind the choices, repeated on a stable baseline
  ([#1](https://github.com/nusu-github/seam/issues/1),
  [#213](https://github.com/nusu-github/seam/issues/213),
  [#214](https://github.com/nusu-github/seam/issues/214)).

## v0.7.0 — Hardening: game versions, conformance, diagnostics

The compiler targets one game version and trusts a set of measured facts; a
new version must not be guessed at, and every diagnostic must be right before
the language is frozen.
[All v0.7.0 issues](https://github.com/nusu-github/seam/issues?q=milestone%3Av0.7.0).

- A target game version, with the command tree and registries regenerated
  from the game's data and a lowering refused until its facts have passed
  there ([#111](https://github.com/nusu-github/seam/issues/111),
  [#162](https://github.com/nusu-github/seam/issues/162)).
- A conformance suite: one scenario per game fact, keyed by version
  ([#110](https://github.com/nusu-github/seam/issues/110)).
- Every name shared with another pack declared on purpose
  ([#109](https://github.com/nusu-github/seam/issues/109)).
- Every diagnostic reviewed, every correct program the row checker rejects
  collected and fixed, a directory of programs that must fail
  ([#166](https://github.com/nusu-github/seam/issues/166),
  [#165](https://github.com/nusu-github/seam/issues/165),
  [#271](https://github.com/nusu-github/seam/issues/271)).

## v0.8.0 — Production: a shipped map and published framework modules

The v0.4.0 modules, hardened and published with a complete map that stands on
them, written entirely in Seam, before the language is frozen.
[All v0.8.0 issues](https://github.com/nusu-github/seam/issues?q=milestone%3Av0.8.0).

- A distribution world, published, with a map-making guide as the tutorial's
  sequel ([#168](https://github.com/nusu-github/seam/issues/168),
  [#169](https://github.com/nusu-github/seam/issues/169)).
- The framework modules as a versioned library pack
  ([#172](https://github.com/nusu-github/seam/issues/172)).
- Every construct of v0.3 to v0.7 reviewed against the admission tests
  ([#170](https://github.com/nusu-github/seam/issues/170)).

## v1.0.0 — Stability

The surface syntax, the context row rules and the stable public names
(`<ns>:<fn>`, `<ns>.<Class>`) freeze under semantic versioning, with a
written policy for breaking changes, deprecation and supported game versions
([#171](https://github.com/nusu-github/seam/issues/171)), and signed or
documented release binaries
([#248](https://github.com/nusu-github/seam/issues/248)).
[All v1.0.0 issues](https://github.com/nusu-github/seam/issues?q=milestone%3Av1.0.0).
