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
use crate::mir::Cond;
use crate::syntax::ast::{BinaryOp, UnaryOp};

/// `storage <id> <path>`: a value in NBT storage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Nbt {
    pub storage: String,
    pub path: String,
}

impl Nbt {
    pub(super) fn render(&self) -> String {
        format!("storage {} {}", self.storage, self.path)
    }
}

/// A float literal as SNBT text, always with a decimal point.
pub(super) fn render_float(value: f64) -> String {
    let text = format!("{value:?}");
    if text.contains(['.', 'e', 'E', 'n', 'i']) {
        text
    } else {
        format!("{text}.0")
    }
}

/// A string literal as SNBT text, in double quotes.
pub(super) fn snbt_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// `{a:{b:{c:<value>}}}` for the path `a.b.c`, for `execute if data`.
pub(super) fn nested_compound(path: &str, value: &str) -> String {
    let keys: Vec<&str> = path.split('.').collect();
    let mut out = value.to_owned();
    for key in keys.iter().rev() {
        out = format!("{{{key}:{out}}}");
    }
    out
}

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
    pub(super) fn float_provider(&mut self, fx: &mut FnLower, expr: &Expr) -> Lowered<String> {
        match expr {
            Expr::Float(value, _) => Ok(render_float(*value)),
            Expr::Unary {
                op: UnaryOp::Neg,
                expr: inner,
                ..
            } => {
                let inner = self.float_provider(fx, inner)?;
                Ok(format!("{{type:\"minecraft:negate\",input:{inner}}}"))
            }
            Expr::Binary { op, lhs, rhs, .. } => {
                let left = self.float_provider(fx, lhs)?;
                let right = self.float_provider(fx, rhs)?;
                Ok(match op {
                    BinaryOp::Add => format!("{{type:\"minecraft:add\",inputs:[{left},{right}]}}"),
                    BinaryOp::Mul => format!("{{type:\"minecraft:mul\",inputs:[{left},{right}]}}"),
                    BinaryOp::Sub => {
                        format!("{{type:\"minecraft:sub\",left:{left},right:{right}}}")
                    }
                    BinaryOp::Div => {
                        format!("{{type:\"minecraft:div\",left:{left},right:{right}}}")
                    }
                    BinaryOp::Rem => {
                        format!("{{type:\"minecraft:mod\",left:{left},right:{right}}}")
                    }
                    _ => {
                        return Err(self.error(expr.span(), "not a float expression", "here"));
                    }
                })
            }
            Expr::Call { callee, args, span } if self.is_builtin(fx, callee) => {
                let Expr::Name(name) = &**callee else {
                    unreachable!()
                };
                match (name.name.as_str(), args.as_slice()) {
                    ("float", [inner]) => {
                        let inner = self.debug_provider(fx, inner)?;
                        Ok(format!(
                            "{{type:\"minecraft:from_int\",input:{}}}",
                            inner.snbt
                        ))
                    }
                    (
                        kind @ ("sqrt" | "sin" | "cos" | "floor" | "ceil" | "round" | "truncate"
                        | "abs"),
                        [inner],
                    ) => {
                        let inner = self.float_provider(fx, inner)?;
                        Ok(format!("{{type:\"minecraft:{kind}\",input:{inner}}}"))
                    }
                    ("pow", [base, exponent]) => {
                        let base = self.float_provider(fx, base)?;
                        let exponent = self.float_provider(fx, exponent)?;
                        Ok(format!(
                            "{{type:\"minecraft:pow\",base:{base},exponent:{exponent}}}"
                        ))
                    }
                    (kind @ ("min" | "max" | "avg"), inputs) if !inputs.is_empty() => {
                        let mut parts = Vec::new();
                        for input in inputs {
                            parts.push(self.float_provider(fx, input)?);
                        }
                        Ok(format!(
                            "{{type:\"minecraft:{kind}\",inputs:[{}]}}",
                            parts.join(",")
                        ))
                    }
                    _ => Err(self.error(*span, "not a float expression", "here")),
                }
            }
            _ => match self.value(fx, expr)? {
                expr::Value::Nbt(place, Ty::Float) => Ok(storage_leaf(&place)),
                expr::Value::Float(value) => Ok(render_float(value)),
                _ => Err(self.error(expr.span(), "not a float expression", "here")),
            },
        }
    }

    /// `data modify storage <id> <path> set ...`: a float expression into
    /// a float place: a literal as a value, a float variable as a copy,
    /// anything else as one `compute`.
    pub(super) fn float_into(&mut self, fx: &mut FnLower, place: &Nbt, expr: &Expr) -> Lowered<()> {
        match expr {
            Expr::Float(value, _) => {
                fx.emit(Command::raw(format!(
                    "data modify {} set value {}f",
                    place.render(),
                    render_float(*value)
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
                        render_float(value)
                    )));
                    Ok(())
                }
                _ => Err(self.error(expr.span(), "not a float expression", "here")),
            },
            Expr::Call { callee, .. } if !self.is_builtin(fx, callee) => {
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
                fx.emit(Command::raw(format!(
                    "data modify {} set compute default float {provider}",
                    place.render()
                )));
                Ok(())
            }
        }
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
                    snbt_string(&text)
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
        if let Some(value) = self.const_int(Some(fx), expr) {
            fx.emit(Command::raw(format!(
                "data modify {} set value {value}",
                place.render()
            )));
            return Ok(());
        }
        if let expr::Value::Nbt(source, Ty::Int | Ty::Bool) = self.value(fx, expr)? {
            if source != *place {
                fx.emit(Command::raw(format!(
                    "data modify {} set from {}",
                    place.render(),
                    source.render()
                )));
            }
            return Ok(());
        }
        let score = self.score(fx, expr)?;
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
        let left = self.float_provider(fx, lhs)?;
        let right = self.float_provider(fx, rhs)?;
        let (test, negated) = match op {
            BinaryOp::Eq => (right, false),
            BinaryOp::Ne => (right, true),
            BinaryOp::Ge => (format!("{{min:{right}}}"), false),
            BinaryOp::Lt => (format!("{{min:{right}}}"), true),
            BinaryOp::Le => (format!("{{max:{right}}}"), false),
            BinaryOp::Gt => (format!("{{max:{right}}}"), true),
            _ => return Err(self.error(lhs.span(), "not a comparison", "here")),
        };
        let predicate =
            format!("{{type:\"minecraft:float_value_check\",value:{left},test:{test}}}");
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
            nested_compound(&place.path, &snbt_string(&text))
        ));
        Ok(expr::Test {
            conds: vec![(cond, op == BinaryOp::Ne)],
        })
    }
}

/// `{type:"minecraft:storage",storage:"<id>",path:"<path>"}`
pub(super) fn storage_leaf(place: &Nbt) -> String {
    format!(
        "{{type:\"minecraft:storage\",storage:\"{}\",path:\"{}\"}}",
        place.storage, place.path
    )
}
