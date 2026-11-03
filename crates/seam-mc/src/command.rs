//! The vanilla commands of Java Edition 26.3: their names, the roots of
//! the embedded command tree ([`crate::tree`]), and what a command line
//! needs from its context (design 3.11), read from the line as parsed
//! against the tree ([`crate::parse`]). A statement that starts with one
//! of these names is a vanilla command (`docs/syntax.md` section 6.1).
//!
//! The requirement comes from the arguments by their kind: a selector
//! argument that names `@s` needs the executor; a relative or local
//! coordinate, a `@p` or a `@n`, and the distance-based selector arguments
//! need the position; and so does a command that acts on the executor or
//! at its position when its target or position is left out, which the
//! tree only marks optional. An `execute` prefix provides context to what
//! follows it (`as` an executor, `at` and `positioned` a position, `on` an
//! executor, `summon` an executor), so a requirement is raised only when
//! nothing before the word has provided it (#45). Quoted text is read
//! where the game reads it: the selectors of a message, and the strings a
//! text component resolves against the executor (the values of its
//! `selector`, `name`, `entity` and `block` keys). A `function` argument
//! is recorded with what the prefix had provided where it stands, so that
//! the checker can hold a function of the program to its row.

use std::ops::Range;

use crate::execute::chain;
use crate::parse::{Arg, Parsed, Part};

/// Whether `name` is the first word of a vanilla command: a child of the
/// command tree's root.
pub fn is_vanilla_command(name: &str) -> bool {
    crate::tree::tree().root.child(name).is_some()
}

/// The names of the vanilla commands, in order.
pub fn commands() -> impl Iterator<Item = &'static str> {
    crate::tree::tree().root.children.keys().map(String::as_str)
}

/// What a command line needs from its context, the first word that needs
/// it, and the functions it names.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Needs {
    /// An executor is needed.
    pub this: Option<Need>,
    /// A position is needed.
    pub at: Option<Need>,
    /// Every `function` argument of the line, in order.
    pub calls: Vec<Call>,
    /// The command that moves the executor itself, when the line has one
    /// and its `execute` prefix has not made `@s` another entity (#20).
    pub moves: Option<Move>,
    /// Every word of the line that reads or writes an entity's NBT, in
    /// order (spec 3.4, #96).
    pub nbt: Vec<NbtAccess>,
}

/// A read or write of entity NBT: a selector with `nbt=`, or the target of
/// `data ... entity`, `execute if|unless data entity` or `execute store
/// ... entity`. The game serializes the whole entity for each, a player
/// with every recipe it has unlocked. `range` is the word's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NbtAccess {
    pub range: Range<usize>,
    pub target: NbtTarget,
}

/// Whose NBT an access is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NbtTarget {
    /// `@s` where the line's executor is the function's own: the row's
    /// `this`.
    Executor,
    /// The entities a selector names, by its range in the line: a target
    /// as written, or the selector of an `execute as` that `@s` stands for.
    /// It may be a spliced range, which the checker knows the type of.
    Selector(Range<usize>),
    /// An entity an `execute on` made the executor: it may be a player.
    Unknown,
    /// The entity an `execute summon` made the executor, never a player.
    Summoned,
}

/// A command that moves the executor: `tp` and `teleport` with `@s` or no
/// target, `ride @s mount`, `spreadplayers` on `@s`. The range is the
/// command word's; `command` is that word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    pub range: Range<usize>,
    pub command: &'static str,
}

/// One requirement: the byte range, in the line, of the word that raises
/// it, and why it does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Need {
    pub range: Range<usize>,
    pub reason: &'static str,
}

/// A `function` argument: the byte range of the id, and whether the
/// `execute` prefix had provided an executor and a position where the
/// function runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Call {
    pub range: Range<usize>,
    pub this: bool,
    pub at: bool,
    /// `schedule function` and `debug function` run the function apart
    /// from the line, as the server: with no executor and no position,
    /// whatever the prefix provides.
    pub detached: bool,
}

impl Needs {
    fn this(&mut self, range: Range<usize>, reason: &'static str) {
        self.this.get_or_insert(Need { range, reason });
    }

    fn at(&mut self, range: Range<usize>, reason: &'static str) {
        self.at.get_or_insert(Need { range, reason });
    }
}

const EXECUTOR_SELECTOR: &str = "`@s` is the executor";
const EXECUTOR_RELATION: &str = "`on` starts from the executor";
const EXECUTOR_DEFAULT: &str = "without a target this command acts on the executor";
const POSITION_COORDS: &str = "`~` and `^` coordinates measure from the executor's position";
const POSITION_DEFAULT: &str = "without a position this command acts at the executor's position";
const POSITION_SUBCOMMAND: &str = "this `execute` subcommand uses the executor's position";

/// Commands that act on the executor when the argument that names their
/// target is left out: the leading literals, and the argument's name in
/// the tree (`None` when the command always acts on the executor). The
/// tree records these arguments as optional; what they default to is the
/// game's meaning, not something the tree says.
const EXECUTOR_DEFAULTS: &[(&str, Option<&str>)] = &[
    ("kill", Some("targets")),
    ("clear", Some("targets")),
    ("gamemode", Some("target")),
    ("spawnpoint", Some("targets")),
    ("trigger", None),
    ("spectate", Some("player")),
    ("transfer", Some("players")),
    // `tp <destination>` and `tp <location>` move the executor.
    ("tp", Some("targets")),
    ("teleport", Some("targets")),
    ("effect clear", Some("targets")),
    ("team join", Some("members")),
];

/// Commands that act at the executor's position when their position is
/// left out.
const POSITION_DEFAULTS: &[(&str, Option<&str>)] = &[
    ("summon", Some("pos")),
    ("particle", Some("pos")),
    ("setworldspawn", Some("pos")),
    ("spawnpoint", Some("pos")),
    ("locate", None),
    ("place feature", Some("pos")),
    ("place structure", Some("pos")),
    ("place template", Some("pos")),
    ("place jigsaw", Some("position")),
];

