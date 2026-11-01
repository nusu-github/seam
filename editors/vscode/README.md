# Seam for Visual Studio Code

Syntax highlighting for [Seam](https://github.com/nusu-github/seam), a
typed language that compiles to Minecraft Java Edition 26.3 data packs.

Highlights keywords, execution context rows (`as`, `at`, `in`), contracts
(`requires`, `ensures`, `invariant`, `assume`, `cost`), `enum` and `match`,
selectors, coordinates, time literals, `${...}` splices, and vanilla 26.3
command statements. Unchecked backtick command blocks are highlighted as raw
command text.

## Installation

Each release on the
[releases page](https://github.com/nusu-github/seam/releases) includes a
prebuilt `seam-language-<version>.vsix`. Install it from the VS Code Extensions
menu (`...` $\rightarrow$ **Install from VSIX...**) or from a terminal:

```sh
code --install-extension seam-language-<version>.vsix
```

## Updating the TextMate grammar

The grammar is defined in `syntaxes/seam.tmLanguage.json`. The pattern matching
vanilla 26.3 command names is generated automatically by
`python tools/gamedata.py grammar` from the embedded Brigadier command tree so
the editor and compiler always recognize the exact same command set:

```sh
npm install
npm test                  # verify snapshot against test/sample.seam
npm run update-snapshots  # update snapshot after an intentional grammar change
npm run package           # build seam-language-<version>.vsix
```
