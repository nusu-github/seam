# Seam for Visual Studio Code

Syntax highlighting for [Seam](https://github.com/nusu-github/seam), a
language that compiles to Minecraft Java Edition data packs. A TextMate
grammar only: keywords, the context rows (`as`, `at`, `in`), contracts,
`enum` and `match`, selectors, coordinates, time literals, `${...}`
splices, and vanilla command lines, which are coloured as commands with
their first word as the command name. Backtick lines and blocks (unchecked
commands) are raw text. Comments are `//` and `/* */`.

There is no language server yet; diagnostics come from `seam check`
([#29](https://github.com/nusu-github/seam/issues/29) tracks the server).

## Install

Each release on the
[releases page](https://github.com/nusu-github/seam/releases) carries a
`seam-language-<version>.vsix`. In VS Code: Extensions, the `...` menu,
"Install from VSIX...". Or from a terminal:

```
code --install-extension seam-language-<version>.vsix
```

## Working on the grammar

The grammar is `syntaxes/seam.tmLanguage.json`. The list of vanilla
command names in it is written by `tools/gamedata.py grammar` from the
command tree the compiler embeds, so that the editor and the compiler
agree on what a command is; do not edit that one pattern by hand.

```
npm install
npm test                  # the snapshot of test/sample.seam
npm run update-snapshots  # after a deliberate change
npm run package           # writes the .vsix (runs vsce from the registry)
```

`vsce` is not a dependency of the extension: its optional signing
binaries carry a licence the repository's dependency policy does not
accept, and packaging needs none of them.