/// Commands that run a `function` argument apart from the line's context.
const DETACHED: &[&str] = &["schedule", "debug"];

/// Commands that can move the executor itself (#20).
const MOVERS: &[&str] = &["tp", "teleport", "ride", "spreadplayers"];

/// The component keys whose string values the game resolves against the
/// executor: a selector, or a position.
const RESOLVED_KEYS: &[&str] = &["selector", "name", "entity", "block"];

/// Whether the string that opens at byte `at` of a text component argument
/// stands where a component is read (#127): the argument itself, an element
/// of a component array, of `extra` or of `with`, a `separator`, or the
/// `value` of a `hover_event`. Other fields, such as `text`, `color` or a
/// `click_event`'s `command`, take a plain string. The `skip` ranges (the
/// placeholders of splices) are values, not read.
///
/// ```
/// use seam_mc::command::component_position as at;
/// assert!(at("\"x\"", 0, &[]));
/// assert!(at("[\"\",\"x\"]", 4, &[]));
/// assert!(at("{\"text\":\"a\",\"extra\":[\"x\"]}", 21, &[]));
/// assert!(at("{text:'a',with:[1,'x']}", 18, &[]));
/// assert!(at("{\"text\":\"\",\"hover_event\":{\"action\":\"show_text\",\"value\":\"x\"}}", 55, &[]));
/// assert!(!at("{\"text\":\"x\"}", 8, &[]));
/// assert!(!at("[\"\",{\"text\":\"x\",\"color\":\"red\"}]", 12, &[]));
/// assert!(!at("{\"click_event\":{\"action\":\"run_command\",\"command\":\"x\"}}", 49, &[]));
/// assert!(!at("{\"text\":\"\"}", 1, &[]));
/// ```
pub fn component_position(text: &str, at: usize, skip: &[Range<usize>]) -> bool {
    #[derive(Clone, Copy, PartialEq)]
    enum Slot {
        Component,
        List,
        Plain,
    }
    struct Frame {
        array: bool,
        slot: Slot,
        /// The key this container is the value of.
        own: Option<String>,
        /// The key whose value comes next, in an object.
        key: Option<String>,
    }
    let slot = |stack: &[Frame]| match stack.last() {
        None => Slot::Component,
        Some(frame) if frame.array => match frame.slot {
            Slot::Plain => Slot::Plain,
            _ => Slot::Component,
        },
        Some(frame) => match (frame.slot, frame.key.as_deref()) {
            (_, None) => Slot::Plain,
            (Slot::Component, Some("extra" | "with")) => Slot::List,
            (Slot::Component, Some("separator")) => Slot::Component,
            (_, Some("value")) if frame.own.as_deref() == Some("hover_event") => Slot::Component,
            _ => Slot::Plain,
        },
    };
    let bytes = text.as_bytes();
    let mut stack: Vec<Frame> = Vec::new();
    let mut last = String::new();
    let mut i = 0;
    while i < bytes.len() {
        if let Some(range) = skip.iter().find(|r| r.start <= i && i < r.end) {
            i = range.end;
            continue;
        }
        match bytes[i] {
            quote @ (b'"' | b'\'') => {
                if i == at {
                    return slot(&stack) == Slot::Component;
                }
                let mut end = i + 1;
                while end < bytes.len() && bytes[end] != quote {
                    end += if bytes[end] == b'\\' { 2 } else { 1 };
                }
                last = text[i + 1..end.min(bytes.len())].to_owned();
                i = end;
            }
            open @ (b'{' | b'[') => {
                let own = stack.last().and_then(|frame| frame.key.clone());
                let slot = slot(&stack);
                stack.push(Frame {
                    array: open == b'[',
                    slot,
                    own,
                    key: None,
                });
            }
            b'}' | b']' => {
                stack.pop();
            }
            b':' => {
                if let Some(frame) = stack.last_mut() {
                    frame.key = Some(std::mem::take(&mut last));
                }
            }
            b',' => {
                if let Some(frame) = stack.last_mut().filter(|frame| !frame.array) {
                    frame.key = None;
                }
            }
            b if b.is_ascii_alphanumeric() || b == b'_' => {
                let start = i;
                while i + 1 < bytes.len()
                    && (bytes[i + 1].is_ascii_alphanumeric() || bytes[i + 1] == b'_')
                {
                    i += 1;
                }
                last = text[start..=i].to_owned();
            }
            _ => {}
        }
        i += 1;
    }
    false
}

/// What an `execute` prefix has provided so far.
#[derive(Clone, Copy, Debug, Default)]
struct Provided {
    this: bool,
    at: bool,
}

/// A word of a command line: its text and where it starts in the line.
#[derive(Clone, Copy, Debug)]
pub struct Word<'a> {
    pub text: &'a str,
    pub start: usize,
}

impl Word<'_> {
    pub fn range(&self) -> Range<usize> {
        self.start..self.start + self.text.len()
    }
}

/// The words of a line: separated by whitespace outside quotes and
/// outside `{ }` and `[ ]`, so that a selector with a quoted name, an SNBT
/// compound, a text component or a `${...}` splice is one word. A single
/// quote opens a string only where SNBT would have one, at the start of a
/// word or after `[`, `{`, `,`, `:` or `=`, so that the apostrophe of a
/// message is text.
pub fn words(line: &str) -> Vec<Word<'_>> {
    let bytes = line.as_bytes();
    let mut words = Vec::new();
    let mut start: Option<usize> = None;
    let mut depth: i32 = 0;
    let mut quote: Option<u8> = None;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            match b {
                b'\\' => i += 1,
                _ if b == q => quote = None,
                _ => {}
            }
        } else {
            match b {
                b'"' => quote = Some(b'"'),
                b'\''
                    if i == 0
                        || matches!(
                            bytes[i - 1],
                            b' ' | b'\t' | b'[' | b'{' | b',' | b':' | b'='
                        ) =>
                {
                    quote = Some(b'\'');
                }
                b'{' | b'[' => depth += 1,
                b'}' | b']' => depth -= 1,
                b' ' | b'\t' if depth <= 0 => {
                    if let Some(s) = start.take() {
                        words.push(Word {
                            text: &line[s..i],
                            start: s,
                        });
                    }
                    i += 1;
                    continue;
                }
                _ => {}
            }
        }
        if start.is_none() {
            start = Some(i);
        }
        i += 1;
    }
    if let Some(s) = start {
        words.push(Word {
            text: &line[s..],
            start: s,
        });
    }
    words
}

