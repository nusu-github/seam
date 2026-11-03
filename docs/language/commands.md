# Vanilla Commands

A vanilla command is a statement. The compiler parses it against the
embedded Java Edition 26.3 command tree, infers the context row it needs,
and expands the `${expr}` splices in it. This page covers recognition,
validation, context inference, splices, text components, `dyn` and
unchecked commands. The context rows themselves are on
[Functions and Context Rows](functions.md); selectors on
[Selectors](selectors.md).

## Recognition

A statement whose first token is a vanilla 26.3 command name is a vanilla
command, unless the name is immediately followed by an assignment operator
(`=`, `+=`, `-=`, `*=`, `/=`, `%=`) or by `(`, `.`, `[` without whitespace:
`kill @s` is a command, `kill(this)` a function call, and `time = 5` an
assignment.

A command runs to the end of the line, to `;`, to an unmatched `}`, or to a
trailing `//` comment that is preceded by whitespace and stands outside
quotes (`"..."`, `'...'`) and brackets (`[...]`, `{...}`).

## Validation

Every vanilla command is checked against the command tree:

- **Validated:** subcommand keywords (with typo suggestions), argument
  counts, numeric bounds, ranges, time literals, selector keys and
  single-entity or player-only constraints, resource locations, the
  code-defined `minecraft:` registries (`attribute`, `block`, `entity_type`,
  `item`, `mob_effect`, `particle_type`, `point_of_interest_type`),
  objective names, scoreboard operations, and coordinates.
- **Shape-checked only:** JSON text components, SNBT compounds and paths,
  item components, block states, loot tables, dimensions, teams, data-driven
  registries (enchantments, biomes, damage types and the like),
  non-`minecraft:` ids, and `#tags`.

## Context inference

The compiler walks the command and its `execute` subcommands from left to
right and infers the row the line needs:

- `@s`, and an omitted entity target (`kill`, `clear`, `gamemode <mode>`,
  `tp <destination>`, `effect clear`, `team join <team>`, `trigger`,
  `spectate`, `transfer`), require `this`.
- `~` and `^` coordinates, `@p`, `@n`, the spatial selector keys
  (`distance`; `dx`, `dy`, `dz` when any of `x`, `y`, `z` is omitted;
  `sort=nearest`, `sort=furthest`), and an omitted position
  (`summon <type>`, `particle <effect>`, `setworldspawn`, `spawnpoint`,
  `locate`, `place`) require `at`.
- An `execute` prefix provides what it establishes to the rest of its own
  line: `as` provides `this`, `at` and `positioned` provide `at`, `on`
  provides `this` from the relation, `summon` provides `this` (and requires
  `at` itself); `align` and `positioned over` require `at`.

### Stale position after moving `@s`

Moving the executor (`tp @s`, `teleport @s`, `ride @s mount`,
`spreadplayers` on `@s`) under `at this` leaves the execution position where
it was. A later use of `~`, `^`, `@p`, `distance`, or a call of a function
that declares `at` gets a warning:

```text
warning: `@s` was moved by `tp`, so the position is no longer the executor's
help: wrap the statements after the `tp` in `at this { ... }`
```

