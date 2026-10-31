//! Tokens of the sketch syntax.

use logos::Logos;

use crate::source::Span;

#[derive(Logos, Clone, Debug, PartialEq)]
#[logos(skip r"[ \t\r\n\f]+")]
#[logos(skip(r"//[^\n]*", allow_greedy = true))]
pub enum Token {
    // Declarations
    #[token("entity")]
    Entity,
    #[token("fn")]
    Fn,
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
    #[token("dyn")]
    Dyn,

    // Context
    #[token("this")]
    This,
    #[token("at")]
    At,
    #[token("in")]
    In,
    #[token("as")]
    As,
    #[token("on")]
    On,
    #[token("positioned")]
    Positioned,

    // Statements
    #[token("let")]
    Let,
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
    #[token("spawn")]
    Spawn,
    #[token("cancel")]
    Cancel,

    // Contracts
    #[token("requires")]
    Requires,
    #[token("ensures")]
    Ensures,
    #[token("invariant")]
    Invariant,
    #[token("old")]
    Old,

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
    #[regex(r#""([^"\\]|\\.)*""#, |lex| { let s = lex.slice(); s[1..s.len() - 1].to_owned() })]
    Str(String),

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
    #[token("..=")]
    DotDotEq,
    #[token("=")]
    Assign,
    #[token("+=")]
    PlusAssign,
    #[token("-=")]
    MinusAssign,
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
    #[token("&&")]
    AndAnd,
    #[token("||")]
    OrOr,
    #[token("!")]
    Bang,
    #[token("?")]
    Question,
    #[token("~")]
    Tilde,
    #[token("^")]
    Caret,
    #[token("->")]
    Arrow,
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

    #[test]
    fn lexes_the_boss_example_without_errors() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/boss.mcpp");
        let text = std::fs::read_to_string(path).expect("examples/boss.mcpp exists");
        let lexed = lex(&text);
        assert!(
            lexed.errors.is_empty(),
            "unexpected characters at {:?}",
            lexed.errors
        );
        let tokens: Vec<Token> = lexed.tokens.into_iter().map(|(token, _)| token).collect();
        assert!(tokens.contains(&Token::Entity));
        assert!(tokens.contains(&Token::Selector('e')));
        assert!(tokens.contains(&Token::Ident("Boss".to_owned())));
        assert!(tokens.contains(&Token::Old));
    }

    #[test]
    fn ranges_and_floats() {
        assert_eq!(
            tokens("1..3 0.5 ..=10"),
            vec![
                Token::Int(1),
                Token::DotDot,
                Token::Int(3),
                Token::Float(0.5),
                Token::DotDotEq,
                Token::Int(10),
            ]
        );
    }

    #[test]
    fn keywords_do_not_swallow_identifiers() {
        assert_eq!(
            tokens("at atlas this_one"),
            vec![
                Token::At,
                Token::Ident("atlas".to_owned()),
                Token::Ident("this_one".to_owned())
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
    fn strings_drop_their_quotes() {
        assert_eq!(
            tokens(r#""phase 2""#),
            vec![Token::Str("phase 2".to_owned())]
        );
    }
}