/// The parts of a word outside quoted strings, each with its byte offset,
/// and, when `resolved` is set, the quoted strings that a text component
/// resolves against the executor (the values of the [`RESOLVED_KEYS`]). A
/// single quote opens a string where SNBT would have one, as in [`words`].
fn visible(word: &str, resolved: bool) -> Vec<(usize, &str)> {
    let bytes = word.as_bytes();
    let mut parts = Vec::new();
    let mut piece_start = 0;
    let mut i = 0;
    while i < bytes.len() {
        let quote = bytes[i];
        let opens = match quote {
            b'"' => true,
            b'\'' => {
                i == 0
                    || matches!(
                        bytes[i - 1],
                        b' ' | b'\t' | b'[' | b'{' | b',' | b':' | b'='
                    )
            }
            _ => false,
        };
        if !opens {
            i += 1;
            continue;
        }
        if i > piece_start {
            parts.push((piece_start, &word[piece_start..i]));
        }
        let open = i;
        let mut close = open + 1;
        while close < bytes.len() && bytes[close] != quote {
            if bytes[close] == b'\\' {
                close += 1;
            }
            close += 1;
        }
        let close = close.min(bytes.len());
        if resolved && key_before(word, open).is_some_and(|key| RESOLVED_KEYS.contains(&key)) {
            parts.push((open + 1, &word[open + 1..close]));
        }
        piece_start = (close + 1).min(bytes.len());
        i = piece_start;
    }
    if piece_start < bytes.len() {
        parts.push((piece_start, &word[piece_start..]));
    }
    parts
}

/// The key a quoted string at `quote` is the value of: the word before the
/// `:` that precedes it, with or without its own quotes.
fn key_before(word: &str, quote: usize) -> Option<&str> {
    let bytes = word.as_bytes();
    let mut i = quote;
    while i > 0 && bytes[i - 1] == b' ' {
        i -= 1;
    }
    if i == 0 || bytes[i - 1] != b':' {
        return None;
    }
    i -= 1;
    while i > 0 && bytes[i - 1] == b' ' {
        i -= 1;
    }
    if i == 0 {
        return None;
    }
    if matches!(bytes[i - 1], b'"' | b'\'') {
        let end = i - 1;
        let start = word[..end].rfind(char::from(bytes[end]))?;
        return Some(&word[start + 1..end]);
    }
    let end = i;
    let mut start = end;
    while start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') {
        start -= 1;
    }
    (start < end).then(|| &word[start..end])
}

/// What a parsed line needs from its context (design 3.11). `spliced` are
/// byte ranges of the line that stand for `${...}` splices: their
/// placeholders say nothing about the row and are not read.
pub fn needs_in(line: &str, parsed: &Parsed, spliced: &[Range<usize>]) -> Needs {
    needs_with_entities(line, parsed, spliced, spliced)
}

/// [`needs_in`], where `entities` are the splices that stand for entities
/// of the language. The NBT scan reads every other splice's text as the
/// line's own: a constant spliced into a selector is that selector.
pub fn needs_with_entities(
    line: &str,
    parsed: &Parsed,
    spliced: &[Range<usize>],
    entities: &[Range<usize>],
) -> Needs {
    let mut scan = Scan {
        line,
        spliced,
        entities,
        needs: Needs::default(),
    };
    scan.parts(&parsed.parts, Provided::default());
    scan.nbt(&parsed.parts, NbtTarget::Executor);
    scan.needs
}

/// [`needs_in`] over a line parsed here. A line the tree rejects needs
/// nothing: the parse error is what the checker reports.
pub fn needs(line: &str) -> Needs {
    match crate::parse::parse(line, &[]) {
        Ok(parsed) => needs_in(line, &parsed, &[]),
        Err(_) => Needs::default(),
    }
}

struct Scan<'a> {
    line: &'a str,
    spliced: &'a [Range<usize>],
    /// The splices that stand for entities, whose placeholder text says
    /// nothing of the entity.
    entities: &'a [Range<usize>],
    needs: Needs,
}

