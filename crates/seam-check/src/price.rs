//! The price tags of NBT in per-tick code (spec 3.4, #96, D46). Reading or
//! writing NBT costs far more than a score: the game serializes a player
//! for every read (9 µs, plus 0.3 µs per unlocked recipe, over 500 µs with
//! every recipe), another entity in about 3 µs, and an `nbt` field goes
//! through a macro on the entity's record (2 to 6 µs). In code that runs
//! every tick, a player's NBT is an error and the rest are warnings.
//!
//! The walk records every access and every call with the unit it runs in;
//! this pass then follows the calls from the units that run every tick:
//! `tick`, `every` under 20 ticks, the condition of an `await until`, and
//! the handlers that can fire on consecutive ticks (`on change`, `stat`).
//! An `every` of 20 ticks or more runs at most once a second, and what it
//! reaches gets a warning even for a player.

use std::collections::{HashMap, VecDeque};

use seam_base::ctx::{ClassId, This};
use seam_base::diag::Diagnostic;
use seam_base::source::Span;
use seam_base::types::Ty;
use seam_mc::command::{NbtAccess, NbtTarget};
use seam_syntax::ast::{
    Block, Expr, FieldKind, Item, Module, Pattern, SelValue, SelectorArg, Stmt,
};

use crate::symbols::{FieldInfo, HandlerTarget};
use crate::{CallEdge, Checker, FnCtx, FnRef, Price, PriceSite, Unit};

const PLAYER_NOTE: &str = "the game serializes the whole player for every read or write: 9 µs, plus 0.3 µs per unlocked recipe (over 500 µs with every recipe unlocked)";
const PLAYER_HELP: &str =
    "keep the value in a `score` or `tag` field, or test items with `execute if items`";
const MOB_NOTE: &str = "the game serializes the whole entity for every read or write: about 3 µs per entity, where a score is 0.3 µs";
const MAYBE_PLAYER_NOTE: &str =
    "this may be a player, whose NBT costs 9 µs plus 0.3 µs per unlocked recipe";
const FIELD_NOTE: &str = "each statement that reads or writes an `nbt` field calls a macro on the entity's record: about 2 µs per entity, 6 µs above 8 entities, since a macro function caches only its 8 most recent argument sets";
const SCORE_HELP: &str = "keep per-tick state in a `score` or `tag` field";

/// The advancement triggers the game tests on every tick of a player, so
/// that a handler on one of them, which revokes itself, can run on
/// consecutive ticks: `tick`, the position (`location`), using an item,
/// standing in a block, sliding down one, levitating, riding in lava.
const TICKING_TRIGGERS: &[&str] = &[
    "minecraft:tick",
    "minecraft:location",
    "minecraft:using_item",
    "minecraft:enter_block",
    "minecraft:slide_down_block",
    "minecraft:levitation",
    "minecraft:ride_entity_in_lava",
];

/// How often a unit runs, as far as the price tags care.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Heat {
    /// Every tick.
    Hot,
    /// At most once a second: an `every` of 20 ticks or more.
    Warm,
}

impl Checker {
    /// An access of NBT at `span`, in the current unit.
    fn price(&mut self, cx: &FnCtx, price: Price, span: Span, field: Option<(String, Span)>) {
        if cx.unit == Unit::Other {
            return;
        }
        self.price_sites.push(PriceSite {
            unit: cx.unit,
            price,
            span,
            field,
            first: cx.first,
        });
    }

    /// A read or write of a field: an `nbt` one has a price.
    pub(crate) fn note_field(&mut self, cx: &FnCtx, field: &FieldInfo, span: Span) {
        if field.kind == FieldKind::Nbt {
            self.price(
                cx,
                Price::Field,
                span,
                Some((field.name.clone(), field.span)),
            );
        }
    }

    /// A call that runs the callee as part of the current unit, or, for a
    /// `start`, the callee's first segment.
    pub(crate) fn note_call(&mut self, cx: &FnCtx, callee: FnRef, start: bool) {
        if cx.unit != Unit::Other {
            self.call_edges.push(CallEdge {
                from: cx.unit,
                to: callee,
                first: cx.first,
                start,
            });
        }
    }

