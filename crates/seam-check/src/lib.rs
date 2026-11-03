//! The checker: name resolution, context rows, types and multiplicities
//! (`docs/spec.md` 3.2 to 3.8).
//!
//! The checker walks every function once, carrying the row that holds at
//! each statement, and reports every violation it finds rather than
//! stopping at the first. The result, [`Checked`], holds the symbol tables
//! and the type of every expression, for the lowering that follows.

mod eval;
mod expr;
mod guard;
mod price;
mod stmt;
mod symbols;

use std::collections::{HashMap, HashSet};

use petgraph::algo::astar;
use petgraph::graph::{DiGraph, NodeIndex};

use seam_base::ctx::{At, ClassId, EnumId, In, Mismatch, Row, This};
use seam_base::diag::Diagnostic;
use seam_base::source::Span;
use seam_base::types::{Location, Ty};
use seam_syntax::ast::*;

pub use eval::{EvalError, eval, game_cos, game_round, game_sin, int_op};
pub use guard::GuardTest;
pub use stmt::MAX_COPIES;
pub use symbols::{BUILTIN_FUNCTIONS, RELATIONS};
pub use symbols::{
    ClassInfo, EVENTS, EventTakes, ExternInfo, FieldInfo, FnInfo, FnRef, HandlerMeta,
    HandlerTarget, Symbols, VarInfo,
};

/// What a call expression resolved to. The lowering reads it instead of
/// resolving the callee a second time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallTarget {
    /// A function of the language itself (`max`, `count`, `float`, ...):
    /// a plain name that nothing in scope shadows.
    Builtin(&'static str),
    /// A declared function or method.
    Fn(FnRef),
    /// An `extern fn`, by its index in `Symbols::externs` (D47).
    Extern(usize),
}

/// Where a `${...}` splice of a vanilla command stands inside a text
/// component argument (design 3.11, #16), so that the lowering writes a
/// component for it instead of a place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextForm {
    /// In component position, `["", ${hp}]`: the splice becomes a
    /// component object.
    Component,
    /// Inside a double-quoted string, `"HP: ${hp}"`: the string, given as
    /// its byte range in the command's text with the quotes, becomes a
    /// component array.
    Quoted { string: std::ops::Range<usize> },
}

/// A value known at compile time.
#[derive(Clone, Debug, PartialEq)]
pub enum Const {
    /// An `int`, or a `bool` as 0 or 1.
    Int(i32),
    Float(f64),
    Str(String),
}

/// The value of a constant expression, as the lowering folds it: `int`
/// arithmetic is 32-bit with floor division and modulo and folds only when
/// it does not overflow; a `float` folds as a literal or its negation; a
/// string as a literal. `name` gives the value of a constant binding, or
/// `None` for any other name; `member` the value of `Enum.Variant`, or
/// `None` for any other `a.b`. Nothing else folds.
pub(crate) fn fold(
    expr: &Expr,
    name: &dyn Fn(&str) -> Option<Const>,
    member: &dyn Fn(&str, &str) -> Option<Const>,
) -> Option<Const> {
    match expr {
        Expr::Int(value, _) => i32::try_from(*value).ok().map(Const::Int),
        Expr::Bool(value, _) => Some(Const::Int(i32::from(*value))),
        Expr::Float(value, _) => Some(Const::Float(*value)),
        Expr::Str(text, _) => Some(Const::Str(text.clone())),
        Expr::Name(ident) => name(&ident.name),
        Expr::Field { base, name: field } => match &**base {
            Expr::Name(prefix) => member(&prefix.name, &field.name),
            _ => None,
        },
        Expr::Unary {
            op: UnaryOp::Neg,
            expr: inner,
            ..
        } => match fold(inner, name, member)? {
            Const::Int(value) => value.checked_neg().map(Const::Int),
            Const::Float(value) => Some(Const::Float(-value)),
            Const::Str(_) => None,
        },
        Expr::Unary {
            op: UnaryOp::Not,
            expr: inner,
            ..
        } => match fold(inner, name, member)? {
            Const::Int(value) => Some(Const::Int(i32::from(value == 0))),
            _ => None,
        },
        Expr::Binary { op, lhs, rhs, .. } => {
            let (Const::Int(l), Const::Int(r)) =
                (fold(lhs, name, member)?, fold(rhs, name, member)?)
            else {
                return None;
            };
            int_op(*op, l, r).map(Const::Int)
        }
        _ => None,
    }
}