impl Scan<'_> {
    /// A command, `execute` or not, under what a prefix has provided.
    fn parts(&mut self, parts: &[Part], mut provided: Provided) {
        if let Some(chain) = chain(parts) {
            for sub in &chain.subcommands {
                for arg in sub.args() {
                    self.arg(arg, provided, false);
                }
                let keyword = sub.parts[0].range();
                if sub.uses_position() && !provided.at {
                    self.needs.at(keyword.clone(), POSITION_SUBCOMMAND);
                }
                if sub.uses_executor() && !provided.this {
                    self.needs.this(keyword, EXECUTOR_RELATION);
                }
                if sub.provides_executor() {
                    provided.this = true;
                }
                if sub.provides_position() {
                    provided.at = true;
                }
            }
            if let Some(rest) = chain.run {
                self.parts(rest, provided);
            }
            return;
        }
        let Some(first) = parts.first() else {
            return;
        };
        let detached = DETACHED.contains(&first.literal().unwrap_or(""));
        if !provided.this
            && EXECUTOR_DEFAULTS
                .iter()
                .any(|(key, arg)| default_applies(parts, key, *arg))
        {
            self.needs.this(first.range(), EXECUTOR_DEFAULT);
        }
        if !provided.at
            && POSITION_DEFAULTS
                .iter()
                .any(|(key, arg)| default_applies(parts, key, *arg))
        {
            self.needs.at(first.range(), POSITION_DEFAULT);
        }
        if !provided.this
            && self.needs.moves.is_none()
            && let Some(command) = self.moves_executor(parts)
        {
            self.needs.moves = Some(Move {
                range: first.range(),
                command,
            });
        }
        for arg in parts.iter().filter_map(Part::arg) {
            self.arg(arg, provided, detached);
        }
    }

    /// What one argument needs, by its kind.
    fn arg(&mut self, arg: &Arg, provided: Provided, detached: bool) {
        if arg.parser == "minecraft:function" {
            self.needs.calls.push(Call {
                range: arg.range.clone(),
                this: provided.this && !detached,
                at: provided.at && !detached,
                detached,
            });
            return;
        }
        let text = &self.line[arg.range.clone()];
        let start = arg.range.start;
        match arg.parser.as_str() {
            // The selector is read whole, its quoted values as text: a
            // quoted name cuts it into pieces, but `x`, `y`, `z` on one side
            // decide what `distance` on the other measures from.
            "minecraft:entity" | "minecraft:score_holder" | "minecraft:game_profile" => {
                let range = arg.range.clone();
                let spliced = self
                    .spliced
                    .iter()
                    .any(|s| s.start <= range.start && range.end <= s.end);
                if !provided.at
                    && !spliced
                    && let Some(reason) = crate::selector::needs_position(text)
                {
                    self.needs.at(range, reason);
                }
                for (offset, piece) in visible(text, false) {
                    self.piece(start + offset, piece, provided, false);
                }
            }
            "minecraft:vec3"
            | "minecraft:block_pos"
            | "minecraft:vec2"
            | "minecraft:rotation"
            | "minecraft:column_pos" => {
                for word in words(text) {
                    self.piece(start + word.start, word.text, provided, true);
                }
            }
            // A message's selectors are read wherever they stand, quotes
            // or not: the game's message parser has no quoting.
            "minecraft:message" => {
                for word in words(text) {
                    if let Some(at) = word.text.find('@') {
                        self.piece(start + word.start + at, &word.text[at..], provided, true);
                    }
                }
            }
            // A component or NBT names an entity or a position only in the
            // strings of the keys the game resolves.
            "minecraft:component" | "minecraft:nbt_compound_tag" | "minecraft:nbt_tag" => {
                for (offset, piece) in visible(text, true) {
                    self.piece(start + offset, piece, provided, true);
                }
            }
            _ => {}
        }
    }

    /// Whether a command moves the executor itself (#20): `tp` and
    /// `teleport` whose target is `@s` or left out (`tp <destination>`,
    /// `tp <x> <y> <z>`), `ride @s mount`, and `spreadplayers` on `@s`.
    /// A target that may include the executor without naming it
    /// (`tp @e[...]`) is not read, nor is a spliced one: its placeholder
    /// says nothing about which entity it is.
    fn moves_executor(&self, parts: &[Part]) -> Option<&'static str> {
        let command = parts.first()?.literal()?;
        let target = |name: &str| {
            parts
                .iter()
                .filter_map(Part::arg)
                .find(|arg| arg.name == name)
        };
        let names_executor = |arg: &Arg| {
            let spliced = self
                .spliced
                .iter()
                .any(|s| s.start < arg.range.end && arg.range.start < s.end);
            let text = &self.line[arg.range.clone()];
            !spliced && (text == "@s" || text.starts_with("@s["))
        };
        let command = MOVERS.iter().find(|mover| **mover == command)?;
        let moves = match *command {
            "tp" | "teleport" => target("targets").is_none_or(names_executor),
            "ride" => {
                target("target").is_some_and(names_executor)
                    && parts.iter().any(|part| part.literal() == Some("mount"))
            }
            _ => target("targets").is_some_and(names_executor),
        };
        moves.then_some(command)
    }

    /// What one piece of text that the game reads as a target or a
    /// position needs, against what the prefix has provided. A piece that
    /// stands in for a `${...}` splice is not read: its placeholder says
    /// nothing about the row; the other pieces of the same argument are
    /// (`^ ^ ^${D}` still needs a position).
    /// The NBT accesses of a command, `execute` or not, where `executor`
    /// is whom `@s` names.
    fn nbt(&mut self, parts: &[Part], mut executor: NbtTarget) {
        if let Some(chain) = chain(parts) {
            for sub in &chain.subcommands {
                let reads_entity = matches!(
                    (sub.keyword(), sub.second()),
                    ("if" | "unless", Some("data")) | ("store", _)
                );
                self.nbt_args(sub.parts, &executor, reads_entity, false);
                match sub.keyword() {
                    "as" => {
                        if let Some(arg) = sub.args().next() {
                            executor = self.whose(arg.range.clone(), &executor);
                        }
                    }
                    "on" => executor = NbtTarget::Unknown,
                    "summon" => executor = NbtTarget::Summoned,
                    _ => {}
                }
            }
            if let Some(rest) = chain.run {
                self.nbt(rest, executor);
            }
            return;
        }
        // `return run <command>` is the command, as after `execute run`.
        if parts.first().and_then(Part::literal) == Some("return")
            && parts.get(1).and_then(Part::literal) == Some("run")
        {
            self.nbt(&parts[2..], executor);
            return;
        }
        // `data ... entity <target>`, and `function <id> with entity
        // <target>`, whose macro arguments are the entity's NBT.
        let first = parts.first().and_then(Part::literal);
        let reads_entity = matches!(first, Some("data" | "function"));
        // NBT the game loads into a block or an entity resolves the
        // components it holds (a sign's `messages`, a text display's
        // `text`); NBT kept in storage or passed to a macro does not.
        let loads = match first {
            Some("function") => false,
            Some("data") => parts.get(2).and_then(Part::literal) != Some("storage"),
            _ => true,
        };
        self.nbt_args(parts, &executor, reads_entity, loads);
    }

    /// The accesses among some parts: each selector with `nbt=`, and, when
    /// `reads_entity`, the entity argument after an `entity` literal.
    fn nbt_args(&mut self, parts: &[Part], executor: &NbtTarget, reads_entity: bool, loads: bool) {
        let mut after_entity = false;
        for part in parts {
            let Some(arg) = part.arg() else {
                after_entity = part.literal() == Some("entity");
                continue;
            };
            let target_arg = std::mem::take(&mut after_entity);
            // The selectors a message or a text component resolves, as the
            // position scan reads them.
            let start = arg.range.start;
            let text = &self.line[arg.range.clone()];
            let pieces: Vec<(usize, &str)> = match arg.parser.as_str() {
                // Every `@` of a message starts a selector when one parses
                // there, as `MessageArgument` reads it.
                "minecraft:message" => crate::selector::selectors_in(text)
                    .into_iter()
                    .filter(|piece| {
                        matches!(
                            piece.as_bytes().get(1),
                            Some(b'a' | b'e' | b'p' | b'r' | b's' | b'n')
                        )
                    })
                    .map(|piece| (piece.as_ptr() as usize - text.as_ptr() as usize, piece))
                    .collect(),
                "minecraft:component" => visible(text, true),
                "minecraft:nbt_compound_tag" | "minecraft:nbt_tag" | "minecraft:block_state"
                    if loads =>
                {
                    visible(text, true)
                }
                _ => Vec::new(),
            };
            for (offset, piece) in pieces {
                let range = start + offset..start + offset + piece.len();
                if piece.starts_with('@')
                    && !self.is_splice(&range)
                    && crate::selector::has_nbt(piece)
                {
                    let target = self.whose(range.clone(), executor);
                    self.needs.nbt.push(NbtAccess { range, target });
                }
            }
            if !matches!(
                arg.parser.as_str(),
                "minecraft:entity" | "minecraft:score_holder" | "minecraft:game_profile"
            ) {
                continue;
            }
            let range = arg.range.clone();
            let text = &self.line[range.clone()];
            // A selector that holds a splice in its `nbt=` value still
            // tests NBT; one that is a splice says nothing of its own.
            let spliced = self.is_splice(&range);
            if (reads_entity && target_arg) || (!spliced && crate::selector::has_nbt(text)) {
                let target = self.whose(range.clone(), executor);
                self.needs.nbt.push(NbtAccess { range, target });
            }
        }
    }

    /// Whom a target argument names: the executor's entity for `@s`, else
    /// the selector itself.
    fn whose(&self, range: Range<usize>, executor: &NbtTarget) -> NbtTarget {
        let text = &self.line[range.clone()];
        // `${b}[...]` stands for `b`, whose placeholder is `@s` too.
        let spliced = self
            .entities
            .iter()
            .any(|s| s.start <= range.start && range.start < s.end);
        if !spliced && (text == "@s" || text.starts_with("@s[")) {
            executor.clone()
        } else {
            NbtTarget::Selector(range)
        }
    }

    /// Whether a range is all splice: a placeholder for a value of the
    /// language.
    fn is_splice(&self, range: &Range<usize>) -> bool {
        self.entities
            .iter()
            .any(|s| s.start <= range.start && range.end <= s.end)
    }

    /// What one piece of an argument needs: `~` and `^`, `@s`, and when
    /// `selector`, the position its selector reads.
    fn piece(&mut self, start: usize, piece: &str, provided: Provided, selector: bool) {
        let range = start..start + piece.len();
        if self
            .spliced
            .iter()
            .any(|s| s.start < range.end && range.start < s.end)
        {
            return;
        }
        if !provided.at {
            if piece.starts_with(['~', '^']) {
                self.needs.at(range.clone(), POSITION_COORDS);
            }
            if selector && let Some(reason) = crate::selector::needs_position(piece) {
                self.needs.at(range.clone(), reason);
            }
        }
        if !provided.this && piece.starts_with("@s") {
            self.needs.this(range, EXECUTOR_SELECTOR);
        }
    }
}

