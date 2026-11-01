//! Names of the vanilla commands of Java Edition 26.3: the roots of the
//! command tree published in `misode/mcmeta` (branch `26.3-summary`,
//! `commands/data.json`). A statement that starts with one of these names is
//! a vanilla command (`docs/syntax.md` section 6.1). Parsing the commands
//! themselves against the tree is open question 9 of the design document.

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
}
