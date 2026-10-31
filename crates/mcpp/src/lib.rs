//! Core of the MCFunctionPP compiler (working name; see `docs/design.md`).
//!
//! The pipeline follows section 4 of the design document:
//!
//! 1. [`syntax`]: tokens and the AST of `docs/syntax.md`. The parser is the
//!    next piece of work and is still a stub.
//! 2. [`ctx`] and [`types`]: context requirement rows, value locations and
//!    multiplicities. The checker will be built on these.
//! 3. [`mir`]: the command graph, every command with its explicit `execute`
//!    prefix.
//! 4. [`cost`]: chain cost, symbolic in selector cardinalities.
//! 5. [`emit`]: the data pack.
//!
//! The crate does no I/O except [`emit::Datapack::write_to`], so a language
//! server can reuse all of it. [`examples`] holds hand-built MIR programs that
//! stand in for the front end until the parser exists.

pub mod cost;
pub mod ctx;
pub mod diag;
pub mod emit;
pub mod examples;
pub mod mir;
pub mod source;
pub mod syntax;
pub mod types;