/// Whether a default of the tables applies: the command's leading literals
/// start with the key's words, and the named argument is absent.
fn default_applies(parts: &[Part], key: &str, arg: Option<&str>) -> bool {
    let mut literals = parts.iter().map_while(Part::literal);
    if !key.split(' ').all(|word| literals.next() == Some(word)) {
        return false;
    }
    match arg {
        None => true,
        Some(name) => !parts
            .iter()
            .filter_map(Part::arg)
            .any(|arg| arg.name == name),
    }
}

/// Whether a line is a `kill` of the executor itself, as a whole statement
/// (D30, #22): `kill` with no target, or with exactly `@s`. A `kill` under
/// an `execute` prefix is not one: the prefix may make it conditional or
/// run it as another entity. A filtered `@s[...]` is not one either: it
/// may not match.
pub fn kills_executor(line: &str) -> bool {
    let Ok(parsed) = crate::parse::parse(line, &[]) else {
        return false;
    };
    let parts = &parsed.parts;
    if parts.first().and_then(Part::literal) != Some("kill") {
        return false;
    }
    match parts
        .iter()
        .filter_map(Part::arg)
        .find(|arg| arg.name == "targets")
    {
        None => true,
        Some(arg) => &line[arg.range.clone()] == "@s",
    }
}

/// The paths of this program's functions that a line names after a
/// `function` word: `ns:boss/hit` gives `boss/hit` when `ns` is the
/// program's namespace. Read from the words, so that a line with `${...}`
/// splices can be scanned before it is lowered.
pub fn own_function_calls(line: &str, namespace: &str) -> Vec<String> {
    let words = words(line);
    words
        .windows(2)
        .filter(|pair| pair[0].text == "function")
        .filter_map(|pair| {
            pair[1]
                .text
                .strip_prefix(namespace)
                .and_then(|rest| rest.strip_prefix(':'))
        })
        .map(str::to_owned)
        .collect()
}

/// What makes a command line's cost opaque to a compiler that does not
/// take the line apart: a `function` call whose lines it does not see, or
/// an `execute` that forks through `as`, `at`, `on` or `facing`, whose
/// contexts it does not count. For an unchecked line (syntax 6.2) and a
/// macro line the tree rejects; a checked line is structured instead and
/// only a function of another pack stays opaque (design 3.11).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opaque {
    Function,
    Fork(&'static str),
}

