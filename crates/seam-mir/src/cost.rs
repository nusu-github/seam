//! Chain cost (`docs/language/contracts.md`): the operations the game
//! counts against `max_command_sequence_length` for one call of a function,
//! worst case, symbolic in the cardinalities of the selectors that fork it.
//!
//! Measured on a 26.3 server (`tools/scenarios/chain-limit.txt`): every
//! `execute` modifier of a command line counts one, once per line however
//! many contexts it is evaluated in, and a failing `if` still counts; the
//! command after `run` counts one per context it runs in; a `function` call
//! counts one plus the callee's operations; `return run <command>` counts
//! as the command alone. The weighted time estimate is a separate metric.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::mir::{Body, Command, Cond, FnId, Modifier, Program};

/// `constant + Σ coefficient · |selector| · |selector| … [+ ?]`
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    pub constant: u64,
    /// Keyed by the sorted product of selector cardinalities.
    pub terms: BTreeMap<Vec<String>, u64>,
    /// The number of commands counted whose own cost is not known: a
    /// `function` of another pack, or a vanilla `execute` whose forks are
    /// not followed (design 3.11). The display appends `+ ?` when it is
    /// not zero, and a `cost` clause over such a function is an error.
    pub unknown: u32,
    /// The functions of other packs whose `extern fn` bound is part of the
    /// constant: asserted by their authors, not counted (spec 3.9, D47).
    /// The display appends `(declared: a, b)` when it is not empty.
    pub declared: BTreeSet<String>,
}

impl Cost {
    pub fn constant(n: u64) -> Self {
        Cost {
            constant: n,
            ..Cost::default()
        }
    }

    pub fn is_constant(&self) -> bool {
        self.terms.is_empty()
    }

    pub fn add(&mut self, other: &Cost) {
        self.constant += other.constant;
        for (key, value) in &other.terms {
            *self.terms.entry(key.clone()).or_insert(0) += value;
        }
        self.unknown += other.unknown;
        self.declared.extend(other.declared.iter().cloned());
    }

    /// The product of two costs: every term of one against every term of
    /// the other. An unknown part stays unknown however often it runs.
    pub fn mul(&self, other: &Cost) -> Cost {
        let mut out = Cost {
            unknown: self.unknown + other.unknown,
            declared: self.declared.union(&other.declared).cloned().collect(),
            ..Cost::default()
        };
        let terms = |cost: &Cost| {
            let mut all: Vec<(Vec<String>, u64)> = vec![(Vec::new(), cost.constant)];
            all.extend(cost.terms.iter().map(|(k, v)| (k.clone(), *v)));
            all
        };
        for (left_key, left) in terms(self) {
            for (right_key, right) in terms(other) {
                let product = left * right;
                if product == 0 {
                    continue;
                }
                let mut key = left_key.clone();
                key.extend(right_key.iter().cloned());
                key.sort();
                if key.is_empty() {
                    out.constant += product;
                } else {
                    *out.terms.entry(key).or_insert(0) += product;
                }
            }
        }
        out
    }

    /// The cost of running this once per entity matched by `selector`. A
    /// selector that matches at most one entity (`@s`, `@p`, `limit=1`)
    /// forks nothing, so the cost is unchanged; a key that is no selector
    /// (`on passengers`) is a variable.
    pub fn times(&self, selector: &str) -> Cost {
        if selector.starts_with('@') && seam_mc::selector::at_most_one(selector) {
            return self.clone();
        }
        let mut out = Cost {
            unknown: self.unknown,
            declared: self.declared.clone(),
            ..Cost::default()
        };
        if self.constant > 0 {
            out.terms.insert(vec![selector.to_owned()], self.constant);
        }
        for (key, value) in &self.terms {
            let mut key = key.clone();
            key.push(selector.to_owned());
            key.sort();
            *out.terms.entry(key).or_insert(0) += value;
        }
        out
    }
}

/// The bound of `selector` among `bounds`: its own, or else the smallest
/// bound of a selector it narrows (`|q[c]| <= |q|`), as a fork over `q` is
/// narrowed when the tests of its body move into its selector (spec 3.5).
pub fn bound_of<'a>(
    bounds: impl IntoIterator<Item = (&'a String, &'a u64)>,
    selector: &str,
) -> Option<u64> {
    let mut narrowest: Option<u64> = None;
    for (base, bound) in bounds {
        if base == selector {
            return Some(*bound);
        }
        if seam_mc::selector::narrows(selector, base) {
            narrowest = Some(narrowest.map_or(*bound, |known| known.min(*bound)));
        }
    }
    narrowest
}

