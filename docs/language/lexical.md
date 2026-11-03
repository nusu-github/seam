# Lexical Structure

This page describes how a `.seam` file is read into tokens: encoding,
comments, identifiers, literals, and where a statement ends. [Programs and
Files](program.md) describes what the tokens make up, [Grammar](grammar.md)
gives the full EBNF, and [Vanilla Commands](commands.md) describes the one
place where a line is read as command text rather than as tokens.

## Tokens

| Element | Form | Examples |
|---|---|---|
| **Encoding** | UTF-8 source files (`.seam`). Keywords and identifiers are ASCII. | `boss_fight.seam` |
| **Comments** | Line comments start with `//`. Block comments are `/* ... */` and do not nest. `#` is not a comment character: it prefixes score holders, function tags, and registry tags. | `// single-line comment` |
| **Identifiers** | `[A-Za-z_][A-Za-z0-9_]*`. Convention: `UpperCamelCase` for entity classes and enums, `lower_snake_case` for functions, fields, and variables, `UPPER_SNAKE_CASE` for constants. | `Boss`, `hit_count`, `MAX_HP` |
| **Resource locations** | `ident [ ":" path ]`, where `path` is `/`-separated identifiers. Without `<ns>:`, the namespace is `minecraft:`. A leading `#` names a tag. | `minecraft:zombie`, `#minecraft:logs` |
| **Function ids** | In `extern fn` and in a call of one: `[#]namespace:path`, written without spaces ([Functions](functions.md#rules): external functions). | `ns:load`, `#bs.raycast:run`, `my-pack:fx/burst` |
| **Integers (`int`)** | Decimal digits; 32-bit signed two's complement, `-2147483648` to `2147483647`. `-` is the unary negation operator. | `0`, `42`, `-10` |
| **Floats (`float`)** | Decimal digits with a decimal point; 32-bit IEEE 754. | `0.0`, `1.5`, `-3.14` |
| **Strings (`string`)** | Double-quoted text with the escapes `\"`, `\\`, and `\n`. | `"The boss is enraged"` |
| **Time literals** | An integer followed by `t` (ticks), `s` (seconds, 20 ticks), or `d` (days, 24,000 ticks), as `/schedule` reads them. | `40t`, `2s`, `1d` |
| **Coordinates** | Relative (`~`, `~1`, `~-1.5`), local (`^`, `^2`), or absolute (`-1 64 0`). An offset attaches to `~` or `^` without a space. | `~ ~1 ~`, `^ ^ ^5` |
| **Selectors** | `@e`, `@a`, `@s`, `@p`, `@n`, `@r`, optionally followed by `[ ... ]` ([Selectors](selectors.md)). | `@a`, `@e[Boss, distance <= 10]` |

## Statement termination

Statements end at a line break, at `;`, or before `}`. A semicolon is needed
only to place several statements on one line:

```seam
score a = 1; score b = 2
```

A line break does not end a statement that is incomplete: inside unclosed
`(` ... `)` or `[` ... `]`, immediately after a binary operator, `=`, or `,`,
and between a `fn` header (parameters, `when` guard, context row, and
clauses) and its opening `{`:

```seam
fn pulse() at
    assume count(@e[Boss, distance <= 10]) <= 8
    cost <= 160
{
    for b in @e[Boss, distance <= 10] { b.hit(5) }
}
```

## Keywords and built-in names

- **Keywords:**
  `anchored`, `as`, `assume`, `async`, `at`, `attach`, `await`, `break`,
  `cancel`, `const`, `continue`, `cost`, `detach`, `dyn`, `else`, `ensures`,
  `entity`, `enum`, `extern`, `false`, `fn`, `for`, `if`, `import`,
  `in`, `invariant`, `let`, `load`, `match`, `namespace`, `nbt`, `old`,
  `positioned`, `requires`, `return`, `score`, `start`, `summon`, `tag`, `this`,
  `tick`, `true`, `until`, `when`, `while`.
- **Contextual and built-in identifiers** (not reserved):
  `on`, `of`, `by`, `advancement`, `trigger`, `change`, `every`, `sweep`, `poll`, `grace`,
  `alive`, `count`, `exists`, `min`, `max`, `abs`, `swap`, `float`, `int`,
  `len`, `wrapping_add`, `wrapping_sub`, `wrapping_mul`, `sqrt`, `sin`, `cos`,
  `pow`, `floor`, `ceil`, `round`, `truncate`, `avg`, `result`, `success`,
  `eyes`, `feet`, `Entity`, `Player`, `Query`.
- **Operators and punctuation:**
  `( ) { } [ ] , : ; . .. -> => ? ! # = += -= *= /= %= == != < <= > >= + - * / % && || ~ ^`
  and `` ` ``.

## Rules

1. **Encoding.** A source file is UTF-8. Keywords and identifiers consist of
   ASCII characters.
2. **Comments.** `//` starts a comment that runs to the end of the line.
   `/*` starts a comment that runs to the first `*/`; block comments do not
   nest. `#` never starts a comment. Inside a vanilla command, a `//` starts
   a comment only when it is preceded by whitespace and stands outside quotes
   and brackets ([Vanilla Commands](commands.md#rules): trailing comments).
3. **Identifiers.** An identifier matches `[A-Za-z_][A-Za-z0-9_]*`. A keyword
   is not an identifier. A contextual name (`on`, `count`, `Entity`, ...) is
   read as a keyword only in the positions that take it and is an identifier
   elsewhere.
4. **Resource locations.** A resource location is `ident [ ":" path ]` with
   `path` a `/`-separated run of identifiers, without spaces. Without the
   namespace, it is read in `minecraft:`. A leading `#` makes it a tag.
5. **Function ids.** A function id, in an `extern fn` declaration and in a
   call of one, is read up to `(` as one run of characters without spaces,
   lower case, with `.` and `-` allowed in the namespace and keywords allowed
   in the path, and is checked as a resource location. A `/` or `..`
   immediately before the `:` is an operator, so `a/ns:f()` divides and
   `0..ns:f()` is a range; a `-` is not, so `a-ns:f()` reads the id `a-ns:f`,
   and a subtraction is written with spaces, `a - ns:f()`.
6. **Integers.** An integer literal is a run of decimal digits and denotes
   a 32-bit signed two's complement value, `-2147483648` to `2147483647`,
   with `-` the unary negation operator.
7. **Floats.** A float literal is a run of decimal digits with a decimal
   point and denotes a 32-bit IEEE 754 value.
8. **Strings.** A string literal is double-quoted text in which `\"`, `\\`
   and `\n` are the escapes.
9. **Time literals.** A time literal is an integer followed by `t`, `s` or
   `d`, denoting that many ticks, seconds of 20 ticks, or days of 24,000
   ticks.
10. **Coordinates.** A coordinate is relative (`~` with an optional offset),
    local (`^` with an optional offset), or absolute (a number). An offset
    attaches to `~` or `^` without a space.
11. **Statement termination.** A statement ends at a line break, at `;`, or
    before `}`. A line break does not end a statement inside unclosed `(`
    or `[`, immediately after a binary operator, `=`, or `,`, or between a
    `fn` header and its `{`.
