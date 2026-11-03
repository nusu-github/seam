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

/// Why `@p` and `@n` need the executor's position.
pub const NEAREST_NEEDS_POSITION: &str =
    "`@p` and `@n` pick the entity nearest to the executor's position";
/// Why `sort=nearest` and `sort=furthest` need it.
pub const SORT_NEEDS_POSITION: &str =
    "`sort=nearest` and `sort=furthest` measure from the executor's position";
/// Why `distance` and a box's extents need it.
pub const EXTENT_NEEDS_POSITION: &str = "`distance` and `dx`/`dy`/`dz` measure from the executor's position unless the selector gives all of `x`, `y`, `z`";

/// Why a selector variable reads the executor's position: `@p` and `@n`
/// pick the nearest entity.
pub fn variable_needs_position(variable: char) -> Option<&'static str> {
    matches!(variable, 'p' | 'n').then_some(NEAREST_NEEDS_POSITION)
}

/// Why a `sort` order reads the executor's position: `nearest` and
/// `furthest` measure from it.
pub fn sort_needs_position(order: &str) -> Option<&'static str> {
    matches!(order, "nearest" | "furthest").then_some(SORT_NEEDS_POSITION)
}

/// Why a selector's extents read the executor's position: `measured` when
/// it has `distance`, `dx`, `dy` or `dz`, which measure from `x`, `y`, `z`,
/// each of which, left out, is the executor's.
pub fn extent_needs_position(measured: bool, origin: [bool; 3]) -> Option<&'static str> {
    (measured && !origin.iter().all(|given| *given)).then_some(EXTENT_NEEDS_POSITION)
}

/// Why a selector, as vanilla text, reads the executor's position: the
/// first of its variable, its `sort` and its extents that does.
///
/// ```
/// use seam_mc::selector::*;
/// assert_eq!(needs_position("@n[tag=a]"), Some(NEAREST_NEEDS_POSITION));
/// assert_eq!(needs_position("@p"), Some(NEAREST_NEEDS_POSITION));
/// assert_eq!(needs_position("@e[sort=furthest,limit=1]"), Some(SORT_NEEDS_POSITION));
/// assert_eq!(needs_position("@e[sort=nearest]"), Some(SORT_NEEDS_POSITION));
/// assert_eq!(needs_position("@e[sort=random]"), None);
/// assert_eq!(needs_position("@e[distance=..5]"), Some(EXTENT_NEEDS_POSITION));
/// assert_eq!(needs_position("@e[x=0,z=0,dx=3,dy=3,dz=3]"), Some(EXTENT_NEEDS_POSITION));
/// assert_eq!(needs_position("@e[x=0,y=0,z=0,distance=..5]"), None);
/// assert_eq!(needs_position("@e[name=\"distance=1\"]"), None);
/// assert_eq!(needs_position("@e[tag=a]"), None);
/// ```
pub fn needs_position(selector: &str) -> Option<&'static str> {
    let variable = selector.strip_prefix('@')?.chars().next()?;
    if let Some(reason) = variable_needs_position(variable) {
        return Some(reason);
    }
    let mut measured = false;
    let mut origin = [false; 3];
    for arg in selector_args(selector).unwrap_or_default() {
        let Some((key, value)) = arg.split_once('=') else {
            continue;
        };
        match key.trim() {
            "sort" => {
                if let Some(reason) = sort_needs_position(value.trim()) {
                    return Some(reason);
                }
            }
            "x" => origin[0] = true,
            "y" => origin[1] = true,
            "z" => origin[2] = true,
            "distance" | "dx" | "dy" | "dz" => measured = true,
            _ => {}
        }
    }
    extent_needs_position(measured, origin)
}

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

