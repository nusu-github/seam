//! Number providers and value-check predicates, as trees rendered inline
//! as SNBT (design 2.2, 3.4, 6.1).
//!
//! The 26.3 registries: `add`, `mul`, `min`, `max` and `avg` take `inputs`;
//! `sub`, `div`, `mod`, `floor_div` and `floor_mod` take `left` and
//! `right`; `pow` takes `base` and `exponent`; `negate`, `abs`, `from_int`,
//! `from_float`, `sqrt`, `sin`, `cos`, `floor`, `ceil`, `round` and
//! `truncate` take `input`. A `score` leaf names the executor as `"this"`
//! and anything else as a fixed name. Providers are written inline, never
//! as registry files (design 4).

use crate::place::{Nbt, Score};
use crate::snbt;

/// A number provider: a tree of operations over constants, scores and
/// storage leaves. The same tree serves the int and the float registries;
/// the caller keeps the leaves and operations to the registry it writes.
#[derive(Clone, Debug, PartialEq)]
pub enum Provider {
    Int(i32),
    Float(f64),
    /// `{type:"minecraft:score",target:...,score:...}`; a holder of `@s`
    /// is the executor, `target:"this"`.
    Score {
        holder: String,
        objective: String,
    },
    Storage {
        storage: String,
        path: String,
    },
    /// `add`, `mul`, `min`, `max`, `avg`: `inputs:[...]`.
    Inputs {
        kind: &'static str,
        inputs: Vec<Provider>,
    },
    /// `sub`, `div`, `mod`, `floor_div`, `floor_mod`: `left` and `right`.
    LeftRight {
        kind: &'static str,
        left: Box<Provider>,
        right: Box<Provider>,
    },
    /// `pow`: `base` and `exponent`.
    Pow {
        base: Box<Provider>,
        exponent: Box<Provider>,
    },
    /// Everything with one `input`.
    Input {
        kind: &'static str,
        input: Box<Provider>,
    },
}

/// The operations that take `inputs`.
const INPUTS: &[&str] = &["add", "mul", "min", "max", "avg"];

impl Provider {
    pub fn score(score: &Score) -> Provider {
        Provider::Score {
            holder: score.holder.clone(),
            objective: score.objective.clone(),
        }
    }

    pub fn storage(place: &Nbt) -> Provider {
        Provider::Storage {
            storage: place.storage.clone(),
            path: place.path.clone(),
        }
    }

    /// A binary operation, with the argument shape of its kind.
    pub fn binary(kind: &'static str, left: Provider, right: Provider) -> Provider {
        if INPUTS.contains(&kind) {
            Provider::Inputs {
                kind,
                inputs: vec![left, right],
            }
        } else {
            Provider::LeftRight {
                kind,
                left: Box::new(left),
                right: Box::new(right),
            }
        }
    }

    pub fn inputs(kind: &'static str, inputs: Vec<Provider>) -> Provider {
        Provider::Inputs { kind, inputs }
    }

    pub fn unary(kind: &'static str, input: Provider) -> Provider {
        Provider::Input {
            kind,
            input: Box::new(input),
        }
    }

    pub fn pow(base: Provider, exponent: Provider) -> Provider {
        Provider::Pow {
            base: Box::new(base),
            exponent: Box::new(exponent),
        }
    }

    /// How many operations the tree applies: the weight of a `compute`
    /// against the scoreboard commands it replaces (design 6.1).
    pub fn ops(&self) -> u32 {
        match self {
            Provider::Int(_)
            | Provider::Float(_)
            | Provider::Score { .. }
            | Provider::Storage { .. } => 0,
            Provider::Inputs { inputs, .. } => 1 + inputs.iter().map(Provider::ops).sum::<u32>(),
            Provider::LeftRight { left, right, .. } => 1 + left.ops() + right.ops(),
            Provider::Pow { base, exponent } => 1 + base.ops() + exponent.ops(),
            Provider::Input { input, .. } => 1 + input.ops(),
        }
    }

    /// The tree as inline SNBT.
    pub fn render(&self) -> String {
        match self {
            Provider::Int(value) => value.to_string(),
            Provider::Float(value) => snbt::float(*value),
            Provider::Score { holder, objective } => {
                let target = if holder == "@s" {
                    "\"this\"".to_owned()
                } else {
                    format!("{{type:\"minecraft:fixed\",name:\"{holder}\"}}")
                };
                format!("{{type:\"minecraft:score\",target:{target},score:\"{objective}\"}}")
            }
            Provider::Storage { storage, path } => {
                format!("{{type:\"minecraft:storage\",storage:\"{storage}\",path:\"{path}\"}}")
            }
            Provider::Inputs { kind, inputs } => {
                let inputs: Vec<String> = inputs.iter().map(Provider::render).collect();
                format!(
                    "{{type:\"minecraft:{kind}\",inputs:[{}]}}",
                    inputs.join(",")
                )
            }
            Provider::LeftRight { kind, left, right } => format!(
                "{{type:\"minecraft:{kind}\",left:{},right:{}}}",
                left.render(),
                right.render()
            ),
            Provider::Pow { base, exponent } => format!(
                "{{type:\"minecraft:pow\",base:{},exponent:{}}}",
                base.render(),
                exponent.render()
            ),
            Provider::Input { kind, input } => {
                format!("{{type:\"minecraft:{kind}\",input:{}}}", input.render())
            }
        }
    }
}

