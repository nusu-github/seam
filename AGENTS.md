# AGENTS.md

Instructions for anyone, human or agent, who changes this repository. Claude
Code reads this file through `CLAUDE.md`. Keep it current: a rule that is no
longer true is removed, not left to rot.

## 1. What Seam is

Seam is a statically typed systems language for the Minecraft Java Edition
command VM. It compiles `.seam` programs to data packs for exactly one game
version (26.3, pack format 121.0). The direction is fixed (`docs/decisions.md`
D35): instructions as thin as C, checks as hard as Rust or SPARK. High-level
game objects (items, dialogs, regions, NPCs, menus) are frameworks written as
Seam modules plus `--merge` JSON, never syntax.

Every proposed construct passes three admission tests or is rejected:

1. **Thinness.** Its lowering is what an expert writes by hand; every emitted
   command is attributable to a source construct and counted by `seam cost`.
2. **Proof.** It rejects at compile time a bug that hand-written mcfunction
   shows only at run time.
3. **Foundation.** It lets a mechanism be written as a Seam module without a
   compiler change.

## 2. Repository map

| Path | Holds |
|---|---|
| `crates/seam-base`, `seam-mc`, `seam-syntax`, `seam-check`, `seam-mir`, `seam-lower`, `seam`, `seam-cli` | The compiler, in dependency order; `seam` is the facade and holds the end-to-end tests, `seam-cli` the binary |
| `docs/` | The public documentation site (VitePress) and `decisions.md`, the decision log (excluded from the site) |
| `examples/` | Ten numbered programs plus `boss.seam` and `fact.seam`, all snapshot-tested and server-verified |
| `tools/` | `mcserver.py` (headless test servers), `mcclient.py` (a real client), `gamedata.py` (embedded command tree), probe programs, packs and scenarios |
| `bench/` | The lowering-cost benchmark pack and its results |
| `server/`, `server-carpet/` | Local test servers, ignored by git |
| `.private/` | Reports and design notes for the maintainer, excluded from git; never committed |

## 3. Building and checking

Run before every commit, in this order; never push a failing state:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm --prefix docs run build
```

- Snapshot tests (insta) in `crates/seam/tests/` pin the compiled release and
  debug output of every lowering rule, example and probe program. A changed
  snapshot is read line by line before it is accepted, and the commit message
  says why the output changed.
- A change to lowering, or to any claim about how the game behaves, gets a
  scenario under `tools/scenarios/` and is run on the headless server
  (`python tools/mcserver.py run ...`, Java 25). Player-side facts run on the
  Carpet server; a death, respawn, kick or timeout needs `tools/mcclient.py`.
- Probe and example `.seam` files are LF. The build id hashes the module, so
  CRLF changes ids and snapshots fail only in CI.
- Never chain `git commit` or `git push` after a test or a server run in one
  shell line unless the chain is gated on the exit code.

## 4. Workflow

- Everything in the repository is in English: documents, comments, commit
  messages, issues, decision entries.
- Commit messages are one imperative sentence without a prefix or a trailing
  period, as in `Accept \`cancel f\` and \`cancel b.f\` without arguments`.
- A small, self-contained fix (a few lines, an obvious defect, its test, a doc
  line) goes straight to `main` with `Fixes #N`. A design item, anything that
  touches many files, or anything a review should see goes on a branch with a
  PR and gets an adversarial review before it is called done.
- Every design decision gets an entry `D<n>` in `docs/decisions.md`: context,
  decision, consequences, alternatives, date. The entry is the only place
  where rationale and rejected alternatives are written down (section 6.4).
- File an issue for every concern found while working, without asking; one
  that proves unnecessary is closed with a reason.
- Until v1.0.0 the repository is private and APIs, syntax, naming and the MSRV
  may break freely. Binaries, the site and packs may ship earlier.
- `docs/spec.md` describes only what the current compiler accepts. A feature's
  documentation lands in the same change as its implementation, never ahead.

A new construct lands with all of: its section and its rules in the language
description, a CLI entry if it has a flag, snapshot tests, a scenario if it
rests on a game fact, a CHANGELOG line, and a decision entry if a decision was
taken.

## 5. Documentation policy: the models

The documentation follows four models. When unsure what a page may say, ask
"would that model's documentation say this here?"

