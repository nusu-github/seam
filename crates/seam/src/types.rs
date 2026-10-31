//! Value types, locations and multiplicities (`docs/design.md` 3.3 and 3.4).

use crate::ctx::ClassId;

/// Where a value lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Location {
    /// A scoreboard score: `int` and `bool`, the cheapest to compare on.
    Score,
    /// NBT storage: anything, compared through predicates only.
    Nbt,
    /// Known at compile time and folded away.
    Const,
}

/// How many entities a world-side expression yields.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Multiplicity {
    /// Exactly one: the executor. Only a context, never a value.
    One,
    /// Zero or one: a relation, `@p`, `limit=1`.
    Optional,
    /// Zero or more: a query.
    Many,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ty {
    Int,
    Float,
    Bool,
    Str,
    Entity(ClassId, Multiplicity),
}

impl Ty {
    /// Whether a value of this type may be stored at `location`. Entities are
    /// contexts, not data, and live nowhere.
    pub fn allowed_in(&self, location: Location) -> bool {
        match self {
            Ty::Int | Ty::Bool => true,
            Ty::Float | Ty::Str => location != Location::Score,
            Ty::Entity(..) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_live_in_nbt_only() {
        assert!(!Ty::Float.allowed_in(Location::Score));
        assert!(Ty::Float.allowed_in(Location::Nbt));
        assert!(Ty::Float.allowed_in(Location::Const));
    }

    #[test]
    fn ints_live_anywhere_and_entities_nowhere() {
        for location in [Location::Score, Location::Nbt, Location::Const] {
            assert!(Ty::Int.allowed_in(location));
            assert!(Ty::Bool.allowed_in(location));
            assert!(!Ty::Entity(ClassId(0), Multiplicity::One).allowed_in(location));
        }
    }
}