/// A program that passed the checker.
#[derive(Clone, Debug)]
pub struct Checked {
    pub symbols: Symbols,
    /// The type of every expression, by its span.
    pub types: HashMap<Span, Ty>,
    /// The target of every call expression, by the span of the call.
    pub calls: HashMap<Span, CallTarget>,
    /// The value of every expression that folds to a constant, by its span.
    pub consts: HashMap<Span, Const>,
    /// Every splice that stands in a text component argument of a vanilla
    /// command, by the span of its expression (#16).
    pub text_splices: HashMap<Span, TextForm>,
    /// The tests of every `when` guard, by function (spec 3.5).
    pub guards: HashMap<FnRef, Vec<GuardTest>>,
    /// The branch every `const if` whose condition folds keeps, by the
    /// statement's span: `true` for the first block (spec 3.4).
    pub const_branches: HashMap<Span, bool>,
    pub warnings: Vec<Diagnostic>,
}

impl Checked {
    /// The constant value of the expression at `span`, if it has one.
    pub fn const_at(&self, span: Span) -> Option<&Const> {
        self.consts.get(&span)
    }

    /// The `int` (or `bool`) constant at `span`, if the expression is one.
    pub fn const_int(&self, span: Span) -> Option<i32> {
        match self.consts.get(&span) {
            Some(Const::Int(value)) => Some(*value),
            _ => None,
        }
    }

    /// The target of the call expression at `span`.
    pub fn call_target(&self, span: Span) -> Option<CallTarget> {
        self.calls.get(&span).copied()
    }

    /// The built-in function called at `span`, if the call is one.
    pub fn builtin_at(&self, span: Span) -> Option<&'static str> {
        match self.call_target(span) {
            Some(CallTarget::Builtin(name)) => Some(name),
            _ => None,
        }
    }

    /// The branch a `const if` keeps when its condition folded in the
    /// checker; `None` when it depends on a `const for` variable.
    pub fn const_branch(&self, span: Span) -> Option<bool> {
        self.const_branches.get(&span).copied()
    }

    /// The tests of the `when` guard of `reference`, if it has one.
    pub fn guard(&self, reference: FnRef) -> Option<&[GuardTest]> {
        self.guards.get(&reference).map(Vec::as_slice)
    }

    /// The declared function called at `span`, if the call is one.
    pub fn fn_at(&self, span: Span) -> Option<FnRef> {
        match self.call_target(span) {
            Some(CallTarget::Fn(reference)) => Some(reference),
            _ => None,
        }
    }

    /// The `extern fn` called at `span`, if the call is one of those.
    pub fn extern_at(&self, span: Span) -> Option<&ExternInfo> {
        match self.call_target(span) {
            Some(CallTarget::Extern(index)) => self.symbols.externs.get(index),
            _ => None,
        }
    }
}

/// Check a parsed module. Every error is reported; the result is returned
/// only when there was none.
pub fn check(module: &Module) -> Result<Checked, Vec<Diagnostic>> {
    let mut missing = None;
    let namespace = match &module.namespace {
        Some(namespace) => namespace.name.clone(),
        None => {
            missing = Some(
                Diagnostic::error("the program declares no `namespace`")
                    .with_note("the root file starts with `namespace <name>`; only a file read through `import` may leave it out (spec 3.10)"),
            );
            String::new()
        }
    };
    let (symbols, mut errors) = symbols::collect(module, &namespace);
    errors.extend(missing);
    let mut checker = Checker {
        symbols,
        namespace,
        types: HashMap::new(),
        calls: HashMap::new(),
        consts: HashMap::new(),
        text_splices: HashMap::new(),
        guards: HashMap::new(),
        const_branches: HashMap::new(),
        errors,
        warnings: Vec::new(),
        await_edges: Vec::new(),
        price_sites: Vec::new(),
        call_edges: Vec::new(),
        coroutines: HashMap::new(),
    };
    checker.collect_coroutines(module);
    checker.module(module);
    checker.awaited_polls();
    checker.async_cycles();
    checker.per_tick_nbt();
    let mut errors = checker.errors;
    if errors.is_empty() {
        Ok(Checked {
            symbols: checker.symbols,
            types: checker.types,
            calls: checker.calls,
            consts: checker.consts,
            text_splices: checker.text_splices,
            guards: checker.guards,
            const_branches: checker.const_branches,
            warnings: checker.warnings,
        })
    } else {
        errors.sort_by_key(|d| d.labels.first().map_or(0, |label| label.span.start));
        Err(errors)
    }
}