| Model | What it decides for Seam |
|---|---|
| **Solidity documentation** | The page map and what each page contains. A language compiled to a constrained VM, with a cost model (gas ↔ chain), VM versions, inline assembly (↔ unchecked commands), a storage layout published as ABI, one language description instead of a separate reference and spec, a security page, a changelog, and no published decision log |
| **The Go language specification** | The prose of every rule in the language description: what is, in the present tense, with no "why", no history, no implementation |
| **The Rust documentation family** | Which pages exist: Book ↔ tutorial, rustc-dev-guide ↔ internals, RFCs ↔ `decisions.md` (kept in the repository, not published), Edition Guide ↔ migration, Release Notes ↔ CHANGELOG |
| **Zig's language reference** | Every snippet on the site is compiled and every printed output is captured from the compiler by a test |

Pages are sorted by Diátaxis genre and never mix genres: a tutorial teaches by
doing, a how-to solves one task, a reference states facts, an explanation
tells why and how.

## 6. Documentation policy: the pages

### 6.1 Page map

| Page | Genre | Reader | Contains | Never contains |
|---|---|---|---|---|
| `README.md` | Overview | Someone deciding whether to try Seam; shipped in the release archive | One-paragraph pitch, the feature list (the only copy), install in five lines, the three CLI commands in one line each, links to the site, "Skip Seam when", a link to CONTRIBUTING, license | Contributor workflow, test infrastructure, server setup, anything about `tools/` |
| `docs/index.md` | Overview | Site visitor | One-line tagline, the features grid, the at-a-glance program with its emitted output, links | Install steps, CLI tables, the example table |
| `docs/install.md` (planned) | How-to | New user | Binary and Cargo install, VS Code extension, first build, `/reload` | Language content |
| `docs/tutorial.md` | Tutorial | Data pack author new to Seam | Eight steps, each a complete file, its command, its printed output, what to look at in the world | Rules stated for their own sake, edge cases, citations, lowering detail beyond "open the emitted file and see" |
| `docs/migration.md` | How-to | Author of an existing pack | Procedures: `--merge`, calling across the boundary, lifting a function, changing pack order | Rules that belong in the spec; it links to them |
| `docs/language/*.md` (planned; replaces `syntax.md` and `spec.md`) | Reference, descriptive then normative | Author looking something up, or settling what a program means | The language description (section 6.7): one page per topic, each with forms, meanings and tables first and a numbered **Rules** block last; a cheatsheet page and the grammar page | Lowering, cost formulas, CLI, rationale, rejected alternatives, history, mechanism, measured times, test evidence |
| `docs/cli.md` (planned) | Reference | User at a terminal | Commands, flags, exit codes, the output directory layout, how to read `seam cost` and `seam cost --tick` | Language rules |
| `docs/security.md` (planned) | Explanation | Author shipping a pack | What the compiler guarantees and what it does not: unchecked commands, `/trigger` values as untrusted input, another pack overriding `--chain-limit`'s game rule, `--merge` collisions, `--debug` chat output in a shipped pack, compiler-owned names | Rules that belong in the language description; it links to them |
| `docs/internals.md` | Explanation, plus the ABI reference | Contributor, or an author who reads the emitted pack | The design principles (the three admission tests), the pipeline, the game model with citations, runtime naming and layout, lowering shapes, the measured weight table with its date and setup | Test inventory, server setup, how to measure, Rust identifiers |
| `docs/glossary.md` (planned) | Reference | Everyone | One entry per term of section 7 | — |
| `docs/roadmap.md` | Explanation | Anyone asking what is next | Future milestones as themes, with issue links | Released versions (CHANGELOG), lowering detail, flag names for releases more than one ahead |
| `CHANGELOG.md` (planned) | Reference | Upgrading user | One section per version, Keep a Changelog headings | — |
| `CONTRIBUTING.md` (planned) | How-to | Contributor | Build and check, snapshot review, the test servers, `mcclient.py`, the scenario inventory, measuring pitfalls | — |
| `docs/decisions.md` | Explanation (ADR log) | Maintainer | One entry per decision; stays out of the site (`srcExclude`) and no user-facing page cites an entry | — |
| `examples/README.md` | Reference | User browsing examples | The table of programs, how to build one, what each warning means | Decision numbers, measured times |

Until the planned pages exist, their content lives where it is today; a change
does not add a third copy.

