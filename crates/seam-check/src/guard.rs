//! `when` guards (spec 3.5): the forms a selector can test, `scores=`,
//! `tag=` and `tag=!`, over `this`'s fields, joined by `&&`.

use super::{Checker, Clause, Const, FnCtx, FnRef};
use seam_base::ctx::{Row, This};
use seam_base::diag::Diagnostic;
use seam_base::types::Ty;
use seam_syntax::ast::*;

/// One test of a `when` guard, in the form a selector writes it. `field`
/// is the field's objective or tag, its `in "..."` name when it has one
/// (D47).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GuardTest {
    /// `scores={field=low..high}`, either end open. A score that was never
    /// set fails it, as it fails `execute if score`.
    Score {
        field: String,
        low: Option<i32>,
        high: Option<i32>,
    },
    /// `tag=field`, or `tag=!field` when `set` is false.
    Tag { field: String, set: bool },
}

const NOTE: &str = "a guard is what an entity selector can test: `score` fields against constants and `tag` fields, joined by `&&` (spec 3.5)";
const IF_HELP: &str = "write other conditions as an `if` in the body";

impl Checker {
    /// Check the `when` clause of `decl` and record its tests.
    pub(super) fn guard(
        &mut self,
        cx: &mut FnCtx,
        row: &Row,
        decl: &FnDecl,
        reference: FnRef,
        guard: &Expr,
    ) {
        let info = self.symbols.function(reference).clone();
        if info.is_async {
            self.error(
                Diagnostic::error("an `async fn` cannot have a `when` guard")
                    .with_label(guard.span(), "guard")
                    .with_note("a coroutine's guard would have to hold at every resume; that waits for the entity work of v0.4")
                    .with_help("test the condition with an `if` at the start of the body"),
            );
            return;
        }
        let This::Entity(class) = row.this else {
            self.error(
                Diagnostic::error(format!(
                    "`{}` has no `this` for its `when` guard to test",
                    info.name
                ))
                .with_label(guard.span(), "guard")
                .with_note(NOTE)
                .with_help("declare the executor's class with `as <Class>`"),
            );
            return;
        };
        if let Some(ret @ (Ty::Float | Ty::Str)) = &info.ret {
            let ret = self.render(ret);
            self.error(
                Diagnostic::error(format!(
                    "a guarded function returns `int`, `bool`, an enum or nothing, not `{ret}`"
                ))
                .with_label(decl.name.span, "declared here")
                .with_note("when the guard fails, the call yields 0, which has no `float` or `string` form"),
            );
            return;
        }
        cx.clause = Clause::Other;
        let errors = self.errors.len();
        self.expect_type(cx, row, guard, &Ty::Bool, "`when`");
        if self.errors.len() > errors {
            return;
        }
        let mut tests = Vec::new();
        if !self.guard_tests(cx, class, guard, &mut tests) {
            return;
        }
        let mut merged: Vec<GuardTest> = Vec::new();
        for test in tests {
            if !merge(&mut merged, test) {
                self.error(
                    Diagnostic::error(format!("the `when` guard of `{}` never holds", info.name))
                        .with_label(guard.span(), "no entity passes every test"),
                );
                return;
            }
        }
        self.guards.insert(reference, merged);
    }

