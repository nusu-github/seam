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
                    let value = self.selector_int(fx, value)?;
                    let range = match op {
                        BinaryOp::Eq => value.to_string(),
                        BinaryOp::Le => format!("..{value}"),
                        BinaryOp::Lt => format!("..{}", value - 1),
                        BinaryOp::Ge => format!("{value}.."),
                        BinaryOp::Gt => format!("{}..", value + 1),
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
                    let mut lo = self.selector_int(fx, low)?;
                    let mut hi = self.selector_int(fx, high)?;
                    if matches!(low_op, BinaryOp::Lt) {
                        lo += 1;
                    }
                    if matches!(high_op, BinaryOp::Lt) {
                        hi -= 1;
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
    fn selector_int(&mut self, fx: &FnLower, expr: &Expr) -> Lowered<i32> {
        match self.const_int(Some(fx), expr) {
            Some(value) => Ok(value),
            None => Err(self.unsupported(expr.span(), "a run-time value in a selector")),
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