struct Checker {
    symbols: Symbols,
    /// The program's namespace, which a `function` argument of a vanilla
    /// command names its functions in.
    namespace: String,
    types: HashMap<Span, Ty>,
    calls: HashMap<Span, CallTarget>,
    consts: HashMap<Span, Const>,
    text_splices: HashMap<Span, TextForm>,
    guards: HashMap<FnRef, Vec<GuardTest>>,
    const_branches: HashMap<Span, bool>,
    errors: Vec<Diagnostic>,
    warnings: Vec<Diagnostic>,
    /// Every `await f()`: the caller, the callee and the call's span, for
    /// the async recursion check (3.8).
    await_edges: Vec<(FnRef, FnRef, Span)>,
    /// Every read or write of NBT that has a price per tick (spec 3.4).
    price_sites: Vec<PriceSite>,
    /// Every call that runs the callee in the caller's tick: a call, an
    /// `await f()`, a `function` line, and a `start`, which runs the
    /// coroutine's first segment.
    call_edges: Vec<CallEdge>,
    /// The body of every coroutine and its owner's class, for whether an
    /// `await f()` waits.
    coroutines: HashMap<FnRef, (Option<ClassId>, Block)>,
}

/// A call, for the price tags: from a unit, to a function, whether it is
/// in the first segment of a coroutine, and whether it runs only the
/// callee's first segment (`start f()`, `await f()`).
#[derive(Clone, Copy, Debug)]
struct CallEdge {
    from: Unit,
    to: FnRef,
    first: bool,
    start: bool,
}

/// What a statement runs as part of, for the price tags of NBT in per-tick
/// code (spec 3.4, #96): the roots are what runs every tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Unit {
    Fn(FnRef),
    Tick,
    /// An `every` block, by its period in ticks.
    Every(u64),
    /// The condition of an `await until` in a coroutine, which its `.poll`
    /// evaluates every tick while an instance waits.
    Poll(FnRef),
    /// The first segment of a coroutine, which `start` runs in its own
    /// chain: what comes before the coroutine's first wait.
    Start(FnRef),
    /// `load`, a contract clause, an initializer: never per tick.
    Other,
}

/// What an access of NBT costs, by whose NBT it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Price {
    /// A player's entity NBT: 9 µs and 0.3 µs per unlocked recipe.
    Player,
    /// Another entity's NBT, or one that may not be a player: about 3 µs.
    Mob { maybe_player: bool },
    /// An `nbt` field, through the macro of its record: 2 to 6 µs.
    Field,
}

/// One access of NBT: where it is, what it costs, and, for a field, its
/// name (the accesses of one field in one unit make one warning).
#[derive(Clone, Debug)]
struct PriceSite {
    unit: Unit,
    price: Price,
    span: Span,
    /// A field's name and the span of its declaration.
    field: Option<(String, Span)>,
    /// Whether it is in the first segment of a coroutine.
    first: bool,
}

/// What a name in scope refers to.
#[derive(Clone, Debug)]
enum Binding {
    /// A `score`, `nbt` or `const` local, or a parameter.
    Local {
        ty: Ty,
        location: Location,
        assignable: bool,
        /// The value of a `const` local whose initializer folds.
        value: Option<Const>,
    },
    /// A world-side name: a bound entity, or a `let` of a query, a relation
    /// or `this`. `executor` is set when the name is an entity that was the
    /// executor where it was bound.
    World { ty: Ty, executor: Option<u32> },
}

#[derive(Default)]
struct Scope {
    names: HashMap<String, Binding>,
    /// A command before the current statement that moved the executor
    /// while the position was the executor's (#20): the statements of this
    /// scope still run at the position taken before the move.
    moved: Option<Moved>,
    /// Whether this scope's row has `at: this`, so that a move in it or in
    /// a nested block of the same executor makes its position stale.
    at_this: bool,
    /// Whether a move inside this scope reaches the scope around it: true
    /// for a block of the same executor (`if`, `while`, `at this`,
    /// `positioned`, ...), false where the executor changes (`for b in q`,
    /// `if let`, `summon`, `attach`) and for the scope of the parameters.
    passes: bool,
}

/// The command that moved the executor: where it stands, and its word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Moved {
    span: Span,
    command: &'static str,
}

/// Which contract clause an expression is in, for `old`, `result` and
/// `alive`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Clause {
    None,
    Requires,
    Ensures,
    Other,
}

/// How a call expression is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CallMode {
    Plain,
    Start,
    Cancel,
    /// `await f()`: inlined into the caller's coroutine (3.8).
    Await,
}

/// The state of one function body while it is checked.
struct FnCtx {
    /// For messages: the function's name, or `tick` and `load`.
    name: String,
    /// The executor the function was declared with; the row after an
    /// `await` returns to it.
    owner: This,
    ret: Option<Ty>,
    is_async: bool,
    /// The function being checked; `None` for `tick`, `load` and clauses.
    reference: Option<FnRef>,
    scopes: Vec<Scope>,
    /// Identity of the current executor; a bound name that aliases it is
    /// `this`.
    executor: u32,
    next_executor: u32,
    /// Nesting inside bodies that run as another entity and may run for
    /// several of them, or for a new one (`for b in q`, `summon`): no
    /// `return` can leave them.
    fork_depth: u32,
    /// Nesting inside the bound body of an `if let`: one other executor,
    /// which a `return` may leave (D18), but not the coroutine's owner.
    binding_depth: u32,
    /// Nesting inside context blocks (`at this`, `positioned`, `in`,
    /// `anchored`, `attach`).
    block_depth: u32,
    /// The loops the current statement is in, innermost last.
    loops: Vec<LoopEntry>,
    clause: Clause,
    /// What the statements run as part of, for the per-tick price tags.
    unit: Unit,
    /// Whether the statement is in the first segment of the coroutine,
    /// which `start` runs in the caller's chain: no `await` comes before it.
    first: bool,
}

