//! Provider lowering (design 3.4, 6.1): an integer expression as one
//! `compute` command, and a comparison as one inline predicate, chosen by
//! the weights the benchmark measured (`bench/results.md`).
//!
//! An inline provider costs about 1.6 scoreboard operations whatever its
//! size, so an expression whose scoreboard lowering needs two or more
//! commands is emitted as `execute store result score <target> run compute
//! default integer <provider>`; one command stays a scoreboard command. An
//! inline `int_value_check` costs about 2.3 operations against 4.5 for the
//! same condition through temporaries, so a comparison that needs any
//! temporary becomes `execute if predicate <predicate>`; a bare comparison
//! of two scores stays `execute if score`.
//!
//! Only pure integer arithmetic qualifies: constants, scores of registers,
//! globals and fields of the executor (`target: "this"`), `old()` snapshots,
//! `result`, the operators `+ - * / %` (floor division and modulo, as in
//! the scoreboard lowering), unary minus, and `min`, `max`, `abs`. A debug
//! build points every score leaf's `fallback` at a division by zero, so
//! that an unset score fails the command instead of reading as 0 (3.7).

use super::*;
use crate::syntax::ast::{BinaryOp, UnaryOp};

/// A context int provider, rendered as SNBT.
#[derive(Clone, Debug)]
pub(super) struct Provider {
    pub snbt: String,
    /// Arithmetic nodes in the tree.
    pub ops: u32,
}

impl Lowerer<'_> {
    /// The provider for an expression, when every leaf and operator has one.
    /// Emits nothing.
    pub(super) fn provider(&mut self, fx: &FnLower, expr: &Expr) -> Option<Provider> {
        if let Some(value) = self.const_int(Some(fx), expr) {
            return Some(Provider {
                snbt: value.to_string(),
                ops: 0,
            });
        }
        match expr {
            Expr::Name(ident) => {
                let score = self.name_score(fx, &ident.name)?;
                Some(Provider {
                    snbt: self.score_leaf(&score),
                    ops: 0,
                })
            }
            Expr::Field { base, name } => {
                let holder = match &**base {
                    Expr::This(_) => "@s".to_owned(),
                    Expr::Name(ident) => match fx.lookup(&ident.name) {
                        Some(Var::Alias) => "@s".to_owned(),
                        _ => return None,
                    },
                    _ => return None,
                };
                let field = self.checked.symbols.field(fx.this?, &name.name)?.clone();
                if field.kind == FieldKind::Tag {
                    return None;
                }
                Some(Provider {
                    snbt: self.score_leaf(&Score::new(holder, name.name.clone())),
                    ops: 0,
                })
            }
            Expr::Old(inner, _) => {
                let score = fx.olds.get(&super::contract::render_expr(inner))?.clone();
                Some(Provider {
                    snbt: self.score_leaf(&score),
                    ops: 0,
                })
            }
            Expr::Unary {
                op: UnaryOp::Neg,
                expr: inner,
                ..
            } => {
                let inner = self.provider(fx, inner)?;
                Some(Provider {
                    snbt: format!("{{type:\"minecraft:negate\",input:{}}}", inner.snbt),
                    ops: inner.ops + 1,
                })
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                let kind = match op {
                    BinaryOp::Add => "add",
                    BinaryOp::Sub => "sub",
                    BinaryOp::Mul => "mul",
                    BinaryOp::Div => "floor_div",
                    BinaryOp::Rem => "floor_mod",
                    _ => return None,
                };
                let left = self.provider(fx, lhs)?;
                let right = self.provider(fx, rhs)?;
                let snbt = match kind {
                    "add" | "mul" => format!(
                        "{{type:\"minecraft:{kind}\",inputs:[{},{}]}}",
                        left.snbt, right.snbt
                    ),
                    _ => format!(
                        "{{type:\"minecraft:{kind}\",left:{},right:{}}}",
                        left.snbt, right.snbt
                    ),
                };
                Some(Provider {
                    snbt,
                    ops: left.ops + right.ops + 1,
                })
            }
            Expr::Call { callee, args, .. } => {
                let Expr::Name(name) = &**callee else {
                    return None;
                };
                if fx.lookup(&name.name).is_some() {
                    return None;
                }
                match (name.name.as_str(), args.as_slice()) {
                    ("max" | "min", [a, b]) => {
                        let (a, b) = (self.provider(fx, a)?, self.provider(fx, b)?);
                        Some(Provider {
                            snbt: format!(
                                "{{type:\"minecraft:{}\",inputs:[{},{}]}}",
                                name.name, a.snbt, b.snbt
                            ),
                            ops: a.ops + b.ops + 1,
                        })
                    }
                    ("abs", [a]) => {
                        let a = self.provider(fx, a)?;
                        Some(Provider {
                            snbt: format!("{{type:\"minecraft:abs\",input:{}}}", a.snbt),
                            ops: a.ops + 1,
                        })
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The score a bare name denotes, if it is one: a local register, a
    /// field of the executor, a global, `result`.
    fn name_score(&self, fx: &FnLower, name: &str) -> Option<Score> {
        if let Some(var) = fx.lookup(name) {
            return match var {
                Var::Score(score) => Some(score.clone()),
                _ => None,
            };
        }
        if name == "result" {
            return fx.ret.clone();
        }
        if let Some(class) = fx.this
            && let Some(field) = self.checked.symbols.field(class, name)
        {
            return (field.kind != FieldKind::Tag).then(|| Score::new("@s", name.to_owned()));
        }
        if self.checked.symbols.global_named(name).is_some() {
            return Some(Score::register(format!("#{name}")));
        }
        None
    }

    /// A `score` leaf: the executor through the context, anything else by
    /// its fixed name. Debug builds make an unset score fail the command.
    fn score_leaf(&self, score: &Score) -> String {
        let target = if score.holder == "@s" {
            "\"this\"".to_owned()
        } else {
            format!("{{type:\"minecraft:fixed\",name:\"{}\"}}", score.holder)
        };
        let fallback = match self.profile {
            Profile::Debug => ",fallback:{type:\"minecraft:div\",left:1,right:0}",
            Profile::Release => "",
        };
        format!(
            "{{type:\"minecraft:score\",target:{target},score:\"{}\"{fallback}}}",
            score.objective
        )
    }

    /// `execute store result score <target> run compute default integer <p>`
    pub(super) fn compute_into(target: &Score, provider: &Provider) -> Command {
        Command::raw(format!("compute default integer {}", provider.snbt)).with(
            Modifier::StoreResultScore {
                holder: target.holder.clone(),
                objective: target.objective.clone(),
            },
        )
    }

    /// `int_value_check`: `left op right` as one predicate, the right side as
    /// the bound of the test.
    pub(super) fn predicate(op: BinaryOp, left: &Provider, right: &Provider) -> Option<String> {
        let test = match op {
            BinaryOp::Eq | BinaryOp::Ne => right.snbt.clone(),
            BinaryOp::Ge => format!("{{min:{}}}", right.snbt),
            BinaryOp::Le => format!("{{max:{}}}", right.snbt),
            BinaryOp::Gt => format!(
                "{{min:{{type:\"minecraft:add\",inputs:[{},1]}}}}",
                right.snbt
            ),
            BinaryOp::Lt => format!(
                "{{max:{{type:\"minecraft:sub\",left:{},right:1}}}}",
                right.snbt
            ),
            _ => return None,
        };
        Some(format!(
            "{{type:\"minecraft:int_value_check\",value:{},test:{test}}}",
            left.snbt
        ))
    }
}