    /// What reading `class`'s NBT costs.
    fn class_price(&self, class: ClassId) -> Price {
        if self
            .symbols
            .classes
            .is_subclass(class, self.symbols.player())
        {
            Price::Player
        } else {
            Price::Mob {
                maybe_player: class == self.symbols.entity(),
            }
        }
    }

    /// A selector of the language with `nbt = ...` (`@a[nbt = {...}]`):
    /// its class, or its `type`, says whose NBT the game reads.
    pub(crate) fn selector_nbt(
        &mut self,
        cx: &FnCtx,
        class: ClassId,
        args: &[SelectorArg],
        span: Span,
    ) {
        let mut price = self.class_price(class);
        if price == (Price::Mob { maybe_player: true }) {
            for arg in args {
                if let SelectorArg::Vanilla { key, value } = arg
                    && key.name == "type"
                {
                    price = match value {
                        SelValue::Resource(resource) if resource.render() == "minecraft:player" => {
                            Price::Player
                        }
                        SelValue::Name(name) if name.name == "player" => Price::Player,
                        SelValue::Resource(_) | SelValue::Name(_) => Price::Mob {
                            maybe_player: false,
                        },
                        _ => price,
                    };
                }
            }
        }
        self.price(cx, price, span, None);
    }

    /// The NBT accesses of a vanilla line. `row_this` is the function's
    /// executor; `spliced` gives the type of the splice a range of the line
    /// stands for, if it is one.
    pub(crate) fn command_nbt(
        &mut self,
        cx: &FnCtx,
        row_this: This,
        line: &str,
        accesses: &[NbtAccess],
        spliced: impl Fn(&std::ops::Range<usize>) -> Option<Ty>,
        span_of: impl Fn(&std::ops::Range<usize>) -> Span,
    ) {
        for access in accesses {
            let price = match &access.target {
                NbtTarget::Executor => match row_this {
                    This::Entity(class) => self.class_price(class),
                    This::None => continue,
                },
                NbtTarget::Selector(range) => match spliced(range) {
                    Some(Ty::Entity(class, _)) => self.class_price(class),
                    // A constant's text, or the line's own.
                    _ => {
                        let text = &line[range.clone()];
                        if text == "@s" || text.starts_with("@s[") {
                            match row_this {
                                This::Entity(class) => self.class_price(class),
                                This::None => continue,
                            }
                        } else {
                            match seam_mc::selector::selects_players(text) {
                                Some(true) => Price::Player,
                                Some(false) => Price::Mob {
                                    maybe_player: false,
                                },
                                None => Price::Mob { maybe_player: true },
                            }
                        }
                    }
                },
                NbtTarget::Unknown => Price::Mob { maybe_player: true },
                NbtTarget::Summoned => Price::Mob {
                    maybe_player: false,
                },
            };
            self.price(cx, price, span_of(&access.range), None);
        }
    }