/// A loop around the current statement, for `break` and `continue`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LoopEntry {
    /// Whether the loop is a fork over a query, which `break` cannot stop.
    fork: bool,
    /// Whether the body awaits, which splits it into continuations.
    awaits: bool,
    /// Whether the loop is a `const for`, unrolled: nothing to leave.
    unrolled: bool,
}

impl FnCtx {
    fn new(name: impl Into<String>, owner: This, ret: Option<Ty>, is_async: bool) -> Self {
        Self {
            name: name.into(),
            owner,
            ret,
            is_async,
            reference: None,
            scopes: vec![Scope::default()],
            executor: 0,
            next_executor: 1,
            fork_depth: 0,
            binding_depth: 0,
            block_depth: 0,
            loops: Vec::new(),
            clause: Clause::None,
            unit: Unit::Other,
            first: true,
        }
    }

    /// A scope for a body that runs as another entity, or that re-enters
    /// a position (`fresh`): a move before it does not reach its
    /// statements, and a move inside it does not reach the scope around.
    fn push(&mut self) {
        self.push_scope(false, false, false);
    }

    fn push_scope(&mut self, at_this: bool, passes: bool, fresh: bool) {
        let moved = if fresh {
            None
        } else {
            self.scopes.last().and_then(|scope| scope.moved)
        };
        self.scopes.push(Scope {
            names: HashMap::new(),
            moved,
            at_this,
            passes,
        });
    }

    fn pop(&mut self) {
        self.scopes.pop();
    }

    /// A command moved the executor (#20): every scope of the same
    /// executor whose position is the executor's own, from the innermost
    /// outwards, now runs at a position taken before the move.
    fn record_move(&mut self, moved: Moved) {
        for scope in self.scopes.iter_mut().rev() {
            if scope.at_this {
                scope.moved = Some(moved);
            }
            if !scope.passes {
                break;
            }
        }
    }

    /// The move that makes the current position stale, if any.
    fn moved(&self) -> Option<Moved> {
        self.scopes.last().and_then(|scope| scope.moved)
    }

    /// Forget one move once it has been reported, so that it is reported
    /// once; or every move, after an `await` rebuilds the row.
    fn forget_move(&mut self, moved: Option<Moved>) {
        for scope in &mut self.scopes {
            if moved.is_none() || scope.moved == moved {
                scope.moved = None;
            }
        }
    }

    /// The class of the coroutine's owner, whose methods a bare call names.
    fn owner_class(&self) -> Option<ClassId> {
        match self.owner {
            This::Entity(class) => Some(class),
            This::None => None,
        }
    }

    fn lookup(&self, name: &str) -> Option<&Binding> {
        self.scopes
            .iter()
            .rev()
            .find_map(|scope| scope.names.get(name))
    }

    fn declared_here(&self, name: &str) -> bool {
        self.scopes
            .last()
            .is_some_and(|scope| scope.names.contains_key(name))
    }

    fn declare(&mut self, name: &str, binding: Binding) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.names.insert(name.to_owned(), binding);
        }
    }

    /// Enter a body that runs as another entity; returns the new executor's id.
    fn enter_executor(&mut self) -> u32 {
        let id = self.next_executor;
        self.next_executor += 1;
        self.executor = id;
        id
    }

    /// After an `await` the continuation runs as the owner at its own
    /// position: no earlier move applies, and the scope's position is the
    /// executor's from here on.
    fn restart_position(&mut self) {
        self.forget_move(None);
        let at_this = self.row_after_await().at == At::This;
        if let Some(scope) = self.scopes.last_mut() {
            scope.at_this = at_this;
        }
    }

    /// The row after an `await`: the owner, at its own position.
    fn row_after_await(&self) -> Row {
        match self.owner {
            This::Entity(class) => Row {
                this: This::Entity(class),
                at: At::This,
                dim: In::Any,
            },
            This::None => Row::EMPTY,
        }
    }
}

/// The row that holds after two branches: the weaker position, the
/// dimension only when both agree.
fn meet(a: &Row, b: &Row) -> Row {
    Row {
        this: a.this,
        at: a.at.min(b.at),
        dim: if a.dim == b.dim {
            a.dim.clone()
        } else {
            In::Any
        },
    }
}