/// A comparison, as a predicate or a score range tests it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cmp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

/// `value cmp bound` as one `int_value_check` predicate, inline. A
/// `test` is a single value or a closed range with `min` and `max`, so
/// the strict forms move the bound by one. `Ne` tests equality: the
/// caller negates it.
pub fn int_value_check(value: &Provider, cmp: Cmp, bound: &Provider) -> String {
    let bound = bound.render();
    let test = match cmp {
        Cmp::Eq | Cmp::Ne => bound,
        Cmp::Ge => format!("{{min:{bound}}}"),
        Cmp::Le => format!("{{max:{bound}}}"),
        Cmp::Gt => format!("{{min:{{type:\"minecraft:add\",inputs:[{bound},1]}}}}"),
        Cmp::Lt => format!("{{max:{{type:\"minecraft:sub\",left:{bound},right:1}}}}"),
    };
    format!(
        "{{type:\"minecraft:int_value_check\",value:{},test:{test}}}",
        value.render()
    )
}

/// `value cmp bound` as one `float_value_check` predicate, inline, and
/// whether the caller must negate it: the ranges are closed, so `<` is
/// `not >=`, `>` is `not <=` and `!=` is `not ==`.
pub fn float_value_check(value: &Provider, cmp: Cmp, bound: &Provider) -> (String, bool) {
    let bound = bound.render();
    let (test, negated) = match cmp {
        Cmp::Eq => (bound, false),
        Cmp::Ne => (bound, true),
        Cmp::Ge => (format!("{{min:{bound}}}"), false),
        Cmp::Lt => (format!("{{min:{bound}}}"), true),
        Cmp::Le => (format!("{{max:{bound}}}"), false),
        Cmp::Gt => (format!("{{max:{bound}}}"), true),
    };
    (
        format!(
            "{{type:\"minecraft:float_value_check\",value:{},test:{test}}}",
            value.render()
        ),
        negated,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hp() -> Provider {
        Provider::score(&Score::new("@s", "hp"))
    }

    #[test]
    fn leaves_render_as_the_registries_read_them() {
        assert_eq!(
            hp().render(),
            r#"{type:"minecraft:score",target:"this",score:"hp"}"#
        );
        assert_eq!(
            Provider::score(&Score::new("#f.x", "ns.seam")).render(),
            r##"{type:"minecraft:score",target:{type:"minecraft:fixed",name:"#f.x"},score:"ns.seam"}"##
        );
        assert_eq!(
            Provider::storage(&Nbt {
                storage: "ns:seam".into(),
                path: "g.f".into()
            })
            .render(),
            r#"{type:"minecraft:storage",storage:"ns:seam",path:"g.f"}"#
        );
        assert_eq!(Provider::Int(-3).render(), "-3");
        assert_eq!(Provider::Float(2.0).render(), "2.0");
    }

    #[test]
    fn operations_take_the_shape_of_their_kind() {
        let sum = Provider::binary("add", hp(), Provider::Int(1));
        assert_eq!(
            sum.render(),
            r#"{type:"minecraft:add",inputs:[{type:"minecraft:score",target:"this",score:"hp"},1]}"#
        );
        let diff = Provider::binary("floor_div", Provider::Int(7), Provider::Int(2));
        assert_eq!(
            diff.render(),
            r#"{type:"minecraft:floor_div",left:7,right:2}"#
        );
        assert_eq!(
            Provider::pow(Provider::Float(2.0), Provider::Float(0.5)).render(),
            r#"{type:"minecraft:pow",base:2.0,exponent:0.5}"#
        );
        assert_eq!(
            Provider::unary("negate", sum.clone()).render(),
            format!(r#"{{type:"minecraft:negate",input:{}}}"#, sum.render())
        );
        assert_eq!(Provider::unary("abs", sum).ops(), 2);
        assert_eq!(hp().ops(), 0);
    }

    #[test]
    fn predicates_move_strict_bounds_by_one() {
        let check = int_value_check(&hp(), Cmp::Gt, &Provider::Int(10));
        assert_eq!(
            check,
            r#"{type:"minecraft:int_value_check",value:{type:"minecraft:score",target:"this",score:"hp"},test:{min:{type:"minecraft:add",inputs:[10,1]}}}"#
        );
        assert_eq!(
            int_value_check(&Provider::Int(1), Cmp::Lt, &Provider::Int(2)),
            r#"{type:"minecraft:int_value_check",value:1,test:{max:{type:"minecraft:sub",left:2,right:1}}}"#
        );
        assert_eq!(
            float_value_check(&Provider::Float(1.5), Cmp::Lt, &Provider::Float(2.0)),
            (
                r#"{type:"minecraft:float_value_check",value:1.5,test:{min:2.0}}"#.to_owned(),
                true
            )
        );
    }
}
