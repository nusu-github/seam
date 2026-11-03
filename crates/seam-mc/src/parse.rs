//! A vanilla command line read against the command tree (design 3.11,
//! #13): the words of the line are matched to the tree's literals and
//! consumed by the shape of each argument's parser (one word for most, two
//! or three for positions and rotations, the rest of the line for a
//! message), so that an unknown subcommand, a missing or an extra argument
//! is an error; the content of the kinds listed in [`check`] is checked
//! too (numbers and their bounds, ranges, times, selectors with their
//! multiplicity, resource locations, the ids of the code-defined
//! registries). Every other kind is consumed by shape and not read.
//!
//! The walk backtracks over the argument children of a node, since
//! Brigadier allows several (`tp <destination>`, `tp <location>`,
//! `tp <targets>`), and reports the error that got furthest. Byte ranges
//! are those of the line; the checker maps them back to the source, since
//! it replaces `${...}` splices by placeholders before the parse and names
//! the placeholders' ranges as `unchecked`, which the walk consumes by
//! shape only.

use std::ops::Range;

use crate::command::{Word, words};
use crate::distance::nearest;
use crate::tree::{GAME_VERSION, Node, NodeKind, Registries, Tree, qualified, registries, tree};

/// One argument of a parsed command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arg {
    /// The node's name in the tree, `targets`, `pos`, `objective`.
    pub name: String,
    /// The parser id, `minecraft:entity`.
    pub parser: String,
    /// The bytes of the line the argument covers.
    pub range: Range<usize>,
}

/// One word group of a parsed command: a literal of the tree, or an
/// argument.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Literal {
        text: String,
        range: Range<usize>,
        /// Whether the literal is a direct child of the `execute` node: a
        /// subcommand keyword (`as`, `if`, `run`, ...), as opposed to the
        /// `as` of `positioned as` or the `score` of `if score`.
        subcommand: bool,
    },
    Arg(Arg),
}

impl Part {
    pub fn range(&self) -> Range<usize> {
        match self {
            Part::Literal { range, .. } => range.clone(),
            Part::Arg(arg) => arg.range.clone(),
        }
    }

    /// The literal's text, if the part is one.
    pub fn literal(&self) -> Option<&str> {
        match self {
            Part::Literal { text, .. } => Some(text),
            Part::Arg(_) => None,
        }
    }

    pub fn arg(&self) -> Option<&Arg> {
        match self {
            Part::Arg(arg) => Some(arg),
            Part::Literal { .. } => None,
        }
    }
}

/// A command line read against the tree: its literals and arguments in
/// order. A `tp` keeps its own spelling, not that of the `teleport` it
/// redirects to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parsed {
    pub parts: Vec<Part>,
}

impl Parsed {
    pub fn args(&self) -> impl Iterator<Item = &Arg> {
        self.parts.iter().filter_map(Part::arg)
    }

    /// The literals before the first argument: `scoreboard players set`,
    /// `effect clear`, `kill`.
    pub fn leading_literals(&self) -> impl Iterator<Item = &str> {
        self.parts.iter().map_while(|part| part.literal())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Error {
    pub range: Range<usize>,
    pub message: String,
    pub note: Option<String>,
    pub help: Option<String>,
    /// Which error to report when branches of the walk fail at the same
    /// position: words left over rank lowest, a shortage next, a wrong
    /// value highest.
    rank: u8,
}

impl Error {
    fn new(range: Range<usize>, message: impl Into<String>) -> Self {
        let message = message.into();
        let rank = if message.contains(" is left over") {
            0
        } else if message.contains(" needs ") {
            1
        } else {
            2
        };
        Error {
            range,
            message,
            note: None,
            help: None,
            rank,
        }
    }

    fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }
}

/// Read `line` against the tree. `unchecked` are byte ranges whose words
/// are consumed by shape only (the placeholders of `dyn` splices).
pub fn parse(line: &str, unchecked: &[Range<usize>]) -> Result<Parsed, Error> {
    let words = words(line);
    if words.is_empty() {
        return Err(Error::new(0..0, "an empty command"));
    }
    let tree = tree();
    let walker = Walker {
        tree,
        execute: tree.root.child("execute").expect("the tree has `execute`"),
        words: &words,
        unchecked,
        registries: registries(),
        line_end: line.len(),
    };
    let mut parts = Vec::new();
    walker.walk(&tree.root, 0, String::new(), &mut parts)?;
    Ok(Parsed { parts })
}

struct Walker<'a> {
    tree: &'static Tree,
    /// The `execute` node, whose direct literal children are the
    /// subcommand keywords.
    execute: &'static Node,
    words: &'a [Word<'a>],
    unchecked: &'a [Range<usize>],
    registries: &'static Registries,
    line_end: usize,
}

