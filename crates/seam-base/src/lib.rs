//! Shared ground of the Seam compiler: what every stage needs and no
//! stage owns.
//!
//! - [`source`]: source files and byte spans.
//! - [`diag`]: diagnostics, and their plain-text rendering.
//! - [`ctx`]: context requirement rows (`docs/design.md` 3.2).
//! - [`types`]: value types, locations and multiplicities (3.3, 3.4).
//!
//! The crate has no dependencies.

pub mod ctx;
pub mod diag;
pub mod source;
pub mod types;
