//! The vanilla commands of Java Edition 26.3: their names, the roots of
//! the command tree published in `misode/mcmeta` (branch `26.3-summary`,
//! `commands/data.json`), and what a command line needs from its context
//! (design 3.11), inferred from its text until the command tree is parsed.
//! A statement that starts with one of these names is a vanilla command
//! (`docs/syntax.md` section 6.1).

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

/// What a command line needs from its context.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Needs {
    pub this: bool,
    pub at: bool,
    /// Why a position is needed, for the diagnostic.
    pub reason: Option<&'static str>,
}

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

pub fn needs(command: &str) -> Needs {
    let mut needs = Needs::default();
    let words: Vec<&str> = command.split_whitespace().collect();
    if let Some(&first) = words.first() {
        if let Some((_, counts)) = EXECUTOR_DEFAULTS.iter().find(|(name, _)| *name == first)
            && counts.contains(&words.len())
        {
            needs.this = true;
        }
        if let Some((_, counts)) = POSITION_DEFAULTS.iter().find(|(name, _)| *name == first)
            && counts.contains(&words.len())
        {
            needs.at = true;
            needs
                .reason
                .get_or_insert("without a position this command acts at the executor's position");
        }
        if let Some(&second) = words.get(1)
            && EXECUTOR_DEFAULT_PAIRS
                .iter()
                .any(|(a, b, count)| *a == first && *b == second && *count == words.len())
        {
            needs.this = true;
        }
    }
    for word in &words {
        if word.starts_with('~') || word.starts_with('^') {
            needs.at = true;
            needs
                .reason
                .get_or_insert("`~` and `^` coordinates measure from the executor's position");
        }
        if word.starts_with("@s") {
            needs.this = true;
        }
        if word.starts_with("@p") || word.starts_with("@n") {
            needs.at = true;
            needs
                .reason
                .get_or_insert("`@p` and `@n` pick the entity nearest to the executor's position");
        }
        for key in [
            "distance=",
            "dx=",
            "dy=",
            "dz=",
            "sort=nearest",
            "sort=furthest",
        ] {
            if word.contains(key) {
                needs.at = true;
                needs.reason.get_or_insert("`distance`, `dx`/`dy`/`dz` and `sort=nearest` measure from the executor's position");
            }
        }
    }
    needs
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
        assert!(needs("tp @s ~ ~1 ~").at);
        assert!(needs("tp @s ~ ~1 ~").this);
        assert!(needs("particle minecraft:flame ^ ^ ^1").at);
        assert!(needs("kill @p").at);
        assert!(!needs("kill @p").this);
        assert!(needs("kill @e[tag=x,distance=..10]").at);
        assert!(needs("kill @e[tag=x, sort=nearest, limit=1]").at);
        assert_eq!(needs("say hello"), Needs::default());
        assert!(!needs("tellraw @a \"x\"").this);
    }

    #[test]
    fn left_out_targets_and_positions_default_to_the_executor() {
        assert!(needs("kill").this);
        assert!(!needs("kill @e[tag=x]").this);
        assert!(needs("gamemode creative").this);
        assert!(!needs("gamemode creative @a").this);
        assert!(needs("tp 0 64 0").this);
        assert!(!needs("tp 0 64 0").at);
        assert!(!needs("tp @e[tag=x] 0 64 0").this);
        assert!(needs("effect clear").this);
        assert!(!needs("effect clear @a").this);
        assert!(needs("team join red").this);
        assert!(needs("summon zombie").at);
        assert!(!needs("summon zombie 0 64 0").at);
        assert!(needs("particle minecraft:flame").at);
        assert!(needs("spawnpoint").this && needs("spawnpoint").at);
        assert!(needs("locate structure minecraft:village").at);
    }

    #[test]
    fn opaque_lines_are_calls_and_forks() {
        assert_eq!(opaque("function ns:f"), Some(Opaque::Function));
        assert_eq!(opaque("execute as @a run say hi"), Some(Opaque::Fork("as")));
        assert_eq!(opaque("execute if entity @s run say hi"), None);
        assert_eq!(opaque("say function"), Some(Opaque::Function));
    }
}