impl Cost {
    /// The cost with the selectors of `bounds` replaced by their bounds
    /// ([`bound_of`]).
    pub fn substitute(&self, bounds: &BTreeMap<String, u64>) -> Cost {
        let mut out = Cost {
            constant: self.constant,
            unknown: self.unknown,
            declared: self.declared.clone(),
            ..Cost::default()
        };
        for (key, value) in &self.terms {
            let mut coefficient = *value;
            let mut rest = Vec::new();
            for selector in key {
                match bound_of(bounds, selector) {
                    Some(bound) => coefficient = coefficient.saturating_mul(bound),
                    None => rest.push(selector.clone()),
                }
            }
            if rest.is_empty() {
                out.constant = out.constant.saturating_add(coefficient);
            } else {
                *out.terms.entry(rest).or_insert(0) += coefficient;
            }
        }
        out
    }
}

impl Cost {
    /// The formula alone, without the `(declared: ...)` marker.
    pub fn formula(&self) -> String {
        let mut parts = Vec::new();
        if self.constant > 0 || self.terms.is_empty() {
            parts.push(self.constant.to_string());
        }
        for (key, value) in &self.terms {
            let vars = key
                .iter()
                .map(|s| format!("|{s}|"))
                .collect::<Vec<_>>()
                .join("*");
            parts.push(if *value == 1 {
                vars
            } else {
                format!("{value}*{vars}")
            });
        }
        if self.unknown > 0 {
            parts.push("?".to_owned());
        }
        parts.join(" + ")
    }
}

/// ` (declared: a, b)`, or nothing for no id: what follows a formula that
/// counts the asserted bounds of these `extern fn`s (D47).
pub fn declared_marker<'a>(ids: impl IntoIterator<Item = &'a String>) -> String {
    let ids: BTreeSet<&str> = ids.into_iter().map(String::as_str).collect();
    if ids.is_empty() {
        String::new()
    } else {
        format!(
            " (declared: {})",
            ids.into_iter().collect::<Vec<_>>().join(", ")
        )
    }
}

impl fmt::Display for Cost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.formula(), declared_marker(&self.declared))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CostError {
    /// The function calls itself, directly or not. Unbounded until loop
    /// bounds (`@assume`) exist.
    Recursive(FnId),
}

impl fmt::Display for CostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CostError::Recursive(id) => write!(f, "recursion through function #{}", id.0),
        }
    }
}

/// Worst-case chain cost of one call of a function: the call itself,
/// its commands, and everything they call.
pub fn chain_cost(program: &Program, id: FnId) -> Result<Cost, CostError> {
    let mut total = Cost::constant(1);
    total.add(&function_cost(program, id, &mut Vec::new())?);
    Ok(total)
}

/// The chain of some of a function's commands, without the call.
pub fn commands_cost(program: &Program, commands: &[Command]) -> Result<Cost, CostError> {
    let mut total = Cost::default();
    let mut stack = Vec::new();
    for command in commands {
        total.add(&command_cost(program, command, &mut stack)?);
    }
    Ok(total)
}

/// How many times one call of a function walks the world's entities, worst
/// case, symbolic like the chain: the scans a chain does not show, because
/// their time grows with what is loaded and their chain does not.
pub fn world_scans(program: &Program, id: FnId) -> Result<Cost, CostError> {
    function_scans(program, id, &mut Vec::new())
}

/// `world_scans` for some of a function's commands.
pub fn commands_scans(program: &Program, commands: &[Command]) -> Result<Cost, CostError> {
    let mut total = Cost::default();
    let mut stack = Vec::new();
    for command in commands {
        total.add(&command_scans(program, command, &mut stack)?);
    }
    Ok(total)
}

fn function_scans(program: &Program, id: FnId, stack: &mut Vec<FnId>) -> Result<Cost, CostError> {
    if stack.contains(&id) {
        return Err(CostError::Recursive(id));
    }
    stack.push(id);
    let mut total = Cost::default();
    for command in &program.function(id).commands {
        total.add(&command_scans(program, command, stack)?);
    }
    stack.pop();
    Ok(total)
}

