//! Value types, locations and multiplicities (`docs/language/entities.md` and `values.md`).

use crate::ctx::{ClassId, Classes, EnumId};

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
    /// Zero or one: a relation, `@p`, `limit = 1`.
    Optional,
    /// Zero or more: a query.
    Many,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Ty {
    Int,
    Float,
    Bool,
    Str,
    /// A declared `enum`: an `int` whose values are its variants (design
    /// 3.4, D27). Lives where an `int` does.
    Enum(EnumId),
    Entity(ClassId, Multiplicity),
    /// The type of a call that returns nothing.
    Unit,
}

impl Ty {
    /// Whether a value of this type may be stored at `location`. Entities are
    /// contexts, not data, and live nowhere.
    pub fn allowed_in(&self, location: Location) -> bool {
        match self {
            Ty::Int | Ty::Bool | Ty::Enum(_) => true,
            Ty::Float | Ty::Str => location != Location::Score,
            Ty::Entity(..) | Ty::Unit => false,
        }
    }

    pub fn is_numeric(&self) -> bool {
        matches!(self, Ty::Int | Ty::Float)
    }

    /// `int`, `Boss`, `Boss?`, `Query<Boss>`, as the syntax writes them.
    pub fn render(&self, classes: &Classes) -> String {
        match self {
            Ty::Int => "int".to_owned(),
            Ty::Float => "float".to_owned(),
            Ty::Bool => "bool".to_owned(),
            Ty::Str => "string".to_owned(),
            Ty::Enum(id) => classes.enum_name(*id).to_owned(),
            Ty::Unit => "nothing".to_owned(),
            Ty::Entity(class, multiplicity) => {
                let name = classes.name(*class);
                match multiplicity {
                    Multiplicity::One => name.to_owned(),
                    Multiplicity::Optional => format!("{name}?"),
                    Multiplicity::Many => format!("Query<{name}>"),
                }
            }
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

    #[test]
    fn renders_like_the_syntax() {
        let mut classes = Classes::new();
        let boss = classes.add("Boss", None);
        assert_eq!(
            Ty::Entity(boss, Multiplicity::Many).render(&classes),
            "Query<Boss>"
        );
        assert_eq!(
            Ty::Entity(boss, Multiplicity::Optional).render(&classes),
            "Boss?"
        );
        assert_eq!(Ty::Unit.render(&classes), "nothing");
    }
}
