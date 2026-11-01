//! Target selectors: the vanilla keys and the entity type argument.

/// Vanilla selector keys that take a number, split by whether `<` and `>`
/// make sense on them (they do not on floats, whose ranges are closed).
pub const FLOAT_KEYS: &[&str] = &[
    "distance",
    "x",
    "y",
    "z",
    "dx",
    "dy",
    "dz",
    "x_rotation",
    "y_rotation",
];
pub const INT_KEYS: &[&str] = &["level"];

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_namespace_is_dropped() {
        assert_eq!(type_arg("minecraft:zombie"), "zombie");
        assert_eq!(type_arg("mod:thing"), "mod:thing");
    }
}