/// Whether evaluating a selector walks every loaded entity of the world, as
/// `@e` and `@n` do (measured: 27 ns per entity, `tools/scenarios/facts-opt-*`).
/// Not with `type=player`, which walks the player list; not with `limit=1` on
/// `@e` in no `sort` order, which stops at the first match; not with a bound
/// `distance` or a box, which ask the chunk index. Other variables are players
/// or the executor.
///
/// ```
/// use seam_mc::selector::scans_world;
/// assert!(scans_world("@e[type=zombie,tag=a.B]"));
/// assert!(scans_world("@e"));
/// assert!(scans_world("@n[tag=a.B]"));
/// assert!(scans_world("@e[distance=5..]"));
/// assert!(!scans_world("@e[type=player,scores={o=1..}]"));
/// assert!(!scans_world("@e[tag=a.B,limit=1]"));
/// assert!(scans_world("@e[tag=a.B,limit=1,sort=nearest]"));
/// assert!(!scans_world("@e[distance=..6]"));
/// assert!(!scans_world("@e[x=0,y=0,z=0,dx=5,dy=5,dz=5]"));
/// assert!(!scans_world("@a"));
/// assert!(!scans_world("@s[tag=a.B]"));
/// ```
pub fn scans_world(selector: &str) -> bool {
    let Some(rest) = selector.strip_prefix('@') else {
        return false;
    };
    let variable = rest.chars().next();
    if !matches!(variable, Some('e' | 'n')) {
        return false;
    }
    let Some(open) = rest.find('[') else {
        return true;
    };
    let inside = rest[open + 1..].trim_end_matches(']');
    let args = split_top_level(inside);
    let sorted = args.iter().any(|arg| {
        arg.split_once('=')
            .is_some_and(|(key, value)| key.trim() == "sort" && value.trim() != "arbitrary")
    });
    for arg in args {
        let Some((key, value)) = arg.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        match key {
            "type" if value == "player" || value == "minecraft:player" => return false,
            "limit" if value == "1" && variable == Some('e') && !sorted => return false,
            "dx" | "dy" | "dz" => return false,
            "distance" => {
                let upper = value.split_once("..").map_or(value, |(_, upper)| upper);
                if !upper.is_empty() {
                    return false;
                }
            }
            _ => {}
        }
    }
    true
}

/// A selector that matches some entity exactly when `selector` does, for a
/// test of existence: `@e` with `limit=1` and no `sort`, so that the game
/// stops at the first match instead of walking every loaded entity
/// ([`scans_world`]). Neither the number of matches nor their order changes
/// whether there is one. Other variables are returned as they are: `@s`,
/// `@p`, `@n` and `@r` pick one, and `@a` walks the player list.
///
/// ```
/// use seam_mc::selector::for_existence;
/// assert_eq!(for_existence("@e[tag=a.B]"), "@e[tag=a.B,limit=1]");
/// assert_eq!(for_existence("@e"), "@e[limit=1]");
/// assert_eq!(for_existence("@e[tag=a.B,sort=nearest,limit=3]"), "@e[tag=a.B,limit=1]");
/// assert_eq!(for_existence("@e[name=\"limit=5\",tag=a]"), "@e[name=\"limit=5\",tag=a,limit=1]");
/// assert_eq!(for_existence("@a[tag=a.B]"), "@a[tag=a.B]");
/// assert_eq!(for_existence("@n[tag=a.B]"), "@n[tag=a.B]");
/// ```
pub fn for_existence(selector: &str) -> String {
    let args = match selector.strip_prefix("@e") {
        Some("") => Vec::new(),
        Some(rest) => match rest.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
            Some(inside) => split_top_level(inside),
            None => return selector.to_owned(),
        },
        None => return selector.to_owned(),
    };
    let picks = |arg: &&str| {
        arg.split_once('=')
            .is_some_and(|(key, _)| matches!(key.trim(), "limit" | "sort"))
    };
    let mut kept: Vec<&str> = args
        .into_iter()
        .filter(|arg| !arg.trim().is_empty() && !picks(arg))
        .collect();
    kept.push("limit=1");
    format!("@e[{}]", kept.join(","))
}

/// Whether a selector tests its entities' NBT with an `nbt=` argument
/// (spec 3.4, #96): the game serializes each candidate to compare it.
///
/// ```
/// use seam_mc::selector::has_nbt;
/// assert!(has_nbt("@a[nbt={SelectedItem:{}}]"));
/// assert!(has_nbt("@e[type=zombie, nbt = !{NoAI:1b}]"));
/// assert!(!has_nbt("@e[tag=x,name=\"nbt=\"]"));
/// assert!(!has_nbt("@a[name='a,nbt=1']"));
/// assert!(has_nbt("@a[name='{',nbt={a:1b}]"));
/// assert!(!seam_mc::selector::scans_world("@e[name=\\'x\\',limit=1]"));
/// assert!(!seam_mc::selector::scans_world("@e[name=\\\"Bo'b\\\",limit=1]"));
/// assert!(!seam_mc::selector::scans_world("@e[name=\\\"a\\\\\\\"b\\\",limit=1]"));
/// assert!(has_nbt("@a[name=\\\"a\\\\\\\\\\\",nbt={OnGround:1b}]"));
/// assert!(!has_nbt("@a"));
/// ```
pub fn has_nbt(selector: &str) -> bool {
    selector_args(selector).is_some_and(|args| {
        args.iter().any(|arg| {
            arg.split_once('=')
                .is_some_and(|(key, _)| key.trim() == "nbt")
        })
    })
}

