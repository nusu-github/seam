//! SNBT literals, as a command line carries them.

/// A string literal in double quotes, with `"`, `\`, newline, tab and
/// carriage return escaped.
pub fn string(text: &str) -> String {
    format!("\"{}\"", escape(text, b'"'))
}

/// Text as the inside of a string quoted with `quote` (`"` or `'`): that
/// quote, `\`, newline, tab and carriage return escaped (#128).
///
/// ```
/// use seam_mc::snbt::escape;
/// assert_eq!(escape("q\"q's", b'"'), "q\\\"q's");
/// assert_eq!(escape("q\"q's", b'\''), "q\"q\\'s");
/// assert_eq!(escape("a\\b", b'"'), "a\\\\b");
/// ```
pub fn escape(text: &str, quote: u8) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_ascii() && c as u8 == quote => {
                out.push('\\');
                out.push(c);
            }
            other => out.push(other),
        }
    }
    out
}

/// The quoted string that byte `at` of a command line lies in, if any: the
/// quote character and the index of the opening quote. A single quote
/// opens a string only where SNBT has one, at the start of a word or after
/// `[`, `{`, `,`, `:` or `=`, so that an apostrophe in a message is text.
/// The `skip` ranges (the splices, or their placeholders) are not read.
///
/// ```
/// use seam_mc::snbt::quote_at;
/// assert_eq!(quote_at("say it's", 7, &[]), None);
/// assert_eq!(quote_at("give @s stone[item_name='a b']", 26, &[]), Some((b'\'', 24)));
/// assert_eq!(quote_at("data modify storage t:x a set value \"q\"", 37, &[]), Some((b'"', 36)));
/// ```
pub fn quote_at(text: &str, at: usize, skip: &[std::ops::Range<usize>]) -> Option<(u8, usize)> {
    let bytes = text.as_bytes();
    let mut quote: Option<(u8, usize)> = None;
    let mut i = 0;
    while i < at.min(bytes.len()) {
        if let Some(range) = skip.iter().find(|r| r.start <= i && i < r.end) {
            i = range.end;
            continue;
        }
        match (quote, bytes[i]) {
            (Some(_), b'\\') => i += 1,
            (Some((q, _)), b) if b == q => quote = None,
            (None, b'"') => quote = Some((b'"', i)),
            (None, b'\'')
                if i == 0
                    || matches!(
                        bytes[i - 1],
                        b' ' | b'\t' | b'[' | b'{' | b',' | b':' | b'='
                    ) =>
            {
                quote = Some((b'\'', i));
            }
            _ => {}
        }
        i += 1;
    }
    quote
}

/// A float literal, always with a decimal point (or an exponent, `inf`
/// or `NaN`), so that the game reads a number and not an int tag. The
/// `f` suffix of a float tag is the caller's.
pub fn float(value: f64) -> String {
    let text = format!("{value:?}");
    if text.contains(['.', 'e', 'E', 'n', 'i']) {
        text
    } else {
        format!("{text}.0")
    }
}

/// A float literal for an `f32` value: the shortest digits that read back
/// as the same `f32`, always with a decimal point and never an exponent,
/// which Brigadier's number reader does not take (`1.3113417e-7` is
/// `0.00000013113417`).
pub fn float32(value: f32) -> String {
    let text = format!("{value}");
    if text.contains(['.', 'n', 'i']) {
        text
    } else {
        format!("{text}.0")
    }
}

/// `{a:{b:{c:<value>}}}` for the path `a.b.c`, for `execute if data`.
pub fn nested_compound(path: &str, value: &str) -> String {
    let keys: Vec<&str> = path.split('.').collect();
    let mut out = value.to_owned();
    for key in keys.iter().rev() {
        out = format!("{{{key}:{out}}}");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_are_quoted_and_escaped() {
        assert_eq!(string("a\"b\\c\nd"), r#""a\"b\\c\nd""#);
        assert_eq!(string(""), r#""""#);
    }

    #[test]
    fn f32_floats_are_shortest_and_never_exponents() {
        assert_eq!(float32(0.1), "0.1");
        assert_eq!(float32(3.0), "3.0");
        assert_eq!(float32(-1.3113417e-7), "-0.00000013113417");
        assert_eq!(float32(0.1f64 as f32 * 3.0), "0.3");
        assert_eq!(float32(1e20), "100000000000000000000.0");
    }

    #[test]
    fn floats_always_carry_a_point() {
        assert_eq!(float(1.0), "1.0");
        assert_eq!(float(0.5), "0.5");
        assert_eq!(float(-2.0), "-2.0");
        assert_eq!(float(1e300), "1e300");
        assert_eq!(float(f64::INFINITY), "inf");
    }

    #[test]
    fn paths_nest_into_compounds() {
        assert_eq!(nested_compound("a.b.c", "1"), "{a:{b:{c:1}}}");
        assert_eq!(nested_compound("x", "\"s\""), "{x:\"s\"}");
    }
}