impl Checker {
    fn error_at(&mut self, span: Span, message: impl Into<String>, label: impl Into<String>) {
        self.errors
            .push(Diagnostic::error(message).with_label(span, label));
    }

    fn error(&mut self, diagnostic: Diagnostic) {
        self.errors.push(diagnostic);
    }

    fn warn(&mut self, diagnostic: Diagnostic) {
        self.warnings.push(diagnostic);
    }

    /// The warning of #20 (design 3.2): a statement that needs the
    /// position after a command moved the executor under `at: this`.
    /// `label` says how the statement uses the position; the move is
    /// reported once.
    fn stale_position(&mut self, cx: &mut FnCtx, span: Span, label: &str) {
        let Some(moved) = cx.moved() else {
            return;
        };
        let command = moved.command;
        self.warn(
            Diagnostic::warning(format!(
                "`@s` was moved by `{command}`, so the position is no longer the executor's"
            ))
            .with_label(span, label)
            .with_label(moved.span, "the executor moved here")
            .with_note("`at this` takes the executor's position when its block is entered; a later move does not follow")
            .with_help(format!("wrap the statements after the `{command}` in `at this {{ ... }}`")),
        );
        cx.forget_move(Some(moved));
    }

    fn class_name(&self, class: ClassId) -> String {
        self.symbols.classes.name(class).to_owned()
    }

    fn render(&self, ty: &Ty) -> String {
        ty.render(&self.symbols.classes)
    }

    fn module(&mut self, module: &Module) {
        let mut sweeps = 0;
        for (index, item) in module.items.iter().enumerate() {
            match item {
                Item::Entity(decl) => self.entity(decl),
                Item::Fn(decl) => {
                    if let Some(index) = self.symbols.free_fn_named(&decl.name.name) {
                        self.function(decl, FnRef::Free(index));
                    }
                }
                Item::Global(decl) => self.global(decl),
                Item::Const(_) | Item::Enum(_) | Item::Extern(_) => {}
                Item::Tick(block) => self.entry("tick", Unit::Tick, block),
                Item::Load(block) => self.entry("load", Unit::Other, block),
                Item::Every(ticks, span, block) => {
                    if *ticks == 0 || *ticks > i32::MAX as u64 {
                        self.error_at(
                            *span,
                            "the period of `every` is at least `1t` and fits a `schedule` time",
                            "period",
                        );
                    }
                    self.entry("every", Unit::Every(*ticks), block);
                }
                Item::Sweep(decl) => self.sweep(decl, &mut sweeps),
                // Resolved by the loader before checking (spec 3.10).
                Item::Import(_) => {}
                // A handler is checked as the function the symbol table made
                // of it: no parameters, a fixed row, at most a `cost` clause.
                Item::Handler(_) => {
                    if let Some(handler) = self
                        .symbols
                        .handler_meta
                        .iter()
                        .position(|meta| meta.item == index)
                    {
                        let decl = self.symbols.handler_decls[handler].clone();
                        self.function(&decl, FnRef::Handler(handler));
                    }
                }
            }
        }
    }

    /// `sweep every <time> [grace <time>]` (spec 3.3, D49): once per
    /// program, each time a `schedule` time.
    fn sweep(&mut self, decl: &SweepDecl, seen: &mut usize) {
        const MAX_GRACE: u64 = i32::MAX as u64 - 1;
        *seen += 1;
        if *seen > 1 {
            self.error_at(
                decl.span,
                "a program has at most one `sweep every`",
                "a second sweep",
            );
        }
        let (period, span) = decl.period;
        if period == 0 || period > i32::MAX as u64 {
            self.error_at(
                span,
                "the period of `sweep every` is at least `1t` and fits a `schedule` time",
                "period",
            );
        }
        // The game time wraps at 2147483647, so a stamp is at most
        // 2147483646 ticks old (D49).
        if let Some((grace, span)) = decl.grace
            && (grace == 0 || grace > MAX_GRACE)
        {
            self.error_at(
                span,
                "the grace of `sweep every` is `1t` to `2147483646t`",
                "grace",
            );
        }
    }

    fn entry(&mut self, name: &str, unit: Unit, block: &Block) {
        let mut cx = FnCtx::new(name, This::None, None, false);
        cx.unit = unit;
        self.block(&mut cx, Row::EMPTY, block);
    }

    fn global(&mut self, decl: &GlobalDecl) {
        let Some(init) = &decl.init else { return };
        let Some(info) = self.symbols.global_named(&decl.name.name).cloned() else {
            return;
        };
        let mut cx = FnCtx::new("load", This::None, None, false);
        if let Some(ty) = self.expr(&mut cx, &Row::EMPTY, init)
            && ty != info.ty
        {
            let (declared, given) = (self.render(&info.ty), self.render(&ty));
            self.error_at(
                init.span(),
                format!(
                    "`{}` is declared `{declared}`, but the initializer is `{given}`",
                    decl.name.name
                ),
                "initializer",
            );
        }
    }

