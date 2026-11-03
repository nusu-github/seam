//! Tokens of the surface syntax (`docs/language/lexical.md`).

use logos::{Lexer, Logos};

use seam_base::source::Span;

/// Ticks in a time literal: `40t`, `2s`, `1d`.
fn time_literal(lex: &mut Lexer<Token>) -> Option<u64> {
    let text = lex.slice();
    let (digits, unit) = text.split_at(text.len() - 1);
    let count: u64 = digits.parse().ok()?;
    let ticks_per_unit = match unit {
        "t" => 1,
        "s" => 20,
        "d" => 24_000,
        _ => return None,
    };
    count.checked_mul(ticks_per_unit)
}

/// The number attached to `~` or `^`, if any.
fn coordinate_offset(lex: &mut Lexer<Token>) -> Option<Option<f64>> {
    let rest = &lex.slice()[1..];
    if rest.is_empty() {
        Some(None)
    } else {
        rest.parse::<f64>().ok().map(Some)
    }
}

/// The text between the backticks.
fn raw_command(lex: &mut Lexer<Token>) -> String {
    let text = lex.slice();
    text[1..text.len() - 1].to_owned()
}

/// The lines between the triple backticks, without the line break that
/// follows the opening fence and without the closing fence's own line.
fn raw_block(lex: &mut Lexer<Token>) -> String {
    let text = lex.slice();
    text[3..text.len() - 3]
        .replace("\r\n", "\n")
        .trim_end_matches([' ', '\t'])
        .trim_matches(['\n', '\r'])
        .to_owned()
}

/// The text between the quotes, with `\"`, `\\` and `\n` unescaped.
fn string_literal(lex: &mut Lexer<Token>) -> String {
    let text = lex.slice();
    let inner = &text[1..text.len() - 1];
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

#[derive(Logos, Clone, Debug, PartialEq)]
// Both skips need `allow_greedy`; clippy mistakes the repeated flag for a duplicate.
#[allow(clippy::duplicated_attributes)]
#[logos(skip r"[ \t\r\n\f]+")]
#[logos(skip(r"//[^\n]*", allow_greedy = true))]
#[logos(skip(r"/\*([^*]|\*+[^*/])*\*+/", allow_greedy = true))]
pub enum Token {
    // Items
    #[token("namespace")]
    Namespace,
    #[token("import")]
    Import,
    #[token("entity")]
    Entity,
    #[token("fn")]
    Fn,
    #[token("extern")]
    Extern,
    #[token("async")]
    Async,
    #[token("tick")]
    Tick,
    #[token("load")]
    Load,
    #[token("score")]
    Score,
    #[token("nbt")]
    Nbt,
    #[token("tag")]
    Tag,
    #[token("const")]
    Const,
    #[token("let")]
    Let,
    #[token("dyn")]
    Dyn,

    // Context
    #[token("this")]
    This,
    #[token("as")]
    As,
    #[token("at")]
    At,
    #[token("in")]
    In,
    #[token("positioned")]
    Positioned,
    #[token("summon")]
    Summon,
    #[token("anchored")]
    Anchored,

    // Contracts
    #[token("when")]
    When,
    #[token("requires")]
    Requires,
    #[token("ensures")]
    Ensures,
    #[token("invariant")]
    Invariant,
    #[token("assume")]
    Assume,
    #[token("cost")]
    Cost,
    #[token("old")]
    Old,

    // Statements
    #[token("if")]
    If,
    #[token("else")]
    Else,
    #[token("for")]
    For,
    #[token("while")]
    While,
    #[token("return")]
    Return,
    #[token("await")]
    Await,
    #[token("until")]
    Until,
    #[token("start")]
    Start,
    #[token("cancel")]
    Cancel,
    #[token("break")]
    Break,
    #[token("continue")]
    Continue,
    #[token("attach")]
    Attach,
    #[token("detach")]
    Detach,
    #[token("enum")]
    Enum,
    #[token("match")]
    Match,

    // Literals and names
    #[token("true")]
    True,
    #[token("false")]
    False,
    /// `@e`, `@a`, `@s`, `@p`, `@n`, `@r`: the variable; arguments follow in brackets.
    #[regex(r"@[a-z]", |lex| lex.slice().as_bytes()[1] as char)]
    Selector(char),
    #[regex(r"[A-Za-z_][A-Za-z0-9_]*", |lex| lex.slice().to_owned())]
    Ident(String),
    #[regex(r"[0-9]+", |lex| lex.slice().parse::<i64>().ok())]
    Int(i64),
    #[regex(r"[0-9]+\.[0-9]+", |lex| lex.slice().parse::<f64>().ok())]
    Float(f64),
    /// A time literal, in ticks.
    #[regex(r"[0-9]+[tsd]", time_literal)]
    Time(u64),
    #[regex(r#""([^"\\\n]|\\.)*""#, string_literal)]
    Str(String),
    /// `~`, `~1`, `~-1.5`
    #[regex(r"~(-?[0-9]+(\.[0-9]+)?)?", coordinate_offset)]
    Relative(Option<f64>),
    /// `^`, `^2`
    #[regex(r"\^(-?[0-9]+(\.[0-9]+)?)?", coordinate_offset)]
    Local(Option<f64>),
    /// A raw command between backticks, without them.
    #[regex(r"`[^`\n]*`", raw_command, allow_greedy = true)]
    Raw(String),
    /// Several unchecked lines between triple backticks, without them.
    #[regex(r"```([^`]|`[^`]|``[^`])*```", raw_block, allow_greedy = true)]
    RawBlock(String),

    // Punctuation
    #[token("(")]
    LParen,
    #[token(")")]
    RParen,
    #[token("{")]
    LBrace,
    #[token("}")]
    RBrace,
    #[token("[")]
    LBracket,
    #[token("]")]
    RBracket,
    #[token(",")]
    Comma,
    #[token(":")]
    Colon,
    #[token(";")]
    Semi,
    #[token(".")]
    Dot,
    #[token("..")]
    DotDot,
    #[token("->")]
    Arrow,
    #[token("=>")]
    FatArrow,
    #[token("?")]
    Question,
    #[token("!")]
    Bang,
    #[token("=")]
    Assign,
    #[token("+=")]
    PlusAssign,
    #[token("-=")]
    MinusAssign,
    #[token("*=")]
    StarAssign,
    #[token("/=")]
    SlashAssign,
    #[token("%=")]
    PercentAssign,
    #[token("==")]
    EqEq,
    #[token("!=")]
    Ne,
    #[token("<")]
    Lt,
    #[token("<=")]
    Le,
    #[token(">")]
    Gt,
    #[token(">=")]
    Ge,
    #[token("+")]
    Plus,
    #[token("-")]
    Minus,
    #[token("*")]
    Star,
    #[token("/")]
    Slash,
    #[token("%")]
    Percent,
    #[token("#")]
    Hash,
    #[token("&&")]
    AndAnd,
    #[token("||")]
    OrOr,
}

/// Lexer output: tokens with their spans, plus the spans of characters that
/// start no token.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lexed {
    pub tokens: Vec<(Token, Span)>,
    pub errors: Vec<Span>,
}

