//! Surface syntax. The token set and the AST follow the sketches in
//! `docs/design.md` section 5. The syntax itself is open question 6.5, so
//! expect both to change; nothing outside this module should depend on
//! spelling.

pub mod ast;
pub mod lexer;
pub mod parser;
