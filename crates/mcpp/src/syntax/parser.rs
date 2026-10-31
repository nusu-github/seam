//! Parser. Not implemented yet; the syntax it will implement is
//! `docs/syntax.md`. [`parse`] already runs the lexer so that characters
//! outside the token set are reported, then stops with one diagnostic.

use crate::diag::Diagnostic;
use crate::source::SourceFile;
use crate::syntax::{ast, lexer};

pub fn parse(file: &SourceFile) -> Result<ast::Module, Vec<Diagnostic>> {
    let lexed = lexer::lex(&file.text);
    let mut diagnostics: Vec<Diagnostic> = lexed
        .errors
        .iter()
        .map(|span| {
            Diagnostic::error("unexpected character").with_label(*span, "no token starts here")
        })
        .collect();
    diagnostics.push(
        Diagnostic::error("the parser is not implemented yet")
            .with_note(format!("lexed {} tokens", lexed.tokens.len()))
            .with_help("the syntax is in docs/syntax.md; the parser is the next step"),
    );
    Err(diagnostics)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_lexer_errors_before_giving_up() {
        let file = SourceFile::new("t.mcpp", "fn f() { $ }");
        let diagnostics = parse(&file).expect_err("the stub never succeeds");
        assert_eq!(diagnostics.len(), 2);
        assert_eq!(diagnostics[0].message, "unexpected character");
    }
}