    /// The pass: which units run every tick, and the diagnostic of each
    /// access in them.
    pub(crate) fn per_tick_nbt(&mut self) {
        let sites = std::mem::take(&mut self.price_sites);
        let edges = std::mem::take(&mut self.call_edges);
        if sites.is_empty() {
            return;
        }
        let mut callees: HashMap<Unit, Vec<Unit>> = HashMap::new();
        let mut units: Vec<Unit> = Vec::new();
        for edge in &edges {
            let to = if edge.start {
                Unit::Start(edge.to)
            } else {
                Unit::Fn(edge.to)
            };
            callees.entry(edge.from).or_default().push(to);
            // What a coroutine calls in its first segment, `start` runs too.
            if let Unit::Fn(function) = edge.from
                && edge.first
            {
                callees.entry(Unit::Start(function)).or_default().push(to);
            }
            units.push(edge.from);
        }
        units.extend(sites.iter().map(|site| site.unit));
        // Each unit once, in the order first seen, so that the paths and
        // the diagnostics do not depend on hashing.
        let mut seen = std::collections::HashSet::new();
        units.retain(|unit| seen.insert(*unit));
        // What reaches each unit, hot roots first, so that a unit both hot
        // and warm is hot; the first path found is the one shown.
        let mut reached: HashMap<Unit, (Heat, Option<Unit>)> = HashMap::new();
        for heat in [Heat::Hot, Heat::Warm] {
            let mut queue: VecDeque<Unit> = VecDeque::new();
            for unit in &units {
                if self.root_heat(*unit) == Some(heat) && !reached.contains_key(unit) {
                    reached.insert(*unit, (heat, None));
                    queue.push_back(*unit);
                }
            }
            while let Some(unit) = queue.pop_front() {
                for callee in callees.get(&unit).into_iter().flatten() {
                    if !reached.contains_key(callee) {
                        reached.insert(*callee, (heat, Some(unit)));
                        queue.push_back(*callee);
                    }
                }
            }
        }
        // The unit through which a site runs hottest: its own, or, in a
        // coroutine's first segment, the `start` of it.
        let via = |site: &PriceSite| -> Option<(Heat, Unit)> {
            let own = reached.get(&site.unit).map(|(heat, _)| (*heat, site.unit));
            let started = match site.unit {
                Unit::Fn(function) if site.first => {
                    let unit = Unit::Start(function);
                    reached.get(&unit).map(|(heat, _)| (*heat, unit))
                }
                _ => None,
            };
            match (own, started) {
                (Some((Heat::Warm, _)), Some(started @ (Heat::Hot, _))) => Some(started),
                (Some(own), _) => Some(own),
                (None, started) => started,
            }
        };
        // The accesses of one field in one unit make one diagnostic.
        let mut groups: Vec<(PriceSite, Heat, Unit, Vec<Span>)> = Vec::new();
        let mut sorted = sites;
        sorted.sort_by_key(|site| (site.span.start, site.span.end));
        for site in sorted {
            let Some((heat, unit)) = via(&site) else {
                continue;
            };
            if let Some(field) = &site.field
                && let Some((_, _, _, more)) = groups
                    .iter_mut()
                    .find(|(first, _, at, _)| *at == unit && first.field.as_ref() == Some(field))
            {
                if !more.contains(&site.span) {
                    more.push(site.span);
                }
                continue;
            }
            groups.push((site, heat, unit, Vec::new()));
        }
        for (site, heat, unit, more) in groups {
            let path = self.path_to(unit, heat, &reached);
            let mut diagnostic = self.price_diagnostic(&site, heat);
            for span in more {
                diagnostic = diagnostic.with_label(span, "and here");
            }
            diagnostic = diagnostic.with_note(path);
            if heat == Heat::Warm && site.price == Price::Player {
                diagnostic = diagnostic.with_note(
                    "an `every` of 20 ticks or more runs at most once a second, so this is a warning and not an error",
                );
            }
            if diagnostic.is_error() {
                self.error(diagnostic);
            } else {
                self.warn(diagnostic);
            }
        }
    }

    fn price_diagnostic(&self, site: &PriceSite, heat: Heat) -> Diagnostic {
        let when = match heat {
            Heat::Hot => "every tick",
            Heat::Warm => "periodically",
        };
        match site.price {
            Price::Player => {
                let message = format!("a player's NBT is serialized {when} here");
                let diagnostic = if heat == Heat::Hot {
                    Diagnostic::error(message)
                } else {
                    Diagnostic::warning(message)
                };
                diagnostic
                    .with_label(site.span, "serializes the player")
                    .with_note(PLAYER_NOTE)
                    .with_help(PLAYER_HELP)
            }
            Price::Mob { maybe_player } => {
                let mut diagnostic =
                    Diagnostic::warning(format!("an entity's NBT is serialized {when} here"))
                        .with_label(site.span, "serializes the entity")
                        .with_note(MOB_NOTE);
                if maybe_player {
                    diagnostic = diagnostic.with_note(MAYBE_PLAYER_NOTE);
                }
                diagnostic.with_help(SCORE_HELP)
            }
            Price::Field => {
                let name = site.field.as_ref().map_or("", |(name, _)| name.as_str());
                Diagnostic::warning(format!(
                    "the `nbt` field `{name}` is accessed {when} through a macro"
                ))
                .with_label(site.span, "a macro call on the entity's record")
                .with_note(FIELD_NOTE)
                .with_help(SCORE_HELP)
            }
        }
    }

