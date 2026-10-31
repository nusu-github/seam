//! Rendering selectors into vanilla syntax (`docs/syntax.md` section 8).

use super::*;
use crate::syntax::ast::{BinaryOp, SelValue, SelectorArg};

impl Lowerer<'_> {
    /// `@e[Boss, enraged, hp <= 100, distance <= 10]` to
    /// `@e[type=zombie,tag=Boss,tag=enraged,scores={hp=..100},distance=..10]`.
    pub(super) fn selector(
        &mut self,
        fx: &FnLower,
        var: char,
        args: &[SelectorArg],
        span: Span,
    ) -> Lowered<String> {
        let symbols = &self.checked.symbols;
        let mut class = None;
        for arg in args {
            if let SelectorArg::Name(ident) = arg
                && let Some(id) = symbols.class_named(&ident.name)
            {
                class = Some(id);
            }
        }
        let mut parts: Vec<String> = Vec::new();
        let mut scores: Vec<String> = Vec::new();
        if let Some(class) = class
            && !symbols.class(class).builtin
        {
            if matches!(var, 'e' | 'n')
                && let Some(vanilla) = symbols.vanilla_type(class)
            {
                parts.push(format!(
                    "type={}",
                    vanilla.strip_prefix("minecraft:").unwrap_or(vanilla)
                ));
            }
            parts.push(format!("tag={}", self.scoped(&symbols.class(class).name)));
        }
        let field_class = class.unwrap_or(match var {
            'a' | 'p' | 'r' => symbols.player(),
            's' => fx.this.unwrap_or(symbols.entity()),
            _ => symbols.entity(),
        });
        for arg in args {
            match arg {
                SelectorArg::Name(ident) => {
                    if symbols.class_named(&ident.name).is_some() {
                        continue;
                    }
                    parts.push(format!("tag={}", ident.name));
                }
                SelectorArg::Not(ident) => parts.push(format!("tag=!{}", ident.name)),
                SelectorArg::Compare { key, op, value } => {
                    let value = self.selector_bound(fx, value)?;
                    let range = match (op, value) {
                        (BinaryOp::Eq, value) => value.to_string(),
                        (BinaryOp::Le, value) => format!("..{value}"),
                        (BinaryOp::Lt, Bound::Int(value)) => format!("..{}", value - 1),
                        (BinaryOp::Ge, value) => format!("{value}.."),
                        (BinaryOp::Gt, Bound::Int(value)) => format!("{}..", value + 1),
                        _ => {
                            return Err(self.error(
                                key.span,
                                "unsupported selector comparison",
                                "here",
                            ));
                        }
                    };
                    if symbols.field(field_class, &key.name).is_some() {
                        scores.push(format!("{}={range}", key.name));
                    } else {
                        parts.push(format!("{}={range}", key.name));
                    }
                }
                SelectorArg::Between {
                    low,
                    low_op,
                    key,
                    high_op,
                    high,
                } => {
                    let mut lo = self.selector_bound(fx, low)?;
                    let mut hi = self.selector_bound(fx, high)?;
                    if let (BinaryOp::Lt, Bound::Int(value)) = (low_op, &mut lo) {
                        *value += 1;
                    }
                    if let (BinaryOp::Lt, Bound::Int(value)) = (high_op, &mut hi) {
                        *value -= 1;
                    }
                    let range = format!("{lo}..{hi}");
                    if symbols.field(field_class, &key.name).is_some() {
                        scores.push(format!("{}={range}", key.name));
                    } else {
                        parts.push(format!("{}={range}", key.name));
                    }
                }
                SelectorArg::Vanilla { key, value } => {
                    parts.push(format!("{}={}", key.name, render_value(value)));
                }
            }
        }
        if !scores.is_empty() {
            parts.push(format!("scores={{{}}}", scores.join(",")));
        }
        let _ = span;
        Ok(if parts.is_empty() {
            format!("@{var}")
        } else {
            format!("@{var}[{}]", parts.join(","))
        })
    }

    /// Selector arguments are compile-time constants in this version.
    fn selector_bound(&mut self, fx: &FnLower, expr: &Expr) -> Lowered<Bound> {
        if let Some(value) = self.const_int(Some(fx), expr) {
            return Ok(Bound::Int(value));
        }
        match self.const_value(Some(fx), expr) {
            Some(expr::Value::Float(value)) => Ok(Bound::Float(value)),
            _ => Err(self.unsupported(expr.span(), "a run-time value in a selector")),
        }
    }
}

/// A selector range's bound: `distance` and the like take a fraction.
#[derive(Clone, Copy)]
enum Bound {
    Int(i32),
    Float(f64),
}

impl std::fmt::Display for Bound {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Bound::Int(value) => write!(f, "{value}"),
            Bound::Float(value) => write!(f, "{value}"),
        }
    }
}

fn render_value(value: &SelValue) -> String {
    match value {
        SelValue::Name(name) => name.name.clone(),
        SelValue::Resource(resource) => resource.render(),
        SelValue::Int(value) => value.to_string(),
        SelValue::Float(value) => value.to_string(),
        SelValue::Str(text) => format!("\"{}\"", text.replace('"', "\\\"")),
        SelValue::Not(inner) => format!("!{}", render_value(inner)),
        SelValue::Nbt(text) => text.clone(),
    }
}
