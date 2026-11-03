//! Values in NBT storage (design 3.4, D16, D18): `nbt` globals and locals
//! at static paths of `<ns>:seam`, `float` arithmetic as float providers,
//! and the string operations that need no macro.
//!
//! Verified on a 26.3 server (`tools/scenarios/facts-float.txt`): `data
//! modify ... set compute default float` writes a float tag; `add`, `mul`,
//! `min`, `max`, `avg` take `inputs`, `sub`, `div`, `mod` take `left` and
//! `right`, `pow` takes `base` and `exponent`, the rest take `input`;
//! `from_int` reads a score inside a float provider, a `storage` leaf reads
//! an int tag as a float, `from_float` truncates toward zero, and
//! `float_value_check` takes a provider as `test`, `test.min` or
//! `test.max`. `data get` on a string yields its length, and `execute if
//! data storage <id> {<path>:"<text>"}` compares it with a literal.

use super::*;
use seam_mir::mir::Cond;
use seam_syntax::ast::{BinaryOp, UnaryOp};

pub(super) use seam_mc::Nbt;

/// The zero of a type, for a global without an initializer.
pub(super) fn zero_of(ty: &Ty) -> &'static str {
    match ty {
        Ty::Float => "0.0f",
        Ty::Str => "\"\"",
        _ => "0",
    }
}