    /// The tests of one conjunct, appended to `out`; false after an error.
    fn guard_tests(
        &mut self,
        cx: &FnCtx,
        class: seam_base::ctx::ClassId,
        expr: &Expr,
        out: &mut Vec<GuardTest>,
    ) -> bool {
        match expr {
            Expr::Binary {
                op: BinaryOp::And,
                lhs,
                rhs,
                ..
            } => self.guard_tests(cx, class, lhs, out) && self.guard_tests(cx, class, rhs, out),
            Expr::Binary {
                op: BinaryOp::Or,
                span,
                ..
            } => {
                self.error(
                    Diagnostic::error("`||` is not available in a `when` guard")
                        .with_label(*span, "here")
                        .with_note(NOTE)
                        .with_help(IF_HELP),
                );
                false
            }
            Expr::Binary {
                op: BinaryOp::Ne,
                span,
                ..
            } => {
                self.error(
                    Diagnostic::error("`!=` is not available in a `when` guard: a selector has no negated score range")
                        .with_label(*span, "here")
                        .with_help("write the two sides as `<` and `>` tests in an `if` in the body"),
                );
                false
            }
            Expr::Binary {
                op: op @ (BinaryOp::Eq | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge),
                lhs,
                rhs,
                span,
            } => {
                let (field, value, op) = match (
                    self.guard_field(cx, class, lhs),
                    self.guard_field(cx, class, rhs),
                ) {
                    (Some(field), None) => (field, rhs, *op),
                    (None, Some(field)) => (field, lhs, flip(*op)),
                    _ => {
                        self.error(
                            Diagnostic::error(
                                "a `when` guard compares a `score` field of `this` with a constant",
                            )
                            .with_label(*span, "here")
                            .with_note(NOTE)
                            .with_help(IF_HELP),
                        );
                        return false;
                    }
                };
                let (field, kind, physical) = field;
                if kind != FieldKind::Score {
                    return self.not_a_score(&field, kind, *span);
                }
                let Some(Const::Int(value)) = self.consts.get(&value.span()).cloned() else {
                    self.error(
                        Diagnostic::error(format!(
                            "`{field}` is compared with a value known only at run time"
                        ))
                        .with_label(value.span(), "not a constant")
                        .with_note(NOTE)
                        .with_help(IF_HELP),
                    );
                    return false;
                };
                let value = i64::from(value);
                let (low, high) = match op {
                    BinaryOp::Eq => (Some(value), Some(value)),
                    BinaryOp::Lt => (None, Some(value - 1)),
                    BinaryOp::Le => (None, Some(value)),
                    BinaryOp::Gt => (Some(value + 1), None),
                    _ => (Some(value), None),
                };
                let bound = |end: Option<i64>| end.map(i32::try_from);
                match (bound(low), bound(high)) {
                    (Some(Err(_)), _) | (_, Some(Err(_))) => {
                        self.error(
                            Diagnostic::error(format!("the test of `{field}` never holds"))
                                .with_label(*span, "no score is outside the `int` range"),
                        );
                        false
                    }
                    (low, high) => {
                        out.push(GuardTest::Score {
                            field: physical,
                            low: low.map(Result::unwrap),
                            high: high.map(Result::unwrap),
                        });
                        true
                    }
                }
            }
            Expr::Unary {
                op: UnaryOp::Not,
                expr: inner,
                span,
            } => match self.guard_field(cx, class, inner) {
                Some((_, FieldKind::Tag, physical)) => {
                    out.push(GuardTest::Tag {
                        field: physical,
                        set: false,
                    });
                    true
                }
                _ => {
                    self.error(
                        Diagnostic::error("`!` in a `when` guard negates a `tag` field")
                            .with_label(*span, "here")
                            .with_note("a selector has no negated score test, and a score that was never set fails every test it has")
                            .with_help("write the opposite comparison, as in `hp <= 0` for `!(hp > 0)` or `flag == false` for `!flag`"),
                    );
                    false
                }
            },
            _ => match self.guard_field(cx, class, expr) {
                Some((_, FieldKind::Tag, physical)) => {
                    out.push(GuardTest::Tag {
                        field: physical,
                        set: true,
                    });
                    true
                }
                // A `bool` score: the type check let only a `bool` through.
                Some((_, FieldKind::Score, physical)) => {
                    out.push(GuardTest::Score {
                        field: physical,
                        low: Some(1),
                        high: Some(1),
                    });
                    true
                }
                Some((field, kind, _)) => self.not_a_score(&field, kind, expr.span()),
                None => {
                    self.error(
                        Diagnostic::error("a `when` guard tests `this`'s `score` and `tag` fields")
                            .with_label(expr.span(), "not a field test")
                            .with_note(NOTE)
                            .with_help(IF_HELP),
                    );
                    false
                }
            },
        }
    }

    /// The field of `this` that `expr` names, as `hp` or `this.hp`, with
    /// its kind. A bare name that a parameter shadows names no field.
    fn guard_field(
        &self,
        cx: &FnCtx,
        class: seam_base::ctx::ClassId,
        expr: &Expr,
    ) -> Option<(String, FieldKind, String)> {
        let name = match expr {
            Expr::Name(name) if cx.lookup(&name.name).is_none() => name,
            Expr::Field { base, name } if matches!(**base, Expr::This(_)) => name,
            _ => return None,
        };
        let field = self.symbols.field(class, &name.name)?;
        Some((field.name.clone(), field.kind, field.physical.clone()))
    }

    fn not_a_score(&mut self, field: &str, kind: FieldKind, span: seam_base::source::Span) -> bool {
        let what = match kind {
            FieldKind::Nbt => "an `nbt` field",
            _ => "a `tag` field",
        };
        self.error(
            Diagnostic::error(format!(
                "`{field}` is {what}, which a selector cannot compare"
            ))
            .with_label(span, "here")
            .with_note(NOTE)
            .with_help(IF_HELP),
        );
        false
    }
}

/// `a op b` written as `b op' a`.
fn flip(op: BinaryOp) -> BinaryOp {
    match op {
        BinaryOp::Lt => BinaryOp::Gt,
        BinaryOp::Le => BinaryOp::Ge,
        BinaryOp::Gt => BinaryOp::Lt,
        BinaryOp::Ge => BinaryOp::Le,
        other => other,
    }
}

/// Add `test` to `tests`, intersecting it with a test of the same field;
/// false when the two cannot both hold.
fn merge(tests: &mut Vec<GuardTest>, test: GuardTest) -> bool {
    for known in tests.iter_mut() {
        match (known, &test) {
            (
                GuardTest::Score { field, low, high },
                GuardTest::Score {
                    field: other,
                    low: other_low,
                    high: other_high,
                },
            ) if field == other => {
                *low = (*low).max(*other_low);
                *high = match (*high, *other_high) {
                    (Some(a), Some(b)) => Some(a.min(b)),
                    (a, b) => a.or(b),
                };
                return !matches!((*low, *high), (Some(low), Some(high)) if low > high);
            }
            (
                GuardTest::Tag { field, set },
                GuardTest::Tag {
                    field: other,
                    set: other_set,
                },
            ) if field == other => {
                return set == other_set;
            }
            _ => {}
        }
    }
    tests.push(test);
    true
}