impl Walker<'_> {
    /// The command from word `i` on, at `node`, whose children (its own, or
    /// those of the node it redirects to) take the next word.
    fn walk(
        &self,
        node: &Node,
        i: usize,
        path: String,
        parts: &mut Vec<Part>,
    ) -> Result<(), Error> {
        if node.continues_at_root() {
            // `execute run`, `return run`: a whole command follows.
            if i == self.words.len() {
                return Err(Error::new(
                    self.line_end..self.line_end,
                    format!("`{path}` needs a command after it"),
                ));
            }
            let word = self.words[i];
            return match self.tree.root.child(word.text) {
                Some(child) if child.kind == NodeKind::Literal => {
                    parts.push(Part::Literal {
                        text: word.text.to_owned(),
                        range: word.range(),
                        subcommand: false,
                    });
                    self.walk(child, i + 1, word.text.to_owned(), parts)
                }
                _ => Err(self.unknown_command(word)),
            };
        }
        let following = self.tree.following(node).unwrap_or(node);
        if i == self.words.len() {
            if node.executable {
                return Ok(());
            }
            return Err(Error::new(
                self.line_end..self.line_end,
                format!("`{path}` needs {} here", expected(following)),
            ));
        }
        let word = self.words[i];
        if let Some(child) = following.child(word.text)
            && child.kind == NodeKind::Literal
        {
            parts.push(Part::Literal {
                text: word.text.to_owned(),
                range: word.range(),
                subcommand: std::ptr::eq(following, self.execute),
            });
            return self.walk(child, i + 1, join(&path, word.text), parts);
        }
        let mut furthest: Option<Error> = None;
        let mut keep = |error: Error| {
            if furthest
                .as_ref()
                .is_none_or(|kept| (error.range.start, error.rank) > (kept.range.start, kept.rank))
            {
                furthest = Some(error);
            }
        };
        let mut any_argument = false;
        for (name, child) in following.arguments() {
            any_argument = true;
            match self.consume(child, name, i, &path) {
                Ok((count, arg)) => {
                    let mark = parts.len();
                    parts.push(Part::Arg(arg));
                    match self.walk(child, i + count, join(&path, &format!("<{name}>")), parts) {
                        Ok(()) => return Ok(()),
                        Err(error) => {
                            parts.truncate(mark);
                            keep(error);
                        }
                    }
                }
                Err(error) => keep(error),
            }
        }
        if !any_argument && following.literals().next().is_none() {
            let rest = &self.words[i..];
            let range = rest[0].start..rest[rest.len() - 1].range().end;
            let text = rest.iter().map(|w| w.text).collect::<Vec<_>>().join(" ");
            return Err(Error::new(
                range,
                format!("`{path}` takes nothing more; `{text}` is left over"),
            ));
        }
        if let Some(error) = furthest {
            return Err(error);
        }
        // Only literals follow and none matched.
        let literals: Vec<&str> = following.literals().collect();
        let mut error = Error::new(
            word.range(),
            format!(
                "`{}` is not a subcommand of `{path}`; expected {}",
                word.text,
                expected(following)
            ),
        );
        if let Some(candidate) = nearest(word.text, literals.iter().copied(), 2) {
            error = error.with_help(format!("did you mean `{candidate}`?"));
        }
        Err(error)
    }

    fn unknown_command(&self, word: Word) -> Error {
        let mut error = Error::new(word.range(), format!("unknown command `{}`", word.text));
        if let Some(candidate) = nearest(word.text, self.tree.root.literals(), 2) {
            error = error.with_help(format!("did you mean `{candidate}`?"));
        }
        error
    }

    fn is_unchecked(&self, range: &Range<usize>) -> bool {
        self.unchecked
            .iter()
            .any(|u| u.start < range.end && range.start < u.end)
    }

    /// Consume the words of one argument from word `i`: how many, and the
    /// argument. The content is checked unless the words are placeholders.
    fn consume(
        &self,
        node: &Node,
        name: &str,
        i: usize,
        path: &str,
    ) -> Result<(usize, Arg), Error> {
        let parser = node.parser().unwrap_or("");
        let word = self.words[i];
        let count = match parser {
            "minecraft:message" => self.words.len() - i,
            "brigadier:string" if node.property("type") == Some("greedy") => self.words.len() - i,
            "minecraft:vec3" | "minecraft:block_pos" => 3,
            "minecraft:vec2" | "minecraft:rotation" | "minecraft:column_pos" => 2,
            _ => 1,
        };
        let coordinates = matches!(
            parser,
            "minecraft:vec3"
                | "minecraft:block_pos"
                | "minecraft:vec2"
                | "minecraft:rotation"
                | "minecraft:column_pos"
        );
        // The words that are there are read first, so that a word that is
        // no coordinate is reported as such rather than as a shortage, and
        // the walk prefers that error over another branch's.
        let available = (self.words.len() - i).min(count);
        let range = word.start..self.words[i + available - 1].range().end;
        let unchecked = self.is_unchecked(&range);
        if coordinates && !unchecked {
            let local_allowed = matches!(parser, "minecraft:vec3" | "minecraft:block_pos");
            let whole = matches!(parser, "minecraft:block_pos" | "minecraft:column_pos");
            self.coordinates(&self.words[i..i + available], name, local_allowed, whole)?;
        }
        if available < count {
            return Err(Error::new(
                self.line_end..self.line_end,
                format!(
                    "`{path}` needs {count} words for <{name}>, a {}; {available} given",
                    describe(parser)
                ),
            ));
        }
        let arg = Arg {
            name: name.to_owned(),
            parser: parser.to_owned(),
            range,
        };
        if !unchecked && !coordinates {
            check(parser, node, word, name, self.registries)?;
        }
        Ok((count, arg))
    }

    /// `~`, `~1.5`, `^`, `^2` and plain numbers, all world or all local.
    /// `whole` is a block or column position, whose absolute coordinates
    /// the game reads as integers (`1.5` is "Invalid integer" on 26.3,
    /// `tools/scenarios/facts-parse.txt`); `~1.5` and `^1.5` it reads as
    /// doubles.
    fn coordinates(
        &self,
        words: &[Word],
        name: &str,
        local_allowed: bool,
        whole: bool,
    ) -> Result<(), Error> {
        let mut local = None;
        for word in words {
            let text = word.text;
            let (is_local, number) = match text.as_bytes().first() {
                Some(b'^') => (true, &text[1..]),
                Some(b'~') => (false, &text[1..]),
                _ => (false, text),
            };
            if is_local && !local_allowed {
                return Err(Error::new(
                    word.range(),
                    format!("`{text}` is a local coordinate, which <{name}> does not take"),
                ));
            }
            if !number.is_empty() && number.parse::<f64>().is_err() {
                return Err(Error::new(
                    word.range(),
                    format!("`{text}` is not a coordinate"),
                ));
            }
            if whole && number == text && number.contains('.') {
                return Err(Error::new(
                    word.range(),
                    format!(
                        "`{text}` has a fraction, which <{name}> does not take: a block position is whole numbers, or `~{text}`"
                    ),
                ));
            }
            if number.is_empty() && !text.starts_with(['~', '^']) {
                return Err(Error::new(
                    word.range(),
                    format!("`{text}` is not a coordinate"),
                ));
            }
            match local {
                None => local = Some(is_local),
                Some(before) if before != is_local => {
                    return Err(Error::new(
                        word.range(),
                        "`^` cannot be mixed with `~` or absolute coordinates in one position",
                    ));
                }
                _ => {}
            }
        }
        Ok(())
    }
}