/// Whether a selector names players only (`Some(true)`: `@a`, `@p`, `@r`,
/// or `type=player`), no player (`Some(false)`: another `type`), or may
/// name either (`None`: `@e` or `@n` with no `type`, a negated `type`, or
/// `@s`, which is whoever the executor is).
///
/// ```
/// use seam_mc::selector::selects_players;
/// assert_eq!(selects_players("@a[nbt={}]"), Some(true));
/// assert_eq!(selects_players("@e[type=minecraft:player]"), Some(true));
/// assert_eq!(selects_players("@e[type=zombie,nbt={}]"), Some(false));
/// assert_eq!(selects_players("@n[type=!zombie]"), None);
/// assert_eq!(selects_players("@e"), None);
/// assert_eq!(selects_players("@s"), None);
/// ```
pub fn selects_players(selector: &str) -> Option<bool> {
    let variable = selector.strip_prefix('@')?.chars().next()?;
    match variable {
        'a' | 'p' | 'r' => return Some(true),
        'e' | 'n' => {}
        _ => return None,
    }
    for arg in selector_args(selector).unwrap_or_default() {
        let Some((key, value)) = arg.split_once('=') else {
            continue;
        };
        if key.trim() != "type" {
            continue;
        }
        let value = value.trim();
        if value.starts_with('!') || value.starts_with('#') {
            return None;
        }
        return Some(value == "player" || value == "minecraft:player");
    }
    None
}

/// The arguments of a selector between its brackets, split at the commas
/// outside quotes and nesting; `None` when it has no brackets.
fn selector_args(selector: &str) -> Option<Vec<&str>> {
    let rest = selector.strip_prefix('@')?;
    let open = rest.find('[')?;
    let inside = rest[open + 1..]
        .strip_suffix(']')
        .unwrap_or(&rest[open + 1..]);
    Some(split_top_level(inside))
}

/// The selectors in a command's text, `@e[...]` with its brackets, those in
/// quotes included: a macro or a text component may hold one.
pub fn selectors_in(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let bytes = text.as_bytes();
    let mut index = 0;
    while index + 1 < bytes.len() {
        if bytes[index] == b'@' && bytes[index + 1].is_ascii_lowercase() {
            let start = index;
            index += 2;
            if bytes.get(index) == Some(&b'[') {
                let mut depth = 0;
                // A bracket inside a quoted option value is text.
                let mut quote: Option<u8> = None;
                while index < bytes.len() {
                    match (bytes[index], quote) {
                        (b'\\', Some(_)) => index += 1,
                        (q @ (b'"' | b'\''), Some(open)) if q == open => quote = None,
                        (_, Some(_)) => {}
                        (q @ (b'"' | b'\''), None) => quote = Some(q),
                        (b'[' | b'{', None) => depth += 1,
                        (b']' | b'}', None) => depth -= 1,
                        _ => {}
                    }
                    index += 1;
                    if depth == 0 {
                        break;
                    }
                }
            }
            out.push(&text[start..index]);
        } else {
            index += 1;
        }
    }
    out
}

/// One entry of a selector's `scores={...}`: `objective=low..high`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScoreTest {
    pub objective: String,
    pub low: Option<i64>,
    pub high: Option<i64>,
}

/// A selector taken apart: its variable, its arguments other than
/// `scores`, and its score tests.
struct Parts<'a> {
    variable: &'a str,
    args: Vec<&'a str>,
    scores: Vec<ScoreTest>,
}