fn text_scans(text: &str) -> u64 {
    seam_mc::selector::selectors_in(text)
        .into_iter()
        .filter(|selector| seam_mc::selector::scans_world(selector))
        .count() as u64
}

/// A modifier's selectors, each once per context the modifiers before it
/// produce; the body's once per context they all produce.
fn command_scans(
    program: &Program,
    command: &Command,
    stack: &mut Vec<FnId>,
) -> Result<Cost, CostError> {
    let mut total = Cost {
        unknown: u32::from(command.opaque),
        ..Cost::default()
    };
    let mut contexts = Cost::constant(1);
    for modifier in &command.modifiers {
        let here = match modifier {
            Modifier::As(selector) | Modifier::At(selector) => text_scans(selector),
            Modifier::If(cond) | Modifier::Unless(cond) => match cond {
                Cond::Entity(selector) => text_scans(selector),
                Cond::Raw(text) => text_scans(text),
                Cond::Call(id) => {
                    total.add(&contexts.mul(&function_scans(program, *id, stack)?));
                    0
                }
                _ => 0,
            },
            Modifier::Vanilla { text, .. } => text_scans(text),
            _ => 0,
        };
        total.add(&contexts.mul(&Cost::constant(here)));
        if let Some(selector) = modifier.fork() {
            contexts = contexts.times(selector);
        }
    }
    let body = match &command.body {
        Body::Call(id) | Body::CallWith(id, _) | Body::CallArgs(id, _) => {
            function_scans(program, *id, stack)?
        }
        // An `extern fn` asserts a chain, not the scans of what it runs.
        Body::Foreign { .. } => Cost {
            unknown: 1,
            ..Cost::default()
        },
        Body::ReturnRun(inner) | Body::Execute(inner) => command_scans(program, inner, stack)?,
        Body::Raw(text) => Cost::constant(text_scans(text)),
        Body::None | Body::Return(_) | Body::ReturnFail | Body::ScoreSet { .. } => Cost::default(),
    };
    total.add(&contexts.mul(&body));
    Ok(total)
}

fn function_cost(program: &Program, id: FnId, stack: &mut Vec<FnId>) -> Result<Cost, CostError> {
    if stack.contains(&id) {
        return Err(CostError::Recursive(id));
    }
    stack.push(id);
    let mut total = Cost::default();
    for command in &program.function(id).commands {
        total.add(&command_cost(program, command, stack)?);
    }
    stack.pop();
    Ok(total)
}