fn join(path: &str, word: &str) -> String {
    if path.is_empty() {
        word.to_owned()
    } else {
        format!("{path} {word}")
    }
}

/// What may follow a node, for a diagnostic: its literals and its
/// arguments as `<name>`.
fn expected(node: &Node) -> String {
    let mut parts: Vec<String> = node.literals().map(|l| format!("`{l}`")).collect();
    parts.extend(node.arguments().map(|(name, _)| format!("<{name}>")));
    match parts.len() {
        0 => "nothing".to_owned(),
        1 => parts.remove(0),
        n if n > 8 => format!("one of {}, …", parts[..8].join(", ")),
        _ => {
            let last = parts.pop().expect("two or more");
            format!("{} or {last}", parts.join(", "))
        }
    }
}

/// A parser kind as the diagnostics name it.
fn describe(parser: &str) -> &'static str {
    match parser {
        "minecraft:vec3" => "position",
        "minecraft:block_pos" => "block position",
        "minecraft:vec2" => "pair of coordinates",
        "minecraft:rotation" => "rotation",
        "minecraft:column_pos" => "column position",
        "minecraft:entity" => "selector",
        "minecraft:message" => "message",
        _ => "value",
    }
}

/// The content check of one word by its parser kind. The kinds not listed
/// are consumed by shape and not read (design 3.11).
fn check(
    parser: &str,
    node: &Node,
    word: Word,
    name: &str,
    registries: &Registries,
) -> Result<(), Error> {
    let text = word.text;
    let range = word.range();
    match parser {
        "brigadier:bool" => {
            if text != "true" && text != "false" {
                return Err(Error::new(
                    range,
                    format!("`{text}` is not `true` or `false`"),
                ));
            }
        }
        "brigadier:integer" | "brigadier:long" => {
            let Ok(value) = text.parse::<i64>() else {
                return Err(Error::new(
                    range,
                    format!("`{text}` is not an integer, which <{name}> takes"),
                ));
            };
            bounds(node, value as f64, text, name, range)?;
        }
        "brigadier:float" | "brigadier:double" => {
            let Ok(value) = text.parse::<f64>() else {
                return Err(Error::new(
                    range,
                    format!("`{text}` is not a number, which <{name}> takes"),
                ));
            };
            bounds(node, value, text, name, range)?;
        }
        "minecraft:time" => {
            let (digits, unit) = match text.as_bytes().last() {
                Some(b't' | b's' | b'd') => (&text[..text.len() - 1], &text[text.len() - 1..]),
                _ => (text, ""),
            };
            let scale = match unit {
                "s" => 20.0,
                "d" => 24000.0,
                _ => 1.0,
            };
            let Ok(value) = digits.parse::<f64>() else {
                return Err(Error::new(
                    range,
                    format!("`{text}` is not a time: a number of ticks, or `40t`, `2s`, `1d`"),
                ));
            };
            if let Some(min) = node.number_property("min")
                && value * scale < min
            {
                return Err(Error::new(
                    range,
                    format!("`{text}` is below the minimum of {} ticks", min),
                ));
            }
        }
        "minecraft:int_range" | "minecraft:float_range" => {
            let (low, high) = match text.split_once("..") {
                Some((low, high)) => (low, high),
                None => (text, text),
            };
            let number = |part: &str| part.is_empty() || part.parse::<f64>().is_ok();
            if (low.is_empty() && high.is_empty()) || !number(low) || !number(high) {
                return Err(Error::new(
                    range,
                    format!("`{text}` is not a range: `5`, `..10`, `5..` or `5..10`"),
                ));
            }
        }
        "minecraft:entity" | "minecraft:score_holder" | "minecraft:game_profile" => {
            if text.starts_with('@') {
                let single = node.property("amount") == Some("single");
                let players =
                    parser == "minecraft:game_profile" || node.property("type") == Some("players");
                selector(word, single, players, name, registries)?;
            } else if text == "*" && parser != "minecraft:score_holder" {
                return Err(Error::new(
                    range,
                    format!("`*` is not a selector; <{name}> takes a player or a selector"),
                ));
            }
        }
        "minecraft:resource_location" | "minecraft:dimension" => {
            if !resource_syntax(text) {
                return Err(not_a_resource(text, range, name));
            }
        }
        "minecraft:objective_criteria" => {
            if let Some(problem) = criterion_problem(text) {
                return Err(Error::new(range, problem));
            }
        }
        "minecraft:function" => {
            let id = text.strip_prefix('#').unwrap_or(text);
            if !resource_syntax(id) {
                return Err(not_a_resource(text, range, name));
            }
        }
        "minecraft:resource" | "minecraft:resource_key" => {
            if !resource_syntax(text) {
                return Err(not_a_resource(text, range, name));
            }
            if let Some(registry) = node.property("registry") {
                registry_check(text, registry, range, registries)?;
            }
        }
        "minecraft:resource_or_tag" | "minecraft:resource_or_tag_key" => {
            let id = text.strip_prefix('#').unwrap_or(text);
            if !resource_syntax(id) {
                return Err(not_a_resource(text, range, name));
            }
            if !text.starts_with('#')
                && let Some(registry) = node.property("registry")
            {
                registry_check(text, registry, range, registries)?;
            }
        }
        "minecraft:item_stack" | "minecraft:item_predicate" => {
            let id = id_part(text);
            if parser == "minecraft:item_predicate" && (id == "*" || id.starts_with('#')) {
                return Ok(());
            }
            if !resource_syntax(id) {
                return Err(not_a_resource(id, range, name));
            }
            registry_check(id, "minecraft:item", range, registries)?;
        }
        "minecraft:block_state" | "minecraft:block_predicate" => {
            let id = id_part(text);
            if parser == "minecraft:block_predicate" && id.starts_with('#') {
                return Ok(());
            }
            if !resource_syntax(id) {
                return Err(not_a_resource(id, range, name));
            }
            registry_check(id, "minecraft:block", range, registries)?;
        }
        "minecraft:particle" => {
            let id = id_part(text);
            if !resource_syntax(id) {
                return Err(not_a_resource(id, range, name));
            }
            registry_check(id, "minecraft:particle_type", range, registries)?;
        }
        "minecraft:objective" => {
            if text.is_empty()
                || !text
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'+' | b'-'))
            {
                return Err(Error::new(
                    range,
                    format!(
                        "`{text}` is not an objective name: letters, digits, `_`, `.`, `+` and `-`"
                    ),
                ));
            }
        }
        "minecraft:operation" => {
            if !["=", "+=", "-=", "*=", "/=", "%=", "<", ">", "><"].contains(&text) {
                return Err(Error::new(
                    range,
                    format!(
                        "`{text}` is not a scoreboard operation: `=`, `+=`, `-=`, `*=`, `/=`, `%=`, `<`, `>` or `><`"
                    ),
                ));
            }
        }
        "minecraft:entity_anchor" => one_of(text, &["eyes", "feet"], range, name)?,
        "minecraft:gamemode" => one_of(
            text,
            &["survival", "creative", "adventure", "spectator"],
            range,
            name,
        )?,
        "minecraft:heightmap" => one_of(
            text,
            &[
                "world_surface",
                "motion_blocking",
                "motion_blocking_no_leaves",
                "ocean_floor",
            ],
            range,
            name,
        )?,
        "minecraft:template_rotation" => one_of(
            text,
            &["none", "clockwise_90", "180", "counterclockwise_90"],
            range,
            name,
        )?,
        "minecraft:template_mirror" => {
            one_of(text, &["none", "left_right", "front_back"], range, name)?
        }
        "minecraft:swizzle" => {
            let mut seen = [false; 3];
            let ok = !text.is_empty()
                && text.chars().all(|c| {
                    let slot = match c {
                        'x' => 0,
                        'y' => 1,
                        'z' => 2,
                        _ => return false,
                    };
                    !std::mem::replace(&mut seen[slot], true)
                });
            if !ok {
                return Err(Error::new(
                    range,
                    format!(
                        "`{text}` is not a set of axes: `x`, `y`, `z` or a combination such as `xz`"
                    ),
                ));
            }
        }
        "minecraft:hex_color" => {
            if text.len() != 6 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(Error::new(
                    range,
                    format!("`{text}` is not a hex colour such as `FF8800`"),
                ));
            }
        }
        "minecraft:nbt_compound_tag" if !text.starts_with('{') => {
            return Err(Error::new(
                range,
                format!("`{text}` is not an NBT compound, which <{name}> takes: `{{...}}`"),
            ));
        }
        _ => {}
    }
    Ok(())
}

