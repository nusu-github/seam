//! The back end of the Seam compiler: the command graph and what is
//! computed from it.
//!
//! - [`mir`]: the command graph (`docs/internals.md` section 1, step 3).
//! - [`cost`]: chain cost, symbolic in selector cardinalities (3.9).
//! - [`emit`]: the data pack (step 5).
//! - [`examples`]: hand-built programs, golden tests of the back end.
//!
//! Nothing here knows the surface syntax or the checker: a program is
//! built directly, or by `seam-lower`.

pub mod cost;
pub mod emit;
pub mod examples;
pub mod mir;
pub mod tick;
