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

/// Why a range of a vanilla range key has no selector form.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KeyRangeError {
    /// No entity's value lies in it.
    Empty,
    /// An end lies outside `low..high`, the values the key takes.
    Beyond { low: f64, high: f64 },
}

/// The values a rotation key takes: vanilla clamps an entity's pitch into
/// `-90..90` (`Entity.setXRot`) and reads its yaw wrapped into `-180..180`
/// (`Mth.wrapDegrees`).
fn rotation_extent(key: &str) -> Option<(f64, f64)> {
    match key {
        "x_rotation" => Some((-90.0, 90.0)),
        "y_rotation" => Some((-180.0, 180.0)),
        _ => None,
    }
}

/// The value of the vanilla range key `key` (`distance`, `level`,
/// `x_rotation`, `y_rotation`) that passes the entities whose value lies in
/// `low..=high`, either end open; `None` when every entity passes, and the
/// key is left out.
///
/// - `distance` and `level` are never negative, and vanilla refuses to read
///   a negative end: a negative high end leaves no value, a negative low end
///   is raised to 0. The key stays, since `distance` keeps the selector in
///   the execution dimension and `level` keeps it to players.
/// - A rotation's ends are taken as vanilla reads them, as `float`. Vanilla
///   reads an open end as 0 or 359 and wraps both ends into `-180..180`
///   (`createRotationPredicate`), so both are written, an open one as the end
///   of the key's extent, and an end beyond the extent is an error. The whole
///   extent leaves the key out: `-180..180` would wrap to `-180..-180`. A low
///   end above the high end is the arc across 180, as vanilla reads it; for
///   the pitch, that is the two steep ends of its extent.
pub fn key_range(
    key: &str,
    low: Option<f64>,
    high: Option<f64>,
) -> Result<Option<String>, KeyRangeError> {
    // `-0` reads as 0; write it so.
    let number = |value: f64| format!("{}", if value == 0.0 { 0.0 } else { value });
    if let Some((min, max)) = rotation_extent(key) {
        // The `float` of each end is compared and written: Rust writes the
        // shortest text that reads back as that `float`, so vanilla reads
        // what was compared, not a second rounding of the source's number.
        let (min, max) = (min as f32, max as f32);
        let (low, high) = (
            low.map_or(min, |v| v as f32),
            high.map_or(max, |v| v as f32),
        );
        if [low, high].iter().any(|value| *value < min || *value > max) {
            return Err(KeyRangeError::Beyond {
                low: f64::from(min),
                high: f64::from(max),
            });
        }
        let write = |value: f32| format!("{}", if value == 0.0 { 0.0 } else { value });
        return Ok(if low == min && high == max {
            None
        } else if low == high {
            Some(write(low))
        } else {
            Some(format!("{}..{}", write(low), write(high)))
        });
    }
    if high.is_some_and(|value| value < 0.0) {
        return Err(KeyRangeError::Empty);
    }
    let low = match low {
        Some(value) if value > 0.0 => Some(value),
        Some(_) => Some(0.0),
        None => high.is_none().then_some(0.0),
    };
    if let (Some(low), Some(high)) = (low, high)
        && low > high
    {
        return Err(KeyRangeError::Empty);
    }
    if key == "level" && low.is_some_and(|value| value > f64::from(i32::MAX)) {
        return Err(KeyRangeError::Empty);
    }
    Ok(Some(match (low, high) {
        (Some(low), Some(high)) if low == high => number(low),
        (low, high) => format!(
            "{}..{}",
            low.map_or(String::new(), number),
            high.map_or(String::new(), number)
        ),
    }))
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

    fn range(key: &str, low: Option<f64>, high: Option<f64>) -> Option<String> {
        key_range(key, low, high).unwrap_or_else(|e| panic!("{key} {low:?} {high:?}: {e:?}"))
    }

    #[test]
    fn distance_and_level_have_no_negative_end() {
        assert_eq!(range("distance", None, Some(10.0)).as_deref(), Some("..10"));
        assert_eq!(
            range("distance", Some(0.5), Some(2.5)).as_deref(),
            Some("0.5..2.5")
        );
        assert_eq!(
            range("distance", Some(-1.0), Some(3.0)).as_deref(),
            Some("0..3")
        );
        assert_eq!(range("distance", Some(-1.0), None).as_deref(), Some("0.."));
        assert_eq!(range("level", Some(-5.0), None).as_deref(), Some("0.."));
        assert_eq!(range("level", Some(5.0), Some(5.0)).as_deref(), Some("5"));
        assert_eq!(
            range("distance", Some(-0.0), Some(0.0)).as_deref(),
            Some("0")
        );
        assert_eq!(
            key_range("level", None, Some(-1.0)),
            Err(KeyRangeError::Empty)
        );
        assert_eq!(
            key_range("distance", Some(-3.0), Some(-1.0)),
            Err(KeyRangeError::Empty)
        );
        assert_eq!(
            key_range("distance", Some(0.6), Some(0.5)),
            Err(KeyRangeError::Empty)
        );
        assert_eq!(
            key_range("level", Some(2_147_483_648.0), None),
            Err(KeyRangeError::Empty)
        );
    }

    #[test]
    fn rotations_write_both_ends_inside_their_extent() {
        assert_eq!(
            range("x_rotation", None, Some(0.0)).as_deref(),
            Some("-90..0")
        );
        assert_eq!(
            range("x_rotation", Some(0.0), None).as_deref(),
            Some("0..90")
        );
        assert_eq!(
            range("x_rotation", Some(45.0), Some(45.0)).as_deref(),
            Some("45")
        );
        assert_eq!(
            range("y_rotation", None, Some(0.0)).as_deref(),
            Some("-180..0")
        );
        assert_eq!(
            range("y_rotation", Some(90.0), None).as_deref(),
            Some("90..180")
        );
        assert_eq!(
            range("y_rotation", Some(170.0), Some(-170.0)).as_deref(),
            Some("170..-170")
        );
        // The whole extent passes every entity.
        assert_eq!(range("y_rotation", Some(-180.0), Some(180.0)), None);
        assert_eq!(range("y_rotation", Some(-180.0), None), None);
        assert_eq!(range("x_rotation", None, Some(90.0)), None);
        assert_eq!(
            range("x_rotation", Some(45.0), Some(-45.0)).as_deref(),
            Some("45..-45")
        );
        // The ends as vanilla reads them, as `float`: one direction, the whole
        // extent, an end on the extent's edge.
        assert_eq!(
            range("y_rotation", Some(10.000_000_1), Some(10.0)).as_deref(),
            Some("10")
        );
        assert_eq!(
            range("y_rotation", Some(-180.0), Some(179.999_999_99)),
            None
        );
        assert_eq!(range("y_rotation", None, Some(180.000_000_1)), None);
        assert_eq!(
            range("x_rotation", Some(-0.0), Some(0.1)).as_deref(),
            Some("0..0.1")
        );
        assert_eq!(
            key_range("y_rotation", Some(0.0), Some(360.0)),
            Err(KeyRangeError::Beyond {
                low: -180.0,
                high: 180.0
            })
        );
        assert_eq!(
            key_range("x_rotation", None, Some(100.0)),
            Err(KeyRangeError::Beyond {
                low: -90.0,
                high: 90.0
            })
        );
    }
}
