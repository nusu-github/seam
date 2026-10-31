# Seam

Seam is a language that compiles to Minecraft Java Edition data packs. It is
designed around the execution model of mcfunction rather than around an
existing language: context requirement rows, value locations, selector
multiplicity, a command cost model, and multi-tick control flow. The name is
the thesis: the seam between the world side and the computation side is
explicit in the source.

Status: design stage with a compiler front end. The repository folder still
carries the old working name, MCFunctionPP. Target: Java Edition 26.3 and
later.

- [docs/design.md](docs/design.md): the language as designed so far.
- [docs/syntax.md](docs/syntax.md): the surface syntax, with a grammar.
- [docs/decisions.md](docs/decisions.md): the decision log, with alternatives.
- [bench/](bench/README.md): a data pack that measures the cost of each
  lowering, to fill the compiler's weight table. Not yet run in-game.
- [examples/boss.seam](examples/boss.seam): the complete example of the
  syntax document.

## Compiler

A Cargo workspace. The core is a library without I/O, so that a language
server can reuse it; the binary is a thin front end.

| Crate | Contents |
|---|---|
| `crates/seam` | `syntax` (tokens, AST, parser, the vanilla command names), `ctx` (context rows and the call check of design 3.2), `types` (locations, multiplicities), `mir` (the command graph), `cost` (chain cost, symbolic in selector cardinalities), `emit` (the data pack), `examples` (hand-built programs) |
| `crates/seam-cli` | the `seam` binary: `check`, `build`, `cost`, `example` |

The back end works end to end on hand-built programs, and the front end
parses `docs/syntax.md` into the AST, so `seam check` reports syntax errors.
The checker that connects the AST to the rows and the back end is the next
piece of work; `build` and `cost` stop after parsing.

```
cargo test --workspace
cargo run -p seam-cli -- example boss -o target/boss-pack
cargo run -p seam-cli -- check examples/boss.seam
```

`example boss` writes the data pack of design section 5 and prints the chain
cost of each function, for instance
`ns:pulse = 2 + 3*|@e[type=zombie,tag=Boss,distance=..10]|`.

Golden tests use [insta](https://insta.rs); after an intended change to the
generated output, review and accept the snapshots with `cargo insta review`
or `INSTA_UPDATE=always cargo test`.
