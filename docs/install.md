# Getting Started

Seam compiles `.seam` programs to data packs for Minecraft Java Edition 26.3
(pack format `121.0`). This page installs the compiler, builds a first pack
and loads it into a world.

## 1. Install the compiler

### Prebuilt binaries

Each release on the [releases page](https://github.com/nusu-github/seam/releases)
provides an archive for Windows x64, Linux x64, and macOS (Apple Silicon and
Intel), with `sha256sums.txt` over the archives. Unpack the archive and place
`seam` on your `PATH`. Windows may show a SmartScreen warning the first time
you run it, because the binary is not signed.

### With Cargo

With Rust 1.88 or later installed:

```sh
# Fetch the prebuilt binary of the latest release
cargo binstall --git https://github.com/nusu-github/seam seam-cli

# Or build from source
cargo install --git https://github.com/nusu-github/seam seam-cli
```

### Check the installation

```sh
seam --version
```

## 2. Syntax highlighting in VS Code

Each release includes `seam-language-<version>.vsix`, which highlights `.seam`
files. Install it from the Extensions menu (`...` → **Install from VSIX...**)
or from a terminal:

```sh
code --install-extension seam-language-<version>.vsix
```

## 3. Build a first pack

Create `hello.seam`:

```seam
namespace hello

load {
    tellraw @a "hello is loaded"
}

fn greet() {
    tellraw @a "Hello from Seam"
}
```

Check it:

```sh
seam check hello.seam
```

```text
ok: 2 items in namespace `hello` from 1 file, 2 classes, 1 functions
```

The two classes are the built-in `Entity` and `Player`. Build it into a
world's `datapacks/` folder:

```sh
seam build hello.seam -o <world>/datapacks/hello
```

The build prints the files it writes and the chain cost of every function
(`greet` costs 2: one for the call, one for its line). The output directory
is a complete data pack:

```text
hello/
├── pack.mcmeta
└── data/
    ├── hello/function/
    │   ├── greet.mcfunction
    │   └── load.mcfunction
    └── minecraft/tags/function/
        └── load.json
```

Every generated function starts with a comment naming its context row;
`greet` needs none:

```mcfunction
# hello:greet  {}
tellraw @a "Hello from Seam"
```

In the world, run `/reload`, then `/function hello:greet`.

The output directory belongs to the compiler: `data/<ns>/function/` and
`data/<ns>/advancement/on/` are cleared before each build. Keep hand-written
files in a separate directory and pass it with `--merge`
([Command-Line Reference](cli.md)).

## Where to go next

- [Seam in 15 Minutes](tutorial.md): execution contexts, entity classes, cost
  budgets, coroutines, contracts, events and multi-file programs, one step
  each.
- [Migrating a Data Pack](migration.md): adopting Seam next to an existing
  pack.
- [Command-Line Reference](cli.md): every command and flag, and how to read
  `seam cost`.
