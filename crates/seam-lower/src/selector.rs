//! Rendering selectors into vanilla syntax (`docs/language/selectors.md`).

use super::*;
use seam_mc::Bound;
use seam_mc::range::KeyRangeError;
use seam_mc::selector::ScoreTest;
use seam_syntax::ast::{BinaryOp, SelValue, SelectorArg};

/// A selector's arguments as they are gathered. Vanilla reads one `scores`
/// with each objective once and refuses a range key written twice, so the
/// tests of each are intersected into one argument.
#[derive(Default)]
struct Args {
    parts: Vec<String>,
    scores: Vec<ScoreTest>,
    ranges: Vec<KeyRange>,
}

/// The tests of one vanilla range key so far, intersected.
struct KeyRange {
    key: String,
    /// Where it was last tested.
    span: Span,
    /// Its place in `Args::parts`, held by an empty string until the end.
    slot: usize,
    low: Option<f64>,
    high: Option<f64>,
}

impl Lowerer<'_> {
    /// `@e[Boss, enraged, hp <= 100, distance <= 10]` to
    /// `@e[type=zombie,tag=Boss,tag=enraged,distance=..10,scores={hp=..100}]`.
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
        let mut out = Args::default();
        if let Some(class) = class
            && !symbols.class(class).builtin
        {
            out.parts
                .extend(self.class_parts(class, matches!(var, 'e' | 'n')));
        }
        let field_class = class.unwrap_or(match var {
            'a' | 'p' | 'r' => symbols.player(),
            's' => fx.this.unwrap_or(symbols.entity()),
            _ => symbols.entity(),
        });
        // A tag field's tag, its `in "..."` name when it has one (D47); a
        // name no field declares is another pack's tag, as written.
        let tag = |ident: &Ident| match symbols.field(field_class, &ident.name) {
            Some(field) if field.kind == FieldKind::Tag => field.physical.clone(),
            _ => ident.name.clone(),
        };
        for arg in args {
            match arg {
                SelectorArg::Name(ident) => {
                    if symbols.class_named(&ident.name).is_some() {
                        continue;
                    }
                    out.parts.push(format!("tag={}", tag(ident)));
                }
                SelectorArg::Not(ident) => out.parts.push(format!("tag=!{}", tag(ident))),
                SelectorArg::Compare { key, value, .. }
                    if seam_mc::selector::POINT_KEYS.contains(&key.name.as_str()) =>
                {
                    // `x = X0 + 16`: one number, folded (#88).
                    let value = self.selector_bound(fx, value)?;
                    out.parts
                        .push(format!("{}={}", key.name, render_point(value)));
                }
                SelectorArg::Compare { key, op, value } => {
                    let value = self.selector_bound(fx, value)?;
                    let int = matches!(value, Bound::Int(_));
                    let value = number(value);
                    let ends = match cmp_of(*op) {
                        Some(Cmp::Eq) => Some((Some(value), Some(value))),
                        Some(Cmp::Le) => Some((None, Some(value))),
                        Some(Cmp::Ge) => Some((Some(value), None)),
                        Some(Cmp::Lt) if int => Some((None, Some(value - 1.0))),
                        Some(Cmp::Gt) if int => Some((Some(value + 1.0), None)),
                        _ => None,
                    };
                    let Some((low, high)) = ends else {
                        return Err(self.error(
                            key.span,
                            "unsupported selector comparison",
                            "here",
                        ));
                    };
                    self.key_test(field_class, key, low, high, &mut out)?;
                }
                SelectorArg::Between {
                    low,
                    low_op,
                    key,
                    high_op,
                    high,
                } => {
                    let low = end(self.selector_bound(fx, low)?, *low_op == BinaryOp::Lt, 1.0);
                    let high = end(
                        self.selector_bound(fx, high)?,
                        *high_op == BinaryOp::Lt,
                        -1.0,
                    );
                    // Vanilla refuses to read a range whose low end is above
                    // its high end, and the function would not load; a
                    // rotation's range is the arc across 180 instead
                    // (`FloatDegrees`).
                    if !is_rotation(&key.name) && low > high {
                        return Err(self.error(
                            key.span,
                            "this selector matches no entity",
                            "no value lies in this range",
                        ));
                    }
                    self.key_test(field_class, key, Some(low), Some(high), &mut out)?;
                }
                SelectorArg::Vanilla {
                    key,
                    value: SelValue::Name(ident),
                } if seam_mc::selector::POINT_KEYS.contains(&key.name.as_str()) => {
                    // `x = X0`: the constant the checker folded at the
                    // name, or a constant of the current copy of a `const
                    // for` (`x = i`).
                    let value = match fx.lookup(&ident.name) {
                        Some(Var::Const(value)) => Some(seam_check::Const::Int(*value)),
                        Some(Var::ConstFloat(value)) => Some(seam_check::Const::Float(*value)),
                        _ => self.checked.const_at(ident.span).cloned(),
                    };
                    let text = match value {
                        Some(seam_check::Const::Int(value)) => value.to_string(),
                        Some(seam_check::Const::Float(value)) => render_point(Bound::Float(value)),
                        _ => {
                            return Err(self.error(
                                ident.span,
                                "a selector's position needs a constant",
                                "not constant",
                            ));
                        }
                    };
                    out.parts.push(format!("{}={text}", key.name));
                }
                SelectorArg::Vanilla {
                    key,
                    value: SelValue::Nbt(text),
                } if key.name == "scores" => {
                    // One `scores` with the score fields' tests.
                    let Some(tests) = seam_mc::selector::score_tests(text) else {
                        return Err(self.error(
                            key.span,
                            "vanilla cannot read this `scores` value",
                            "expected `{objective=range, ...}` with int ranges",
                        ));
                    };
                    out.scores.extend(tests);
                }
                // `limit = N`, `limit = i`: the constant's value.
                SelectorArg::Vanilla {
                    key,
                    value: SelValue::Name(ident),
                } if key.name == "limit" => {
                    let value = match fx.lookup(&ident.name) {
                        Some(Var::Const(value)) => Some(*value),
                        _ => self.checked.const_int(ident.span),
                    };
                    match value {
                        Some(value) if value >= 1 => out.parts.push(format!("limit={value}")),
                        Some(_) => {
                            return Err(self.error(key.span, "`limit` is at least 1", "value"));
                        }
                        None => {
                            return Err(self.error(
                                ident.span,
                                "`limit` takes an `int` constant",
                                "not constant",
                            ));
                        }
                    }
                }
                SelectorArg::Vanilla { key, value } => {
                    out.parts
                        .push(format!("{}={}", key.name, render_value(value)));
                }
            }
        }
        for range in std::mem::take(&mut out.ranges) {
            let text = match seam_mc::range::key_range(&range.key, range.low, range.high) {
                Ok(text) => text,
                Err(KeyRangeError::Empty) => {
                    return Err(self.error(
                        range.span,
                        "this selector matches no entity",
                        "no value lies in this range",
                    ));
                }
                Err(KeyRangeError::Beyond { low, high }) => {
                    let note = if range.key == "y_rotation" {
                        "vanilla reads a yaw wrapped into -180..180, where 180 and -180 are one direction; a range from a higher to a lower end is the arc across 180, as in `170 <= y_rotation <= -170`"
                    } else {
                        "the game keeps an entity's pitch in -90..90"
                    };
                    self.errors.push(
                        Diagnostic::error(format!("`{}` lies in {low}..{high}", range.key))
                            .with_label(range.span, "this range reaches beyond it")
                            .with_note(note),
                    );
                    return Err(Failed);
                }
            };
            out.parts[range.slot] =
                text.map_or(String::new(), |text| format!("{}={text}", range.key));
        }
        // Each objective once: vanilla keeps only the last test of an
        // objective written twice.
        if !out.scores.is_empty() {
            let arg = seam_mc::selector::scores_arg(&out.scores).ok_or_else(|| {
                self.error(
                    span,
                    "this selector matches no entity",
                    "its score tests leave no value",
                )
            })?;
            out.parts.push(arg);
        }
        out.parts.retain(|part| !part.is_empty());
        Ok(if out.parts.is_empty() {
            format!("@{var}")
        } else {
            format!("@{var}[{}]", out.parts.join(","))
        })
    }

    /// The test `low <= key <= high`, either end open: a score field's goes
    /// among the score tests, a vanilla range key's intersects the key's
    /// earlier tests. A rotation's range may be an arc across 180, which a
    /// second test could cut in two, so a rotation key is tested once.
    fn key_test(
        &mut self,
        class: ClassId,
        key: &Ident,
        low: Option<f64>,
        high: Option<f64>,
        out: &mut Args,
    ) -> Lowered<()> {
        if let Some(field) = self.checked.symbols.field(class, &key.name) {
            // Int ends, one past the 32 bits at most.
            out.scores.push(ScoreTest {
                objective: field.physical.clone(),
                low: low.map(|value| value as i64),
                high: high.map(|value| value as i64),
            });
            return Ok(());
        }
        let Some(known) = out.ranges.iter_mut().find(|range| range.key == key.name) else {
            out.ranges.push(KeyRange {
                key: key.name.clone(),
                span: key.span,
                slot: out.parts.len(),
                low,
                high,
            });
            out.parts.push(String::new());
            return Ok(());
        };
        if is_rotation(&key.name) {
            self.errors.push(
                Diagnostic::error(format!("`{}` is tested twice", key.name))
                    .with_label(key.span, "tested again here")
                    .with_label(known.span, "first tested here")
                    .with_help(format!("write its range once, as in `-45 <= {} <= 45`; a range from a higher to a lower end is the arc across 180", key.name)),
            );
            return Err(Failed);
        }
        known.span = key.span;
        known.low = match (known.low, low) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        known.high = match (known.high, high) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        Ok(())
    }

    /// Selector arguments are compile-time constants in this version.
    fn selector_bound(&mut self, fx: &FnLower, expr: &Expr) -> Lowered<Bound> {
        if let Some(value) = self.const_int(fx, expr) {
            return Ok(Bound::Int(value));
        }
        match self.const_value(fx, expr) {
            Some(expr::Value::Float(value)) => Ok(Bound::Float(value)),
            _ => Err(self.unsupported(expr.span(), "a run-time value in a selector")),
        }
    }
}

/// `x_rotation` and `y_rotation`, whose ranges vanilla wraps.
fn is_rotation(key: &str) -> bool {
    matches!(key, "x_rotation" | "y_rotation")
}

fn number(bound: Bound) -> f64 {
    match bound {
        Bound::Int(value) => f64::from(value),
        Bound::Float(value) => value,
    }
}

/// An end of a double comparison: a strict int end moves by `step`, one
/// inward. A strict fraction is taken as closed: the checker does not let
/// one through.
fn end(bound: Bound, strict: bool, step: f64) -> f64 {
    match bound {
        Bound::Int(_) if strict => number(bound) + step,
        _ => number(bound),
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