fn bounds(
    node: &Node,
    value: f64,
    text: &str,
    name: &str,
    range: Range<usize>,
) -> Result<(), Error> {
    if let Some(min) = node.number_property("min")
        && value < min
    {
        return Err(Error::new(
            range,
            format!("`{text}` is below the minimum {min} of <{name}>"),
        ));
    }
    if let Some(max) = node.number_property("max")
        && value > max
    {
        return Err(Error::new(
            range,
            format!("`{text}` is above the maximum {max} of <{name}>"),
        ));
    }
    Ok(())
}

fn one_of(text: &str, values: &[&str], range: Range<usize>, name: &str) -> Result<(), Error> {
    if values.contains(&text) {
        return Ok(());
    }
    let list = values
        .iter()
        .map(|v| format!("`{v}`"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut error = Error::new(
        range,
        format!("`{text}` is not one of {list}, which <{name}> takes"),
    );
    if let Some(candidate) = nearest(text, values.iter().copied(), 2) {
        error = error.with_help(format!("did you mean `{candidate}`?"));
    }
    Err(error)
}

/// The id before a block state's `[...]`, an item's `[...]` components or a
/// particle's `{...}`.
fn id_part(text: &str) -> &str {
    let end = text.find(['[', '{']).unwrap_or(text.len());
    &text[..end]
}

/// `namespace:path` or `path`: lower-case letters, digits, `_`, `.`, `-`,
/// and `/` in the path.
pub fn resource_syntax(text: &str) -> bool {
    let (namespace, path) = match text.split_once(':') {
        Some((namespace, path)) => (namespace, path),
        None => ("minecraft", text),
    };
    !path.is_empty()
        && !namespace.is_empty()
        && namespace.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-')
        })
        && path.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'.' | b'-' | b'/')
        })
}

