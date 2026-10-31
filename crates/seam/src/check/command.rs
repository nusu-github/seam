//! Row requirements of a vanilla command line (`docs/design.md` 3.11),
//! inferred from its text until the command tree is parsed.

/// What a command line needs from its context.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Needs {
    pub this: bool,
    pub at: bool,
    /// Why a position is needed, for the diagnostic.
    pub reason: Option<&'static str>,
}

pub fn needs(command: &str) -> Needs {
    let mut needs = Needs::default();
    for word in command.split_whitespace() {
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