/// `None` for text that is not a selector, or holds a `scores` this does
/// not read (two of them, or a range that is not an int range).
fn parts(selector: &str) -> Option<Parts<'_>> {
    if !selector.starts_with('@') {
        return None;
    }
    let (variable, inside) = match selector.find('[') {
        Some(open) => (&selector[..open], selector[open + 1..].strip_suffix(']')?),
        None => (selector, ""),
    };
    let mut args = Vec::new();
    let mut scores = None;
    for arg in split_top_level(inside) {
        let arg = arg.trim();
        if arg.is_empty() {
            continue;
        }
        match arg.split_once('=') {
            Some((key, value)) if key.trim() == "scores" => {
                if scores.is_some() {
                    return None;
                }
                scores = Some(score_tests(value)?);
            }
            _ => args.push(arg),
        }
    }
    Some(Parts {
        variable,
        args,
        scores: scores.unwrap_or_default(),
    })
}

/// The tests of a `scores` value, `{hp=1..,mp=..3}`, read as vanilla reads
/// it: blanks between the parts, a comma after an entry optional, and an
/// objective written twice keeping its last range (the value is read into a
/// `HashMap`). `None` for text that is not one.
///
/// ```
/// use seam_mc::selector::score_tests;
/// let tests = score_tests("{f=5.., g=1, f=..10}").unwrap();
/// assert_eq!(tests.len(), 2);
/// assert_eq!((tests[1].objective.as_str(), tests[1].low, tests[1].high), ("f", None, Some(10)));
/// assert_eq!(score_tests("{ a.b = 1.. c=2 }").unwrap().len(), 2);
/// assert!(score_tests("{f=1.5}").is_none());
/// assert!(score_tests("{,}").is_none());
/// ```
pub fn score_tests(value: &str) -> Option<Vec<ScoreTest>> {
    let mut rest = value.trim().strip_prefix('{')?.strip_suffix('}')?;
    let mut tests: Vec<ScoreTest> = Vec::new();
    // `StringReader.readUnquotedString`, then the characters
    // `MinMaxBounds$Ints` reads.
    let unquoted = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+');
    let number = |c: char| c.is_ascii_digit() || matches!(c, '-' | '.');
    loop {
        rest = rest.trim_start();
        if rest.is_empty() {
            return Some(tests);
        }
        let (objective, after) = rest.split_at(rest.find(|c| !unquoted(c)).unwrap_or(rest.len()));
        let after = after.trim_start().strip_prefix('=')?.trim_start();
        let (range, after) = after.split_at(after.find(|c| !number(c)).unwrap_or(after.len()));
        let (low, high) = crate::range::parse_int_range(range)?;
        if objective.is_empty() {
            return None;
        }
        tests.retain(|t| t.objective != objective);
        tests.push(ScoreTest {
            objective: objective.to_owned(),
            low,
            high,
        });
        let after = after.trim_start();
        rest = after.strip_prefix(',').unwrap_or(after);
    }
}

/// Intersect `test` into `tests`; false when no score passes them, `test`
/// alone included.
fn intersect(tests: &mut Vec<ScoreTest>, test: &ScoreTest) -> bool {
    let Some(known) = tests.iter_mut().find(|t| t.objective == test.objective) else {
        tests.push(test.clone());
        return has_value(test);
    };
    known.low = known.low.max(test.low);
    known.high = match (known.high, test.high) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    has_value(known)
}

/// Whether some score passes `test`: a score is 32 bits, and vanilla
/// refuses to read an end beyond them, or a low end above the high end.
fn has_value(test: &ScoreTest) -> bool {
    let low = test.low.unwrap_or(i64::from(i32::MIN));
    let high = test.high.unwrap_or(i64::from(i32::MAX));
    low <= high && low <= i64::from(i32::MAX) && high >= i64::from(i32::MIN)
}

/// `scores={...}` of `tests`, each objective once: vanilla keeps only the
/// last test of an objective written twice. `None` when the tests of an
/// objective leave no score.
pub fn scores_arg(tests: &[ScoreTest]) -> Option<String> {
    let mut merged = Vec::new();
    for test in tests {
        if !intersect(&mut merged, test) {
            return None;
        }
    }
    let entries: Vec<String> = merged
        .iter()
        .map(|t| {
            // An end beyond the 32 bits, which vanilla cannot read, passes
            // the scores the 32-bit end does.
            let low = t.low.map(|low| low.max(i64::from(i32::MIN)));
            let high = t.high.map(|high| high.min(i64::from(i32::MAX)));
            format!("{}={}", t.objective, crate::range::int_range(low, high))
        })
        .collect();
    Some(format!("scores={{{}}}", entries.join(",")))
}

