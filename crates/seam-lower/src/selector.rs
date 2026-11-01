//! Rendering selectors into vanilla syntax (`docs/syntax.md` section 8).

use super::*;
use seam_mc::Bound;
use seam_syntax::ast::{BinaryOp, SelValue, SelectorArg};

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
                parts.push(format!("type={}", seam_mc::selector::type_arg(vanilla)));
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
                    let value = self.selector_bound(value)?;
                    let range = cmp_of(*op)
                        .filter(|cmp| *cmp != Cmp::Ne)
                        .and_then(|cmp| seam_mc::range::bound(cmp, value));
                    let Some(range) = range else {
                        return Err(self.error(
                            key.span,
                            "unsupported selector comparison",
                            "here",
                        ));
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
                    let lo = self.selector_bound(low)?;
                    let hi = self.selector_bound(high)?;
                    let range = seam_mc::range::between(
                        lo,
                        *low_op == BinaryOp::Lt,
                        hi,
                        *high_op == BinaryOp::Lt,
                    );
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
    fn selector_bound(&mut self, expr: &Expr) -> Lowered<Bound> {
        if let Some(value) = self.const_int(expr) {
            return Ok(Bound::Int(value));
        }
        match self.const_value(expr) {
            Some(expr::Value::Float(value)) => Ok(Bound::Float(value)),
            _ => Err(self.unsupported(expr.span(), "a run-time value in a selector")),
        }
    }
}

fn render_value(value: &SelValue) -> String {
    match value {
        SelValue::Name(name) => name.name.clone(),
        SelValue::Resource(resource) => resource.render(),
        SelValue::Int(value) => value.to_string(),
        SelValue::Float(value) => value.to_string(),
        SelValue::Str(text) => snbt::string(text),
        SelValue::Not(inner) => format!("!{}", render_value(inner)),
        SelValue::Nbt(text) => text.clone(),
    }
}
