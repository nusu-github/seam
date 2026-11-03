//! Score and selector ranges: closed intervals, `n`, `..n`, `n..`, `a..b`
//! (design 2.2). There is no strict inequality, so a strict int bound
//! moves by one, computed in 64 bits so that `i32::MIN` and `i32::MAX`
//! render rather than wrap.

use std::fmt;

use crate::provider::Cmp;

/// A range bound: an int, or a fraction where the key takes one
/// (`distance`, the coordinates, the rotations).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Bound {
    Int(i32),
    Float(f64),
}

impl fmt::Display for Bound {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Bound::Int(value) => write!(f, "{value}"),
            Bound::Float(value) => write!(f, "{value}"),
        }
    }
}

/// The range a score matches when `score cmp value` holds. `Ne` gives
/// the range of `Eq`: the caller negates the test.
pub fn int(cmp: Cmp, value: i32) -> String {
    let value = i64::from(value);
    match cmp {
        Cmp::Eq | Cmp::Ne => value.to_string(),
        Cmp::Lt => format!("..{}", value - 1),
        Cmp::Le => format!("..{value}"),
        Cmp::Gt => format!("{}..", value + 1),
        Cmp::Ge => format!("{value}.."),
    }
}

/// The range a selector key matches when `key cmp bound` holds; `None`
/// for a strict comparison on a fraction, which the closed ranges cannot
/// express.
pub fn bound(cmp: Cmp, bound: Bound) -> Option<String> {
    Some(match (cmp, bound) {
        (Cmp::Eq, bound) => bound.to_string(),
        (Cmp::Le, bound) => format!("..{bound}"),
        (Cmp::Ge, bound) => format!("{bound}.."),
        (Cmp::Lt, Bound::Int(value)) => int(Cmp::Lt, value),
        (Cmp::Gt, Bound::Int(value)) => int(Cmp::Gt, value),
        _ => return None,
    })
}

/// `low..high`, with a strict int bound moved by one. A strict fraction
/// is taken as closed: the checker does not let one through.
pub fn between(low: Bound, low_strict: bool, high: Bound, high_strict: bool) -> String {
    let low = match (low_strict, low) {
        (true, Bound::Int(value)) => Bound::Int(value + 1),
        (_, bound) => bound,
    };
    let high = match (high_strict, high) {
        (true, Bound::Int(value)) => Bound::Int(value - 1),
        (_, bound) => bound,
    };
    format!("{low}..{high}")
}

/// `low..high` with either end open, `n` when they meet. At least one end
/// is given: vanilla reads `..` as no range at all.
pub fn int_range(low: Option<i64>, high: Option<i64>) -> String {
    match (low, high) {
        (Some(low), Some(high)) if low == high => low.to_string(),
        (low, high) => format!(
            "{}..{}",
            low.map_or(String::new(), |v| v.to_string()),
            high.map_or(String::new(), |v| v.to_string())
        ),
    }
}

/// The ends of an int range as [`int_range`] writes it; `None` for text
/// that is not one.
pub fn parse_int_range(text: &str) -> Option<(Option<i64>, Option<i64>)> {
    let end = |part: &str| -> Option<Option<i64>> {
        if part.is_empty() {
            Some(None)
        } else {
            part.parse().ok().map(Some)
        }
    };
    match text.split_once("..") {
        Some((low, high)) => {
            let (low, high) = (end(low)?, end(high)?);
            (low.is_some() || high.is_some()).then_some((low, high))
        }
        None => {
            let value = text.parse().ok()?;
            Some((Some(value), Some(value)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn int_ranges_read_back() {
        for (low, high, text) in [
            (Some(1), None, "1.."),
            (None, Some(-4), "..-4"),
            (Some(3), Some(3), "3"),
            (Some(-2), Some(7), "-2..7"),
        ] {
            assert_eq!(int_range(low, high), text);
            assert_eq!(parse_int_range(text), Some((low, high)));
        }
        assert_eq!(parse_int_range(".."), None);
        assert_eq!(parse_int_range("1.5.."), None);
        assert_eq!(parse_int_range("x"), None);
    }

    #[test]
    fn strict_int_bounds_move_by_one() {
        assert_eq!(int(Cmp::Lt, 10), "..9");
        assert_eq!(int(Cmp::Gt, 10), "11..");
        assert_eq!(int(Cmp::Le, 10), "..10");
        assert_eq!(int(Cmp::Ge, 10), "10..");
        assert_eq!(int(Cmp::Eq, 10), "10");
        assert_eq!(int(Cmp::Lt, i32::MIN), "..-2147483649");
    }

    #[test]
    fn fractions_keep_closed_bounds() {
        assert_eq!(bound(Cmp::Le, Bound::Float(10.0)), Some("..10".to_owned()));
        assert_eq!(bound(Cmp::Ge, Bound::Float(0.5)), Some("0.5..".to_owned()));
        assert_eq!(bound(Cmp::Lt, Bound::Float(10.0)), None);
        assert_eq!(bound(Cmp::Lt, Bound::Int(10)), Some("..9".to_owned()));
        assert_eq!(between(Bound::Int(5), true, Bound::Int(10), true), "6..9");
        assert_eq!(
            between(Bound::Float(0.5), false, Bound::Int(3), false),
            "0.5..3"
        );
    }
}
