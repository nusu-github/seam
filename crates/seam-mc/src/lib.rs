//! Minecraft Java Edition 26.3 as text, for the compiler: what the game
//! reads, written exactly as it reads it, and nothing about the Seam
//! language.
//!
//! - [`snbt`]: string and float literals, nested compounds.
//! - [`place`]: a score (`holder objective`) and a storage path.
//! - [`provider`]: number providers (`compute`, `data modify ... compute`)
//!   and the `int_value_check` and `float_value_check` predicates, as trees
//!   rendered inline (design 3.4, 6.1).
//! - [`range`]: score ranges, `..n`, `n..`, `a..b`.
//! - [`selector`]: the vanilla selector keys and the entity type argument.
//! - [`tree`]: the command tree and the registries of the game, embedded
//!   from the server jar's data generator (design 3.11, #13).
//! - [`command`]: the vanilla command names and what a parsed command line
//!   needs from its context (design 3.11).
//! - [`parse`]: a command line read against the tree: the shape of every
//!   argument, and the content of the kinds the compiler checks (#13).
//! - [`execute`]: an `execute` line taken apart into its subcommands, what
//!   each provides and forks over, and the command after `run`.
//! - [`distance`]: the edit distance behind the suggestions.
//!
//! Every renderer here is pinned by the golden tests of the lowering: a
//! change in spacing or quoting is a change in the data packs.

pub mod command;
pub mod distance;
pub mod execute;
pub mod parse;
pub mod place;
pub mod provider;
pub mod range;
pub mod selector;
pub mod snbt;
pub mod tree;

pub use place::{Nbt, Score};
pub use provider::{Cmp, Provider};
pub use range::Bound;
