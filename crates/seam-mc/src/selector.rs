//! Target selectors: the vanilla keys and the entity type argument.

/// Vanilla selector keys that take a numeric range, split by whether `<`
/// and `>` make sense on them (they do not on floats, whose ranges are
/// closed).
pub const FLOAT_KEYS: &[&str] = &["distance", "x_rotation", "y_rotation"];
pub const INT_KEYS: &[&str] = &["level"];

/// Vanilla selector keys that take one number, not a range: the origin and
/// the extent of a box. A selector that gives all three of `x`, `y`, `z`
/// measures from that point instead of the execution position.
pub const POINT_KEYS: &[&str] = &["x", "y", "z", "dx", "dy", "dz"];

/// The keys that keep a selector in the execution dimension (design 2.2).
pub const DIMENSION_KEYS: &[&str] = &["distance", "x", "y", "z", "dx", "dy", "dz"];

/// Vanilla keys passed through as `key = value`.
pub const VANILLA_KEYS: &[&str] = &[
    "advancements",
    "gamemode",
    "limit",
    "name",
    "nbt",
    "predicate",
    "scores",
    "sort",
    "tag",
    "team",
    "type",
];

/// The entity type as a selector writes it: `zombie` for `minecraft:zombie`,
/// other namespaces in full.
pub fn type_arg(resource: &str) -> &str {
    resource.strip_prefix("minecraft:").unwrap_or(resource)
}

/// Whether a selector matches at most one entity, so that a fork over it
/// is no fork: `@s`; `@p`, `@n` and `@r` without a `limit` above one;
/// `@a` and `@e` with `limit=1`. A name is one player or one fake player.
pub fn at_most_one(selector: &str) -> bool {
    let Some(rest) = selector.strip_prefix('@') else {
        return true;
    };
    let limit = rest.find('[').and_then(|open| {
        let inside = rest[open + 1..].trim_end_matches(']');
        split_top_level(inside).into_iter().find_map(|arg| {
            let (key, value) = arg.split_once('=')?;
            (key.trim() == "limit").then(|| value.trim().parse::<u64>().ok())?
        })
    });
    match rest.chars().next() {
        Some('s') => true,
        Some('p' | 'n' | 'r') => limit.is_none_or(|n| n <= 1),
        _ => limit == Some(1),
    }
}

/// The comma-separated arguments of a selector, commas inside `{}` and
/// `[]` and quotes not counted.
fn split_top_level(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut quoted = false;
    let mut start = 0;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if quoted => i += 1,
            b'"' => quoted = !quoted,
            b'{' | b'[' if !quoted => depth += 1,
            b'}' | b']' if !quoted => depth -= 1,
            b',' if !quoted && depth == 0 => {
                parts.push(&text[start..i]);
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(&text[start..]);
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_namespace_is_dropped() {
        assert_eq!(type_arg("minecraft:zombie"), "zombie");
        assert_eq!(type_arg("mod:thing"), "mod:thing");
    }

    #[test]
    fn single_selectors_are_known() {
        assert!(at_most_one("@s"));
        assert!(at_most_one("@p"));
        assert!(at_most_one("@n[tag=x]"));
        assert!(at_most_one("@r"));
        assert!(!at_most_one("@r[limit=3]"));
        assert!(at_most_one("@e[type=zombie,tag=ns.Boss,limit=1]"));
        assert!(at_most_one("@e[scores={hp=1..,x=2},limit=1]"));
        assert!(!at_most_one("@e[tag=x]"));
        assert!(!at_most_one("@a"));
        assert!(!at_most_one("@a[limit=2]"));
        assert!(at_most_one("Steve"));
        assert!(at_most_one("#t0"));
    }
}