/// One per modifier, whether or not its condition holds, plus the body
/// once per context the forks produce: one for a command, one plus the
/// callee for a call, nothing for a chain with no `run` part and nothing
/// for a `return` (measured: `tools/scenarios/facts-parse.txt`). An
/// `if function` of this program is a call per context the modifiers
/// before it produce, one plus the callee's lines, and counts nothing per
/// line. An opaque command counts as one and marks the total unknown.
fn command_cost(
    program: &Program,
    command: &Command,
    stack: &mut Vec<FnId>,
) -> Result<Cost, CostError> {
    let mut total = Cost {
        unknown: u32::from(command.opaque),
        ..Cost::default()
    };
    let mut contexts = Cost::constant(1);
    for modifier in &command.modifiers {
        if let Some(selector) = modifier.fork() {
            contexts = contexts.times(selector);
        }
        match modifier {
            Modifier::If(Cond::Call(id)) | Modifier::Unless(Cond::Call(id)) => {
                let mut call = Cost::constant(1);
                call.add(&function_cost(program, *id, stack)?);
                total.add(&contexts.mul(&call));
            }
            _ => total.constant += 1,
        }
    }
    let body = match &command.body {
        Body::Call(id) | Body::CallWith(id, _) | Body::CallArgs(id, _) => {
            let mut body = Cost::constant(1);
            body.add(&function_cost(program, *id, stack)?);
            body
        }
        Body::Foreign {
            id,
            declared: Some(bound),
        } => Cost {
            constant: 1 + u64::from(*bound),
            declared: BTreeSet::from([id.clone()]),
            ..Cost::default()
        },
        Body::Foreign { declared: None, .. } => Cost {
            constant: 1,
            unknown: 1,
            ..Cost::default()
        },
        Body::ReturnRun(inner) | Body::Execute(inner) => command_cost(program, inner, stack)?,
        Body::None | Body::Return(_) | Body::ReturnFail => Cost::default(),
        Body::Raw(_) | Body::ScoreSet { .. } => Cost::constant(1),
    };
    total.add(&contexts.mul(&body));
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::examples;
    use crate::mir::Function;
    use seam_base::ctx::{Classes, Row};

    #[test]
    fn boss_example_matches_the_design_document() {
        let program = examples::boss();
        let by_path = |path: &str| {
            let id = FnId(
                program
                    .functions
                    .iter()
                    .position(|f| f.path == path)
                    .unwrap(),
            );
            chain_cost(&program, id).unwrap().to_string()
        };
        // The call, then `store` + `compute` and `if` + `tag`.
        assert_eq!(by_path("boss/hit"), "5");
        // The call, the `set`, the `as`, and per boss the call of `hit`.
        assert_eq!(
            by_path("pulse"),
            "3 + 5*|@e[type=zombie,tag=ns.Boss,distance=..10]|"
        );
        // The call, `as` and `at` once, and per player the call of `pulse`.
        assert_eq!(
            by_path("tick"),
            "3 + 3*|@a| + 5*|@a|*|@e[type=zombie,tag=ns.Boss,distance=..10]|"
        );
    }

    #[test]
    fn costs_multiply_term_by_term() {
        let mut a = Cost::constant(2);
        a.terms.insert(vec!["@a".to_owned()], 3);
        let mut b = Cost::constant(1);
        b.terms.insert(vec!["@e".to_owned()], 4);
        assert_eq!(a.mul(&b).to_string(), "2 + 3*|@a| + 12*|@a|*|@e| + 8*|@e|");
        assert_eq!(Cost::default().mul(&b).to_string(), "0");
    }

    #[test]
    fn recursion_is_reported() {
        let mut program = Program::new("t", Classes::new());
        let id = program.add_function(Function {
            path: "loop".into(),
            row: Row::EMPTY,
            commands: Vec::new(),
        });
        program.functions[0]
            .commands
            .push(Command::new(Body::Call(id)));
        assert_eq!(chain_cost(&program, id), Err(CostError::Recursive(id)));
    }

    #[test]
    fn a_chain_without_run_costs_its_modifiers() {
        use crate::mir::{Cond, Modifier};
        let mut program = Program::new("t", Classes::new());
        let id = program.add_function(Function {
            path: "f".into(),
            row: Row::EMPTY,
            commands: vec![Command::modifiers_only(vec![
                Modifier::StoreSuccessScore {
                    holder: "#t0".into(),
                    objective: "seam".into(),
                },
                Modifier::As("@a".into()),
                Modifier::If(Cond::Entity("@s[tag=x]".into())),
            ])],
        });
        // The call, then one per modifier; the `as` multiplies nothing.
        assert_eq!(chain_cost(&program, id).unwrap().to_string(), "4");
    }

    #[test]
    fn an_opaque_command_marks_the_total_unknown() {
        let mut program = Program::new("t", Classes::new());
        let mut call = Command::raw("function other:thing");
        call.opaque = true;
        let callee = program.add_function(Function {
            path: "g".into(),
            row: Row::EMPTY,
            commands: vec![call],
        });
        let caller = program.add_function(Function {
            path: "f".into(),
            row: Row::EMPTY,
            commands: vec![
                Command::raw("say hi"),
                Command::new(Body::Call(callee)).with(Modifier::As("@a".into())),
            ],
        });
        // The call, the line, and the unknown rest of the other pack.
        assert_eq!(chain_cost(&program, callee).unwrap().to_string(), "2 + ?");
        // The unknown part survives the fork and the sum.
        assert_eq!(
            chain_cost(&program, caller).unwrap().to_string(),
            "3 + 2*|@a| + ?"
        );
        let mut known = Cost::constant(2);
        known.add(&Cost::constant(1));
        assert_eq!(known.unknown, 0);
        assert_eq!(known.to_string(), "3");
    }

    #[test]
    fn a_declared_foreign_call_counts_its_bound() {
        let mut program = Program::new("t", Classes::new());
        let declared = Command::new(Body::Foreign {
            id: "#bs.math:sin".into(),
            declared: Some(12),
        });
        let callee = program.add_function(Function {
            path: "g".into(),
            row: Row::EMPTY,
            commands: vec![
                declared,
                Command::new(Body::Foreign {
                    id: "other:thing".into(),
                    declared: Some(3),
                }),
            ],
        });
        let caller = program.add_function(Function {
            path: "f".into(),
            row: Row::EMPTY,
            commands: vec![
                Command::raw("say hi"),
                Command::new(Body::Call(callee)).with(Modifier::As("@a".into())),
            ],
        });
        // The call, then one plus each bound.
        assert_eq!(
            chain_cost(&program, callee).unwrap().to_string(),
            "18 (declared: #bs.math:sin, other:thing)"
        );
        // The marker survives the fork and the sum.
        assert_eq!(
            chain_cost(&program, caller).unwrap().to_string(),
            "3 + 18*|@a| (declared: #bs.math:sin, other:thing)"
        );
        // Without a bound the call is one command and an unknown rest.
        let unknown = program.add_function(Function {
            path: "h".into(),
            row: Row::EMPTY,
            commands: vec![Command::new(Body::Foreign {
                id: "other:thing".into(),
                declared: None,
            })],
        });
        assert_eq!(chain_cost(&program, unknown).unwrap().to_string(), "2 + ?");
    }

    #[test]
    fn zero_prints_as_zero() {
        assert_eq!(Cost::default().to_string(), "0");
        assert_eq!(Cost::constant(0).times("@a").to_string(), "0");
        assert_eq!(Cost::constant(1).times("@a").to_string(), "|@a|");
    }

    #[test]
    fn a_single_selector_forks_nothing() {
        assert_eq!(Cost::constant(2).times("@s").to_string(), "2");
        assert_eq!(Cost::constant(2).times("@p").to_string(), "2");
        assert_eq!(
            Cost::constant(2).times("@e[tag=x,limit=1]").to_string(),
            "2"
        );
        assert_eq!(
            Cost::constant(2).times("@e[tag=x]").to_string(),
            "2*|@e[tag=x]|"
        );
    }

    #[test]
    fn vanilla_forks_and_calls_are_counted() {
        use crate::mir::{Cond, Function, Modifier};
        let mut program = Program::new("t", Classes::new());
        let callee = program.add_function(Function {
            path: "g".into(),
            row: Row::EMPTY,
            commands: vec![Command::raw("say a"), Command::raw("say b")],
        });
        // `execute at @a positioned as @e[tag=x] run say hi`: two
        // modifiers, the body once per player per entity.
        let forks =
            Command::raw("say hi")
                .with(Modifier::At("@a".into()))
                .with(Modifier::Vanilla {
                    text: "positioned as @e[tag=x]".into(),
                    fork: Some("@e[tag=x]".into()),
                });
        // `execute as @a if function t:g run say hi`: the `if function` is
        // a call per player, one plus the callee's two, after the fork;
        // the body runs per player too.
        let call_in_if = Command::raw("say hi")
            .with(Modifier::As("@a".into()))
            .with(Modifier::If(Cond::Call(callee)));
        // `execute on passengers run function t:g`.
        let passengers = Command::new(Body::Call(callee)).with(Modifier::On("passengers".into()));
        // `execute as @a run execute at @s run say hi`: the inner line's
        // modifier and body once per player.
        let nested = Command::new(Body::Execute(Box::new(
            Command::raw("say hi").with(Modifier::At("@s".into())),
        )))
        .with(Modifier::As("@a".into()));
        let f = program.add_function(Function {
            path: "f".into(),
            row: Row::EMPTY,
            commands: vec![forks, call_in_if, passengers, nested],
        });
        assert_eq!(
            chain_cost(&program, f).unwrap().to_string(),
            "6 + 6*|@a| + |@a|*|@e[tag=x]| + 3*|on passengers|"
        );
    }

    #[test]
    fn a_return_costs_nothing() {
        let mut program = Program::new("t", Classes::new());
        let id = program.add_function(Function {
            path: "f".into(),
            row: Row::EMPTY,
            commands: vec![
                Command::raw("say hi"),
                Command::new(Body::Return(1)),
                Command::new(Body::ReturnFail)
                    .with(Modifier::If(crate::mir::Cond::Entity("@s".into()))),
                Command::new(Body::ReturnRun(Box::new(Command::raw("say bye")))),
            ],
        });
        // The call, `say hi`, the `if`, `say bye`.
        assert_eq!(chain_cost(&program, id).unwrap().to_string(), "4");
    }
}
