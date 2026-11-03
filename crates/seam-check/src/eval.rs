//! Constant evaluation (#18): the value of an expression in a constant
//! position, folded the way the game computes it at run time.
//!
//! `int` arithmetic is 32-bit with floor `/` and `%`; an overflow or a
//! division by zero is an error. `float` arithmetic is `f32`, each operand
//! and each result rounded to `f32`, and every built-in follows the 26.3
//! number provider of the same name, read off the server jar
//! (`net.minecraft.world.level.storage.loot.providers.number.floats`):
//!
//! - `sin` and `cos` read the game's table of 65536 sines (`Mth.sin`,
//!   `Mth.cos`), not `Math.sin`: the index is `(long)(x * 10430.378...)`
//!   (plus 16384 for `cos`) masked to 16 bits.
//! - `round` is `Math.round(float)`, half up towards `+∞` (`-2.5` gives
//!   `-2`), and `ceil` goes through `Mth.ceil(float)`; both saturate at
//!   the `int` range.
//! - `%` is Java's `frem`, truncating: the result has the sign of the
//!   dividend (`-7.5 % 2.0` is `-1.5`), unlike `int`'s floor `%`.
//! - `pow` is `Math.pow` on doubles rounded to `f32`; `pow(0.0, 0.0)` is
//!   NaN in the game.
//! - `sqrt`, `floor` and `truncate` work on the double and round back.
//!
//! A result that is not finite, and an `int(f)` outside the `int` range,
//! is an error: a constant has no debug watch to report it at run time.

use seam_base::source::Span;
use seam_syntax::ast::{BinaryOp, Expr, UnaryOp};

use crate::Const;

/// Why an expression has no constant value.
#[derive(Clone, Debug, PartialEq)]
pub enum EvalError {
    /// It is not a constant, or reads one whose value is not known yet
    /// (the variable of a `const for` while the checker reads the body).
    Unknown,
    /// It is a constant expression that has no value: an overflow, a
    /// division by zero, a result that is not finite. The span is the
    /// subexpression that failed.
    Invalid(Span, String),
}

/// `Mth.sin`'s scale: 65536 entries per turn.
const SIN_SCALE: f64 = 10430.378350470453;

/// The entry of the game's sine table at `index` (`Mth.SIN`).
fn sin_table(index: i64) -> f32 {
    ((index & 65535) as f64 / SIN_SCALE).sin() as f32
}

/// `Mth.sin(double)`.
pub fn game_sin(x: f32) -> f32 {
    sin_table((f64::from(x) * SIN_SCALE) as i64)
}

/// `Mth.cos(double)`.
pub fn game_cos(x: f32) -> f32 {
    sin_table((f64::from(x) * SIN_SCALE + 16384.0) as i64)
}

/// `Math.round(float)`: half up, saturating at the `int` range.
pub fn game_round(x: f32) -> f32 {
    (f64::from(x) + 0.5).floor() as i32 as f32
}

/// `int` arithmetic of the language: 32-bit, floor `/` and `%`. `None`
/// when the result does not fit or the divisor is 0.
pub fn int_op(op: BinaryOp, l: i32, r: i32) -> Option<i32> {
    let (wide_l, wide_r) = (i64::from(l), i64::from(r));
    match op {
        BinaryOp::Add => l.checked_add(r),
        BinaryOp::Sub => l.checked_sub(r),
        BinaryOp::Mul => l.checked_mul(r),
        BinaryOp::Div if r != 0 => i32::try_from(floor_div(wide_l, wide_r)).ok(),
        BinaryOp::Rem if r != 0 => i32::try_from(wide_l - wide_r * floor_div(wide_l, wide_r)).ok(),
        BinaryOp::Eq => Some(i32::from(l == r)),
        BinaryOp::Ne => Some(i32::from(l != r)),
        BinaryOp::Lt => Some(i32::from(l < r)),
        BinaryOp::Le => Some(i32::from(l <= r)),
        BinaryOp::Gt => Some(i32::from(l > r)),
        BinaryOp::Ge => Some(i32::from(l >= r)),
        BinaryOp::And => Some(i32::from(l != 0 && r != 0)),
        BinaryOp::Or => Some(i32::from(l != 0 || r != 0)),
        _ => None,
    }
}

fn floor_div(l: i64, r: i64) -> i64 {
    let q = l / r;
    if (l % r != 0) && ((l < 0) != (r < 0)) {
        q - 1
    } else {
        q
    }
}

/// The value of a constant expression. `name` gives the value of a
/// constant in scope (`None` for any other name, or a constant whose value
/// is not known), `member` the value of `Enum.Variant`, and `builtin` the
/// built-in a call at a span resolved to.
pub fn eval(
    expr: &Expr,
    name: &dyn Fn(&str) -> Option<Const>,
    member: &dyn Fn(&str, &str) -> Option<Const>,
    builtin: &dyn Fn(Span) -> Option<&'static str>,
) -> Result<Const, EvalError> {
    Eval {
        name,
        member,
        builtin,
    }
    .expr(expr)
}

