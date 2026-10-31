//! Chain cost (`docs/design.md` section 3.9): the number of commands a
//! function executes per command chain, worst case, symbolic in the
//! cardinalities of the selectors that fork it. This is the exact metric
//! checked against `max_command_sequence_length`; the weighted time estimate
//! comes later, once the benchmark has filled the weight table.

use std::collections::BTreeMap;
use std::fmt;

use crate::mir::{Body, Command, FnId, Modifier, Program};

/// `constant + Σ coefficient · |selector| · |selector| …`
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    pub constant: u64,
    /// Keyed by the sorted product of selector cardinalities.
    pub terms: BTreeMap<Vec<String>, u64>,
}

impl Cost {
    pub fn constant(n: u64) -> Self {
        Cost {
            constant: n,
            terms: BTreeMap::new(),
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
    }

    /// The cost of running this once per entity matched by `selector`.
    pub fn times(&self, selector: &str) -> Cost {
        let mut out = Cost::default();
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

impl fmt::Display for Cost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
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
        write!(f, "{}", parts.join(" + "))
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

/// Worst-case chain cost of one function, including everything it calls.
pub fn chain_cost(program: &Program, id: FnId) -> Result<Cost, CostError> {
    function_cost(program, id, &mut Vec::new())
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

/// One for the command itself, plus whatever its body calls, once per fork.
/// A conditional command counts whether or not its condition holds.
fn command_cost(
    program: &Program,
    command: &Command,
    stack: &mut Vec<FnId>,
) -> Result<Cost, CostError> {
    let mut callee = match &command.body {
        Body::Call(id) => function_cost(program, *id, stack)?,
        Body::ReturnRun(inner) => {
            // `return run X` is one command; X's own callees still run.
            let inner = command_cost(program, inner, stack)?;
            Cost {
                constant: inner.constant - 1,
                terms: inner.terms,
            }
        }
        Body::Raw(_) | Body::Return(_) | Body::ReturnFail => Cost::default(),
    };
    for modifier in &command.modifiers {
        if let Modifier::As(selector) = modifier {
            callee = callee.times(selector);
        }
    }
    let mut total = Cost::constant(1);
    total.add(&callee);
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ctx::{Classes, Row};
    use crate::examples;
    use crate::mir::Function;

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
        assert_eq!(by_path("boss/hit"), "3");
        assert_eq!(
            by_path("pulse"),
            "2 + 3*|@e[type=zombie,tag=Boss,distance=..10]|"
        );
        assert_eq!(
            by_path("tick"),
            "1 + 2*|@a| + 3*|@a|*|@e[type=zombie,tag=Boss,distance=..10]|"
        );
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
    fn zero_prints_as_zero() {
        assert_eq!(Cost::default().to_string(), "0");
        assert_eq!(Cost::constant(0).times("@a").to_string(), "0");
        assert_eq!(Cost::constant(1).times("@a").to_string(), "|@a|");
    }
}