fn not_a_resource(text: &str, range: Range<usize>, name: &str) -> Error {
    Error::new(
        range,
        format!(
            "`{text}` is not a resource location, which <{name}> takes: `namespace:path` in lower case"
        ),
    )
}

/// What is wrong with a scoreboard criterion, or `None` when the game takes
/// it (spec 3.12; `ObjectiveCriteria.byName`). A wrong criterion in a
/// function makes the whole function fail to load, so that a `load` with one
/// creates nothing. Other namespaces' stats pass, as ids do.
pub fn criterion_problem(text: &str) -> Option<String> {
    const SIMPLE: &[&str] = &[
        "dummy",
        "trigger",
        "deathCount",
        "playerKillCount",
        "totalKillCount",
        "health",
        "food",
        "air",
        "armor",
        "xp",
        "level",
    ];
    const COLORS: &[&str] = &[
        "black",
        "dark_blue",
        "dark_green",
        "dark_aqua",
        "dark_red",
        "dark_purple",
        "gold",
        "gray",
        "dark_gray",
        "blue",
        "green",
        "aqua",
        "red",
        "light_purple",
        "yellow",
        "white",
    ];
    if SIMPLE.contains(&text) {
        return None;
    }
    if let Some(color) = text
        .strip_prefix("teamkill.")
        .or_else(|| text.strip_prefix("killedByTeam."))
    {
        return (!COLORS.contains(&color)).then(|| format!("`{color}` is not a team color"));
    }
    let shape = || {
        format!(
            "`{text}` is not a scoreboard criterion: a stat is `minecraft.<type>:minecraft.<name>`, as in `minecraft.custom:minecraft.jump`, and the others are single names, as in `deathCount`"
        )
    };
    let Some((kind, stat)) = text.split_once(':') else {
        return Some(shape());
    };
    // The namespace and the path of each side are joined by `.`, not `:`.
    if stat.contains(':') {
        return Some(shape());
    }
    let id = |part: &str| match part.split_once('.') {
        Some((namespace, path)) => format!("{namespace}:{path}"),
        None => format!("minecraft:{part}"),
    };
    let (kind, stat) = (id(kind), id(stat));
    if !resource_syntax(&kind) || !resource_syntax(&stat) {
        return Some(shape());
    }
    if !kind.starts_with("minecraft:") {
        return None;
    }
    let registries = registries();
    if !registries.contains("minecraft:stat_type", &kind) {
        return Some(format!(
            "`{kind}` is not a stat type of {GAME_VERSION}: `custom`, `mined`, `crafted`, `used`, `broken`, `picked_up`, `dropped`, `killed` or `killed_by`"
        ));
    }
    if !stat.starts_with("minecraft:") {
        return None;
    }
    let (registry, what) = match kind.as_str() {
        "minecraft:custom" => ("minecraft:custom_stat", "a custom stat"),
        "minecraft:mined" => ("minecraft:block", "a block"),
        "minecraft:killed" | "minecraft:killed_by" => ("minecraft:entity_type", "an entity type"),
        _ => ("minecraft:item", "an item"),
    };
    if registries.contains(registry, &stat) {
        return None;
    }
    let name = stat.strip_prefix("minecraft:").unwrap_or(&stat);
    let candidates = registries
        .entries(registry)
        .unwrap_or(&[])
        .iter()
        .filter_map(|entry| entry.strip_prefix("minecraft:"));
    let mut message = format!("`{name}` is not {what} of {GAME_VERSION}");
    if let Some(candidate) = nearest(name, candidates, 2) {
        message.push_str(&format!("; did you mean `{candidate}`?"));
    }
    Some(message)
}