    fn entity(&mut self, decl: &EntityDecl) {
        let Some(class) = self.symbols.class_named(&decl.name.name) else {
            return;
        };
        let row = Row::EMPTY.requiring_this(class);
        for field in &decl.fields {
            let Some(default) = &field.default else {
                continue;
            };
            let Some(info) = self.symbols.field(class, &field.name.name).cloned() else {
                continue;
            };
            let mut cx = FnCtx::new(decl.name.name.clone(), This::None, None, false);
            if let Some(ty) = self.expr(&mut cx, &Row::EMPTY, default)
                && ty != info.ty
            {
                let (declared, given) = (self.render(&info.ty), self.render(&ty));
                self.error_at(
                    default.span(),
                    format!(
                        "the default of `{}` must be `{declared}`, but it is `{given}`",
                        field.name.name
                    ),
                    "default",
                );
            }
            if self.is_constant(&cx, default) {
                self.const_eval(&cx, default);
            } else {
                self.error_at(
                    default.span(),
                    "a field default must be a constant",
                    "not constant",
                );
            }
        }
        for invariant in &decl.invariants {
            let mut cx = FnCtx::new(decl.name.name.clone(), This::Entity(class), None, false);
            cx.clause = Clause::Other;
            self.expect_type(&mut cx, &row, invariant, &Ty::Bool, "an invariant");
        }
        for (index, method) in decl.methods.iter().enumerate() {
            if index < self.symbols.class(class).methods.len() {
                self.function(method, FnRef::Method(class, index));
            }
        }
    }

    /// Spec 3.8: only `score` locals and `score`-backed parameters may be
    /// live across an `await`. An `nbt` local and a `float` or `string`
    /// parameter live in storage shared by every instance of the coroutine,
    /// so a use of one with an `await` between its definition and the use
    /// is an error (#79). A local declared and consumed between two awaits,
    /// even inside a loop that awaits, is fine: nothing of it survives a
    /// suspension.
    fn storage_across_await(&mut self, decl: &FnDecl, info: &FnInfo) {
        let mut walk = StorageWalk::default();
        for (param, (_, ty)) in decl.params.iter().zip(&info.params) {
            if matches!(ty, Ty::Float | Ty::Str) {
                let kind = self.render(ty);
                walk.declared.insert(
                    param.name.name.clone(),
                    (
                        param.name.span,
                        format!("a `{kind}` parameter, passed in storage"),
                    ),
                );
            }
        }
        walk.block(&decl.body.stmts);
        for (name, use_span, (decl_span, what)) in walk.crossings {
            self.error(
                Diagnostic::error(format!(
                    "`{name}` is {what}; it cannot be used after an `await`"
                ))
                .with_label(use_span, "used here, after an `await`")
                .with_label(decl_span, "defined here")
                .with_note("storage is shared by every instance of the coroutine, so only `score` values survive a suspension (spec 3.8)")
                .with_help("keep it in a `score` (`int(...)` for a fixed-point value), or define and use it between two awaits"),
            );
        }
    }

    fn function(&mut self, decl: &FnDecl, reference: FnRef) {
        let info = self.symbols.function(reference).clone();
        let mut cx = FnCtx::new(
            info.name.clone(),
            info.row.this,
            info.ret.clone(),
            info.is_async,
        );
        cx.reference = Some(reference);
        cx.unit = Unit::Fn(reference);
        for (name, ty) in &info.params {
            cx.declare(
                name,
                Binding::Local {
                    ty: ty.clone(),
                    location: Location::Score,
                    assignable: false,
                    value: None,
                },
            );
        }
        if info.is_async && decl.body.awaits() {
            self.storage_across_await(decl, &info);
        }
        if info.class.is_some() && info.row.at == At::Some {
            self.warn(
                Diagnostic::warning(format!(
                    "`{}` declares a bare `at`; a method usually means `at this`",
                    info.name
                ))
                .with_label(decl.name.span, "declared here")
                .with_help("write `at this` if the method uses its own entity's position"),
            );
        }
        let row = info.row.clone();
        if let Some(guard) = &decl.guard {
            self.guard(&mut cx, &row, decl, reference, guard);
        }
        // Contract clauses run in debug builds only.
        cx.unit = Unit::Other;
        cx.clause = Clause::Requires;
        for condition in &decl.requires {
            self.expect_type(&mut cx, &row, condition, &Ty::Bool, "`requires`");
        }
        cx.clause = Clause::Ensures;
        for condition in &decl.ensures {
            self.expect_type(&mut cx, &row, condition, &Ty::Bool, "`ensures`");
        }
        cx.clause = Clause::Other;
        for condition in &decl.assumes {
            self.expect_type(&mut cx, &row, condition, &Ty::Bool, "`assume`");
        }
        if let Some((cost, span)) = decl.cost
            && cost < 0
        {
            self.error_at(span, "a cost budget cannot be negative", "negative");
        }
        cx.clause = Clause::None;
        cx.unit = Unit::Fn(reference);
        self.block(&mut cx, row, &decl.body);
        if let Some(ret) = &info.ret
            && !returns(&decl.body, &self.const_branches)
        {
            let wanted = self.render(ret);
            self.error(
                Diagnostic::error(format!("`{}` returns `{wanted}`, but not every path ends in `return`", info.name))
                    .with_label(decl.name.span, "declared here")
                    .with_note("a function that executes no `return` has no result, so a caller would read a stale value"),
            );
        }
    }
}

