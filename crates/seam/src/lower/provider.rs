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
//! the scoreboard lowering), unary minus, and `min`, `max`, `abs`. The
//! leaves carry no `fallback`: a leaf that fails inside a predicate makes
//! the predicate false, which would misreport a clause or skip a branch;
//! unset scores are caught at method entry instead (`contract`).

use super::*;
use crate::syntax::ast::{BinaryOp, UnaryOp};
use crate::types::Ty;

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
    pub(super) fn provider(&mut self, fx: &mut FnLower, expr: &Expr) -> Option<Provider> {
        if let Some(value) = self.const_int(Some(fx), expr) {
            return Some(Provider {
                snbt: value.to_string(),
                ops: 0,
            });
        }
        match expr {
            Expr::Name(ident) => {
                if let Some((place, Ty::Int | Ty::Bool)) = self.nbt_of_name(fx, &ident.name) {
                    return Some(Provider {
                        snbt: super::nbt::storage_leaf(&place),
                        ops: 0,
                    });
                }
                if fx.lookup(&ident.name).is_none()
                    && let Some(field) = self.this_field(fx, &ident.name)
                    && field.kind == FieldKind::Nbt
                {
                    // An `nbt` field of the executor: a storage leaf in the
                    // statement's macro, for `int` and `bool`.
                    if !matches!(field.ty, Ty::Int | Ty::Bool) {
                        return None;
                    }
                    let storage = self
                        .record_of(fx, &super::expr::World::Executor, ident.span)
                        .ok()?;
                    return Some(Provider {
                        snbt: super::nbt::storage_leaf(&super::nbt::Nbt {
                            storage,
                            path: ident.name.clone(),
                        }),
                        ops: 0,
                    });
                }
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
                if field.kind == FieldKind::Nbt {
                    if !matches!(field.ty, Ty::Int | Ty::Bool) {
                        return None;
                    }
                    let storage = self
                        .record_of(fx, &super::expr::World::Executor, name.span)
                        .ok()?;
                    return Some(Provider {
                        snbt: super::nbt::storage_leaf(&super::nbt::Nbt {
                            storage,
                            path: name.name.clone(),
                        }),
                        ops: 0,
                    });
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
            } => Some(unary_provider("negate", &self.provider(fx, inner)?)),
            Expr::Binary { op, lhs, rhs, .. } => {
                let kind = binary_kind(*op)?;
                let left = self.provider(fx, lhs)?;
                let right = self.provider(fx, rhs)?;
                Some(binary_provider(kind, &left, &right))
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
                        Some(binary_provider(&name.name, &a, &b))
                    }
                    ("abs", [a]) => Some(unary_provider("abs", &self.provider(fx, a)?)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The provider of an arithmetic expression for a debug build: like
    /// [`Self::provider`], but a leaf that has no provider (a call, a command
    /// result, `count`) is evaluated into a temporary first, so that every
    /// arithmetic operation of the expression runs inside one `compute`
    /// whose failure is observable (design 3.4).
    pub(super) fn debug_provider(&mut self, fx: &mut FnLower, expr: &Expr) -> Lowered<Provider> {
        if let Some(provider) = self.provider(fx, expr) {
            return Ok(provider);
        }
        match expr {
            Expr::Unary {
                op: UnaryOp::Neg,
                expr: inner,
                ..
            } => Ok(unary_provider("negate", &self.debug_provider(fx, inner)?)),
            Expr::Binary { op, lhs, rhs, .. } if binary_kind(*op).is_some() => {
                let kind = binary_kind(*op).expect("arithmetic");
                let left = self.debug_provider(fx, lhs)?;
                let right = self.debug_provider(fx, rhs)?;
                Ok(binary_provider(kind, &left, &right))
            }
            Expr::Call { callee, args, .. } if self.is_builtin(fx, callee) => {
                let Expr::Name(name) = &**callee else {
                    unreachable!()
                };
                match (name.name.as_str(), args.as_slice()) {
                    ("max" | "min", [a, b]) => {
                        let a = self.debug_provider(fx, a)?;
                        let b = self.debug_provider(fx, b)?;
                        Ok(binary_provider(&name.name, &a, &b))
                    }
                    ("abs", [a]) => Ok(unary_provider("abs", &self.debug_provider(fx, a)?)),
                    _ => self.leaf_in_temporary(fx, expr),
                }
            }
            _ => self.leaf_in_temporary(fx, expr),
        }
    }

    fn leaf_in_temporary(&mut self, fx: &mut FnLower, expr: &Expr) -> Lowered<Provider> {
        let temp = fx.temp();
        self.lower_into(fx, &temp, expr)?;
        Ok(Provider {
            snbt: self.score_leaf(&temp),
            ops: 0,
        })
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
            return (field.kind == FieldKind::Score).then(|| Score::new("@s", name.to_owned()));
        }
        if self.checked.symbols.global_named(name).is_some() {
            return Some(fx.register(format!("#{name}")));
        }
        None
    }

    /// A `score` leaf: the executor through the context, anything else by
    /// its fixed name.
    fn score_leaf(&self, score: &Score) -> String {
        let target = if score.holder == "@s" {
            "\"this\"".to_owned()
        } else {
            format!("{{type:\"minecraft:fixed\",name:\"{}\"}}", score.holder)
        };
        format!(
            "{{type:\"minecraft:score\",target:{target},score:\"{}\"}}",
            score.objective
        )
    }

    /// `execute store success score #<function>.ok seam store result score
    /// <target> run compute default integer <p>`, then a report when the
    /// `compute` failed: an overflow or a division by zero is a contract
    /// violation (D3), and a failed `compute` stores 0, so the report says
    /// so and the function goes on.
    pub(super) fn checked_compute(
        &mut self,
        fx: &mut FnLower,
        target: &Score,
        provider: &Provider,
        expr: &Expr,
    ) -> Lowered<()> {
        let ok = fx.ok_flag();
        let report = self.arith_report(fx, expr)?;
        let mut command = Self::compute_into(target, provider);
        command.modifiers.insert(
            0,
            Modifier::StoreSuccessScore {
                holder: ok.holder.clone(),
                objective: ok.objective.clone(),
            },
        );
        fx.emit(command);
        fx.emit(
            Command::new(Body::Call(report)).with(Modifier::If(super::expr::matches(&ok, "0"))),
        );
        Ok(())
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

/// The provider type of an arithmetic operator: floor division and modulo,
/// as in the scoreboard lowering.
fn binary_kind(op: BinaryOp) -> Option<&'static str> {
    Some(match op {
        BinaryOp::Add => "add",
        BinaryOp::Sub => "sub",
        BinaryOp::Mul => "mul",
        BinaryOp::Div => "floor_div",
        BinaryOp::Rem => "floor_mod",
        _ => return None,
    })
}

/// `add`, `mul`, `min` and `max` take `inputs`; the rest `left` and `right`.
fn binary_provider(kind: &str, left: &Provider, right: &Provider) -> Provider {
    let snbt = match kind {
        "add" | "mul" | "min" | "max" => format!(
            "{{type:\"minecraft:{kind}\",inputs:[{},{}]}}",
            left.snbt, right.snbt
        ),
        _ => format!(
            "{{type:\"minecraft:{kind}\",left:{},right:{}}}",
            left.snbt, right.snbt
        ),
    };
    Provider {
        snbt,
        ops: left.ops + right.ops + 1,
    }
}

fn unary_provider(kind: &str, inner: &Provider) -> Provider {
    Provider {
        snbt: format!("{{type:\"minecraft:{kind}\",input:{}}}", inner.snbt),
        ops: inner.ops + 1,
    }
}

/// Whether an expression applies an arithmetic operator (`+ - * / %`,
/// unary minus, `abs`, `min`, `max`) at its top, so that a debug build must
/// watch it for overflow and division by zero. The wrapping built-ins are
/// not arithmetic in this sense: wrapping is their meaning.
pub(super) fn is_arithmetic(expr: &Expr, fx: &FnLower) -> bool {
    match expr {
        Expr::Binary { op, .. } => binary_kind(*op).is_some(),
        Expr::Unary {
            op: UnaryOp::Neg, ..
        } => true,
        Expr::Call { callee, args, .. } => match &**callee {
            Expr::Name(name) if fx.lookup(&name.name).is_none() => matches!(
                (name.name.as_str(), args.len()),
                ("abs", 1) | ("min", 2) | ("max", 2)
            ),
            _ => false,
        },
        _ => false,
    }
}