### 6.2 What user-facing pages never contain

User-facing pages are every page above except `internals.md`,
`CONTRIBUTING.md` and `decisions.md`. Until the planned pages exist,
`syntax.md` and `spec.md` are user-facing pages under the rules of the
language description. They never contain:

- Paths under `tools/` (scenarios, probe programs, packs, generators), test
  names, or "measured with", "verified by".
- Decision numbers (`D47`), issue or PR numbers (`#94`), except that the
  roadmap links issues and the changelog links PRs.
- Dates, or the words "now", "currently", "no longer", "was rejected", "used
  to", "amended": the page describes the present release.
- Measured times (`µs`, `ns`, `ms`). A ratio is allowed ("a player's NBT test
  costs about a thousand scores") and links to the weight table in
  `internals.md`.
- Rust identifiers, crate paths, module names, MIR node names, Mojang class
  names.
- The first person, and the reader addressed as a colleague ("we chose",
  "we measured").
- A rule and its rationale in one sentence. The rule stays; the rationale goes
  to `decisions.md` or, when a user needs it, to `internals.md`.

### 6.3 Rules per genre

**Language description.** Each page has two parts. The description comes
first: tables and short prose giving form, meaning and one example per row,
one term per concept (the glossary's), cost only as a category ("per tick",
"per event") with a link to the CLI page, an edge case as one example with a
pointer to its rule. The **Rules** block comes last: present tense,
indicative, one rule per numbered item, stating what the compiler accepts,
rejects or emits and what the program then does in the game. Mechanism is
named only through public names (section 7 and the stable public names);
compiler-owned names, helper functions and register choices are
`internals.md`. A procedure (how to reorder packs, how to migrate) is
`migration.md`; the rule it rests on is stated here and linked. A limitation
is stated as a rule ("`sin` is unrelated to the sine beyond `|x| ≈ 8.8e14`"),
not as a confession. Rules are cited as "Entities, rule 4".

**Tutorial.** Every step is a whole file the reader can copy, followed by the
exact command and the exact output, then one paragraph on what happened. A
step shows an error or a warning only on purpose, and then says so. Nothing
is introduced that the step does not use.

**How-to.** Numbered steps, each with the command or the code. Starts from a
stated situation, ends at a stated result. Links to the spec for every rule it
relies on.

**Internals.** May cite a scenario or a benchmark once per fact, in
parentheses, as evidence. Every measured number appears once, in the weight
table, with the server, the method and the date; other sections refer to the
table. Mojang class names are citations, written as such. Rust symbols belong
in rustdoc and code comments, not here.

**Changelog.** Added, Changed, Removed, Fixed; one line per user-visible
change; the compiler's output format is user-visible.

**Roadmap.** The future only, as themes. A milestone names its problem and
links its issues; it does not name flags, lowering, or helper functions.

### 6.4 Where each kind of sentence goes

| The sentence says | It goes to |
|---|---|
| What a construct accepts, rejects, emits, does | The **Rules** block of its language page |
| The form to write and a lookup table | The description part of its language page, or the cheatsheet |
| How to achieve a task, in steps | `migration.md`, `install.md` |
| Why the rule is what it is; what else was tried | `decisions.md` (never cited from a user page) |
| How the compiler implements it; what the game does underneath | `internals.md` |
| What the compiler does not protect against | `security.md` |
| What it costs in time | `internals.md` section 5, once |
| How it was tested or measured | `CONTRIBUTING.md`, or a parenthesis in `internals.md` |
| What changed between versions | `CHANGELOG.md` |
| What is planned | `roadmap.md` |

### 6.5 Snippets and printed output

- Every `seam` fence on a user-facing page is a complete program unless it is
  marked as a fragment, and compiles with `seam check` as written.
- A fence whose first line is `// file: <name>.seam` is a whole program and
  the file the surrounding text names. A `sh` fence that runs `seam <command>
  <file>` is followed by a `text` fence holding that command's exact output.
  These pairs are what the documentation test compiles and compares.
- A fragment fence (no `// file:` line, not a whole program) is marked with
  the attribute `seam fragment` and is not run.
- Emitted `.mcfunction` shown on a page is copied from a build of the program
  shown, never written by hand.
- A snippet that prints a warning either avoids it or shows it and explains
  it; an unmentioned warning is a defect of the page.
- A change that alters the compiler's printed output, costs, or emitted shape
  updates the pages in the same commit.

### 6.6 Checklist for a documentation change

1. Which page, by genre? Does the sentence belong there (6.4)?
2. Any token from 6.2? Remove it or move the sentence.
3. Snippet compiled, output pasted from the compiler, warning accounted for?
4. Cross-reference by page and section title, not "see above".
5. Term in the glossary? If new, add it there first.
6. `npm --prefix docs run build` clean (dead links, anchors).

### 6.7 The language description

`syntax.md` and `spec.md` merge into one section of the site, "Language",
on the Solidity model, so that a form and its rule are never written twice:

| Page | Covers (today's sections) |
|---|---|
| `lexical.md` | Encoding, comments, identifiers, literals, statement termination, keywords (syntax 1) |
| `program.md` | Root file, `namespace`, `import`, top-level items, entry points, load and tick order, output directory and `--merge` (syntax 2, spec 3.10) |
| `entities.md` | Classes, inheritance, fields and physical names, multiplicity, relations, captures, `summon`/`attach`/`detach`, records and `sweep every` (syntax 3, 7 relations, spec 3.3) |
| `values.md` | Locations, `int`, `float`, `bool`, `string`, `enum`, constants, `const for`/`const if`, per-tick NBT price tags, types table (syntax 5, 10, spec 3.4) |
| `functions.md` | Signatures, parameters and returns, context rows, `when` guards, forks, recursion, `extern fn` (syntax 4, spec 3.2, 3.5) |
| `statements.md` | The statement table, `if`/`match`/loops/blocks, `return`/`break`/`continue`, expressions, operator precedence, built-ins (syntax 6, 7) |
| `commands.md` | Vanilla commands as statements, validation, context inference, splices, text components, `dyn`, unchecked commands (syntax 6.1, 6.2, spec 3.6, 3.11) |
| `selectors.md` | Selector arguments, range rules, multiplicity (syntax 8) |
| `coroutines.md` | `async fn`, `await`, `start`/`cancel`, liveness, `poll every`, `/reload` (spec 3.8) |
| `contracts.md` | `requires`, `ensures`, `invariant`, `assume`, `cost <= N`, debug builds, the chain cost model (spec 3.7, 3.9) |
| `events.md` | `on` handlers of the three kinds, `every`, periodic entries (syntax 9, spec 3.12) |
| `cheatsheet.md` | One-screen tables: statements, clauses, selector forms, built-ins |
| `grammar.md` | The EBNF (syntax 11) |

Each page: description, then **Rules**. The overview of today's spec §1–2
(what the type system captures, mcfunction as an instruction set) becomes the
opening of `internals.md`; the three admission tests go with it.

## 7. Vocabulary

One word per concept, everywhere. These are the terms, with the word that is
not used in parentheses:

- **context row**, **row**: the `this` / `at` / `in` requirement of a function
  or block (not "context signature")
- **executor**: the entity `@s` stands for (not "sender", "source")
- **fork**: an `execute as`/`at` over a selector that runs a line once per
  entity (not "loop" for this)
- **chain**, **chain cost**: the count against `max_command_sequence_length`
  (not "command count", "budget" alone)
- **budget**: a `cost <= N` clause
- **scan**: one evaluation of a selector that walks every loaded entity
- **segment**: the commands of a coroutine between two waits
- **instance**: one entity's run of a coroutine
- **record**: an entity's storage compound `<ns>:seam/e/<id>`
- **sweep**: the periodic deletion of records of missing entities
- **generation**: the count epoch of a `poll every` coroutine
- **world epoch**: the load counter behind `join` and `leave`
- **price tag**: the per-tick NBT diagnostic
- **physical name**: the objective, tag or holder bound with `in "..."`
- **action handler**, **scanned handler**, **change handler**: the three kinds
  of `on`
- **periodic entry**: an `every` block, the sweep, or a `.every` of
  `poll every`
- **unchecked command**: a backtick line or block (not "raw", "inline
  assembly" except as a simile once)
- **splice**: `${expr}` (not "interpolation")
- **the game**, **the server**: Minecraft Java Edition 26.3 (not "MC",
  "vanilla" except to contrast with a mod)
- **the compiler**: `seam` (not "we", "Seam" as an actor)