impl Checker {
    /// `await f()` inlines `f` into the caller's instance (3.8), so the
    /// `poll every` of `f` does not apply to it; the caller's does (D49).
    /// One warning per `await` of a `poll every` coroutine from a
    /// coroutine without it.
    fn awaited_polls(&mut self) {
        let edges = self.await_edges.clone();
        for (from, to, span) in edges {
            let callee = self.symbols.function(to);
            let caller = self.symbols.function(from);
            if callee.poll.is_some() && caller.poll.is_none() {
                let (callee, caller) = (callee.name.clone(), caller.name.clone());
                self.warn(
                    Diagnostic::warning(format!(
                        "`{callee}` declares `poll every`, but `await {callee}()` runs it inside `{caller}`, which does not"
                    ))
                    .with_label(span, "inlined here")
                    .with_note("an awaited coroutine is part of its caller's instance; only a started one has its own poll")
                    .with_help(format!("declare `poll every` on `{caller}` too")),
                );
            }
        }
    }

    /// Async recursion (3.8): an awaited coroutine is inlined into its
    /// caller, so a chain of `await f()` that comes back to its start
    /// would inline a function into itself. Reported once per function,
    /// at the `await` that closes the cycle.
    fn async_cycles(&mut self) {
        let edges = std::mem::take(&mut self.await_edges);
        // The graph of `await`s: a node per coroutine, an edge per `await f()`.
        let mut graph: DiGraph<FnRef, ()> = DiGraph::new();
        let mut index: HashMap<FnRef, NodeIndex> = HashMap::new();
        for (from, to, _) in &edges {
            for reference in [from, to] {
                index
                    .entry(*reference)
                    .or_insert_with(|| graph.add_node(*reference));
            }
            graph.update_edge(index[from], index[to], ());
        }
        let mut reported: HashSet<FnRef> = HashSet::new();
        for (from, to, span) in &edges {
            if reported.contains(from) {
                continue;
            }
            // The shortest chain of awaits from `to` back to `from`, if any.
            let goal = index[from];
            let Some((_, path)) = astar(&graph, index[to], |node| node == goal, |_| 1, |_| 0)
            else {
                continue;
            };
            reported.insert(*from);
            let chain: Vec<FnRef> = path.into_iter().map(|node| graph[node]).collect();
            let names: Vec<String> = chain
                .iter()
                .map(|r| format!("`{}`", self.symbols.function(*r).name))
                .collect();
            let name = &names[0];
            let message = if chain.len() == 1 {
                format!("{name} awaits itself")
            } else {
                format!("{name} awaits itself through {}", names[1..].join(", "))
            };
            self.error(
                Diagnostic::error(message)
                    .with_label(*span, "this `await` closes the cycle")
                    .with_note("an awaited coroutine is inlined into its caller (design 3.8), so a coroutine cannot await itself"),
            );
        }
    }
}

/// Whether every path through a block ends in `return`: its last statement
/// is a `return`, an `if` whose both branches return, or a `const if`
/// whose kept branch returns (both, when the branch is chosen per copy).
fn returns(block: &Block, branches: &HashMap<Span, bool>) -> bool {
    match block.stmts.last() {
        Some(Stmt::Return(..)) => true,
        Some(Stmt::If {
            then,
            otherwise: Some(otherwise),
            ..
        }) => returns(then, branches) && returns(otherwise, branches),
        Some(Stmt::ConstIf {
            then,
            otherwise,
            span,
            ..
        }) => {
            let otherwise = otherwise.as_ref().is_some_and(|b| returns(b, branches));
            match branches.get(span) {
                Some(true) => returns(then, branches),
                Some(false) => otherwise,
                None => returns(then, branches) && otherwise,
            }
        }
        _ => false,
    }
}

