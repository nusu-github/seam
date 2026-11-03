//! Shared ground of the Seam compiler: what every stage needs and no
//! stage owns.
//!
//! - [`source`]: source files and byte spans.
//! - [`diag`]: diagnostics, and their plain-text rendering.
//! - [`ctx`]: context requirement rows (`docs/language/functions.md`).
//! - [`types`]: value types, locations and multiplicities (3.3, 3.4).
//!
//! The only dependency is `codespan-reporting`, which draws [`diag::render`].

pub mod ctx;
pub mod diag;
pub mod source;
pub mod types;