    /// Whether a unit runs every tick or every second of its own, before
    /// any call reaches it.
    fn root_heat(&self, unit: Unit) -> Option<Heat> {
        match unit {
            Unit::Tick | Unit::Poll(_) => Some(Heat::Hot),
            Unit::Every(ticks) if ticks < 20 => Some(Heat::Hot),
            Unit::Every(_) => Some(Heat::Warm),
            // A handler the tick fires whenever its value moves: `on
            // change`, and `stat`, which can count on every tick (walking).
            // The other scanned events happen once per death, join, leave
            // or `/trigger`.
            Unit::Fn(FnRef::Handler(index)) => {
                let meta = self.symbols.handler_meta.get(index)?;
                match &meta.target {
                    HandlerTarget::Change { .. } | HandlerTarget::Criterion(_) => Some(Heat::Hot),
                    _ if TICKING_TRIGGERS.contains(&meta.trigger.as_str()) => Some(Heat::Hot),
                    _ => None,
                }
            }
            Unit::Fn(_) | Unit::Start(_) | Unit::Other => None,
        }
    }

    /// The note that says how a unit comes to run every tick: the root and
    /// the calls from it.
    fn path_to(
        &self,
        unit: Unit,
        heat: Heat,
        reached: &HashMap<Unit, (Heat, Option<Unit>)>,
    ) -> String {
        let mut chain = vec![unit];
        let mut at = unit;
        while let Some((_, Some(caller))) = reached.get(&at) {
            if chain.contains(caller) {
                break;
            }
            chain.push(*caller);
            at = *caller;
        }
        chain.reverse();
        let names: Vec<String> = chain.iter().map(|unit| self.unit_name(*unit)).collect();
        let when = match heat {
            Heat::Hot => "this runs every tick",
            Heat::Warm => "this runs periodically",
        };
        format!("{when}: {}", names.join(" → "))
    }

    fn unit_name(&self, unit: Unit) -> String {
        match unit {
            Unit::Tick => "`tick`".to_owned(),
            Unit::Every(ticks) if ticks % 20 == 0 => format!("`every {}s`", ticks / 20),
            Unit::Every(ticks) => format!("`every {ticks}t`"),
            Unit::Poll(reference) => format!(
                "the `await until` condition of `{}`",
                self.fn_name(reference)
            ),
            Unit::Fn(reference) => format!("`{}`", self.fn_name(reference)),
            Unit::Start(reference) => format!("`start {}`", self.fn_name(reference)),
            Unit::Other => "`load`".to_owned(),
        }
    }

    fn fn_name(&self, reference: FnRef) -> String {
        if let FnRef::Handler(index) = reference
            && let Some(meta) = self.symbols.handler_meta.get(index)
        {
            let class = self.class_name(meta.class);
            return match &meta.target {
                HandlerTarget::Change { field } => format!("on change {field}` of `{class}"),
                HandlerTarget::Criterion(criterion) => format!("on {class}.stat {criterion}"),
                HandlerTarget::Advancement { trigger, .. } => {
                    format!("on {class}.advancement {trigger}")
                }
                _ => format!("on {class}.{}", meta.event),
            };
        }
        let info = self.symbols.function(reference);
        match info.class {
            Some(class) => format!("{}.{}", self.class_name(class), info.name),
            None => info.name.clone(),
        }
    }
}

/// How a statement can end, for the first segment of a coroutine: whether
/// some path reaches the statement after it without a wait, and whether some
/// path leaves the coroutine by `return` without a wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Reach {
    pub through: bool,
    pub returns: bool,
}