/// An id of a code-defined registry, in the `minecraft` namespace, must be
/// an entry of the release. Other namespaces and the data-driven registries
/// pass (design 3.11).
fn registry_check(
    id: &str,
    registry: &str,
    range: Range<usize>,
    registries: &Registries,
) -> Result<(), Error> {
    if !registries.holds(registry) {
        return Ok(());
    }
    let full = qualified(id);
    if !full.starts_with("minecraft:") || registries.contains(registry, &full) {
        return Ok(());
    }
    let what = match registry.strip_prefix("minecraft:").unwrap_or(registry) {
        "item" => "an item",
        "block" => "a block",
        "entity_type" => "an entity type",
        "mob_effect" => "a mob effect",
        "particle_type" => "a particle",
        "attribute" => "an attribute",
        "point_of_interest_type" => "a point of interest type",
        other => other,
    };
    let mut error = Error::new(range, format!("`{id}` is not {what} of {GAME_VERSION}"));
    let path = full.strip_prefix("minecraft:").unwrap_or(&full);
    let candidates = registries
        .entries(registry)
        .unwrap_or(&[])
        .iter()
        .filter_map(|entry| entry.strip_prefix("minecraft:"));
    if let Some(candidate) = nearest(path, candidates, 2) {
        error = error.with_help(format!("did you mean `minecraft:{candidate}`?"));
    } else {
        error = error.with_note("an id of another pack needs its own namespace, `pack:name`");
    }
    Err(error)
}

const SELECTOR_KEYS: &[&str] = &[
    "advancements",
    "distance",
    "dx",
    "dy",
    "dz",
    "gamemode",
    "level",
    "limit",
    "name",
    "nbt",
    "predicate",
    "scores",
    "sort",
    "tag",
    "team",
    "type",
    "x",
    "x_rotation",
    "y",
    "y_rotation",
    "z",
];

/// A vanilla selector: `@e[type=zombie,distance=..10,scores={hp=1..}]`.
/// `single` and `players` are what the argument demands.
fn selector(
    word: Word,
    single: bool,
    players: bool,
    name: &str,
    registries: &Registries,
) -> Result<(), Error> {
    let text = word.text;
    let range = word.range();
    let variable = text.as_bytes().get(1).copied();
    if !matches!(variable, Some(b'p' | b'a' | b'r' | b's' | b'e' | b'n')) {
        return Err(Error::new(
            range,
            format!(
                "`{}` is not a selector: `@p`, `@a`, `@r`, `@s`, `@e` or `@n`",
                &text[..text.len().min(2)]
            ),
        ));
    }
    let variable = variable.expect("checked") as char;
    let rest = &text[2..];
    let mut limit_one = false;
    let mut type_player = false;
    if !rest.is_empty() {
        if !rest.starts_with('[') || !rest.ends_with(']') {
            return Err(Error::new(
                range,
                format!(
                    "`{text}` is not a selector: the arguments go in `[...]` right after `@{variable}`"
                ),
            ));
        }
        for (offset, part) in split_args(&rest[1..rest.len() - 1]) {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let Some((key, value)) = part.split_once('=') else {
                return Err(Error::new(
                    word.start + 3 + offset..word.start + 3 + offset + part.len(),
                    format!("`{part}` is not a selector argument: `key=value`"),
                ));
            };
            let key = key.trim();
            let value = value.trim();
            let key_range = word.start + 3 + offset..word.start + 3 + offset + key.len();
            if !SELECTOR_KEYS.contains(&key) {
                let mut error =
                    Error::new(key_range, format!("`{key}` is not a selector argument"));
                if let Some(candidate) = nearest(key, SELECTOR_KEYS.iter().copied(), 2) {
                    error = error.with_help(format!("did you mean `{candidate}`?"));
                }
                return Err(error);
            }
            let value_range = key_range.end + 1..key_range.end + 1 + value.len();
            match key {
                // `StringReader.readInt`: a 32-bit int.
                // `StringReader.readInt` takes digits, `.` and `-`: not `+`.
                "limit" => match value.parse::<i32>() {
                    Ok(n) if n >= 1 && !value.starts_with('+') => limit_one = n == 1,
                    _ => {
                        return Err(Error::new(
                            value_range,
                            format!(
                                "`{value}` is not a limit: a whole number from 1 to 2147483647"
                            ),
                        ));
                    }
                },
                "sort" => {
                    if !["nearest", "furthest", "random", "arbitrary"].contains(&value) {
                        return Err(Error::new(
                            value_range,
                            format!(
                                "`{value}` is not a sort order: `nearest`, `furthest`, `random` or `arbitrary`"
                            ),
                        ));
                    }
                }
                "gamemode" => {
                    let mode = value.strip_prefix('!').unwrap_or(value);
                    if !["survival", "creative", "adventure", "spectator"].contains(&mode) {
                        return Err(Error::new(
                            value_range,
                            format!("`{value}` is not a game mode"),
                        ));
                    }
                }
                "type" => {
                    let kind = value.strip_prefix('!').unwrap_or(value);
                    if !kind.starts_with('#') {
                        if !resource_syntax(kind) {
                            return Err(not_a_resource(kind, value_range, "type"));
                        }
                        registry_check(kind, "minecraft:entity_type", value_range, registries)?;
                        if !value.starts_with('!') && qualified(kind) == "minecraft:player" {
                            type_player = true;
                        }
                    }
                }
                "distance" | "x" | "y" | "z" | "dx" | "dy" | "dz" | "x_rotation" | "y_rotation"
                | "level" => {
                    let (low, high) = match value.split_once("..") {
                        Some((low, high)) => (low, high),
                        None => (value, value),
                    };
                    let number = |part: &str| part.is_empty() || part.parse::<f64>().is_ok();
                    if (low.is_empty() && high.is_empty()) || !number(low) || !number(high) {
                        return Err(Error::new(
                            value_range,
                            format!("`{value}` is not a number or a range for `{key}`"),
                        ));
                    }
                }
                "scores" | "advancements" if !value.starts_with('{') || !value.ends_with('}') => {
                    return Err(Error::new(value_range, format!("`{key}` takes `{{...}}`")));
                }
                _ => {}
            }
        }
    }
    let is_single = matches!(variable, 'p' | 's' | 'r' | 'n') || limit_one;
    if single && !is_single {
        return Err(Error::new(
            range,
            format!("<{name}> takes one entity, but `@{variable}` may match several"),
        )
        .with_help("add `limit=1`, or use `@p` or `@n`"));
    }
    let is_players = matches!(variable, 'p' | 'a' | 'r' | 's') || type_player;
    if players && !is_players {
        return Err(Error::new(
            range,
            format!("<{name}> takes players, but `@{variable}` matches other entities too"),
        )
        .with_help("use `@a`, or add `type=player`"));
    }
    Ok(())
}

