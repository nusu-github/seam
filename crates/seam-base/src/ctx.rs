//! Context requirement rows (`docs/design.md` section 3.2).
//!
//! A row has three slots: the executor (`this`), the position (`at`) and the
//! dimension (`in`). Functions only *require* a row. The block constructs
//! (`for`, `if let`, `as`, `at`, `positioned`, `in`, `on`) are the only
//! things that *provide* one, and they do it by producing the row of their
//! body with the `enter_*` methods below. A call type-checks when the
//! caller's current row contains the callee's requirement ([`check_call`]).

/// Index of an entity class in a [`Classes`] table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ClassId(pub usize);

/// Index of an `enum` in a [`Classes`] table, which keeps the names of
/// the program's enums next to its classes so that a type renders from
/// the one table.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct EnumId(pub usize);

/// The entity classes of a program and their parent links, and the names
/// of its enums.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Classes {
    entries: Vec<ClassEntry>,
    enums: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct ClassEntry {
    name: String,
    parent: Option<ClassId>,
}

impl Classes {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, name: impl Into<String>, parent: Option<ClassId>) -> ClassId {
        self.entries.push(ClassEntry {
            name: name.into(),
            parent,
        });
        ClassId(self.entries.len() - 1)
    }

    pub fn name(&self, id: ClassId) -> &str {
        &self.entries[id.0].name
    }

    pub fn parent(&self, id: ClassId) -> Option<ClassId> {
        self.entries[id.0].parent
    }

    /// Link a class to its parent after both exist.
    pub fn set_parent(&mut self, id: ClassId, parent: Option<ClassId>) {
        self.entries[id.0].parent = parent;
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The class and its parents, nearest first, the root last.
    pub fn ancestors(&self, id: ClassId) -> Vec<ClassId> {
        let mut chain = Vec::new();
        let mut current = Some(id);
        while let Some(class) = current {
            chain.push(class);
            current = self.parent(class);
        }
        chain
    }

    /// `sub <: sup`, reflexive.
    pub fn is_subclass(&self, sub: ClassId, sup: ClassId) -> bool {
        self.ancestors(sub).contains(&sup)
    }

    pub fn add_enum(&mut self, name: impl Into<String>) -> EnumId {
        self.enums.push(name.into());
        EnumId(self.enums.len() - 1)
    }

    pub fn enum_name(&self, id: EnumId) -> &str {
        &self.enums[id.0]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum This {
    None,
    Entity(ClassId),
}

/// Ordered: a context with `This` satisfies a need for `Some`, which
/// satisfies `None`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum At {
    None,
    /// A position, but not the executor's own.
    Some,
    /// The executor's own position, as after `execute at @s`.
    This,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum In {
    Any,
    Dim(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub this: This,
    pub at: At,
    /// The `in` slot.
    pub dim: In,
}

impl Row {
    /// The row of `tick`, `load` and free functions by default.
    pub const EMPTY: Row = Row {
        this: This::None,
        at: At::None,
        dim: In::Any,
    };

    // Requirement builders, for signatures.

    pub fn requiring_this(self, class: ClassId) -> Row {
        Row {
            this: This::Entity(class),
            ..self
        }
    }

    pub fn requiring_at(self, at: At) -> Row {
        Row { at, ..self }
    }

    pub fn requiring_dim(self, dim: impl Into<String>) -> Row {
        Row {
            dim: In::Dim(dim.into()),
            ..self
        }
    }

    // Providers, for block constructs. Each returns the row of the body.

    /// `for b in q { ... }`, `if let b = rel { ... }`, `as <sel> { ... }`:
    /// the executor changes. A position that was the old executor's own is
    /// still a position, but no longer the executor's, so `This` degrades to
    /// `Some`. `execute as` moves neither the position nor the dimension.
    pub fn enter_as(&self, class: ClassId) -> Row {
        Row {
            this: This::Entity(class),
            at: self.at.min(At::Some),
            dim: self.dim.clone(),
        }
    }

    /// `for b in q at b { ... }`: executor and position both become `b`'s.
    /// `execute at` also moves the dimension to the entity's. A query
    /// bounded by `distance`, `dx`/`dy`/`dz` or `x`/`y`/`z` matches only
    /// entities in the dimension it runs in (design 2.2), so `b` is in the
    /// known dimension and the row keeps it; otherwise `b` may be anywhere
    /// and a known dimension is lost.
    pub fn enter_as_at(&self, class: ClassId, bounded: bool) -> Row {
        Row {
            this: This::Entity(class),
            at: At::This,
            dim: if bounded { self.dim.clone() } else { In::Any },
        }
    }

    /// `at this { ... }`: the position becomes the executor's own. Needs an
    /// executor; returns `None` without one. `execute as` did not move the
    /// position, so the executor may stand in another dimension than the
    /// one the block runs in: a known dimension is lost unless the position
    /// already was the executor's, in which case the block changes nothing.
    pub fn enter_at_this(&self) -> Option<Row> {
        match self.this {
            This::None => None,
            This::Entity(_) if self.at == At::This => Some(self.clone()),
            This::Entity(_) => Some(Row {
                at: At::This,
                dim: In::Any,
                ..self.clone()
            }),
        }
    }

    /// `at <other> { ... }`, `positioned <x y z> { ... }`: some position that
    /// is not the executor's.
    pub fn enter_at(&self) -> Row {
        Row {
            at: At::Some,
            ..self.clone()
        }
    }

    /// `in <dim> { ... }`.
    pub fn enter_in(&self, dim: impl Into<String>) -> Row {
        Row {
            dim: In::Dim(dim.into()),
            ..self.clone()
        }
    }

    /// `{ this: Boss, at: this }`, as written in the design document.
    pub fn render(&self, classes: &Classes) -> String {
        let mut parts = Vec::new();
        if let This::Entity(class) = self.this {
            parts.push(format!("this: {}", classes.name(class)));
        }
        match self.at {
            At::None => {}
            At::Some => parts.push("at".to_owned()),
            At::This => parts.push("at: this".to_owned()),
        }
        if let In::Dim(dim) = &self.dim {
            parts.push(format!("in: {dim}"));
        }
        if parts.is_empty() {
            "{}".to_owned()
        } else {
            format!("{{ {} }}", parts.join(", "))
        }
    }
}

/// One way in which a context fails to provide what a callee requires.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mismatch {
    This { needed: ClassId, had: This },
    At { needed: At, had: At },
    In { needed: String, had: In },
}

impl Mismatch {
    /// One sentence for a diagnostic.
    pub fn describe(&self, classes: &Classes) -> String {
        match self {
            Mismatch::This { needed, had } => match had {
                This::None => {
                    format!("requires an executor of class `{}`, but there is none", classes.name(*needed))
                }
                This::Entity(had) => format!(
                    "requires an executor of class `{}`, but the executor is a `{}`",
                    classes.name(*needed),
                    classes.name(*had)
                ),
            },
            Mismatch::At { needed, had } => match (needed, had) {
                (At::This, At::Some) => {
                    "requires the executor's own position (`at this`), but the position belongs to something else"
                        .to_owned()
                }
                (At::This, _) => {
                    "requires the executor's own position (`at this`), but there is no position".to_owned()
                }
                _ => "requires a position, but there is none".to_owned(),
            },
            Mismatch::In { needed, had } => match had {
                In::Any => format!("requires dimension `{needed}`, but the dimension is not known"),
                In::Dim(had) => format!("requires dimension `{needed}`, but the dimension is `{had}`"),
            },
        }
    }
}

/// Every way in which a context `have` fails to provide what a callee
/// `need`s. Empty means the call type-checks.
pub fn check_call(classes: &Classes, have: &Row, need: &Row) -> Vec<Mismatch> {
    let mut out = Vec::new();
    if let This::Entity(needed) = need.this {
        let ok = matches!(have.this, This::Entity(had) if classes.is_subclass(had, needed));
        if !ok {
            out.push(Mismatch::This {
                needed,
                had: have.this,
            });
        }
    }
    if have.at < need.at {
        out.push(Mismatch::At {
            needed: need.at,
            had: have.at,
        });
    }
    if let In::Dim(needed) = &need.dim {
        let ok = matches!(&have.dim, In::Dim(had) if had == needed);
        if !ok {
            out.push(Mismatch::In {
                needed: needed.clone(),
                had: have.dim.clone(),
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct World {
        classes: Classes,
        player: ClassId,
        zombie: ClassId,
        boss: ClassId,
    }

    fn world() -> World {
        let mut classes = Classes::new();
        let entity = classes.add("Entity", None);
        let player = classes.add("Player", Some(entity));
        let zombie = classes.add("Zombie", Some(entity));
        let boss = classes.add("Boss", Some(zombie));
        World {
            classes,
            player,
            zombie,
            boss,
        }
    }

    #[test]
    fn tick_cannot_call_a_function_that_needs_a_position() {
        let w = world();
        let pulse = Row::EMPTY.requiring_at(At::Some);
        assert_eq!(
            check_call(&w.classes, &Row::EMPTY, &pulse),
            vec![Mismatch::At {
                needed: At::Some,
                had: At::None
            }]
        );
        assert_eq!(
            Mismatch::At {
                needed: At::Some,
                had: At::None
            }
            .describe(&w.classes),
            "requires a position, but there is none"
        );
    }

    #[test]
    fn a_fork_provides_the_executor_but_not_its_position() {
        let w = world();
        let pulse = Row::EMPTY.requiring_at(At::Some);
        let body = pulse.enter_as(w.boss);
        assert_eq!(body.render(&w.classes), "{ this: Boss, at }");

        let hit = Row::EMPTY.requiring_this(w.boss);
        assert!(check_call(&w.classes, &body, &hit).is_empty());

        let burst = Row::EMPTY.requiring_this(w.boss).requiring_at(At::This);
        assert_eq!(
            check_call(&w.classes, &body, &burst),
            vec![Mismatch::At {
                needed: At::This,
                had: At::Some
            }]
        );

        let body_at = pulse.enter_as_at(w.boss, false);
        assert_eq!(body_at.render(&w.classes), "{ this: Boss, at: this }");
        assert!(check_call(&w.classes, &body_at, &burst).is_empty());
    }

    #[test]
    fn subtyping_goes_one_way() {
        let w = world();
        let zombie_method = Row::EMPTY.requiring_this(w.zombie);
        let boss_method = Row::EMPTY.requiring_this(w.boss);
        let as_boss = Row::EMPTY.enter_as(w.boss);
        let as_zombie = Row::EMPTY.enter_as(w.zombie);
        assert!(check_call(&w.classes, &as_boss, &zombie_method).is_empty());
        assert_eq!(
            check_call(&w.classes, &as_zombie, &boss_method),
            vec![Mismatch::This {
                needed: w.boss,
                had: This::Entity(w.zombie)
            }]
        );
        assert_eq!(
            check_call(&w.classes, &Row::EMPTY, &boss_method)[0].describe(&w.classes),
            "requires an executor of class `Boss`, but there is none"
        );
    }

    #[test]
    fn changing_the_executor_degrades_its_own_position() {
        let w = world();
        let player_here = Row::EMPTY.enter_as_at(w.player, false);
        assert_eq!(player_here.at, At::This);
        let inner = player_here.enter_as(w.boss);
        assert_eq!(inner.at, At::Some);
        assert_eq!(inner.enter_at_this().map(|r| r.at), Some(At::This));
        assert_eq!(Row::EMPTY.enter_at_this(), None);
    }

    #[test]
    fn moving_to_an_entity_forgets_the_dimension() {
        let w = world();
        let in_nether = Row::EMPTY.enter_in("minecraft:the_nether");
        // `execute as` keeps the dimension; `execute at` moves it to the
        // entity's, wherever that is.
        assert_eq!(
            in_nether.enter_as(w.boss).dim,
            In::Dim("minecraft:the_nether".to_owned())
        );
        assert_eq!(in_nether.enter_as_at(w.boss, false).dim, In::Any);
        // A query bounded to the dimension cannot lead out of it.
        assert_eq!(
            in_nether.enter_as_at(w.boss, true).dim,
            In::Dim("minecraft:the_nether".to_owned())
        );
        assert_eq!(Row::EMPTY.enter_as_at(w.boss, true).dim, In::Any);
        let as_boss = in_nether.enter_as(w.boss);
        assert_eq!(as_boss.enter_at_this().map(|r| r.dim), Some(In::Any));
        // Already at the executor: the block changes nothing.
        let here = in_nether
            .enter_as_at(w.boss, false)
            .enter_in("minecraft:the_end");
        assert_eq!(here.enter_at_this(), Some(here.clone()));
        // Absolute coordinates keep the dimension.
        assert_eq!(
            in_nether.enter_at().dim,
            In::Dim("minecraft:the_nether".to_owned())
        );
    }

    #[test]
    fn dimensions_must_match_exactly() {
        let w = world();
        let nether_only = Row::EMPTY.requiring_dim("minecraft:the_nether");
        assert_eq!(
            check_call(&w.classes, &Row::EMPTY, &nether_only),
            vec![Mismatch::In {
                needed: "minecraft:the_nether".to_owned(),
                had: In::Any
            }]
        );
        let in_nether = Row::EMPTY.enter_in("minecraft:the_nether");
        assert!(check_call(&w.classes, &in_nether, &nether_only).is_empty());
        assert_eq!(in_nether.render(&w.classes), "{ in: minecraft:the_nether }");
        assert_eq!(Row::EMPTY.render(&w.classes), "{}");
    }
}