struct Eval<'a> {
    name: &'a dyn Fn(&str) -> Option<Const>,
    member: &'a dyn Fn(&str, &str) -> Option<Const>,
    builtin: &'a dyn Fn(Span) -> Option<&'static str>,
}

/// A `float` result, rounded to `f32`; an error when it is not finite.
fn finite(value: f32, span: Span) -> Result<Const, EvalError> {
    if value.is_finite() {
        Ok(Const::Float(f64::from(value)))
    } else {
        Err(EvalError::Invalid(
            span,
            "this constant `float` is not finite".to_owned(),
        ))
    }
}

impl Eval<'_> {
    fn expr(&self, expr: &Expr) -> Result<Const, EvalError> {
        match expr {
            Expr::Int(value, span) => i32::try_from(*value).map(Const::Int).map_err(|_| {
                EvalError::Invalid(*span, "an integer literal must fit in 32 bits".to_owned())
            }),
            Expr::Bool(value, _) => Ok(Const::Int(i32::from(*value))),
            // Kept as written until an operation rounds it, so that a
            // literal prints as the source has it; one beyond the `f32`
            // range would be infinite in the game.
            Expr::Float(value, span) => {
                if (*value as f32).is_finite() {
                    Ok(Const::Float(*value))
                } else {
                    Err(EvalError::Invalid(
                        *span,
                        "this `float` literal is outside the `f32` range".to_owned(),
                    ))
                }
            }
            Expr::Str(text, _) => Ok(Const::Str(text.clone())),
            Expr::Name(ident) => (self.name)(&ident.name).ok_or(EvalError::Unknown),
            Expr::Field { base, name: field } => match &**base {
                Expr::Name(prefix) => {
                    (self.member)(&prefix.name, &field.name).ok_or(EvalError::Unknown)
                }
                _ => Err(EvalError::Unknown),
            },
            Expr::Unary {
                op,
                expr: inner,
                span,
            } => match (op, self.expr(inner)?) {
                (UnaryOp::Neg, Const::Int(value)) => value
                    .checked_neg()
                    .map(Const::Int)
                    .ok_or_else(|| overflow(*span)),
                (UnaryOp::Neg, Const::Float(value)) => Ok(Const::Float(-value)),
                (UnaryOp::Not, Const::Int(value)) => Ok(Const::Int(i32::from(value == 0))),
                _ => Err(EvalError::Unknown),
            },
            Expr::Binary { op, lhs, rhs, span } => self.binary(*op, lhs, rhs, *span),
            Expr::Call { args, span, .. } => match (self.builtin)(*span) {
                Some(name) => self.call(name, args, *span),
                None => Err(EvalError::Unknown),
            },
            _ => Err(EvalError::Unknown),
        }
    }

    fn binary(&self, op: BinaryOp, lhs: &Expr, rhs: &Expr, span: Span) -> Result<Const, EvalError> {
        let left = self.expr(lhs)?;
        // `&&` and `||` short-circuit, as at run time.
        match (op, &left) {
            (BinaryOp::And, Const::Int(0)) => return Ok(Const::Int(0)),
            (BinaryOp::Or, Const::Int(l)) if *l != 0 => return Ok(Const::Int(1)),
            _ => {}
        }
        let right = self.expr(rhs)?;
        match (left, right) {
            (Const::Int(l), Const::Int(r)) => match int_op(op, l, r) {
                Some(value) => Ok(Const::Int(value)),
                None if matches!(op, BinaryOp::Div | BinaryOp::Rem) && r == 0 => Err(
                    EvalError::Invalid(span, "division by zero in a constant".to_owned()),
                ),
                None => Err(overflow(span)),
            },
            (Const::Float(l), Const::Float(r)) => {
                let (l, r) = (l as f32, r as f32);
                let compare = |test: bool| Ok(Const::Int(i32::from(test)));
                match op {
                    // `Sum` starts from `0.0f`, which turns `-0.0` into `0.0`.
                    BinaryOp::Add => finite(0.0 + l + r, span),
                    BinaryOp::Sub => finite(l - r, span),
                    BinaryOp::Mul => finite(l * r, span),
                    BinaryOp::Div => finite(l / r, span),
                    BinaryOp::Rem => finite(l % r, span),
                    BinaryOp::Eq => compare(l == r),
                    BinaryOp::Ne => compare(l != r),
                    BinaryOp::Lt => compare(l < r),
                    BinaryOp::Le => compare(l <= r),
                    BinaryOp::Gt => compare(l > r),
                    BinaryOp::Ge => compare(l >= r),
                    BinaryOp::And | BinaryOp::Or => Err(EvalError::Unknown),
                }
            }
            (Const::Str(l), Const::Str(r)) => match op {
                BinaryOp::Eq => Ok(Const::Int(i32::from(l == r))),
                BinaryOp::Ne => Ok(Const::Int(i32::from(l != r))),
                _ => Err(EvalError::Unknown),
            },
            _ => Err(EvalError::Unknown),
        }
    }

    fn call(&self, name: &str, args: &[Expr], span: Span) -> Result<Const, EvalError> {
        let values = args
            .iter()
            .map(|arg| self.expr(arg))
            .collect::<Result<Vec<_>, _>>()?;
        let float = |value: &Const| match value {
            Const::Float(value) => Some(*value as f32),
            _ => None,
        };
        let floats: Option<Vec<f32>> = values.iter().map(float).collect();
        let ints: Option<Vec<i32>> = values
            .iter()
            .map(|value| match value {
                Const::Int(value) => Some(*value),
                _ => None,
            })
            .collect();
        match (name, floats.as_deref(), ints.as_deref()) {
            ("float", _, Some([i])) => finite(*i as f32, span),
            // An enum's value, or an `int` already.
            ("int", _, Some([i])) => Ok(Const::Int(*i)),
            ("int", Some([f]), _) => {
                let truncated = f64::from(*f).trunc();
                if truncated >= f64::from(i32::MIN) && truncated <= f64::from(i32::MAX) {
                    Ok(Const::Int(truncated as i32))
                } else {
                    Err(EvalError::Invalid(
                        span,
                        "`int(...)` of this constant is outside the `int` range".to_owned(),
                    ))
                }
            }
            ("abs", _, Some([i])) => i
                .checked_abs()
                .map(Const::Int)
                .ok_or_else(|| overflow(span)),
            ("abs", Some([f]), _) => finite(f.abs(), span),
            ("min", _, Some([a, b])) => Ok(Const::Int(*a.min(b))),
            ("max", _, Some([a, b])) => Ok(Const::Int(*a.max(b))),
            ("min", Some([a, b]), _) => finite(java_min(*a, *b), span),
            ("max", Some([a, b]), _) => finite(java_max(*a, *b), span),
            ("sqrt", Some([f]), _) => finite(f64::from(*f).sqrt() as f32, span),
            ("sin", Some([f]), _) => finite(game_sin(*f), span),
            ("cos", Some([f]), _) => finite(game_cos(*f), span),
            ("floor", Some([f]), _) => finite(f64::from(*f).floor() as f32, span),
            ("ceil", Some([f]), _) => finite(f64::from(*f).ceil() as i32 as f32, span),
            ("round", Some([f]), _) => finite(game_round(*f), span),
            ("truncate", Some([f]), _) => finite(f64::from(*f).trunc() as f32, span),
            ("pow", Some([base, exponent]), _) => {
                if *base == 0.0 && *exponent == 0.0 {
                    return finite(f32::NAN, span);
                }
                finite(f64::from(*base).powf(f64::from(*exponent)) as f32, span)
            }
            ("avg", Some(inputs), _) if !inputs.is_empty() => {
                let mut sum = 0.0f32;
                for input in inputs {
                    sum += input;
                }
                finite(sum / inputs.len() as f32, span)
            }
            _ => Err(EvalError::Unknown),
        }
    }
}