/// `selector` narrowed by more tests of the entity: each score test
/// intersects the selector's test of the same objective, each tag is
/// added. `None` when the narrowed selector would not pick exactly the
/// entities of `selector` that pass the tests: a variable other than `@e`
/// and `@a`, a `limit` or `sort` (which pick among the matches), tests that
/// no score passes, or a `scores` this does not read.
pub fn narrow(selector: &str, scores: &[ScoreTest], tags: &[String]) -> Option<String> {
    let mut parts = parts(selector)?;
    if !matches!(parts.variable, "@e" | "@a") {
        return None;
    }
    let picks = |arg: &&str| {
        arg.split_once('=')
            .is_some_and(|(key, _)| matches!(key.trim(), "limit" | "sort"))
    };
    if parts.args.iter().any(picks) {
        return None;
    }
    for test in scores {
        if !intersect(&mut parts.scores, test) {
            return None;
        }
    }
    let mut args: Vec<String> = parts.args.iter().map(|arg| (*arg).to_owned()).collect();
    for tag in tags {
        let arg = format!("tag={tag}");
        if !args.contains(&arg) {
            args.push(arg);
        }
    }
    if !parts.scores.is_empty() {
        args.push(scores_arg(&parts.scores)?);
    }
    Some(format!("{}[{}]", parts.variable, args.join(",")))
}

/// Whether `narrow` picks a subset of what `base` picks, because it is
/// `base` with more tests of the entity: every argument of `base`, more
/// `tag` arguments, and score tests that lie inside `base`'s. Then a bound
/// on the number of `base`'s entities bounds `narrow`'s (`|q[c]| <= |q|`).
///
/// ```
/// use seam_mc::selector::narrows;
/// assert!(narrows("@e[type=zombie,tag=t.G,tag=!s,scores={hp=1..}]", "@e[type=zombie,tag=t.G]"));
/// assert!(narrows("@e[tag=t.G,scores={hp=1..5}]", "@e[tag=t.G,scores={hp=..10}]"));
/// assert!(!narrows("@e[tag=t.G,scores={hp=1..}]", "@e[tag=t.G,scores={hp=..10}]"));
/// assert!(!narrows("@e[tag=t.G,distance=..4]", "@e[tag=t.G]"));
/// assert!(!narrows("@e[tag=t.G]", "@e[tag=t.G,distance=..4]"));
/// assert!(!narrows("@a[tag=t.G]", "@e[tag=t.G]"));
/// ```
pub fn narrows(narrow: &str, base: &str) -> bool {
    if narrow == base {
        return true;
    }
    let (Some(narrow), Some(base)) = (parts(narrow), parts(base)) else {
        return false;
    };
    if narrow.variable != base.variable || !base.args.iter().all(|arg| narrow.args.contains(arg)) {
        return false;
    }
    let extra_is_tag = |arg: &&str| {
        base.args.contains(arg)
            || arg
                .split_once('=')
                .is_some_and(|(key, _)| key.trim() == "tag")
    };
    if !narrow.args.iter().all(extra_is_tag) {
        return false;
    }
    base.scores.iter().all(|wide| {
        narrow.scores.iter().any(|test| {
            test.objective == wide.objective
                && wide
                    .low
                    .is_none_or(|low| test.low.is_some_and(|l| l >= low))
                && wide
                    .high
                    .is_none_or(|high| test.high.is_some_and(|h| h <= high))
        })
    })
}