/// The `key=value` parts of a selector's arguments, split at the commas
/// outside quotes and brackets, each with its byte offset in the text.
fn split_args(text: &str) -> Vec<(usize, &str)> {
    let bytes = text.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0;
    let mut depth: i32 = 0;
    let mut quote: Option<u8> = None;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) => {
                if b == b'\\' {
                    i += 1;
                } else if b == q {
                    quote = None;
                }
            }
            None => match b {
                b'"' | b'\'' => quote = Some(b),
                b'{' | b'[' => depth += 1,
                b'}' | b']' => depth -= 1,
                b',' if depth == 0 => {
                    parts.push((start, &text[start..i]));
                    start = i + 1;
                }
                _ => {}
            },
        }
        i += 1;
    }
    parts.push((start, &text[start..]));
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(line: &str) -> Parsed {
        match parse(line, &[]) {
            Ok(parsed) => parsed,
            Err(error) => panic!("{line}: {}", error.message),
        }
    }

    fn err(line: &str) -> Error {
        match parse(line, &[]) {
            Ok(_) => panic!("{line}: parsed"),
            Err(error) => error,
        }
    }

    #[test]
    fn whole_commands_parse_by_shape() {
        let parsed = ok("scoreboard players set @s hp 0");
        assert_eq!(
            parsed.args().map(|a| a.name.as_str()).collect::<Vec<_>>(),
            ["targets", "objective", "score"]
        );
        let first = parsed.args().next().unwrap();
        assert_eq!(first.parser, "minecraft:score_holder");
        assert_eq!(first.range, 23..25);
        assert_eq!(
            parsed.leading_literals().collect::<Vec<_>>(),
            ["scoreboard", "players", "set"]
        );
        ok("kill");
        ok("kill @e[type=zombie,tag=hoist.Unit,scores={hp=95}]");
        ok("tellraw @a \"The boss is enraged\"");
        ok(
            "tellraw @a [\"\",{\"text\":\"HP \"},{\"score\":{\"name\":\"@s\",\"objective\":\"hp\"}}]",
        );
        ok("particle minecraft:flame ^ ^ ^5 0 0 0 0 10");
        ok("setblock ^ ^ ^5 minecraft:diamond_block");
        ok("summon minecraft:marker 0 -60 0 {Tags:[\"chain\",\"c1\"]}");
        ok("forceload add -32 -32 32 32");
        ok("gamerule max_command_sequence_length 200");
        ok("time set day");
        ok("schedule function ns:f 40t append");
        ok("data modify storage s:x u set value [I; 1, 2]");
        ok("say [{a:1}] and more words");
        ok("bossbar set boss_fight:boss players @a");
        ok("execute store result bossbar boss_fight:boss value run scoreboard players get @s hp");
        ok(
            "execute anchored eyes positioned ^ ^ ^ run function #bs.raycast:run {with:{max_distance:10}}",
        );
        ok(
            "function #bs.schedule:schedule {run:\"function bsx:probe/callback\",with:{time:40,unit:\"t\"}}",
        );
        ok("execute as @e[type=zombie] at @s run setblock ~ ~ ~ minecraft:stone");
        ok("execute if score @s hp matches 1.. run say hi");
        ok("execute if entity @s[tag=x]");
        ok("tp @s ~ ~1 ~");
        ok("tp 0 64 0");
        ok("give @s diamond[custom_name=\"x y\"] 3");
        ok("effect give @a minecraft:speed 30 1 true");
        ok("data get storage p:seam/stack frames");
        ok("execute if data storage recursion:seam/stack frames[0]");
        ok("execute unless score #x t.seam = #x t.seam run scoreboard players set #x t.seam 0");
        ok("tag @s add enraged");
        ok("return run function other:thing");
        ok("execute as @e run return 1");
        ok("teleport @s 0 64 0 0 90");
        ok("tp @e[type=marker,tag=bsx.Probe,limit=1] 0 -59 0 0 90");
    }

    #[test]
    fn the_shape_is_checked() {
        let e = err("give @s minecraft:diamond 1 2 3 4 5");
        assert!(e.message.contains("takes nothing more"), "{}", e.message);
        assert!(
            e.message.contains("`2 3 4 5` is left over"),
            "{}",
            e.message
        );
        let e = err("scoreboard players giv @s hp");
        assert!(
            e.message
                .contains("`giv` is not a subcommand of `scoreboard players`"),
            "{}",
            e.message
        );
        assert_eq!(e.help.as_deref(), Some("did you mean `get`?"));
        let e = err("scoreboard players set @s hp");
        assert!(e.message.contains("needs <score> here"), "{}", e.message);
        assert_eq!(e.range, 28..28);
        let e = err("execute as @e run");
        assert!(
            e.message.contains("needs a command after it"),
            "{}",
            e.message
        );
        let e = err("execute as @e run kil @s");
        assert_eq!(e.message, "unknown command `kil`");
        let e = err("tp @s ~ ~1");
        assert!(e.message.contains("needs 3 words"), "{}", e.message);
    }

    #[test]
    fn the_content_is_checked() {
        let e = err("effect give @a notaneffect banana");
        assert!(
            e.message
                .contains("`notaneffect` is not a mob effect of 26.3"),
            "{}",
            e.message
        );
        let e = err("effect give @a minecraft:speed banana");
        assert!(e.message.contains("is not an integer"), "{}", e.message);
        let e = err("schedule function ns:f banana");
        assert!(e.message.contains("is not a time"), "{}", e.message);
        let e = err("summon minecraft:zombi 0 0 0");
        assert_eq!(e.help.as_deref(), Some("did you mean `minecraft:zombie`?"));
        let e = err("particle minecraft:flme ~ ~ ~");
        assert!(
            e.message.contains("`minecraft:flme` is not a particle"),
            "{}",
            e.message
        );
        assert_eq!(e.help.as_deref(), Some("did you mean `minecraft:flame`?"));
        let e = err("give @s minecraft:not_an_item");
        assert!(
            e.message.contains("is not an item of 26.3"),
            "{}",
            e.message
        );
        let e = err("give @a[limit=] diamond -3");
        assert!(e.message.contains("is not a limit"), "{}", e.message);
        let e = err("give @a diamond -3");
        assert!(e.message.contains("below the minimum 1"), "{}", e.message);
        let e = err("kill @e[nosuchkey=1]");
        assert_eq!(e.message, "`nosuchkey` is not a selector argument");
        let e = err("kill @e[distanse=..3]");
        assert_eq!(e.help.as_deref(), Some("did you mean `distance`?"));
        let e = err("tp @a @a");
        assert!(
            e.message
                .contains("takes one entity, but `@a` may match several"),
            "{}",
            e.message
        );
        ok("tp @a @p");
        ok("tp @a @e[limit=1]");
        let e = err("gamemode creative @e");
        assert!(e.message.contains("takes players"), "{}", e.message);
        ok("gamemode creative @e[type=player]");
        ok("gamemode creative @s");
        let e = err("setblock ~ ^1 ~ stone");
        assert!(e.message.contains("cannot be mixed"), "{}", e.message);
        // A block position is integers, except after `~` or `^` (26.3,
        // `tools/scenarios/facts-parse.txt`).
        let e = err("setblock 1.5 -60 0 minecraft:stone");
        assert!(e.message.contains("has a fraction"), "{}", e.message);
        ok("setblock ~1.5 -60 0 minecraft:stone");
        ok("setblock ^ ^ ^1.5 minecraft:stone");
        ok("tp @s 1.5 -60 0");
        let e = err("scoreboard players set @s hp x");
        assert!(e.message.contains("is not an integer"), "{}", e.message);
        let e = err("scoreboard players operation @s hp ** @s hp");
        assert!(
            e.message.contains("is not a scoreboard operation"),
            "{}",
            e.message
        );
    }

    #[test]
    fn what_is_not_read_passes() {
        ok("scoreboard players add @a nosuchobj 1");
        ok("function nosuch:thing");
        ok("enchant @s mypack:fire 1");
        ok("loot give @s loot minecraft:anything");
        ok("summon mypack:golem 0 0 0");
        ok("give @s mypack:sword");
        ok("tellraw @a {\"text\":\"anything\",\"bogus\":1}");
        ok("data modify storage s:x path.to[0].thing set value {anything:1b}");
        ok("execute if predicate ns:whatever run say hi");
        ok("playsound minecraft:nosuch.sound master @a");
    }

    #[test]
    fn placeholders_are_consumed_by_shape_only() {
        // A `dyn` splice stands for a value the compiler does not know.
        assert!(parse("tp @s $seam_splice 0 0", std::slice::from_ref(&(6..18))).is_ok());
        assert!(parse("tp @s $seam_splice 0 0", &[]).is_err());
        // A score place is two words, a storage place three.
        ok("scoreboard players set #seam.splice seam.splice 5");
        ok("data modify storage seam:splice x set from storage seam:splice y");
        // An entity placeholder keeps its multiplicity.
        let e = err("tp @a @e");
        assert!(e.message.contains("may match several"), "{}", e.message);
    }

    #[test]
    fn selectors_split_at_the_right_commas() {
        assert_eq!(
            split_args("type=zombie,scores={a=1,b=2},name=\"x,y\"")
                .iter()
                .map(|(_, p)| *p)
                .collect::<Vec<_>>(),
            ["type=zombie", "scores={a=1,b=2}", "name=\"x,y\""]
        );
        assert!(resource_syntax("minecraft:zombie"));
        assert!(resource_syntax("bs.raycast:run"));
        assert!(!resource_syntax("Zombie"));
        assert!(!resource_syntax("a:"));
    }
}
