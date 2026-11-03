//! Rendering selectors into vanilla syntax (`docs/syntax.md` section 8).

use super::*;
use seam_mc::Bound;
use seam_mc::selector::ScoreTest;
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
            parts.extend(self.class_parts(class, matches!(var, 'e' | 'n')));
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
                SelectorArg::Compare { key, value, .. }
                    if seam_mc::selector::POINT_KEYS.contains(&key.name.as_str()) =>
                {
                    // `x = X0 + 16`: one number, folded (#88).
                    let value = self.selector_bound(value)?;
                    parts.push(format!("{}={}", key.name, render_point(value)));
                }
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
                    // Vanilla refuses to read a range whose low end is above
                    // its high end, and the function would not load; a
                    // rotation's range wraps instead (`FloatDegrees`).
                    let rotation = matches!(key.name.as_str(), "x_rotation" | "y_rotation");
                    let end = |bound: Bound, strict: bool, step: f64| match bound {
                        Bound::Int(value) if strict => f64::from(value) + step,
                        Bound::Int(value) => f64::from(value),
                        Bound::Float(value) => value,
                    };
                    if !rotation
                        && end(lo, *low_op == BinaryOp::Lt, 1.0)
                            > end(hi, *high_op == BinaryOp::Lt, -1.0)
                    {
                        return Err(self.error(
                            key.span,
                            "this selector matches no entity",
                            "no value lies in this range",
                        ));
                    }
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
                SelectorArg::Vanilla {
                    key,
                    value: SelValue::Name(ident),
                } if seam_mc::selector::POINT_KEYS.contains(&key.name.as_str()) => {
                    // `x = X0`: the constant the checker folded at the name.
                    let text = match self.checked.const_at(ident.span) {
                        Some(seam_check::Const::Int(value)) => value.to_string(),
                        Some(seam_check::Const::Float(value)) => render_point(Bound::Float(*value)),
                        _ => {
                            return Err(self.error(
                                ident.span,
                                "a selector's position needs a constant",
                                "not constant",
                            ));
                        }
                    };
                    parts.push(format!("{}={text}", key.name));
                }
                SelectorArg::Vanilla { key, value } => {
                    parts.push(format!("{}={}", key.name, render_value(value)));
                }
            }
        }
        if !scores.is_empty() {
            let tests: Option<Vec<ScoreTest>> = scores
                .iter()
                .map(|entry| {
                    let (objective, range) = entry.split_once('=')?;
                    let (low, high) = seam_mc::range::parse_int_range(range)?;
                    Some(ScoreTest {
                        objective: objective.to_owned(),
                        low,
                        high,
                    })
                })
                .collect();
            // Each objective once: vanilla keeps only the last test of an
            // objective written twice.
            let arg = match tests {
                Some(tests) => seam_mc::selector::scores_arg(&tests).ok_or_else(|| {
                    self.error(
                        span,
                        "this selector matches no entity",
                        "its score tests leave no value",
                    )
                })?,
                None => format!("scores={{{}}}", scores.join(",")),
            };
            parts.push(arg);
        }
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

/// One number of a point key: an integer as is, a float in the shortest
/// form that reads back the same (`32`, `0.5`, `-1.5`).
fn render_point(bound: Bound) -> String {
    match bound {
        Bound::Int(value) => value.to_string(),
        Bound::Float(value) => {
            if value.fract() == 0.0 && value.abs() < 1e15 {
                format!("{}", value as i64)
            } else {
                format!("{value}")
            }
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
