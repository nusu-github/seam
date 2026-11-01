//! The vanilla commands of Java Edition 26.3: their names, the roots of
//! the command tree published in `misode/mcmeta` (branch `26.3-summary`,
//! `commands/data.json`), and what a command line needs from its context
//! (design 3.11), inferred from its text until the command tree is parsed
//! (#13). A statement that starts with one of these names is a vanilla
//! command (`docs/syntax.md` section 6.1).
//!
//! The inference walks the line from the left. An `execute` prefix provides
//! context to what follows it (`as` an executor, `at` and `positioned` a
//! position, `on` an executor, `summon` an executor), so a word that needs
//! the executor or a position raises a requirement on the function's row
//! only when nothing before it has provided one (#45). Quoted text is not
//! read, except the strings a text component resolves against the
//! executor: the values of its `selector`, `name`, `entity` and `block`
//! keys.

use std::ops::Range;

/// Sorted, so that [`is_vanilla_command`] can binary-search it.
pub const VANILLA_COMMANDS: &[&str] = &[
    "advancement",
    "attribute",
    "ban",
    "ban-ip",
    "banlist",
    "bossbar",
    "clear",
    "clone",
    "compute",
    "damage",
    "data",
    "datapack",
    "debug",
    "defaultgamemode",
    "deop",
    "dialog",
    "difficulty",
    "effect",
    "enchant",
    "execute",
    "experience",
    "fetchprofile",
    "fill",
    "fillbiome",
    "forceload",
    "function",
    "gamemode",
    "gamerule",
    "give",
    "help",
    "item",
    "jfr",
    "kick",
    "kill",
    "list",
    "locate",
    "loot",
    "me",
    "msg",
    "op",
    "pardon",
    "pardon-ip",
    "particle",
    "perf",
    "place",
    "playsound",
    "posteffect",
    "publish",
    "random",
    "recipe",
    "reload",
    "return",
    "ride",
    "rotate",
    "save-all",
    "save-off",
    "save-on",
    "say",
    "schedule",
    "scoreboard",
    "seed",
    "setblock",
    "setidletimeout",
    "setworldspawn",
    "spawnpoint",
    "spectate",
    "spreadplayers",
    "stop",
    "stopsound",
    "stopwatch",
    "summon",
    "swing",
    "tag",
    "team",
    "teammsg",
    "teleport",
    "tell",
    "tellraw",
    "test",
    "tick",
    "time",
    "title",
    "tm",
    "tp",
    "transfer",
    "trigger",
    "unpublish",
    "version",
    "w",
    "waypoint",
    "weather",
    "whitelist",
    "worldborder",
    "xp",
];

/// Whether `name` is the first word of a vanilla command.
pub fn is_vanilla_command(name: &str) -> bool {
    VANILLA_COMMANDS.binary_search(&name).is_ok()
}

/// What a command line needs from its context, and the first word that
/// needs it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Needs {
    /// An executor is needed.
    pub this: Option<Need>,
    /// A position is needed.
    pub at: Option<Need>,
}

/// One requirement: the byte range, in the line, of the word that raises
/// it, and why it does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Need {
    pub range: Range<usize>,
    pub reason: &'static str,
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
const POSITION_NEAREST: &str = "`@p` and `@n` pick the entity nearest to the executor's position";
const POSITION_DISTANCE: &str =
    "`distance`, `dx`/`dy`/`dz` and `sort=nearest` measure from the executor's position";
const POSITION_DEFAULT: &str = "without a position this command acts at the executor's position";
const POSITION_SUBCOMMAND: &str = "this `execute` subcommand uses the executor's position";

/// Commands that act on the executor when their target is left out, with
/// the number of words (command name included) at which the target is
/// absent. The command tree records these arguments as optional; what they
/// default to is the game's meaning, not something the tree says.
const EXECUTOR_DEFAULTS: &[(&str, &[usize])] = &[
    ("kill", &[1]),
    ("clear", &[1]),
    ("gamemode", &[2]),
    ("spawnpoint", &[1]),
    ("trigger", &[2, 3, 4]),
    ("spectate", &[1, 2]),
    ("transfer", &[2, 3]),
    // `tp <destination>` and `tp <x> <y> <z>` move the executor.
    ("tp", &[2, 4]),
    ("teleport", &[2, 4]),
];

/// Commands that act at the executor's position when their position is
/// left out.
const POSITION_DEFAULTS: &[(&str, &[usize])] = &[
    ("summon", &[2]),
    ("particle", &[2]),
    ("setworldspawn", &[1]),
    ("spawnpoint", &[1, 2]),
    ("locate", &[3]),
    // `place feature|jigsaw|structure|template <id>`
    ("place", &[3]),
];

/// `effect clear` and `team join <team>` act on the executor at three words.
const EXECUTOR_DEFAULT_PAIRS: &[(&str, &str, usize)] =
    &[("effect", "clear", 2), ("team", "join", 3)];

