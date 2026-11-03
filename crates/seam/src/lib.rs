//! The Seam compiler, assembled (see `docs/internals.md` section 1).
//!
//! Each stage is its own crate; this crate re-exports them under the
//! module names the design document uses, so that the pipeline reads as
//! it always has:
//!
//! 1. [`syntax`] (`seam-syntax`): tokens, the AST and the parser of
//!    `docs/language/`.
//! 2. [`check`] (`seam-check`): the checker, built on [`ctx`] (context
//!    requirement rows) and [`types`] (value locations and
//!    multiplicities) of `seam-base`.
//! 3. [`lower`] (`seam-lower`): from the checked program to [`mir`], the
//!    command graph, every command with its explicit `execute` prefix.
//! 4. [`cost`] (`seam-mir`): chain cost, symbolic in selector cardinalities.
//! 5. [`emit`] (`seam-mir`): the data pack.
//!
//! `seam-mc` ([`mc`]) holds the game's text forms (SNBT, providers,
//! ranges, the vanilla command names), the embedded command tree and
//! registries, and the reading of a command line against them; it knows
//! nothing of the language.
//!
//! No library crate does I/O except [`emit::Datapack::write_to`], so a language
//! server can reuse all of it. [`examples`] holds hand-built MIR programs
//! that double as golden tests of the back end.

pub mod load;

pub use seam_base::{ctx, diag, source, types};
pub use seam_check as check;
pub use seam_lower as lower;
pub use seam_mc as mc;
pub use seam_mir::{cost, emit, examples, mir, tick};
pub use seam_syntax as syntax;