pub fn opaque(text: &str) -> Option<Opaque> {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.contains(&"function") {
        return Some(Opaque::Function);
    }
    if words.first() == Some(&"execute") {
        for word in &words {
            for fork in ["as", "at", "on", "facing"] {
                if *word == fork {
                    return Some(Opaque::Fork(fork));
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn this(command: &str) -> bool {
        needs(command).this.is_some()
    }

    fn at(command: &str) -> bool {
        needs(command).at.is_some()
    }

    fn no_calls(needs: Needs) -> Needs {
        Needs {
            calls: Vec::new(),
            ..needs
        }
    }

    /// The text and the target of every NBT access of a line.
    fn nbt(command: &str) -> Vec<(&str, NbtTarget)> {
        needs(command)
            .nbt
            .into_iter()
            .map(|access| (&command[access.range], access.target))
            .collect()
    }

    fn selector(command: &str, text: &str) -> NbtTarget {
        let start = command.find(text).unwrap();
        NbtTarget::Selector(start..start + text.len())
    }

    #[test]
    fn a_selector_needs_a_position_for_one_reason_per_fact() {
        use crate::selector::{EXTENT_NEEDS_POSITION, NEAREST_NEEDS_POSITION, SORT_NEEDS_POSITION};
        let reason = |command: &str| needs(command).at.map(|need| need.reason);
        assert_eq!(reason("kill @p"), Some(NEAREST_NEEDS_POSITION));
        assert_eq!(reason("kill @n[type=pig]"), Some(NEAREST_NEEDS_POSITION));
        assert_eq!(
            reason("kill @e[sort=nearest,limit=1]"),
            Some(SORT_NEEDS_POSITION)
        );
        assert_eq!(
            reason("kill @e[sort=furthest,limit=1]"),
            Some(SORT_NEEDS_POSITION)
        );
        assert_eq!(reason("kill @e[sort=random,limit=1]"), None);
        assert_eq!(reason("kill @e[distance=..5]"), Some(EXTENT_NEEDS_POSITION));
        assert_eq!(reason("kill @e[x=0,y=0,dx=4]"), Some(EXTENT_NEEDS_POSITION));
        // A selector that gives all of `x`, `y`, `z` measures from there,
        // in a raw command as in a Seam selector (#88, #197).
        assert_eq!(reason("kill @e[x=0,y=0,z=0,distance=..5]"), None);
        assert_eq!(reason("kill @e[x=0,y=0,z=0,dx=4,dy=4,dz=4]"), None);
        // A key's name inside a quoted value is text.
        assert_eq!(reason("kill @e[name=\"distance=1\"]"), None);
        assert_eq!(
            reason("tellraw @a {\"selector\":\"@e[distance=..5]\"}"),
            Some(EXTENT_NEEDS_POSITION)
        );
    }

    #[test]
    fn entity_nbt_is_read_by_data_by_store_and_by_a_selector() {
        assert_eq!(
            nbt("data get entity @s SelectedItem"),
            [("@s", NbtTarget::Executor)]
        );
        assert_eq!(
            nbt("data modify entity @s Motion set value [0d,1d,0d]"),
            [("@s", NbtTarget::Executor)]
        );
        let line = "data modify storage a:b x set from entity @p Pos";
        assert_eq!(nbt(line), [("@p", selector(line, "@p"))]);
        let line = "execute as @a if data entity @s Inventory[0] run say hi";
        assert_eq!(nbt(line), [("@s", selector(line, "@a"))]);
        let line = "execute on attacker run data get entity @s Health";
        assert_eq!(nbt(line), [("@s", NbtTarget::Unknown)]);
        let line = "execute summon minecraft:zombie run data merge entity @s {NoAI:1b}";
        assert_eq!(nbt(line), [("@s", NbtTarget::Summoned)]);
        let line = "execute if entity @s run return run data get entity @s Health";
        assert_eq!(nbt(line), [("@s", NbtTarget::Executor)]);
        let line = "function a:b with entity @s SelectedItem";
        assert_eq!(nbt(line), [("@s", NbtTarget::Executor)]);
        let line =
            "execute store result entity @s Pos[1] double 0.1 run scoreboard players get #y t";
        assert_eq!(nbt(line), [("@s", NbtTarget::Executor)]);
        let line = "kill @e[type=zombie,nbt={NoAI:1b}]";
        assert_eq!(nbt(line), [(&line[5..], selector(line, &line[5..]))]);
        let line = "execute as @e[type=zombie] run kill @s[nbt={NoAI:1b}]";
        assert_eq!(
            nbt(line),
            [("@s[nbt={NoAI:1b}]", selector(line, "@e[type=zombie]"))]
        );
    }

    #[test]
    fn an_entity_argument_that_does_not_read_nbt_is_not_an_access() {
        assert!(nbt("execute if entity @s run say hi").is_empty());
        assert!(nbt("item replace entity @s weapon.mainhand with minecraft:stick").is_empty());
        assert!(nbt("data get storage a:b x").is_empty());
        assert!(nbt("kill @e[type=zombie]").is_empty());
    }

    #[test]
    fn recognizes_commands_and_nothing_else() {
        assert!(is_vanilla_command("kill"));
        assert!(is_vanilla_command("tellraw"));
        assert!(is_vanilla_command("xp"));
        assert!(!is_vanilla_command("pulse"));
        assert!(!is_vanilla_command("Boss"));
    }

    #[test]
    fn coordinates_and_selectors_need_a_position() {
        assert!(at("tp @s ~ ~1 ~"));
        assert!(this("tp @s ~ ~1 ~"));
        assert!(at("tp @s 0 ~ 0"));
        assert!(at("particle minecraft:flame ^ ^ ^1"));
        assert!(at("kill @p"));
        assert!(!this("kill @p"));
        assert!(at("kill @e[tag=x,distance=..10]"));
        assert!(at("kill @e[tag=x,sort=nearest,limit=1]"));
        assert_eq!(needs("say hello"), Needs::default());
        assert!(!this("tellraw @a \"x\""));
    }

    #[test]
    fn left_out_targets_and_positions_default_to_the_executor() {
        assert!(this("kill"));
        assert!(!this("kill @e[tag=x]"));
        assert!(this("gamemode creative"));
        assert!(!this("gamemode creative @a"));
        assert!(this("tp 0 64 0"));
        assert!(!at("tp 0 64 0"));
        assert!(this("tp @p"));
        assert!(!this("tp @e[tag=x] 0 64 0"));
        assert!(this("effect clear"));
        assert!(!this("effect clear @a"));
        assert!(this("team join red"));
        assert!(!this("team join red @a"));
        assert!(this("trigger obj add 1"));
        assert!(at("summon zombie"));
        assert!(!at("summon zombie 0 64 0"));
        assert!(at("particle minecraft:flame"));
        assert!(this("spawnpoint") && at("spawnpoint"));
        assert!(at("spawnpoint @a") && !this("spawnpoint @a"));
        assert!(at("locate structure minecraft:village"));
        assert!(at("place template minecraft:x"));
        assert!(!at("place template minecraft:x 0 64 0"));
    }

    #[test]
    fn an_execute_prefix_provides_what_follows_it() {
        // The four programs of #45.
        assert_eq!(
            needs("execute as @e[type=zombie] run kill @s"),
            Needs::default()
        );
        assert_eq!(
            needs("execute positioned 0 0 0 run setblock ~ ~ ~ minecraft:stone"),
            Needs::default()
        );
        assert_eq!(needs("tellraw @a \"~ @s\""), Needs::default());
        assert_eq!(
            needs("execute as @e[type=zombie] at @s run setblock ~ ~ ~ minecraft:stone"),
            Needs::default()
        );
        // What a prefix needs itself, and what it does not provide.
        assert!(at("execute as @e[distance=..5] run say hi"));
        assert!(!this("execute as @e[distance=..5] run say hi"));
        assert!(this("execute if entity @s run say hi"));
        let n = needs("execute at @s run setblock ~ ~ ~ stone");
        assert!(n.this.is_some() && n.at.is_none());
        assert!(at("execute as @e run setblock ~ ~ ~ stone"));
        assert!(this("execute on attacker run say hi"));
        assert!(!this("execute as @e on attacker run kill @s"));
        assert!(at("execute summon zombie run say hi"));
        assert!(!this("execute summon zombie run kill @s"));
        assert!(this("execute positioned as @e run kill @s"));
        assert!(!at("execute positioned as @e run setblock ~ ~ ~ stone"));
        assert!(at("execute positioned over world_surface run say hi"));
        assert!(at("execute align xyz run say hi"));
        assert!(at("execute facing ~ ~1 ~ run say hi"));
        assert!(!this("execute facing entity @e[tag=x] eyes run say hi"));
        assert!(this("execute facing entity @s eyes run say hi"));
        assert!(this(
            "execute store result score @s obj run time query gametime"
        ));
        assert!(at("execute if block ~ ~-1 ~ minecraft:stone run say hi"));
        assert!(!this("execute as @e run execute if entity @s run say hi"));
        assert!(at("execute as @e run execute if entity @p run say hi"));
        // The requirement points at the word that raised it.
        let n = needs("execute as @e[type=zombie] run tp @s ~ ~1 ~");
        assert_eq!(n.this, None);
        assert_eq!(n.at.unwrap().range, 37..38);
        let n = needs("kill");
        assert_eq!(n.this.unwrap().range, 0..4);
        let n = needs("execute if score @s hp matches 1 run say hi");
        assert_eq!(n.this.unwrap().range, 17..19);
    }

    #[test]
    fn quoted_text_counts_where_the_game_reads_it() {
        // A message has no quoting: its selectors are read, its `~` is text.
        let n = needs("say \"@s ~\"");
        assert!(n.this.is_some() && n.at.is_none());
        assert!(at("say hello @p"));
        assert!(!at("say ~hi"));
        // A component resolves only the strings of a few keys.
        assert_eq!(needs("tellraw @a \"go to @p\""), Needs::default());
        assert_eq!(needs("tellraw @a {\"text\":\"~ ~ ~\"}"), Needs::default());
        assert!(this("tellraw @a {\"selector\":\"@s\"}"));
        assert!(this(
            "tellraw @a {\"score\":{\"name\":\"@s\",\"objective\":\"hp\"}}"
        ));
        assert!(at("tellraw @a {\"selector\":\"@p\"}"));
        assert!(at("tellraw @a {\"nbt\":\"Pos\",\"block\":\"~ ~ ~\"}"));
        assert!(this("tellraw @a {\"nbt\":\"Health\",\"entity\":\"@s\"}"));
        assert!(this("tellraw @a {selector:\"@s\"}"));
        assert!(this(
            "tellraw @a [\"\",{\"text\":\"HP \"},{\"score\":{\"name\":\"@s\",\"objective\":\"hp\"}}]"
        ));
        assert!(!this("tellraw @a {\"text\":\"@s\"}"));
        // A quoted name inside a selector keeps the selector one word and
        // is not read.
        assert!(at("kill @e[name=\"a b\",distance=..3]"));
        assert!(!this("kill @e[name=\"@s\"]"));
        assert!(!this("kill @e[name='@s']"));
    }

    #[test]
    fn a_single_quoted_snbt_string_is_read_as_a_double_quoted_one() {
        // #246: SNBT and 26.3's components take either quote.
        assert!(this("tellraw @a {selector:'@s'}"));
        assert!(this("tellraw @a {'selector':'@s'}"));
        assert!(this("tellraw @a {entity:'@s',nbt:'x'}"));
        assert!(at("tellraw @a {block:'~ ~ ~',nbt:'x'}"));
        assert!(at("tellraw @a {selector:'@e[distance=..3]'}"));
        // A `text` value is text, and an apostrophe inside a word opens no
        // string.
        assert_eq!(needs("tellraw @a {text:'@s'}"), Needs::default());
        assert_eq!(needs("tellraw @a {text:'it''s @s'}"), Needs::default());
        assert_eq!(needs("tellraw @a {text:\"it's\",x:'@s'}"), Needs::default());
        // The NBT price tag sees a selector in either quote (#136).
        assert_eq!(
            nbt("tellraw @a {selector:'@a[nbt={OnGround:1b}]'}"),
            [(
                "@a[nbt={OnGround:1b}]",
                selector(
                    "tellraw @a {selector:'@a[nbt={OnGround:1b}]'}",
                    "@a[nbt={OnGround:1b}]"
                )
            )]
        );
    }

    #[test]
    fn function_arguments_are_recorded_with_what_the_prefix_provides() {
        let n = needs("function t:f");
        assert_eq!(
            n.calls,
            [Call {
                range: 9..12,
                this: false,
                at: false,
                detached: false
            }]
        );
        let n = needs("execute as @a run function t:f");
        assert!(n.calls[0].this && !n.calls[0].at);
        let n = needs("execute at @s if function t:f run function t:g");
        assert_eq!(n.calls.len(), 2);
        assert!(!n.calls[0].this && n.calls[0].at);
        assert!(!n.calls[1].this && n.calls[1].at);
        let n = needs("execute as @a at @s run schedule function t:f 1t");
        assert!(n.calls[0].detached && !n.calls[0].this && !n.calls[0].at);
        assert_eq!(no_calls(needs("return run function t:f")), Needs::default());
        assert_eq!(
            own_function_calls("execute if function t:a run function t:b/c", "t"),
            ["a", "b/c"]
        );
        assert_eq!(
            own_function_calls("function other:x", "t"),
            Vec::<String>::new()
        );
        assert_eq!(
            own_function_calls("tellraw @a \"function t:x\"", "t"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn commands_that_move_the_executor_are_recorded() {
        let moved = |line: &str| needs(line).moves.map(|m| (m.command, m.range));
        assert_eq!(moved("tp @s ~ ~5 ~"), Some(("tp", 0..2)));
        assert_eq!(moved("tp ~ ~5 ~"), Some(("tp", 0..2)));
        assert_eq!(moved("tp @p"), Some(("tp", 0..2)));
        assert_eq!(moved("teleport @s[tag=x] 0 64 0"), Some(("teleport", 0..8)));
        assert_eq!(
            moved("ride @s mount @e[type=oak_boat,limit=1]"),
            Some(("ride", 0..4))
        );
        assert_eq!(
            moved("spreadplayers 0 0 1 5 false @s"),
            Some(("spreadplayers", 0..13))
        );
        // The prefix moves it too: `at` keeps `@s` the executor.
        assert_eq!(
            moved("execute at @s run tp @s ~ ~5 ~"),
            Some(("tp", 18..20))
        );
        // Another target, another executor, a dismount, or a line that
        // moves nothing.
        assert_eq!(moved("tp @e[tag=x] ~ ~5 ~"), None);
        assert_eq!(moved("tp @s @e[tag=x,limit=1]"), Some(("tp", 0..2)));
        assert_eq!(moved("execute as @e[tag=x] run tp @s ~ ~5 ~"), None);
        assert_eq!(moved("ride @s dismount"), None);
        assert_eq!(moved("spreadplayers 0 0 1 5 false @a"), None);
        assert_eq!(moved("particle minecraft:flame ~ ~1 ~"), None);
        // A spliced target is not read.
        let line = "tp @s ~ ~5 ~";
        let parsed = crate::parse::parse(line, &[]).unwrap();
        assert_eq!(
            needs_in(line, &parsed, std::slice::from_ref(&(3..5))).moves,
            None
        );
    }

    #[test]
    fn a_kill_of_the_executor_is_a_whole_statement() {
        assert!(kills_executor("kill"));
        assert!(kills_executor("kill @s"));
        assert!(!kills_executor("kill @s[tag=x]"));
        assert!(!kills_executor("kill @e[tag=x]"));
        assert!(!kills_executor("execute as @e[tag=x] run kill @s"));
        assert!(!kills_executor(
            "execute if score @s hp matches ..0 run kill @s"
        ));
        assert!(!kills_executor("say kill"));
    }

    #[test]
    fn a_splice_placeholder_is_not_read() {
        let line = "execute as @s run tp @s ~ ~1 ~";
        let parsed = crate::parse::parse(line, &[]).unwrap();
        // The `@s` after `as` stands for a splice: it raises nothing, but
        // `as` still provides the executor.
        let n = needs_in(line, &parsed, std::slice::from_ref(&(11..13)));
        assert_eq!(n.this, None);
        assert!(n.at.is_some());
        // The other pieces of a partly spliced argument are still read:
        // `^ ^ ^5` with the `5` standing for `${DISTANCE}` needs a position,
        // and `@e[tag=x]` with a spliced `x` names no executor.
        let line = "particle minecraft:flame ^ ^ ^5 0 0 0 0 10";
        let parsed = crate::parse::parse(line, &[]).unwrap();
        let n = needs_in(line, &parsed, std::slice::from_ref(&(30..31)));
        assert!(n.at.is_some(), "{n:?}");
        let line = "tp @s ~ ~5 ~";
        let parsed = crate::parse::parse(line, &[]).unwrap();
        let n = needs_in(line, &parsed, std::slice::from_ref(&(3..5)));
        assert_eq!(n.this, None);
        assert!(n.at.is_some());
    }

    #[test]
    fn opaque_lines_are_calls_and_forks() {
        assert_eq!(opaque("function ns:f"), Some(Opaque::Function));
        assert_eq!(opaque("execute as @a run say hi"), Some(Opaque::Fork("as")));
        assert_eq!(opaque("execute if entity @s run say hi"), None);
        assert_eq!(opaque("say function"), Some(Opaque::Function));
    }
}