/// The liveness walk of `storage_across_await`: storage-backed names that
/// are defined, and which of them an `await` has been seen since.
#[derive(Default)]
struct StorageWalk {
    /// Name to its definition span and what it is, for the message.
    declared: HashMap<String, (Span, String)>,
    /// Names whose definition lies before an `await` on the current path.
    tainted: HashMap<String, (Span, String)>,
    /// One report per name: (name, use span, definition).
    crossings: Vec<(String, Span, (Span, String))>,
    reported: HashSet<String>,
}

impl StorageWalk {
    fn taint_all(&mut self) {
        for (name, what) in &self.declared {
            self.tainted.insert(name.clone(), what.clone());
        }
    }

    fn uses(&mut self, expr: &Expr) {
        let mut idents = Vec::new();
        seam_syntax::names::idents_in_expr(expr, &mut idents);
        for ident in idents {
            if let Some(what) = self.tainted.get(&ident.name)
                && self.reported.insert(ident.name.clone())
            {
                self.crossings
                    .push((ident.name.clone(), ident.span, what.clone()));
            }
        }
    }

    fn uses_in_command(&mut self, command: &CommandText) {
        for splice in &command.splices {
            self.uses(&splice.expr);
        }
    }

    fn block(&mut self, stmts: &[Stmt]) {
        for stmt in stmts {
            self.stmt(stmt);
        }
    }

    fn stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Local {
                location,
                name,
                init,
                ..
            } => {
                self.uses(init);
                if *location == Location::Nbt {
                    // A fresh definition: whatever the name meant before is
                    // not what a later use reads.
                    self.tainted.remove(&name.name);
                    self.declared
                        .insert(name.name.clone(), (name.span, "an `nbt` local".to_owned()));
                }
            }
            Stmt::Let { init, .. } => self.uses(init),
            Stmt::Assign { place, value, .. } => {
                self.uses(value);
                self.uses(place);
            }
            Stmt::Expr(expr) | Stmt::Start(expr) | Stmt::Cancel(expr) => self.uses(expr),
            Stmt::Return(value, _) => {
                if let Some(expr) = value {
                    self.uses(expr);
                }
            }
            Stmt::Command(command, _) => self.uses_in_command(command),
            Stmt::AwaitTime(..) => self.taint_all(),
            Stmt::AwaitUntil(cond) => {
                // Evaluated again at every resume.
                self.taint_all();
                self.uses(cond);
            }
            Stmt::AwaitCall(call) => {
                self.uses(call);
                self.taint_all();
            }
            Stmt::If {
                cond,
                then,
                otherwise,
            } => {
                self.uses(cond);
                let before = self.tainted.clone();
                self.block(&then.stmts);
                let after_then = std::mem::replace(&mut self.tainted, before);
                if let Some(block) = otherwise {
                    self.block(&block.stmts);
                }
                self.tainted.extend(after_then);
            }
            Stmt::While { cond, body } => {
                if body.awaits() {
                    // The next iteration reads the condition and the body
                    // after the body's await.
                    self.taint_all();
                }
                self.uses(cond);
                self.block(&body.stmts);
            }
            Stmt::ForRange { from, to, body, .. } => {
                self.uses(from);
                self.uses(to);
                if body.awaits() {
                    self.taint_all();
                    // The bound is read again at every iteration.
                    self.uses(to);
                }
                self.block(&body.stmts);
            }
            // No await can appear inside these (3.8), so they read as
            // straight-line code.
            Stmt::IfLet {
                value,
                then,
                otherwise,
                ..
            } => {
                self.uses(value);
                self.block(&then.stmts);
                if let Some(block) = otherwise {
                    self.block(&block.stmts);
                }
            }
            Stmt::Match {
                scrutinee, arms, ..
            } => {
                self.uses(scrutinee);
                for arm in arms {
                    self.block(&arm.body.stmts);
                }
            }
            Stmt::ForQuery { query, body, .. } => {
                self.uses(query);
                self.block(&body.stmts);
            }
            // No await inside either (spec 3.4).
            Stmt::ConstIf {
                cond,
                then,
                otherwise,
                ..
            } => {
                self.uses(cond);
                self.block(&then.stmts);
                if let Some(block) = otherwise {
                    self.block(&block.stmts);
                }
            }
            Stmt::ConstFor { from, to, body, .. } => {
                self.uses(from);
                self.uses(to);
                self.block(&body.stmts);
            }
            Stmt::AtThis(body)
            | Stmt::Positioned(_, body)
            | Stmt::In(_, body)
            | Stmt::Anchored(_, body) => self.block(&body.stmts),
            Stmt::Summon { body, .. } | Stmt::Attach { body, .. } => {
                if let Some(block) = body {
                    self.block(&block.stmts);
                }
            }
            Stmt::Unchecked(..) | Stmt::Break(_) | Stmt::Continue(_) | Stmt::Detach { .. } => {}
        }
    }
}