/// The comma-separated arguments of a selector, commas inside `{}` and
/// `[]` and quotes not counted.
fn split_top_level(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    // The quote the current string opened with, and whether it was escaped:
    // a selector's strings take either quote, as `StringReader.readString`
    // reads them, and a selector held in the text of an SNBT or JSON string
    // is still escaped, `name=\"Bo'b\"`.
    let mut quote: Option<(u8, bool)> = None;
    let mut start = 0;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let quoted = quote.is_some();
        match bytes[i] {
            // A run of backslashes: one before a quote is the escaping of
            // the text that holds the selector, three are a quote escaped
            // inside the selector's own escaped string.
            b'\\' => {
                let run = bytes[i..].iter().take_while(|b| **b == b'\\').count();
                let after = bytes.get(i + run).copied();
                match quote {
                    Some((_, false)) => i += 1,
                    // Decoded one level, `run` backslashes and a quote are
                    // `run / 2` backslashes and the quote, which delimits
                    // the selector's string when they are even in number.
                    Some((q, true)) if run % 4 == 1 && after == Some(q) => {
                        quote = None;
                        i += run;
                    }
                    None if run % 4 == 1 && matches!(after, Some(b'"' | b'\'')) => {
                        quote = after.map(|q| (q, true));
                        i += run;
                    }
                    // Skip the run, and the character an odd run escapes.
                    _ => i += run - 1 + run % 2,
                }
            }
            b'"' | b'\'' if quote == Some((bytes[i], false)) => quote = None,
            b'"' | b'\'' if !quoted => quote = Some((bytes[i], false)),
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

    fn test(objective: &str, low: Option<i64>, high: Option<i64>) -> ScoreTest {
        ScoreTest {
            objective: objective.to_owned(),
            low,
            high,
        }
    }

    #[test]
    fn a_narrowed_selector_intersects_its_scores_and_adds_tags() {
        let hp = [test("hp", Some(1), None)];
        assert_eq!(
            narrow("@e[type=zombie,tag=t.G]", &hp, &["!stunned".to_owned()]).as_deref(),
            Some("@e[type=zombie,tag=t.G,tag=!stunned,scores={hp=1..}]")
        );
        assert_eq!(
            narrow("@e[tag=t.G,scores={hp=..100,mp=3}]", &hp, &[]).as_deref(),
            Some("@e[tag=t.G,scores={hp=1..100,mp=3}]")
        );
        assert_eq!(
            narrow("@a", &hp, &[]).as_deref(),
            Some("@a[scores={hp=1..}]")
        );
        assert_eq!(
            narrow("@e[tag=t.G]", &[], &["t.G".to_owned()]).as_deref(),
            Some("@e[tag=t.G]")
        );
        // Picking among the matches, or a selector of one, is not narrowing.
        assert_eq!(narrow("@e[tag=t.G,limit=3,sort=nearest]", &hp, &[]), None);
        assert_eq!(narrow("@p", &hp, &[]), None);
        assert_eq!(narrow("@e[scores={hp=..0}]", &hp, &[]), None);
        assert!(narrows(
            "@e[tag=t.G,scores={hp=1..100,mp=3}]",
            "@e[tag=t.G,scores={hp=..100}]"
        ));
    }

    #[test]
    fn a_repeated_objective_reads_as_vanilla_reads_it() {
        // Vanilla keeps `..10` of `f=5..,f=..10`.
        assert_eq!(
            narrow(
                "@e[tag=t.G,scores={f=5..,f=..10}]",
                &[test("f", Some(0), None)],
                &[]
            )
            .as_deref(),
            Some("@e[tag=t.G,scores={f=0..10}]")
        );
        assert!(!narrows(
            "@e[tag=t.G,scores={f=1..3,f=..100}]",
            "@e[tag=t.G,scores={f=1..}]"
        ));
        assert!(narrows(
            "@e[tag=t.G,scores={f=..100,f=1..3}]",
            "@e[tag=t.G,scores={f=1..}]"
        ));
    }

    #[test]
    fn an_objective_is_written_once() {
        assert_eq!(
            scores_arg(&[
                test("hp", Some(5), None),
                test("mp", None, Some(2)),
                test("hp", None, Some(9))
            ])
            .as_deref(),
            Some("scores={hp=5..9,mp=..2}")
        );
        assert_eq!(
            scores_arg(&[test("hp", Some(6), None), test("hp", None, Some(2))]),
            None
        );
        assert_eq!(scores_arg(&[test("hp", Some(6), Some(5))]), None);
        // `hp > 2147483647`: no score is above the 32 bits.
        assert_eq!(scores_arg(&[test("hp", Some(2_147_483_648), None)]), None);
        assert_eq!(scores_arg(&[test("hp", None, Some(-2_147_483_649))]), None);
        assert_eq!(
            scores_arg(&[test("hp", Some(2_147_483_647), None)]).as_deref(),
            Some("scores={hp=2147483647..}")
        );
        // A `scores` written out may reach beyond them; vanilla could not
        // read that end.
        assert_eq!(
            scores_arg(&[test("hp", Some(-2_147_483_649), Some(2_147_483_648))]).as_deref(),
            Some("scores={hp=-2147483648..2147483647}")
        );
    }
}