`at this { ... }` after the move takes the new position;
`positioned ~ ~ ~ { ... }` keeps the old one on purpose
([Functions and Context Rows](functions.md#rules): stale position).

## Splices

Inside a vanilla command, `${expr}` stands for the compiled form of `expr`:

| Spliced expression | Substituted syntax in `.mcfunction` | Example |
|---|---|---|
| `const` value `${BASE_DAMAGE}` | Literal constant text; a `float` in the shortest digits of its `f32`, never with an exponent | `particle ... ^ ^ ^${DISTANCE}` → `^ ^ ^5`; `~${dx}` → `~0.00000013113417` |
| `score` local, global, or field `${hp}` | `<holder> <objective>` pair | `scoreboard players set ${hp} 0` → `@s hp 0` |
| Computed integer expression `${hp / 2}` | Temporary `<holder> <objective>` evaluated before the line | `scoreboard players operation ... = ${hp / 2}` |
| `nbt` variable `${v}` | `storage <ns>:seam <path>` triple | `data get ${v}` |
| Executor `${this}`, bound entity `${b}`, query `${q}` | Entity selector (`@s`, `@e[...]`) | `effect give ${b} minecraft:speed 5 1` |
| Captured outer entity `${me}` | Scoped tag selector `@e[tag=<ns>.sel<n>,limit=1]`, tagged before the line and untagged after | `tp @s ${me}` |
| `dyn ${expr}` | Macro placeholder `$(a<i>)` via a generated macro function | `particle ... ~ ~${dyn height} ~` |

### Text component splices

In any argument whose parser is `minecraft:component` (`tellraw`, `title`,
`bossbar ... name`, `team modify ... displayName`, `scoreboard objectives
... displayname`), a `${expr}` inside a double-quoted string or a JSON array
becomes a native text component, without a macro:

```seam
tellraw @a "HP: ${hp} / ${MAX_HP}"
// Emits: tellraw @a ["HP: ",{"score":{"name":"@s","objective":"hp"}}," / 500"]

tellraw @a ["", {"text": "Boss: ", "color": "red"}, ${this}, " has ", ${hp}, " HP"]
```

| Spliced type in a text component | Generated component |
|---|---|
| `score` variable, field, or `int` expression | `{"score": {"name": "<holder>", "objective": "<obj>"}}` |
| `nbt` `string` variable or field | `{"storage": "<id>", "nbt": "<path>", "interpret": true}` |
| `nbt` `int`, `bool`, or `float` (`1.5f`) | `{"storage": "<id>", "nbt": "<path>"}` |
| Entity (`this`, `b`, `q`) | `{"selector": "<selector>"}` |
| `const` | Folded into the surrounding string |

> [!WARNING]
> In a plain string argument such as `say "HP: ${hp}"` the game reads no components, so a run-time `score` or `nbt` splice there is a compile error. Write `say "HP: ${dyn hp}"` or use `tellraw`.

### `dyn` splices

`dyn ${expr}` splices the run-time value's text into the command line before
the game parses it, so a score, an `nbt` value or a `string` can name a
resource location, an objective, a storage path, a tag, a coordinate offset
or raw message text:

```seam
particle minecraft:flame ~ ~${dyn height} ~ 0 0 0 0 10
```

The line becomes a macro function. The game keeps the 8 most recent argument
sets of each macro function: a `dyn` line called with repeating values is
cheap, one that sees more than 8 distinct values in a loop is re-parsed on
every call ([Values and Locations](values.md#entity-nbt-fields-and-the-price-of-nbt)).

## Unchecked commands

A single command in backticks (`` `...` ``) or several lines in a
triple-backtick block (` ``` ... ``` `) bypass command-tree parsing, context
inference, the per-tick NBT price tags and splice expansion:

````seam
`kill @s`

```
bossbar add boss_fight:boss "Boss"
bossbar set boss_fight:boss max 500
```
````

Each line is emitted verbatim after the common leading indentation is
stripped.

## Rules

### Recognition and validation

1. **Recognition.** A statement whose first token is a vanilla command name
   is a vanilla command unless the name is immediately followed by an
   assignment operator or by `(`, `.` or `[` without whitespace.
2. **Extent.** A command ends at the end of the line, at `;`, at an
   unmatched `}`, or at a `//` preceded by whitespace outside quotes and
   brackets, which starts a comment.
3. **Command tree.** Every vanilla command line parses against the embedded
   26.3 command tree: an unknown subcommand, a missing argument and an extra
   argument are errors, with the nearest subcommand suggested.
4. **Checked arguments.** Integer and float bounds, ranges, time literals,
   selectors (keys, `limit`, `sort`, `gamemode`, ranges, the single-value
   point and box keys `x`, `y`, `z`, `dx`, `dy`, `dz`, and single-entity or
   player-only constraints), resource locations, the code-defined
   `minecraft:` registries (`attribute`, `block`, `entity_type`, `item`,
   `mob_effect`, `particle_type`, `point_of_interest_type`), objective
   names, scoreboard operations, and coordinates (`^` is not mixed with `~`
   or absolute coordinates) are checked.
5. **Shape-checked arguments.** Text components, NBT compounds and paths,
   item components, block states, loot tables, dimensions, teams,
   data-driven registries, ids in namespaces other than `minecraft`, and
   `#tags` are consumed by shape only.

### Context inference

6. **Requirements.** `@s` requires `this`. `~` and `^` coordinates, `@p`,
   `@n`, and `distance`, `dx`, `dy`, `dz` (when any of `x`, `y`, `z` is
   omitted), `sort=nearest` and `sort=furthest` require `at`. A command
   whose target argument is optional in the command tree requires `this`
   when it is omitted (`kill`, `clear`, `gamemode <mode>`,
   `tp <destination>`, `effect clear`, `team join <team>`, `trigger`,
   `spectate`, `transfer`); one whose position argument is optional requires
   `at` when it is omitted (`summon <type>`, `particle <effect>`,
   `setworldspawn`, `spawnpoint`, `locate`, `place`).
7. **`execute` prefixes.** An `execute` prefix provides context to the
   subcommands and the `run` command that follow it on the same line, and
   to nothing after the line: `as` provides `this`; `at` and `positioned`
   provide `at`; `on` provides `this` from the relation; `summon` provides
   `this` and requires `at`; `align` and `positioned over` require `at`.
8. **Quoted text.** Quoted text is scanned only where the game resolves
   selectors: the message arguments of `say` and `me` for `@s`, `@p`, `@n`;
   JSON text components and NBT only in the string values of the `selector`,
   `score.name`, `entity` and `block` keys.
9. **Stale position.** Under `at: this`, a command that moves the executor
   (`tp` or `teleport` with `@s` or no target, `ride @s mount`,
   `spreadplayers` on `@s`, unless an `execute as` prefix made `@s` another
   entity) marks the position stale for the rest of the block and the
   enclosing blocks of the same executor. The first later statement that
   uses the position gets a warning. Entering `at this { }`, `positioned`,
   `for b in q at b`, `if let b = r at b` or `summon { }`, or resuming after
   an `await`, takes a fresh position.
10. **Function calls.** A `function <ns>:<path>` argument in the program's
    own namespace, under `execute run`, `execute if function` or
    `execute unless function` included, names a declared function or method
    (`<ns>:<class>/<method>`), and its row is satisfied by the enclosing
    function's row plus the line's `execute` prefix. `schedule function` and
    `debug function` run from the server with an empty context and cannot
    name a function with a non-empty row. The ids of other packs, declared
    or not, are [Functions and Context Rows](functions.md#rules): external
    functions.
11. **Record drop on `kill`.** A whole-statement `kill`, `kill @s`,
    `kill ${this}` or `kill ${b}` (where `b` is the executor) on a class with
    `nbt` fields whose vanilla type is not `minecraft:player` drops the
    entity's record before the `kill` ([Entities](entities.md#rules):
    lifetime).
12. **Price tags.** A vanilla line's accesses of NBT are priced as every
    other access ([Values and Locations](values.md#rules): NBT in per-tick
    code).

### Splices

13. **Substitution.** A `${expr}` splice stands for the grammatical shape of
    what `expr` lowers to: a constant for its literal text (a `float` in
    the shortest digits that read back as the same `f32`, never with an
    exponent); a `score` variable or field for its `<holder> <objective>`
    pair; a computed integer expression for a temporary pair evaluated
    before the command; an `nbt` variable for its `storage <id> <path>`
    triple; `this`, a bound entity or a query for its selector; a captured
    entity for a selector of one scoped tag, set before the line and removed
    after it; `dyn ${expr}` for a macro placeholder.
14. **Text components.** In an argument whose parser is
    `minecraft:component`, a `${expr}` inside a double-quoted string or a
    JSON array becomes a component: a `score` place or a computed integer
    expression a `score` component; an `nbt` variable or field a `storage`
    component, a `string` with `"interpret": true` and a `float` displayed
    as `1.5f`; an entity or query a `selector` component; a constant folds
    into the surrounding text.
15. **Where a string is a component.** Only a string that stands where a
    component is read becomes an array: the argument itself, an element of a
    component array, of `extra` or of `with`, a `separator`, or a
    `hover_event`'s `value`. A field that takes a plain string (`text`,
    `color`, a `click_event`'s `command`, a `score`'s `name`) takes a
    constant or an entity's selector as text; a run-time value there is a
    compile error.
16. **Non-component strings.** Inside a quoted string of a non-component
    argument (`say "HP: ${hp}"`), a run-time `score` or `nbt` splice is a
    compile error unless marked `dyn`.
17. **`dyn`.** Every splice that needs a macro function is marked `dyn`;
    `dyn ${expr}` splices the run-time value's text into the line before the
    game parses it. An entity cannot be spliced with `dyn`. The game caches
    the 8 most recent argument sets of a macro function; a `dyn` line that
    sees more distinct values is re-parsed on each call. A function that
    recurses through a `dyn` call is an error.

### Unchecked commands

18. **Verbatim.** A backtick line and each line of a triple-backtick block
    are emitted as written, with the common leading indentation stripped,
    with no command-tree parsing, no row inference, no price tags and no
    splice expansion.
19. **Cost.** Each unchecked line counts `1` toward the chain cost, unless
    it calls `function` or forks through `execute`, which makes the
    function's chain cost unknown (`+ ?`) and forbids a `cost <= N` clause
    on it and on every function that reaches it
    ([Contracts and Cost](contracts.md#rules): unknown costs).

### Boundary of guarantees

20. **What is guaranteed.** A checked vanilla command parses against the
    26.3 command tree, satisfies its inferred context row, resolves
    same-namespace function calls, and counts accurately toward the chain
    cost. It is not prevented from changing class tags
    (`tag @s remove ...`), resetting compiler-owned scores, or running a
    method under an `execute as <selector>` of its own
    ([Security Considerations](../security.md)).