/// The subcommands of `execute`. Inside an `execute` line, a word equal to
/// one of these starts a subcommand; the words between two of them are the
/// arguments of the first.
const EXECUTE_SUBCOMMANDS: &[&str] = &[
    "align",
    "anchored",
    "as",
    "at",
    "facing",
    "if",
    "in",
    "on",
    "positioned",
    "rotated",
    "run",
    "store",
    "summon",
    "unless",
];

/// The component keys whose string values the game resolves against the
/// executor: a selector, or a position.
const VISIBLE_KEYS: &[&str] = &["selector", "name", "entity", "block"];

/// What an `execute` prefix has provided so far.
#[derive(Clone, Copy, Debug, Default)]
struct Provided {
    this: bool,
    at: bool,
}

/// A word of a command line: its text and where it starts in the line.
#[derive(Clone, Copy, Debug)]
struct Word<'a> {
    text: &'a str,
    start: usize,
}

impl Word<'_> {
    fn range(&self) -> Range<usize> {
        self.start..self.start + self.text.len()
    }
}

/// The words of a line: separated by whitespace outside double quotes and
/// outside `{ }` and `[ ]`, so that a selector with a quoted name, an SNBT
/// compound or a text component is one word.
fn words(line: &str) -> Vec<Word<'_>> {
    let bytes = line.as_bytes();
    let mut words = Vec::new();
    let mut start: Option<usize> = None;
    let mut depth: i32 = 0;
    let mut quoted = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if quoted {
            match b {
                b'\\' => i += 1,
                b'"' => quoted = false,
                _ => {}
            }
        } else {
            match b {
                b'"' => quoted = true,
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

/// The parts of a word that the game reads as a target or a position: the
/// text outside double quotes, and the quoted strings that a text component
/// resolves against the executor (the values of the [`VISIBLE_KEYS`]).
/// Each part comes with its byte offset in the word.
fn visible(word: &str) -> Vec<(usize, &str)> {
    let bytes = word.as_bytes();
    let mut parts = Vec::new();
    let mut piece_start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'"' {
            i += 1;
            continue;
        }
        if i > piece_start {
            parts.push((piece_start, &word[piece_start..i]));
        }
        let open = i;
        let mut close = open + 1;
        while close < bytes.len() && bytes[close] != b'"' {
            if bytes[close] == b'\\' {
                close += 1;
            }
            close += 1;
        }
        let close = close.min(bytes.len());
        if key_before(word, open).is_some_and(|key| VISIBLE_KEYS.contains(&key)) {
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
    if bytes[i - 1] == b'"' {
        let end = i - 1;
        let start = word[..end].rfind('"')?;
        return Some(&word[start + 1..end]);
    }
    let end = i;
    let mut start = end;
    while start > 0 && (bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_') {
        start -= 1;
    }
    (start < end).then(|| &word[start..end])
}

/// What one word needs, against what the prefix has provided.
fn scan(word: &Word, provided: Provided, needs: &mut Needs) {
    for (offset, piece) in visible(word.text) {
        let range = word.start + offset..word.start + offset + piece.len();
        if !provided.at {
            if piece.starts_with('~') || piece.starts_with('^') {
                needs.at(range.clone(), POSITION_COORDS);
            }
            if piece.starts_with("@p") || piece.starts_with("@n") {
                needs.at(range.clone(), POSITION_NEAREST);
            }
            if [
                "distance=",
                "dx=",
                "dy=",
                "dz=",
                "sort=nearest",
                "sort=furthest",
            ]
            .iter()
            .any(|key| piece.contains(key))
            {
                needs.at(range.clone(), POSITION_DISTANCE);
            }
        }
        if !provided.this && piece.starts_with("@s") {
            needs.this(range, EXECUTOR_SELECTOR);
        }
    }
}

/// What a command line needs from its context (design 3.11).
pub fn needs(command: &str) -> Needs {
    let mut needs = Needs::default();
    walk(&words(command), Provided::default(), &mut needs);
    needs
}

/// A command, `execute` or not, under what a prefix has provided.
fn walk(words: &[Word], provided: Provided, needs: &mut Needs) {
    let Some(first) = words.first() else {
        return;
    };
    if first.text != "execute" {
        plain(words, provided, needs);
        return;
    }
    let mut provided = provided;
    let mut i = 1;
    while i < words.len() {
        let sub = words[i];
        i += 1;
        let next = |k: usize| words.get(i + k).map(|w| w.text);
        match sub.text {
            "as" | "at" => {
                if let Some(target) = words.get(i) {
                    scan(target, provided, needs);
                }
                i += 1;
                if sub.text == "as" {
                    provided.this = true;
                } else {
                    provided.at = true;
                }
            }
            "on" => {
                if !provided.this {
                    needs.this(sub.range(), EXECUTOR_RELATION);
                }
                i += 1;
                provided.this = true;
            }
            "summon" => {
                if !provided.at {
                    needs.at(sub.range(), POSITION_SUBCOMMAND);
                }
                i += 1;
                provided.this = true;
            }
            "positioned" => {
                match next(0) {
                    Some("as") => {
                        if let Some(target) = words.get(i + 1) {
                            scan(target, provided, needs);
                        }
                        i += 2;
                    }
                    Some("over") => {
                        if !provided.at {
                            needs.at(sub.range(), POSITION_SUBCOMMAND);
                        }
                        i += 2;
                    }
                    _ => {
                        for coordinate in words.iter().skip(i).take(3) {
                            scan(coordinate, provided, needs);
                        }
                        i += 3;
                    }
                }
                provided.at = true;
            }
            "align" => {
                if !provided.at {
                    needs.at(sub.range(), POSITION_SUBCOMMAND);
                }
                i += 1;
            }
            "anchored" | "in" => i += 1,
            "rotated" => {
                if next(0) == Some("as") {
                    if let Some(target) = words.get(i + 1) {
                        scan(target, provided, needs);
                    }
                } else {
                    for rotation in words.iter().skip(i).take(2) {
                        scan(rotation, provided, needs);
                    }
                }
                i += 2;
            }
            "facing" => {
                if next(0) == Some("entity") {
                    if let Some(target) = words.get(i + 1) {
                        scan(target, provided, needs);
                    }
                } else {
                    for coordinate in words.iter().skip(i).take(3) {
                        scan(coordinate, provided, needs);
                    }
                }
                i += 3;
            }
            "run" => {
                walk(&words[i..], provided, needs);
                return;
            }
            // `if`, `unless`, `store`: their arguments run to the next
            // subcommand, and so do the words of anything unknown.
            _ => {
                while i < words.len() && !EXECUTE_SUBCOMMANDS.contains(&words[i].text) {
                    scan(&words[i], provided, needs);
                    i += 1;
                }
            }
        }
    }
}

/// A command that is not `execute`: the executor and position defaults of
/// its first word, then every word.
fn plain(words: &[Word], provided: Provided, needs: &mut Needs) {
    let first = words[0];
    if !provided.this {
        if let Some((_, counts)) = EXECUTOR_DEFAULTS
            .iter()
            .find(|(name, _)| *name == first.text)
            && counts.contains(&words.len())
        {
            needs.this(first.range(), EXECUTOR_DEFAULT);
        }
        if let Some(second) = words.get(1)
            && EXECUTOR_DEFAULT_PAIRS
                .iter()
                .any(|(a, b, count)| *a == first.text && *b == second.text && *count == words.len())
        {
            needs.this(first.range(), EXECUTOR_DEFAULT);
        }
    }
    if !provided.at
        && let Some((_, counts)) = POSITION_DEFAULTS
            .iter()
            .find(|(name, _)| *name == first.text)
        && counts.contains(&words.len())
    {
        needs.at(first.range(), POSITION_DEFAULT);
    }
    for word in words {
        scan(word, provided, needs);
    }
}

/// What makes a command line's cost opaque to a compiler that counts
/// commands: a `function` call whose lines it does not see, or an
/// `execute` that forks through `as`, `at`, `on` or `facing`, whose
/// contexts it does not count. The command tree is not followed inside
/// `execute`, so the words are matched as written.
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

    #[test]
    fn the_table_is_sorted() {
        assert!(VANILLA_COMMANDS.windows(2).all(|pair| pair[0] < pair[1]));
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
        assert!(at("particle minecraft:flame ^ ^ ^1"));
        assert!(at("kill @p"));
        assert!(!this("kill @p"));
        assert!(at("kill @e[tag=x,distance=..10]"));
        assert!(at("kill @e[tag=x, sort=nearest, limit=1]"));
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
        assert!(!this("tp @e[tag=x] 0 64 0"));
        assert!(this("effect clear"));
        assert!(!this("effect clear @a"));
        assert!(this("team join red"));
        assert!(at("summon zombie"));
        assert!(!at("summon zombie 0 64 0"));
        assert!(at("particle minecraft:flame"));
        assert!(this("spawnpoint") && at("spawnpoint"));
        assert!(at("locate structure minecraft:village"));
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
    fn quoted_text_does_not_count_unless_a_component_resolves_it() {
        assert_eq!(needs("say \"@s ~\""), Needs::default());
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
        // A quoted name inside a selector keeps the selector one word.
        assert!(at("kill @e[name=\"a b\",distance=..3]"));
    }

    #[test]
    fn opaque_lines_are_calls_and_forks() {
        assert_eq!(opaque("function ns:f"), Some(Opaque::Function));
        assert_eq!(opaque("execute as @a run say hi"), Some(Opaque::Fork("as")));
        assert_eq!(opaque("execute if entity @s run say hi"), None);
        assert_eq!(opaque("say function"), Some(Opaque::Function));
    }
}