impl Reach {
    const THROUGH: Reach = Reach {
        through: true,
        returns: false,
    };
    const WAITS: Reach = Reach {
        through: false,
        returns: false,
    };

    fn either(self, other: Reach) -> Reach {
        Reach {
            through: self.through || other.through,
            returns: self.returns || other.returns,
        }
    }
}

impl Checker {
    /// The body of every coroutine and the class of its owner, by its
    /// reference.
    pub(crate) fn collect_coroutines(&mut self, module: &Module) {
        for (index, item) in module.items.iter().enumerate() {
            match item {
                Item::Fn(decl) if decl.is_async => {
                    if let Some(free) = self.symbols.free_fn_named(&decl.name.name) {
                        self.coroutines
                            .insert(FnRef::Free(free), (None, decl.body.clone()));
                    }
                }
                Item::Entity(entity) => {
                    let Some(class) = self.symbols.class_named(&entity.name.name) else {
                        continue;
                    };
                    for method in entity.methods.iter().filter(|m| m.is_async) {
                        if let Some(reference) = self.symbols.method(class, &method.name.name)
                            && self.symbols.function(reference).item == index
                        {
                            self.coroutines
                                .insert(reference, (Some(class), method.body.clone()));
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// How a block can end, read as the lowering splits a coroutine
    /// (`coroutine.rs`): it leaves the chain only where a wait runs. `owner`
    /// is the class whose methods a bare call names; `path` holds the
    /// awaited coroutines being read, against a cycle.
    pub(crate) fn block_reach(
        &self,
        block: &Block,
        owner: Option<ClassId>,
        path: &mut Vec<FnRef>,
    ) -> Reach {
        let mut reach = Reach::THROUGH;
        for stmt in &block.stmts {
            if !reach.through {
                break;
            }
            let next = self.reach(stmt, owner, path);
            reach = Reach {
                through: next.through,
                returns: reach.returns || next.returns,
            };
        }
        reach
    }

    /// How a statement can end (see [`Reach`]).
    pub(crate) fn reach(
        &self,
        stmt: &Stmt,
        owner: Option<ClassId>,
        path: &mut Vec<FnRef>,
    ) -> Reach {
        match stmt {
            Stmt::AwaitTime(..) | Stmt::AwaitUntil(_) => Reach::WAITS,
            Stmt::Return(..) => Reach {
                through: false,
                returns: true,
            },
            // An awaited coroutine is inlined: its `return` continues the
            // caller in the same chain.
            Stmt::AwaitCall(call) => {
                let Some(reference) = self.awaited(call, owner) else {
                    return Reach::THROUGH;
                };
                let Some((class, body)) = self.coroutines.get(&reference) else {
                    return Reach::THROUGH;
                };
                if path.contains(&reference) {
                    return Reach::THROUGH;
                }
                path.push(reference);
                let inner = self.block_reach(body, *class, path);
                path.pop();
                Reach {
                    through: inner.through || inner.returns,
                    returns: false,
                }
            }
            Stmt::If {
                then, otherwise, ..
            }
            | Stmt::IfLet {
                then, otherwise, ..
            } => {
                let then = self.block_reach(then, owner, path);
                match otherwise {
                    Some(otherwise) => then.either(self.block_reach(otherwise, owner, path)),
                    None => then.either(Reach::THROUGH),
                }
            }
            Stmt::Match { arms, .. } => {
                let mut reach = Reach::WAITS;
                for arm in arms {
                    reach = reach.either(self.block_reach(&arm.body, owner, path));
                }
                // Without `_`, a value no arm takes goes on.
                let total = arms.iter().any(|arm| {
                    arm.patterns
                        .iter()
                        .any(|p| matches!(p, Pattern::Wildcard(_)))
                });
                if total {
                    reach
                } else {
                    reach.either(Reach::THROUGH)
                }
            }
            // A loop that runs at least once and waits on every path through
            // its body reaches what follows only after a wait; `while true`
            // without `break` never does.
            Stmt::While { cond, body } => {
                let reach = self.block_reach(body, owner, path);
                if matches!(cond, Expr::Bool(true, _)) && !contains_break(body) {
                    Reach {
                        through: false,
                        returns: reach.returns,
                    }
                } else {
                    reach.either(Reach::THROUGH)
                }
            }
            Stmt::ForRange { from, to, body, .. } => {
                let body = self.block_reach(body, owner, path);
                let runs = match (self.consts.get(&from.span()), self.consts.get(&to.span())) {
                    (Some(crate::Const::Int(a)), Some(crate::Const::Int(b))) => a < b,
                    _ => false,
                };
                if runs {
                    body
                } else {
                    body.either(Reach::THROUGH)
                }
            }
            Stmt::AtThis(body)
            | Stmt::Positioned(_, body)
            | Stmt::In(_, body)
            | Stmt::Anchored(_, body) => self.block_reach(body, owner, path),
            // `const if` keeps one branch per copy; a `const for` body cannot
            // wait and may run no time.
            Stmt::ConstIf {
                then, otherwise, ..
            } => {
                let then = self.block_reach(then, owner, path);
                match otherwise {
                    Some(otherwise) => then.either(self.block_reach(otherwise, owner, path)),
                    None => then.either(Reach::THROUGH),
                }
            }
            Stmt::ConstFor { body, .. } => {
                self.block_reach(body, owner, path).either(Reach::THROUGH)
            }
            // An `attach` body runs only on an entity not yet attached.
            Stmt::Attach {
                body: Some(body), ..
            } => self.block_reach(body, owner, path).either(Reach::THROUGH),
            _ => Reach::THROUGH,
        }
    }

    /// The coroutine an `await f()` names: as the walk resolved the call, or
    /// by its name when the walk has not reached it.
    fn awaited(&self, call: &Expr, owner: Option<ClassId>) -> Option<FnRef> {
        let Expr::Call { callee, span, .. } = call else {
            return None;
        };
        if let Some(crate::CallTarget::Fn(reference)) = self.calls.get(span) {
            return Some(*reference);
        }
        match &**callee {
            Expr::Name(name) => owner
                .and_then(|class| self.symbols.method(class, &name.name))
                .or_else(|| self.symbols.free_fn_named(&name.name).map(FnRef::Free)),
            // `await this.v()`: a coroutine of the same owner.
            Expr::Field { base, name } if matches!(&**base, Expr::This(_)) => {
                owner.and_then(|class| self.symbols.method(class, &name.name))
            }
            _ => None,
        }
    }
}

/// Whether a loop body holds a `break` that leaves it (not one of a nested
/// loop).
fn contains_break(block: &Block) -> bool {
    block.stmts.iter().any(|stmt| match stmt {
        Stmt::Break(..) => true,
        Stmt::If {
            then, otherwise, ..
        }
        | Stmt::IfLet {
            then, otherwise, ..
        } => contains_break(then) || otherwise.as_ref().is_some_and(contains_break),
        Stmt::Match { arms, .. } => arms.iter().any(|arm| contains_break(&arm.body)),
        Stmt::ConstIf {
            then, otherwise, ..
        } => contains_break(then) || otherwise.as_ref().is_some_and(contains_break),
        Stmt::AtThis(body)
        | Stmt::Positioned(_, body)
        | Stmt::In(_, body)
        | Stmt::Anchored(_, body) => contains_break(body),
        Stmt::Attach {
            body: Some(body), ..
        }
        | Stmt::Summon {
            body: Some(body), ..
        } => contains_break(body),
        _ => false,
    })
}

impl Checker {
    /// An `nbt` field named in a selector: it lives in the entity's record,
    /// not in a score, so no selector argument can test it.
    pub(crate) fn nbt_in_selector(&mut self, name: &str, span: Span) {
        self.error(
            Diagnostic::error(format!(
                "`{name}` is an `nbt` field, which a selector cannot test"
            ))
            .with_label(span, "kept in the entity's record, not in a score")
            .with_help(format!(
                "bind the entity and test it in the body: `for e in @e[...] {{ if e.{name} ... }}`"
            )),
        );
    }
}