pub fn lex(text: &str) -> Lexed {
    let mut out = Lexed::default();
    for (item, range) in Token::lexer(text).spanned() {
        let span = Span::from(range);
        match item {
            Ok(token) => out.tokens.push((token, span)),
            Err(()) => out.errors.push(span),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens(text: &str) -> Vec<Token> {
        lex(text)
            .tokens
            .into_iter()
            .map(|(token, _)| token)
            .collect()
    }

    fn ident(name: &str) -> Token {
        Token::Ident(name.to_owned())
    }

    #[test]
    fn lexes_the_boss_example_without_errors() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/boss.seam");
        let text = std::fs::read_to_string(path).expect("examples/boss.seam exists");
        let lexed = lex(&text);
        assert!(
            lexed.errors.is_empty(),
            "unexpected characters at {:?}",
            lexed.errors
        );
        let tokens: Vec<Token> = lexed.tokens.into_iter().map(|(token, _)| token).collect();
        for expected in [
            Token::Namespace,
            Token::Entity,
            Token::Selector('e'),
            ident("Boss"),
            Token::Old,
            Token::Start,
            Token::Time(40),
            Token::Until,
            Token::Assume,
            Token::Cost,
            Token::RawBlock(
                "    bossbar add boss_fight:boss \"Boss\"\n    bossbar set boss_fight:boss max 500"
                    .to_owned(),
            ),
        ] {
            assert!(tokens.contains(&expected), "missing {expected:?}");
        }
    }

    #[test]
    fn numbers_ranges_and_times() {
        assert_eq!(
            tokens("1..3 0.5 40t 2s 1d"),
            vec![
                Token::Int(1),
                Token::DotDot,
                Token::Int(3),
                Token::Float(0.5),
                Token::Time(40),
                Token::Time(40),
                Token::Time(24_000),
            ]
        );
    }

    #[test]
    fn coordinates_keep_their_offsets() {
        assert_eq!(
            tokens("~ ~1 ~-1.5 ^ ^2"),
            vec![
                Token::Relative(None),
                Token::Relative(Some(1.0)),
                Token::Relative(Some(-1.5)),
                Token::Local(None),
                Token::Local(Some(2.0)),
            ]
        );
    }

    #[test]
    fn raw_commands_and_block_comments() {
        assert_eq!(
            tokens("/* skipped\n   entirely */ `kill @s` // trailing"),
            vec![Token::Raw("kill @s".to_owned())]
        );
    }

    #[test]
    fn raw_blocks_keep_their_lines() {
        assert_eq!(
            tokens("```\n  a b\n  c d\n```"),
            vec![Token::RawBlock("  a b\n  c d".to_owned())]
        );
    }

    #[test]
    fn compound_assignments() {
        assert_eq!(
            tokens("x *= 2; y %= 3"),
            vec![
                ident("x"),
                Token::StarAssign,
                Token::Int(2),
                Token::Semi,
                ident("y"),
                Token::PercentAssign,
                Token::Int(3),
            ]
        );
    }

    #[test]
    fn keywords_do_not_swallow_identifiers() {
        assert_eq!(
            tokens("at atlas this_one costly when whenever"),
            vec![
                Token::At,
                ident("atlas"),
                ident("this_one"),
                ident("costly"),
                Token::When,
                ident("whenever")
            ]
        );
    }

    #[test]
    fn reports_unknown_characters() {
        let lexed = lex("a $ b");
        assert_eq!(lexed.errors, vec![Span::new(2, 3)]);
        assert_eq!(lexed.tokens.len(), 2);
    }

    #[test]
    fn strings_drop_their_quotes_and_unescape() {
        assert_eq!(
            tokens(r#""phase 2" "a\"b\n""#),
            vec![
                Token::Str("phase 2".to_owned()),
                Token::Str("a\"b\n".to_owned())
            ]
        );
    }
}