impl Lowerer<'_> {
    /// The float provider of an expression, as SNBT. A float `nbt` value is
    /// a `storage` leaf, a score inside `float(...)` a `from_int` leaf.
    pub(super) fn float_provider(&mut self, fx: &mut FnLower, expr: &Expr) -> Lowered<Provider> {
        // In a copy of a `const for`, a constant part of the expression is
        // its value; one that has none there is recorded by `fold_in` and
        // reported as the copy's error (#18).
        if fx.unrolling > 0 {
            if matches!(expr, Expr::Float(..)) {
                let _ = self.fold_in(fx, expr);
            } else if let Some(expr::Value::Float(value)) = self.const_value(fx, expr) {
                return Ok(Provider::Float(value));
            }
        }
        match expr {
            Expr::Float(value, _) => Ok(Provider::Float(*value)),
            Expr::Unary {
                op: UnaryOp::Neg,
                expr: inner,
                ..
            } => {
                let inner = self.float_provider(fx, inner)?;
                Ok(Provider::unary("negate", inner))
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                let left = self.float_provider(fx, lhs)?;
                let right = self.float_provider(fx, rhs)?;
                let kind = match op {
                    BinaryOp::Add => "add",
                    BinaryOp::Mul => "mul",
                    BinaryOp::Sub => "sub",
                    BinaryOp::Div => "div",
                    BinaryOp::Rem => "mod",
                    _ => {
                        return Err(self.error(expr.span(), "not a float expression", "here"));
                    }
                };
                Ok(Provider::binary(kind, left, right))
            }
            Expr::Call { args, span, .. } if self.builtin_at(*span).is_some() => {
                let name = self.builtin_at(*span).expect("a built-in");
                match (name, args.as_slice()) {
                    ("float", [inner]) => {
                        let inner = self.debug_provider(fx, inner)?;
                        Ok(Provider::unary("from_int", inner))
                    }
                    (
                        kind @ ("sqrt" | "sin" | "cos" | "floor" | "ceil" | "round" | "truncate"
                        | "abs"),
                        [inner],
                    ) => {
                        let inner = self.float_provider(fx, inner)?;
                        Ok(Provider::unary(kind, inner))
                    }
                    ("pow", [base, exponent]) => {
                        let base = self.float_provider(fx, base)?;
                        let exponent = self.float_provider(fx, exponent)?;
                        Ok(Provider::pow(base, exponent))
                    }
                    (kind @ ("min" | "max" | "avg"), inputs) if !inputs.is_empty() => {
                        let mut parts = Vec::new();
                        for input in inputs {
                            parts.push(self.float_provider(fx, input)?);
                        }
                        Ok(Provider::inputs(kind, parts))
                    }
                    _ => Err(self.error(*span, "not a float expression", "here")),
                }
            }
            _ => match self.value(fx, expr)? {
                expr::Value::Nbt(place, Ty::Float) => Ok(Provider::storage(&place)),
                expr::Value::Float(value) => Ok(Provider::Float(value)),
                _ => Err(self.error(expr.span(), "not a float expression", "here")),
            },
        }
    }

    /// `data modify storage <id> <path> set ...`: a float expression into
    /// a float place: a literal as a value, a float variable as a copy,
    /// anything else as one `compute`.
    pub(super) fn float_into(&mut self, fx: &mut FnLower, place: &Nbt, expr: &Expr) -> Lowered<()> {
        // In a copy of a `const for`, a constant expression is its value,
        // and a literal beyond the `f32` range an error of the copy.
        if fx.unrolling > 0 && matches!(expr, Expr::Float(..)) {
            let _ = self.fold_in(fx, expr);
        }
        if fx.unrolling > 0
            && !matches!(expr, Expr::Float(..))
            && let Some(expr::Value::Float(value)) = self.const_value(fx, expr)
        {
            // Printed as a constant outside a copy is, so that the game
            // rounds the same digits to the same `f32`.
            fx.emit(Command::raw(format!(
                "data modify {} set value {}f",
                place.render(),
                snbt::float(value)
            )));
            return Ok(());
        }
        match expr {
            Expr::Float(value, _) => {
                fx.emit(Command::raw(format!(
                    "data modify {} set value {}f",
                    place.render(),
                    snbt::float(*value)
                )));
                Ok(())
            }
            Expr::Name(_) | Expr::Field { .. } | Expr::Old(..) => match self.value(fx, expr)? {
                expr::Value::Nbt(source, Ty::Float) => {
                    if source != *place {
                        fx.emit(Command::raw(format!(
                            "data modify {} set from {}",
                            place.render(),
                            source.render()
                        )));
                    }
                    Ok(())
                }
                expr::Value::Float(value) => {
                    fx.emit(Command::raw(format!(
                        "data modify {} set value {}f",
                        place.render(),
                        snbt::float(value)
                    )));
                    Ok(())
                }
                _ => Err(self.error(expr.span(), "not a float expression", "here")),
            },
            Expr::Call { span, .. } if self.builtin_at(*span).is_none() => {
                // A function's result: a copy of its result place.
                match self.value(fx, expr)? {
                    expr::Value::Nbt(source, Ty::Float) => {
                        fx.emit(Command::raw(format!(
                            "data modify {} set from {}",
                            place.render(),
                            source.render()
                        )));
                        Ok(())
                    }
                    _ => Err(self.error(expr.span(), "not a float expression", "here")),
                }
            }
            _ => {
                let provider = self.float_provider(fx, expr)?;
                // The watch goes first: the store may write a place the
                // provider reads (`f = f * 2.0`).
                if self.profile == Profile::Debug && self.is_float_arithmetic(expr) {
                    self.watch_float(fx, &provider, expr)?;
                }
                fx.emit(Command::raw(format!(
                    "data modify {} set compute default float {}",
                    place.render(),
                    provider.render()
                )));
                Ok(())
            }
        }
    }

    /// The debug watch of a float result (#40, D29): `data modify ... set
    /// compute float` stores `0.0f` and succeeds when the result is not
    /// finite (2.2), so the same provider, which has no side effects, is
    /// evaluated once more by `/compute float`, which fails on it, into the
    /// `ok` flag; the scale 0 keeps a large finite value inside the int
    /// range the command stores. A 0 flag calls the report. It runs before
    /// the store, which may change what the provider reads (#245).
    fn watch_float(&mut self, fx: &mut FnLower, provider: &Provider, expr: &Expr) -> Lowered<()> {
        let ok = fx.ok_flag();
        let report = self.float_report(fx, expr)?;
        fx.emit(
            Command::raw(format!("compute default float {} 0", provider.render()))
                .with(Modifier::store_success(&ok)),
        );
        fx.emit(Command::new(Body::Call(report)).with(Modifier::If(expr::matches(&ok, "0"))));
        Ok(())
    }

    /// Whether a float expression can produce a result that is not finite
    /// from finite inputs: an operator (an overflow, a division or a
    /// modulo by zero), `sqrt` (of a negative), `pow` (an overflow, a
    /// negative base), `avg` (its sum overflows), or a negation or another
    /// built-in applied to such an expression. A copy, a literal, `-f`,
    /// `float(i)`, `floor(f)` and the like add nothing to watch.
    pub(super) fn is_float_arithmetic(&self, expr: &Expr) -> bool {
        if !self.is_float(expr) {
            return false;
        }
        match expr {
            Expr::Binary { .. } => true,
            Expr::Unary {
                op: UnaryOp::Neg,
                expr: inner,
                ..
            } => self.is_float_arithmetic(inner),
            Expr::Call { args, span, .. } => match self.builtin_at(*span) {
                Some("sqrt" | "pow" | "avg") => true,
                Some("float") | None => false,
                Some(_) => args.iter().any(|arg| self.is_float_arithmetic(arg)),
            },
            _ => false,
        }
    }

    /// One side of a float comparison as a provider. In a debug build a
    /// side that computes is evaluated into a temporary first, where the
    /// result is watched, since the predicate would compare a result that
    /// is not finite as `0.0` without a trace (2.2).
    fn float_operand(&mut self, fx: &mut FnLower, expr: &Expr) -> Lowered<Provider> {
        if self.profile == Profile::Debug && self.is_float_arithmetic(expr) {
            let temp = fx.nbt_temp();
            self.float_into(fx, &temp, expr)?;
            return Ok(Provider::storage(&temp));
        }
        self.float_provider(fx, expr)
    }

    /// A string expression into a string place: a literal as a value, a
    /// string variable as a copy; anything else is not in this version
    /// (D18: no concatenation).
    pub(super) fn string_into(
        &mut self,
        fx: &mut FnLower,
        place: &Nbt,
        expr: &Expr,
    ) -> Lowered<()> {
        match self.value(fx, expr)? {
            expr::Value::Str(text) => {
                fx.emit(Command::raw(format!(
                    "data modify {} set value {}",
                    place.render(),
                    snbt::string(&text)
                )));
                Ok(())
            }
            expr::Value::Nbt(source, Ty::Str) => {
                if source != *place {
                    fx.emit(Command::raw(format!(
                        "data modify {} set from {}",
                        place.render(),
                        source.render()
                    )));
                }
                Ok(())
            }
            _ => Err(self.error(
                expr.span(),
                "a string is assigned from a literal or another string; concatenation is not in this version",
                "here",
            )),
        }
    }

    /// An `int` or `bool` expression into an `nbt` place: a constant as a
    /// value, anything else through a score, `execute store result storage
    /// ... int 1`.
    pub(super) fn int_into_nbt(
        &mut self,
        fx: &mut FnLower,
        place: &Nbt,
        expr: &Expr,
    ) -> Lowered<()> {
        if let Some(value) = self.const_int(fx, expr) {
            fx.emit(Command::raw(format!(
                "data modify {} set value {value}",
                place.render()
            )));
            return Ok(());
        }
        // Lowered once: a value that is not already in NBT goes through a
        // score, without lowering the expression a second time.
        let value = self.value(fx, expr)?;
        if let expr::Value::Nbt(source, Ty::Int | Ty::Bool) = &value {
            if source != place {
                fx.emit(Command::raw(format!(
                    "data modify {} set from {}",
                    place.render(),
                    source.render()
                )));
            }
            return Ok(());
        }
        let score = self.value_score(fx, value, expr.span())?;
        fx.emit(Command::raw(format!(
            "execute store result {} int 1 run scoreboard players get {}",
            place.render(),
            score.render()
        )));
        Ok(())
    }

    /// An expression of any type into an `nbt` place of that type.
    pub(super) fn lower_into_nbt(
        &mut self,
        fx: &mut FnLower,
        place: &Nbt,
        ty: &Ty,
        expr: &Expr,
    ) -> Lowered<()> {
        match ty {
            Ty::Float => self.float_into(fx, place, expr),
            Ty::Str => self.string_into(fx, place, expr),
            _ => self.int_into_nbt(fx, place, expr),
        }
    }

    /// `execute store result score <temp> run data get storage ...`: an
    /// `int` or `bool` in NBT read into a register.
    pub(super) fn nbt_into_score(&mut self, fx: &mut FnLower, place: &Nbt) -> Score {
        let temp = fx.temp();
        fx.emit(Command::raw(format!(
            "execute store result score {} run data get {}",
            temp.render(),
            place.render()
        )));
        temp
    }

    /// A float comparison as one `float_value_check` predicate (negated
    /// for the strict forms and `!=`, since the ranges are closed).
    pub(super) fn float_comparison(
        &mut self,
        fx: &mut FnLower,
        op: BinaryOp,
        lhs: &Expr,
        rhs: &Expr,
    ) -> Lowered<expr::Test> {
        let left = self.float_operand(fx, lhs)?;
        let right = self.float_operand(fx, rhs)?;
        let Some(cmp) = cmp_of(op) else {
            return Err(self.error(lhs.span(), "not a comparison", "here"));
        };
        let (predicate, negated) = seam_mc::provider::float_value_check(&left, cmp, &right);
        Ok(expr::Test {
            conds: vec![(Cond::Predicate(predicate), negated)],
        })
    }

    /// `s == "literal"` as `execute if data storage <id> {<path>:"literal"}`.
    pub(super) fn string_comparison(
        &mut self,
        fx: &mut FnLower,
        op: BinaryOp,
        lhs: &Expr,
        rhs: &Expr,
    ) -> Lowered<expr::Test> {
        let left = self.value(fx, lhs)?;
        let right = self.value(fx, rhs)?;
        let (place, text) = match (left, right) {
            (expr::Value::Nbt(place, Ty::Str), expr::Value::Str(text))
            | (expr::Value::Str(text), expr::Value::Nbt(place, Ty::Str)) => (place, text),
            (expr::Value::Str(a), expr::Value::Str(b)) => {
                let temp = fx.temp();
                fx.emit(expr::set(&temp, i32::from(a == b)));
                return Ok(expr::Test {
                    conds: vec![(expr::matches(&temp, "1"), op == BinaryOp::Ne)],
                });
            }
            _ => {
                return Err(self.error(
                    lhs.span(),
                    "a string compares with a literal; two strings cannot be compared in this version",
                    "here",
                ));
            }
        };
        let cond = Cond::Raw(format!(
            "data storage {} {}",
            place.storage,
            snbt::nested_compound(&place.path, &snbt::string(&text))
        ));
        Ok(expr::Test {
            conds: vec![(cond, op == BinaryOp::Ne)],
        })
    }
}
