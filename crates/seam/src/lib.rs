//! Core of the Seam compiler (see `docs/design.md`).
//!
//! The pipeline follows section 4 of the design document:
//!
//! 1. [`syntax`]: tokens, the AST and the parser of `docs/syntax.md`.
//! 2. [`check`]: the checker, built on [`ctx`] (context requirement rows)
//!    and [`types`] (value locations and multiplicities).
//! 3. [`lower`]: from the checked program to [`mir`], the command graph,
//!    every command with its explicit `execute` prefix.
//! 4. [`cost`]: chain cost, symbolic in selector cardinalities.
//! 5. [`emit`]: the data pack.
//!
//! The crate does no I/O except [`emit::Datapack::write_to`], so a language
//! server can reuse all of it. [`examples`] holds hand-built MIR programs that
//! stand in for the front end until the parser exists.

pub mod check;
pub mod cost;
pub mod ctx;
pub mod diag;
pub mod emit;
pub mod examples;
pub mod lower;
pub mod mir;
pub mod source;
pub mod syntax;
pub mod types;
