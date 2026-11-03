//! `when` guards (spec 3.5, internals 3.4): the first line of a guarded
//! function, the test at a call site, and a fork's tests of the executor
//! moved into its selector.

use super::*;
use seam_check::GuardTest;
use seam_mc::selector::ScoreTest;
use seam_mir::mir::Cond;

/// The guard as tests of `@s`, one `if`/`unless` per test, for a call site.
pub(super) fn guard_conds(tests: &[GuardTest]) -> Vec<Modifier> {
    tests
        .iter()
        .map(|test| match test {
            GuardTest::Score { field, low, high } => Modifier::If(Cond::ScoreMatches {
                holder: "@s".to_owned(),
                objective: field.clone(),
                range: seam_mc::range::int_range(low.map(i64::from), high.map(i64::from)),
            }),
            GuardTest::Tag { field, set: true } => {
                Modifier::If(Cond::Entity(format!("@s[tag={field}]")))
            }
            GuardTest::Tag { field, set: false } => {
                Modifier::Unless(Cond::Entity(format!("@s[tag={field}]")))
            }
        })
        .collect()
}

/// `execute unless <guard> run return 0`: the first line of a guarded
/// function, before its entry checks, for a caller outside the program.
/// Several tests share one `@s[...]`, which fails when any of them does.
pub(super) fn guard_return(tests: &[GuardTest]) -> Command {
    let cond = match guard_conds(tests).as_slice() {
        [Modifier::If(cond)] => Modifier::Unless(cond.clone()),
        [Modifier::Unless(cond)] => Modifier::If(cond.clone()),
        _ => {
            let mut args = Vec::new();
            let mut scores = Vec::new();
            for test in tests {
                match test {
                    GuardTest::Score { field, low, high } => scores.push(ScoreTest {
                        objective: field.clone(),
                        low: low.map(i64::from),
                        high: high.map(i64::from),
                    }),
                    GuardTest::Tag { field, set } => {
                        args.push(format!("tag={}{field}", if *set { "" } else { "!" }));
                    }
                }
            }
            if !scores.is_empty() {
                // The checker merged the tests of each field, so they meet.
                args.extend(seam_mc::selector::scores_arg(&scores));
            }
            Modifier::Unless(Cond::Entity(format!("@s[{}]", args.join(","))))
        }
    };
    Command::new(Body::Return(0)).with(cond)
}

/// A fork whose body is one command tests every selected entity against
/// that command's leading conditions before it runs any (vanilla applies
/// each subcommand to all contexts in turn), as its selector would: so the
/// tests of `@s` that a selector can write move into it, where an entity
/// that fails them costs nothing (`execute as @e[...,scores={hp=1..}]`,
/// `facts-opt-1.txt`). The scan stops at a condition that may have an
/// effect (`if function`, a raw test), which must keep seeing the entities
/// it saw. `modifiers` is returned as it was when the fork is not `as` a
/// selector (with `at @s`), or the selector picks among its matches.
pub(super) fn narrow_fork(mut modifiers: Vec<Modifier>, command: &mut Command) -> Vec<Modifier> {
    let selector = match modifiers.as_slice() {
        [Modifier::As(selector)] => selector.clone(),
        [Modifier::As(selector), Modifier::At(at)] if at == "@s" => selector.clone(),
        _ => return modifiers,
    };
    let mut scores = Vec::new();
    let mut tags = Vec::new();
    let mut moved = Vec::new();
    for (index, modifier) in command.modifiers.iter().enumerate() {
        let (cond, negated) = match modifier {
            Modifier::If(cond) => (cond, false),
            Modifier::Unless(cond) => (cond, true),
            _ => break,
        };
        match (cond, negated) {
            (
                Cond::ScoreMatches {
                    holder,
                    objective,
                    range,
                },
                false,
            ) if holder == "@s" => {
                let Some((low, high)) = seam_mc::range::parse_int_range(range) else {
                    continue;
                };
                scores.push(ScoreTest {
                    objective: objective.clone(),
                    low,
                    high,
                });
                moved.push(index);
            }
            (Cond::Entity(text), negated) => {
                if let Some(tag) = own_tag(text) {
                    tags.push(match (negated, tag.strip_prefix('!')) {
                        (false, _) => tag.to_owned(),
                        (true, Some(set)) => set.to_owned(),
                        (true, None) => format!("!{tag}"),
                    });
                    moved.push(index);
                }
            }
            (Cond::ScoreMatches { .. } | Cond::ScoreCmp { .. } | Cond::Predicate(_), _) => {}
            (Cond::Call(_) | Cond::Function(_) | Cond::Raw(_), _) => break,
        }
    }
    if moved.is_empty() {
        return modifiers;
    }
    let Some(narrowed) = seam_mc::selector::narrow(&selector, &scores, &tags) else {
        return modifiers;
    };
    modifiers[0] = Modifier::As(narrowed);
    for index in moved.into_iter().rev() {
        command.modifiers.remove(index);
    }
    modifiers
}

/// `X` of `@s[tag=X]`, the one test of the executor's tags a condition
/// writes; `X` may be `!Y`.
fn own_tag(text: &str) -> Option<&str> {
    let tag = text.strip_prefix("@s[tag=")?.strip_suffix(']')?;
    let name = tag.strip_prefix('!').unwrap_or(tag);
    (!name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '+')))
    .then_some(tag)
}