/// `Math.min(float, float)`: `-0.0` is less than `0.0`.
fn java_min(a: f32, b: f32) -> f32 {
    if a == b {
        if a.is_sign_negative() { a } else { b }
    } else if a < b {
        a
    } else {
        b
    }
}

/// `Math.max(float, float)`: `0.0` is greater than `-0.0`.
fn java_max(a: f32, b: f32) -> f32 {
    if a == b {
        if a.is_sign_positive() { a } else { b }
    } else if a > b {
        a
    } else {
        b
    }
}

fn overflow(span: Span) -> EvalError {
    EvalError::Invalid(span, "this constant overflows `int`".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sine_table_is_the_games() {
        assert_eq!(game_sin(0.0), 0.0);
        // A quarter turn is entry 16384, exactly 1.
        assert_eq!(game_sin(std::f32::consts::FRAC_PI_2), 1.0);
        assert_eq!(game_cos(0.0), 1.0);
        // Within one step of the table, 2π / 65536.
        for k in 0..64 {
            let x = k as f32 * 0.1 - 3.0;
            assert!((game_sin(x) - x.sin()).abs() < 1e-4);
            assert!((game_cos(x) - x.cos()).abs() < 1e-4);
        }
    }

    #[test]
    fn rounding_is_half_up_and_saturates() {
        assert_eq!(game_round(2.5), 3.0);
        assert_eq!(game_round(-2.5), -2.0);
        assert_eq!(game_round(0.5), 1.0);
        assert_eq!(game_round(-0.5), 0.0);
        assert_eq!(game_round(0.49999997), 0.0);
        assert_eq!(game_round(1e20), i32::MAX as f32);
    }

    #[test]
    fn int_division_and_modulo_are_floor_based() {
        assert_eq!(int_op(BinaryOp::Div, -7, 2), Some(-4));
        assert_eq!(int_op(BinaryOp::Rem, -7, 2), Some(1));
        assert_eq!(int_op(BinaryOp::Div, 7, -2), Some(-4));
        assert_eq!(int_op(BinaryOp::Rem, 7, -2), Some(-1));
        assert_eq!(int_op(BinaryOp::Div, i32::MIN, -1), None);
        assert_eq!(int_op(BinaryOp::Rem, 1, 0), None);
    }
}
