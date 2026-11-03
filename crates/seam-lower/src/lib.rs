//! Lowering: from a checked module to the command graph (`docs/internals.md`
//! section 1, steps 3 and 4). A [`Profile::Debug`] build adds the contract
//! wrappers of `docs/language/contracts.md` (`contract`).
//!
//! Every function body becomes a list of commands. Values live in scores:
//! parameters and locals in `#<function>.<name> <ns>.seam`, temporaries in
//! `#<function>.$t<n> <ns>.seam`, globals in `#<name> <ns>.seam`, fields of
//! the executor in `@s <field>`; `nbt` values and strings live in storage
//! (`nbt`). Fork bodies of one command are inlined into
//! the `execute` chain, longer ones become `<function>.<n>`. Coroutines
//! become the state machines of design 3.8.
//!
//! Not lowered yet, reported as `unsupported` errors: among others,
//! indexing, `swap` of tags, a field of a relation, a non-constant field
//! default, `dyn` before a whole expression, and `await` inside the blocks
//! the automaton cannot cut.

mod contract;
mod coroutine;
mod cost_check;
mod events;
mod expr;
mod guard;
mod nbt;
mod periodic;
mod provider;
mod recursion;
mod selector;
mod stmt;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use seam_base::ctx::{At, ClassId, EnumId, In, Row, This};
use seam_base::diag::Diagnostic;
use seam_base::source::Span;
use seam_base::types::{Location, Ty};
use seam_check::{
    CallTarget, Checked, Const, EvalError, FnInfo, FnRef, HandlerTarget, Symbols, TextForm,
};
use seam_mc::{Cmp, Provider, Score, snbt};
use seam_mir::mir::{Body, Command, FnId, Function, Modifier, Program};
use seam_syntax::ast::*;
use serde_json::json;

/// The objective of every register the compiler owns.
/// Which build is produced: a release build emits no contract check, a
/// debug build wraps every function that has contracts (design 3.7).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Profile {
    #[default]
    Release,
    Debug,
}

/// Lower a checked module. Every unsupported construct is reported; the
/// program is returned only when there was none.
pub fn lower(
    module: &Module,
    checked: &Checked,
    profile: Profile,
) -> Result<Program, Vec<Diagnostic>> {
    let mut lowerer = Lowerer::new(module, checked, profile);
    lowerer.run();
    if lowerer.errors.is_empty() {
        Ok(lowerer.program)
    } else {
        lowerer
            .errors
            .sort_by_key(|d| d.labels.first().map_or(0, |label| label.span.start));
        Err(lowerer.errors)
    }
}

/// An error that has already been recorded.
#[derive(Debug)]
struct Failed;

type Lowered<T> = Result<T, Failed>;

/// The comparison a binary operator tests, if it is one.
fn cmp_of(op: BinaryOp) -> Option<Cmp> {
    Some(match op {
        BinaryOp::Eq => Cmp::Eq,
        BinaryOp::Ne => Cmp::Ne,
        BinaryOp::Lt => Cmp::Lt,
        BinaryOp::Le => Cmp::Le,
        BinaryOp::Gt => Cmp::Gt,
        BinaryOp::Ge => Cmp::Ge,
        _ => return None,
    })
}

/// What a name in scope denotes while lowering.
#[derive(Clone, Debug)]
enum Var {
    Score(Score),
    Const(i32),
    /// A bound entity that is the current executor.
    Alias,
    /// `let q = @e[...]`: a rendered selector.
    Query(String),
    /// `let a = this.attacker`: a chain of relations from the executor,
    /// with the class filters of `[Class]` (design 3.3).
    Relation(Vec<expr::Hop>),
    /// An outer executor used inside a fork: captured by its id into
    /// `register`, and reached through `modifiers`, a fork over its class
    /// filtered by the id (design 3.3).
    Capture {
        register: Score,
        modifiers: Vec<Modifier>,
    },
    /// An `nbt` local: a value in storage, of the given type (3.4).
    Nbt(nbt::Nbt, Ty),
    ConstFloat(f64),
    ConstStr(String),
}

/// The counters of the flags a block may raise, taken before a block is
/// lowered: a `return`, `continue` or `break` inside it raises the
/// matching flag, and the enclosing function checks the flag right after
/// the block's call (design 3.5).
#[derive(Clone, Copy, Debug)]
struct Marks {
    returns: u32,
    continues: u32,
    breaks: u32,
}

/// The state of one output function while its body is lowered.
struct FnLower {
    /// `boss/hit`: the function's path, the base of its sub-functions.
    path: String,
    /// `boss.hit`: the prefix of its registers.
    prefix: String,
    /// The prefix of its locals: the same, except inside an awaited
    /// coroutine inlined by `await f()`, whose locals are namespaced
    /// under the caller, `<caller>.<callee>` (3.8).
    locals_prefix: String,
    /// `<ns>.seam`: the objective of the registers and globals (3.10).
    objective: String,
    /// `<ns>:seam`: the storage of the `nbt` globals and locals (3.4).
    storage: String,
    /// How many `nbt` temporaries were used: `f.<function>.$f<n>`.
    nbt_temps: u32,
    /// The class of the current executor, for bare field names.
    this: Option<ClassId>,
    /// Commands lowered so far into the current output.
    out: Vec<Command>,
    scopes: Vec<HashMap<String, Var>>,
    temps: u32,
    subs: u32,
    /// Nesting of blocks whose bodies become separate functions.
    depth: u32,
    /// The `old(e)` snapshots of an `ensures` wrapper, by the rendered `e`.
    olds: HashMap<String, Score>,
    /// A `float` or string result: `f.<function>.$ret` in storage (3.5),
    /// instead of the register.
    ret_nbt: Option<(nbt::Nbt, Ty)>,
    /// The `old(e)` snapshots of `float` operands, at `f.<function>.$old.<name>`.
    nbt_olds: HashMap<String, (nbt::Nbt, Ty)>,
    /// The register that holds the function's result: `#<function>.$ret`,
    /// written by a `return` inside a block and by the body of a debug
    /// wrapper; `result` in `ensures` reads it.
    ret: Option<Score>,
    /// How many `return`s inside blocks were lowered: each sets
    /// `#<function>.$returned`, which the enclosing functions check.
    returns: u32,
    /// The command that ends the coroutine instance, which a `return`
    /// runs: the tag's removal, or the clearing of a global's flag.
    finish: Option<Command>,
    /// In a coroutine with awaits: the objective prefix `<ns>.co.<function>` of
    /// the locals that live per entity, and their names.
    entity_prefix: Option<String>,
    entity_names: HashSet<String>,
    /// The function being lowered, for the call graph's cycles.
    reference: Option<FnRef>,
    /// Whether a `return` sits inside a block, so that the flag is in use
    /// and a recursive call must clear it afterwards.
    has_block_returns: bool,
    /// How many arithmetic reports a debug build made for this function.
    ariths: u32,
    /// How many `continue`s and `break`s were lowered: each sets
    /// `#<function>.$continued` or `#<function>.$broke`, which the
    /// enclosing blocks check and the loop consumes.
    continues: u32,
    breaks: u32,
    /// How many captures were made: each takes `#<function>.$cap<n>`.
    caps: u32,
    /// The arguments of the macro the current statement is becoming: the
    /// ids of the entities whose `nbt` fields it touches, and the values
    /// of its `dyn` splices (3.4, 3.6), keyed by their `$(name)`.
    macro_args: Vec<(String, MacroArg)>,
    /// Whether a statement is being lowered into a macro function.
    in_macro: bool,
    /// How many macro functions this function made: `<function>.m<n>`.
    macros: u32,
    /// Nesting of the `const for` copies being lowered (#18), and how many
    /// copies of each `const for` body the current nest has made, by the
    /// loop's span.
    unrolling: u32,
    copies: HashMap<Span, i64>,
}

/// Where a splice of a vanilla command stands (design 3.11, #16): in the
/// plain text of the line, inside a double-quoted string of a text
/// component, or in component position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpliceMode {
    Text,
    Quoted,
    Component,
}

/// What a splice becomes: text to put into the line, or a component
/// object of a text component.
enum Rendered {
    Text(String),
    Component(serde_json::Value),
}

/// What a macro argument is written from, before the `function ... with`.
#[derive(Clone, Debug)]
enum MacroArg {
    /// An id score of an entity record (3.4): `@s <ns>.id`, given first
    /// when `@s` has none, or a capture register that holds one.
    Id(Score),
    Score(Score),
    Nbt(nbt::Nbt),
    /// SNBT text.
    Literal(String),
}

impl FnLower {
    fn new(path: &str, this: Option<ClassId>, objective: &str, storage: &str) -> Self {
        Self {
            path: path.to_owned(),
            prefix: path.replace('/', "."),
            locals_prefix: path.replace('/', "."),
            objective: objective.to_owned(),
            storage: storage.to_owned(),
            nbt_temps: 0,
            this,
            out: Vec::new(),
            scopes: vec![HashMap::new()],
            temps: 0,
            subs: 0,
            depth: 0,
            olds: HashMap::new(),
            ret_nbt: None,
            nbt_olds: HashMap::new(),
            ret: None,
            returns: 0,
            finish: None,
            entity_prefix: None,
            entity_names: HashSet::new(),
            reference: None,
            has_block_returns: false,
            ariths: 0,
            continues: 0,
            breaks: 0,
            caps: 0,
            macro_args: Vec::new(),
            in_macro: false,
            macros: 0,
            unrolling: 0,
            copies: HashMap::new(),
        }
    }

    /// The macro argument `key`, added once.
    fn macro_arg(&mut self, key: &str, arg: MacroArg) {
        if !self.macro_args.iter().any(|(k, _)| k == key) {
            self.macro_args.push((key.to_owned(), arg));
        }
    }

    fn marks(&self) -> Marks {
        Marks {
            returns: self.returns,
            continues: self.continues,
            breaks: self.breaks,
        }
    }

    /// `#<function>.$continued`: set by a `continue` inside a loop body.
    fn continued_flag(&self) -> Score {
        self.register(format!("#{}.$continued", self.prefix))
    }

    /// `#<function>.$broke`: set by a `break` inside a loop body.
    fn broke_flag(&self) -> Score {
        self.register(format!("#{}.$broke", self.prefix))
    }

    /// A register: a fake player in the pack's objective.
    fn register(&self, holder: impl Into<String>) -> Score {
        Score::new(holder, &self.objective)
    }

    /// `f.<function>.<name>` in the pack's storage: an `nbt` local.
    fn nbt_local(&self, name: &str) -> nbt::Nbt {
        nbt::Nbt {
            storage: self.storage.clone(),
            path: format!("f.{}.{name}", self.locals_prefix),
        }
    }

    /// A fresh `nbt` temporary, `f.<function>.$f<n>`.
    fn nbt_temp(&mut self) -> nbt::Nbt {
        let place = self.nbt_local(&format!("$f{}", self.nbt_temps));
        self.nbt_temps += 1;
        place
    }

    /// `#<function>.$ok`: the success of a watched `compute` in a debug
    /// build, consumed by the command right after it.
    fn ok_flag(&self) -> Score {
        self.register(format!("#{}.$ok", self.prefix))
    }

    /// The registers a recursive call must save: the parameters and locals
    /// in scope and the temporaries used so far, except `exclude`, which
    /// receives the call's result.
    fn live_registers(&self, exclude: Option<&Score>) -> Vec<Score> {
        let mut live: Vec<Score> = Vec::new();
        for scope in &self.scopes {
            let mut names: Vec<&String> = scope.keys().collect();
            names.sort();
            for name in names {
                let score = match &scope[name] {
                    Var::Score(score) => score,
                    Var::Capture { register, .. } => register,
                    _ => continue,
                };
                if score.holder.starts_with('#') && !live.contains(score) {
                    live.push(score.clone());
                }
            }
        }
        for n in 0..self.temps {
            live.push(self.register(format!("#{}.$t{n}", self.prefix)));
        }
        let mut olds: Vec<&Score> = self.olds.values().collect();
        olds.sort_by(|a, b| a.holder.cmp(&b.holder));
        for score in olds {
            if !live.contains(score) {
                live.push(score.clone());
            }
        }
        live.retain(|score| Some(score) != exclude);
        live
    }

    /// The `nbt` places a recursive call must save: the `float` and string
    /// parameters and locals in scope, the `float` temporaries used so far
    /// and the `old()` snapshots; never the result place.
    fn live_nbt(&self) -> Vec<nbt::Nbt> {
        let own = format!("f.{}.", self.prefix);
        let mut live: Vec<nbt::Nbt> = Vec::new();
        for scope in &self.scopes {
            let mut names: Vec<&String> = scope.keys().collect();
            names.sort();
            for name in names {
                if let Var::Nbt(place, _) = &scope[name]
                    && place.path.starts_with(&own)
                    && !live.contains(place)
                {
                    live.push(place.clone());
                }
            }
        }
        for n in 0..self.nbt_temps {
            live.push(self.nbt_local(&format!("$f{n}")));
        }
        let mut olds: Vec<&(nbt::Nbt, Ty)> = self.nbt_olds.values().collect();
        olds.sort_by(|a, b| a.0.path.cmp(&b.0.path));
        for (place, _) in olds {
            if !live.contains(place) {
                live.push(place.clone());
            }
        }
        live
    }

    /// `#<function>.$returned`: set by a `return` inside a block.
    fn returned_flag(&self) -> Score {
        self.register(format!("#{}.$returned", self.prefix))
    }

    /// The commands lowered so far, with the block-return flag cleared on
    /// entry when a `return` inside a block sets it.
    fn finish(&mut self) -> Vec<Command> {
        let mut commands = std::mem::take(&mut self.out);
        if self.returns > 0 {
            commands.insert(0, expr::set(&self.returned_flag(), 0));
        }
        commands
    }

    fn push(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop(&mut self) {
        self.scopes.pop();
    }

    fn lookup(&self, name: &str) -> Option<&Var> {
        self.scopes.iter().rev().find_map(|scope| scope.get(name))
    }

    fn declare(&mut self, name: &str, var: Var) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_owned(), var);
        }
    }

    /// A fresh temporary register, `#<function>.$t<n>`.
    fn temp(&mut self) -> Score {
        let score = self.register(format!("#{}.$t{}", self.prefix, self.temps));
        self.temps += 1;
        score
    }

    /// The score of a local, unique within the function: a register, or a
    /// per-entity score in a coroutine when the local outlives an await.
    fn local(&mut self, name: &str) -> Score {
        let taken = self.scopes.iter().any(|scope| scope.contains_key(name));
        let unique = if taken {
            let n = self.temps;
            self.temps += 1;
            format!("{name}.{n}")
        } else {
            name.to_owned()
        };
        match &self.entity_prefix {
            Some(prefix) if self.entity_names.contains(name) => {
                Score::new("@s", format!("{prefix}.{unique}"))
            }
            _ => self.register(format!("#{}.{unique}", self.locals_prefix)),
        }
    }

    fn emit(&mut self, command: Command) {
        self.out.push(command);
    }

    /// Lower into a fresh buffer and return it, leaving `out` as it was.
    fn capture<T>(&mut self, body: impl FnOnce(&mut Self) -> T) -> (T, Vec<Command>) {
        let saved = std::mem::take(&mut self.out);
        self.depth += 1;
        let result = body(self);
        self.depth -= 1;
        let captured = std::mem::replace(&mut self.out, saved);
        (result, captured)
    }
}

struct Lowerer<'a> {
    module: &'a Module,
    checked: &'a Checked,
    profile: Profile,
    program: Program,
    /// `<ns>.seam`: the objective of registers and globals (3.10).
    objective: String,
    /// `<ns>:seam`: the storage of `nbt` globals and locals (3.4).
    storage: String,
    /// `<ns>:seam/args`: the storage of the macro arguments (3.6).
    args_storage: String,
    fn_ids: HashMap<FnRef, FnId>,
    constructors: HashMap<ClassId, FnId>,
    /// `<class>/attach`: the class tags and the defaults of the unset
    /// fields, for `attach` (design 3.3).
    attachers: HashMap<ClassId, FnId>,
    /// Constants that need a register, for `*=`, `/=` and `%=`.
    const_registers: BTreeSet<i32>,
    objectives: BTreeSet<String>,
    /// Objectives with a criterion of the game, for the scanned events
    /// (spec 3.12): the name and the criterion.
    criteria: BTreeMap<String, String>,
    /// While lowering an `on change` handler, the register that
    /// `old(<field>)` reads.
    change_old: Option<Score>,
    /// The report function of each class invariant, shared by its methods.
    invariant_reports: HashMap<(ClassId, usize), FnId>,
    /// The report function of each class for an unset score field.
    unset_reports: HashMap<ClassId, FnId>,
    /// The report function of each class for an enum field outside its
    /// variants (design 3.7, D27).
    enum_reports: HashMap<ClassId, FnId>,
    /// `<class>/drop` of each class with `nbt` fields: removes the
    /// executor's record before a `kill` of it (design 3.4, D30).
    drops: HashMap<ClassId, FnId>,
    /// The call graph, and the cycle of it each recursive function belongs
    /// to.
    call_graph: recursion::CallGraph,
    cycles: HashMap<FnRef, usize>,
    /// `_rt/id`: gives the executor an id score, once something needs one.
    runtime_id: Option<FnId>,
    /// One command per coroutine that cancels every instance of it, for
    /// `_rt/rebuild` when the program changed (3.8).
    coroutine_resets: Vec<Command>,
    /// `sweep every`: its period and grace in ticks (spec 3.3, D49).
    sweep: Option<(u64, u64)>,
    /// The `poll every` coroutines lowered so far, for their `.every`
    /// functions (spec 3.8, D49).
    polls: Vec<periodic::Poll>,
    /// `<fn>.end` of each `poll every` coroutine, once something needs it.
    coroutine_ends: HashMap<FnRef, FnId>,
    /// Per function of a debug build, the `assume count(<query>) <= k`
    /// clauses to recheck where the query forks: the rendered selector, the
    /// clause's index among the function's `assume`s, and its report.
    assume_checks: HashMap<FnRef, Vec<(String, usize, FnId)>>,
    errors: Vec<Diagnostic>,
    /// The expressions of constants that failed to fold in the current
    /// copy of a `const for` (#18), for `block` to report.
    fold_errors: std::cell::RefCell<Vec<(Span, String)>>,
    /// The index in `errors` of a `const for` nest's copy limit, which no
    /// copy's note applies to.
    nest_limit: Option<usize>,
}

impl<'a> Lowerer<'a> {
    fn new(module: &'a Module, checked: &'a Checked, profile: Profile) -> Self {
        // The checker refused a module without a namespace.
        let namespace = module
            .namespace
            .as_ref()
            .map(|namespace| namespace.name.clone())
            .unwrap_or_default();
        let program = Program::new(namespace.clone(), checked.symbols.classes.clone());
        let objective = format!("{namespace}.seam");
        let storage = format!("{namespace}:seam");
        let mut objectives = BTreeSet::new();
        objectives.insert(objective.clone());
        // The grace defaults to three periods, within the age a stamp can
        // have, 2147483646 ticks: the game time wraps at 2147483647.
        let sweep = module.items.iter().find_map(|item| match item {
            Item::Sweep(decl) => {
                let period = decl.period.0;
                let grace = decl
                    .grace
                    .map_or(period.saturating_mul(3), |(grace, _)| grace);
                Some((period, grace.min(i32::MAX as u64 - 1)))
            }
            _ => None,
        });
        Self {
            module,
            checked,
            profile,
            program,
            objective,
            storage,
            args_storage: format!("{namespace}:seam/args"),
            fn_ids: HashMap::new(),
            constructors: HashMap::new(),
            attachers: HashMap::new(),
            const_registers: BTreeSet::new(),
            objectives,
            criteria: BTreeMap::new(),
            change_old: None,
            invariant_reports: HashMap::new(),
            unset_reports: HashMap::new(),
            enum_reports: HashMap::new(),
            drops: HashMap::new(),
            call_graph: recursion::CallGraph::default(),
            cycles: HashMap::new(),
            runtime_id: None,
            coroutine_resets: Vec::new(),
            sweep,
            polls: Vec::new(),
            coroutine_ends: HashMap::new(),
            assume_checks: HashMap::new(),
            errors: Vec::new(),
            fold_errors: std::cell::RefCell::new(Vec::new()),
            nest_limit: None,
        }
    }

    /// The declaration of a function, from the module.
    fn decl_of(&self, reference: FnRef) -> &'a FnDecl {
        let module: &'a Module = self.module;
        let checked: &'a Checked = self.checked;
        if let FnRef::Handler(index) = reference {
            // The function the symbol table made of the `on` item.
            return &checked.symbols.handler_decls[index];
        }
        let info = checked.symbols.function(reference);
        match (&module.items[info.item], reference) {
            (Item::Fn(decl), FnRef::Free(_)) => decl,
            (Item::Entity(decl), FnRef::Method(_, index)) => &decl.methods[index],
            _ => unreachable!("the checker indexed the declaration of every function"),
        }
    }

    /// The declaration of a class, from the module; `None` for a built-in.
    fn class_decl(&self, class: ClassId) -> Option<&'a EntityDecl> {
        let module: &'a Module = self.module;
        let item = self.checked.symbols.class(class).item?;
        match &module.items[item] {
            Item::Entity(decl) => Some(decl),
            _ => unreachable!("the checker indexed the declaration of every class"),
        }
    }

    /// Every declared function with its declaration, in source order.
    fn declared_functions(&self) -> Vec<(FnRef, &'a FnDecl)> {
        let symbols = &self.checked.symbols;
        let mut out: Vec<(usize, FnRef)> = Vec::new();
        for (index, info) in symbols.info.iter().enumerate() {
            let Some(item) = info.item else { continue };
            for method in 0..info.methods.len() {
                out.push((item, FnRef::Method(ClassId(index), method)));
            }
        }
        for (index, info) in symbols.functions.iter().enumerate() {
            out.push((info.item, FnRef::Free(index)));
        }
        for (index, meta) in symbols.handler_meta.iter().enumerate() {
            out.push((meta.item, FnRef::Handler(index)));
        }
        // Stable: methods keep their order within their class.
        out.sort_by_key(|(item, _)| *item);
        out.into_iter()
            .map(|(_, reference)| (reference, self.decl_of(reference)))
            .collect()
    }

    /// The selector arguments that pick out a class: its vanilla type
    /// (when `with_type`, which `@a` and `@s` do not take) and, unless the
    /// class is built in, its tag (design 3.3).
    fn class_parts(&self, class: ClassId, with_type: bool) -> Vec<String> {
        let symbols = &self.checked.symbols;
        let info = symbols.class(class);
        let mut parts = Vec::new();
        if with_type && let Some(vanilla) = symbols.vanilla_type(class) {
            parts.push(format!("type={}", seam_mc::selector::type_arg(vanilla)));
        }
        if !info.builtin {
            parts.push(format!("tag={}", self.scoped(&info.name)));
        }
        parts
    }

    /// The declared function a call expression resolved to.
    fn fn_at(&mut self, span: Span) -> Lowered<FnRef> {
        match self.checked.call_target(span) {
            Some(CallTarget::Fn(reference)) => Ok(reference),
            Some(CallTarget::Builtin(name)) => Err(self.error(
                span,
                format!("`{name}` is a built-in, not a declared function"),
                "here",
            )),
            Some(CallTarget::Extern(_)) => Err(self.error(
                span,
                "an `extern fn` is a function of another pack, not of this program",
                "here",
            )),
            None => Err(self.error(span, "the checker did not resolve this call", "here")),
        }
    }

    /// The built-in function a call expression resolved to, if any.
    fn builtin_at(&self, span: Span) -> Option<&'static str> {
        self.checked.builtin_at(span)
    }

    fn error(
        &mut self,
        span: Span,
        message: impl Into<String>,
        label: impl Into<String>,
    ) -> Failed {
        self.errors
            .push(Diagnostic::error(message).with_label(span, label));
        Failed
    }

    fn unsupported(&mut self, span: Span, what: &str) -> Failed {
        self.errors.push(
            Diagnostic::error(format!("{what} is not lowered yet"))
                .with_label(span, "here")
                .with_note(
                    "the checker accepts it; the lowering of this construct is still to be written",
                ),
        );
        Failed
    }

    /// `ns:path`
    fn resource(&self, id: FnId) -> String {
        self.program.resource(id)
    }

    /// A register: a fake player in the pack's objective.
    fn register(&self, holder: impl Into<String>) -> Score {
        Score::new(holder, &self.objective)
    }

    /// A compiler-owned name scoped to the pack: `<ns>.<name>`, for
    /// objectives and tags, which cannot carry a `$` (3.10).
    fn scoped(&self, name: &str) -> String {
        format!("{}.{name}", self.program.namespace)
    }

    /// The register that holds a constant, `#$c<value>`, created on `load`.
    fn const_register(&mut self, value: i32) -> Score {
        self.const_registers.insert(value);
        self.register(format!("#$c{value}"))
    }

    /// A per-entity score needs its objective created on load.
    fn note_objective(&mut self, score: &Score) {
        if score.holder == "@s" {
            self.objectives.insert(score.objective.clone());
        }
    }

    fn add_function(&mut self, path: impl Into<String>, row: Row) -> FnId {
        self.program.add_function(Function {
            path: path.into(),
            row,
            commands: Vec::new(),
        })
    }

    fn set_commands(&mut self, id: FnId, commands: Vec<Command>) {
        self.program.functions[id.0].commands = commands;
    }

    /// A sub-function of the current one, `<path>.<n>`.
    fn sub(&mut self, fx: &mut FnLower, row: Row, commands: Vec<Command>) -> FnId {
        let path = format!("{}.{}", fx.path, fx.subs);
        fx.subs += 1;
        let id = self.add_function(path, row);
        self.set_commands(id, commands);
        id
    }

    fn run(&mut self) {
        let checked = self.checked;
        let symbols = &checked.symbols;
        // Declare every function first, so that calls can refer to later ones.
        for (index, info) in symbols.info.iter().enumerate() {
            if info.builtin {
                continue;
            }
            let class = ClassId(index);
            for (method_index, method) in info.methods.iter().enumerate() {
                let path = format!("{}/{}", info.name.to_lowercase(), method.name);
                let id = self.program.add_function(Function {
                    path,
                    row: method.row.clone(),
                    commands: Vec::new(),
                });
                self.fn_ids.insert(FnRef::Method(class, method_index), id);
            }
            for field in &info.fields {
                if field.kind == FieldKind::Score {
                    self.objectives.insert(field.physical.clone());
                }
            }
        }
        // A global bound to another pack's objective: `load` creates it
        // too, which does nothing when the other pack already has (D47).
        for global in &symbols.globals {
            if let Some((_, objective)) = &global.physical {
                self.objectives.insert(objective.clone());
            }
        }
        for (index, info) in symbols.functions.iter().enumerate() {
            let id = self.program.add_function(Function {
                path: info.name.clone(),
                row: info.row.clone(),
                commands: Vec::new(),
            });
            self.fn_ids.insert(FnRef::Free(index), id);
        }
        for (index, info) in symbols.handlers.iter().enumerate() {
            let id = self.program.add_function(Function {
                path: info.name.clone(),
                row: info.row.clone(),
                commands: Vec::new(),
            });
            self.fn_ids.insert(FnRef::Handler(index), id);
        }
        for (index, info) in symbols.info.iter().enumerate() {
            let class = ClassId(index);
            if info.builtin || symbols.vanilla_type(class).is_none() {
                continue;
            }
            let row = Row {
                this: This::Entity(class),
                at: At::This,
                dim: In::Any,
            };
            let id = self.program.add_function(Function {
                path: format!("{}/new", info.name.to_lowercase()),
                row,
                commands: Vec::new(),
            });
            self.constructors.insert(class, id);
            let row = Row {
                this: This::Entity(class),
                at: At::None,
                dim: In::Any,
            };
            let id = self.program.add_function(Function {
                path: format!("{}/attach", info.name.to_lowercase()),
                row,
                commands: Vec::new(),
            });
            self.attachers.insert(class, id);
        }

        self.call_graph = self.build_call_graph();
        self.cycles = self.call_graph.cycles();

        // Bodies.
        for (reference, decl) in self.declared_functions() {
            self.function(decl, reference);
        }
        self.constructor_bodies();
        self.handler_resources();
        self.entry_points();
        if self.profile == Profile::Release {
            self.check_costs();
        }
        self.check_paths();
        self.report_tables();
    }

    /// Two functions on one path would overwrite each other's file: a class
    /// `On` with a method `death_0` against the handler `on/death_0`, or a
    /// method `new` against the constructor.
    fn check_paths(&mut self) {
        let mut seen = HashMap::new();
        for function in &self.program.functions {
            let first = seen
                .entry(function.path.as_str())
                .or_insert(&function.commands);
            if *first != &function.commands {
                self.errors.push(Diagnostic::error(format!(
                    "two functions of this program would be `{}:{}`",
                    self.program.namespace, function.path
                )));
            }
        }
    }

    fn function(&mut self, decl: &FnDecl, reference: FnRef) {
        let info = self.checked.symbols.function(reference).clone();
        let id = self.fn_ids[&reference];
        let path = self.program.function(id).path.clone();
        let this = match info.row.this {
            This::Entity(class) => Some(class),
            This::None => None,
        };
        let mut fx = FnLower::new(&path, this, &self.objective, &self.storage);
        for (name, ty) in &info.params {
            // `int` and `bool` in registers, `float` and strings in storage (3.5).
            if matches!(ty, Ty::Float | Ty::Str) {
                let place = fx.nbt_local(name);
                fx.declare(name, Var::Nbt(place, ty.clone()));
            } else {
                let register = fx.register(format!("#{}.{}", fx.prefix, name));
                fx.declare(name, Var::Score(register));
            }
        }
        match &info.ret {
            Some(ty @ (Ty::Float | Ty::Str)) => {
                fx.ret_nbt = Some((fx.nbt_local("$ret"), ty.clone()));
            }
            Some(_) => fx.ret = Some(fx.register(format!("#{}.$ret", fx.prefix))),
            None => {}
        }
        fx.reference = Some(reference);
        let reported = self.errors.len();
        fx.has_block_returns = recursion::returns_inside_blocks(&decl.body.stmts, false);
        if let FnRef::Handler(index) = reference {
            for command in self.handler_prelude(index, &path, &fx) {
                fx.emit(command);
            }
            self.change_old = self.watched_old(index);
        }
        let result = if info.is_async {
            self.coroutine(&mut fx, decl, &info, id)
        } else if self.profile == Profile::Debug && self.has_contracts(decl, &info) {
            self.contracted(&mut fx, decl, &info, id)
        } else {
            self.block(&mut fx, &decl.body).map(|()| {
                let commands = fx.finish();
                self.set_commands(id, commands);
            })
        };
        if result.is_err() && self.errors.len() == reported {
            // A failure is reported where it happens; one that was not
            // would leave the function empty without a word.
            self.errors.push(
                Diagnostic::error(format!(
                    "internal error: `{}` could not be lowered, and no reason was given",
                    info.name
                ))
                .with_label(decl.name.span, "this function")
                .with_note("this is a bug of the compiler; please report it"),
            );
        }
        self.change_old = None;
        if let Some(tests) = self.checked.guard(reference) {
            let line = guard::guard_return(tests);
            self.program.functions[id.0].commands.insert(0, line);
        }
    }

    /// `<class>/new`: the class tags, then every score field at its
    /// default; `<class>/attach`: the same tags, then the default of every
    /// score field that is unset.
    fn constructor_bodies(&mut self) {
        let symbols = self.checked.symbols.clone();
        for (class, id) in self.constructors.clone() {
            let mut commands = Vec::new();
            let mut attach_commands = Vec::new();
            let mut nbt_defaults: Vec<(String, String)> = Vec::new();
            let chain = symbols.classes.ancestors(class);
            for c in chain.iter().rev() {
                if !symbols.class(*c).builtin {
                    let tag = Command::raw(format!(
                        "tag @s add {}",
                        self.scoped(&symbols.class(*c).name)
                    ));
                    commands.push(tag.clone());
                    attach_commands.push(tag);
                }
            }
            for c in chain.iter().rev() {
                let decl = self.class_decl(*c);
                for field in &symbols.class(*c).fields {
                    if field.kind == FieldKind::Tag {
                        continue;
                    }
                    let default = decl
                        .and_then(|decl| decl.fields.iter().find(|f| f.name.name == field.name))
                        .and_then(|f| f.default.as_ref());
                    if field.kind == FieldKind::Nbt {
                        // Into the entity's record, through the macro below.
                        let text = match default {
                            Some(expr) => match (
                                self.checked.const_int(expr.span()),
                                self.const_value_at(expr),
                            ) {
                                (Some(value), _) => value.to_string(),
                                (None, Some(expr::Value::Float(value))) => {
                                    format!("{}f", snbt::float(value))
                                }
                                (None, Some(expr::Value::Str(text))) => snbt::string(&text),
                                _ => {
                                    self.unsupported(expr.span(), "a non-constant field default");
                                    self.default_text(&field.ty)
                                }
                            },
                            None => self.default_text(&field.ty),
                        };
                        nbt_defaults.push((field.name.clone(), text));
                        continue;
                    }
                    let value = match default {
                        Some(expr) => match self.checked.const_int(expr.span()) {
                            Some(value) => value,
                            None => {
                                self.unsupported(expr.span(), "a non-constant field default");
                                0
                            }
                        },
                        None => self.default_int(&field.ty),
                    };
                    commands.push(Command::raw(format!(
                        "scoreboard players set @s {} {value}",
                        field.physical
                    )));
                    attach_commands.push(Command::raw(format!(
                        "execute unless score @s {0} = @s {0} run scoreboard players set @s {0} {value}",
                        field.physical
                    )));
                }
            }
            if !nbt_defaults.is_empty() {
                // The record needs the id: a new entity takes the next one,
                // an attached entity the one it has or the next one. The
                // defaults are written by a macro that names the record.
                let class_path = symbols.class(class).name.to_lowercase();
                let id_score = Score::new("@s", self.scoped("id"));
                self.objectives.insert(id_score.objective.clone());
                let give = self.id_function();
                commands.push(Command::new(Body::Call(give)));
                attach_commands.push(
                    Command::new(Body::Call(give))
                        .with(Modifier::Unless(contract::set_cond(&id_score))),
                );
                for (path, attach_only_if_unset, target) in [
                    (format!("{class_path}/new.m0"), false, &mut commands),
                    (
                        format!("{class_path}/attach.m0"),
                        true,
                        &mut attach_commands,
                    ),
                ] {
                    let prefix = path.replace('/', ".");
                    let row = Row {
                        this: This::Entity(class),
                        at: At::None,
                        dim: In::Any,
                    };
                    let macro_id = self.add_function(path, row);
                    let record = format!("{}:seam/e/$(id0)", self.program.namespace);
                    // The index first: a chain cut after a default must not
                    // leave a record outside the index (D49).
                    let mut lines: Vec<Command> =
                        self.sweep_index(Some(class), &record).into_iter().collect();
                    lines.extend(nbt_defaults
                        .iter()
                        .map(|(name, text)| {
                            let mut line = if attach_only_if_unset {
                                Command::raw(format!(
                                    "execute unless data storage {record} {name} run data modify storage {record} {name} set value {text}"
                                ))
                            } else {
                                Command::raw(format!(
                                    "data modify storage {record} {name} set value {text}"
                                ))
                            };
                            line.macro_line = true;
                            line
                        })
                        );
                    self.set_commands(macro_id, lines);
                    target.push(Command::raw(format!(
                        "execute store result storage {} {prefix}.id0 int 1 run scoreboard players get {}",
                        self.args_storage,
                        id_score.render()
                    )));
                    target.push(Command::new(Body::CallWith(
                        macro_id,
                        format!("{} {prefix}", self.args_storage),
                    )));
                }
            }
            self.set_commands(id, commands);
            if let Some(attach) = self.attachers.get(&class).copied() {
                self.set_commands(attach, attach_commands);
            }
        }
    }

    /// `<ns>:seam/stack`: the storage that holds the recursion frames, the
    /// list `frames` (design 3.5).
    pub(crate) fn stack_storage(&self) -> String {
        format!("{}:seam/stack", self.program.namespace)
    }

    /// `load` and `tick`: the compiler's runtime, then the user's blocks.
    fn entry_points(&mut self) {
        let module = self.module;
        let mut tick_blocks = Vec::new();
        let mut load_blocks = Vec::new();
        for item in &module.items {
            match item {
                Item::Tick(block) => tick_blocks.push(block),
                Item::Load(block) => load_blocks.push(block),
                _ => {}
            }
        }
        // User blocks first, so that the registers they need are known.
        let mut fx = FnLower::new("tick", None, &self.objective, &self.storage);
        for block in &tick_blocks {
            let _ = self.block(&mut fx, block);
        }
        let mut tick_commands = fx.finish();
        // The scanned events run before the user's blocks (spec 3.10).
        let mut first = Vec::new();
        if let Some(scan) = self.event_scan() {
            first.push(Command::new(Body::Call(scan)));
        }
        first.extend(self.change_scan());
        self.program.tick_generated = first.len();
        tick_commands.splice(0..0, first);
        let everies = self.periodic_entries();
        self.program.unswept = self.unswept();
        let mut fx = FnLower::new("load", None, &self.objective, &self.storage);
        for block in &load_blocks {
            let _ = self.block(&mut fx, block);
        }
        let mut load_user = fx.finish();
        let mut load_commands = Vec::new();
        for objective in &self.objectives {
            load_commands.push(Command::raw(format!(
                "scoreboard objectives add {objective} dummy"
            )));
        }
        for (objective, criterion) in &self.criteria {
            load_commands.push(Command::raw(format!(
                "scoreboard objectives add {objective} {criterion}"
            )));
        }
        for value in &self.const_registers {
            load_commands.push(Command::raw(format!(
                "scoreboard players set #$c{value} {} {value}",
                self.objective
            )));
        }
        load_commands.extend(self.epoch_commands());
        // Before the user's `load`, which may return early or run out of chain.
        load_commands.extend(everies);
        // A recursion cut short by the chain limit never reaches the pops
        // after its calls, so its frames stay on the stack with a stale
        // result (3.5); `load` clears them (#46).
        if !self.cycles.is_empty() {
            load_commands.push(Command::raw(format!(
                "data remove storage {} frames",
                self.stack_storage()
            )));
        }
        // A changed program cancels every coroutine instance: the saved
        // program counters would point into the new automaton at random
        // (3.8). The build id is a hash of the program.
        if !self.coroutine_resets.is_empty() {
            let build = self.build_id();
            let rebuild = self.add_function("_rt/rebuild", Row::EMPTY);
            let resets = self.coroutine_resets.clone();
            self.set_commands(rebuild, resets);
            load_commands.push(Command::new(Body::Call(rebuild)).with(Modifier::Unless(
                seam_mir::mir::Cond::Raw(format!(
                    "data storage {} {{\"$build\":\"{build}\"}}",
                    self.storage
                )),
            )));
            load_commands.push(Command::raw(format!(
                "data modify storage {} $build set value \"{build}\"",
                self.storage
            )));
        }
        let globals: Vec<(String, Option<Expr>, Ty)> = module
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Global(decl) if decl.location == Location::Score => {
                    let ty = self
                        .checked
                        .symbols
                        .global_named(&decl.name.name)
                        .map_or(Ty::Int, |global| global.ty.clone());
                    Some((decl.name.name.clone(), decl.init.clone(), ty))
                }
                _ => None,
            })
            .collect();
        let mut fx = FnLower::new("load", None, &self.objective, &self.storage);
        for (name, init, ty) in globals {
            let target = self.global_score(&fx, &name);
            match init {
                // Only when unset, so that the state survives `/reload`.
                None => fx.emit(Command::raw(format!(
                    "execute unless score {0} = {0} run scoreboard players set {0} {1}",
                    target.render(),
                    self.default_int(&ty)
                ))),
                Some(expr) => {
                    let _ = self.lower_into(&mut fx, &target, &expr);
                }
            }
        }
        // `nbt` globals: a value on every load with an initializer, the
        // type's zero once without one, so that the state survives `/reload`.
        for item in &module.items {
            let Item::Global(decl) = item else {
                continue;
            };
            if decl.location != Location::Nbt {
                continue;
            }
            let Some(global) = self.checked.symbols.global_named(&decl.name.name) else {
                continue;
            };
            let ty = global.ty.clone();
            let place = nbt::Nbt {
                storage: self.storage.clone(),
                path: format!("g.{}", decl.name.name),
            };
            match &decl.init {
                Some(expr) => {
                    let _ = self.lower_into_nbt(&mut fx, &place, &ty, expr);
                }
                None => fx.emit(Command::raw(format!(
                    "execute unless data {0} run data modify {0} set value {1}",
                    place.render(),
                    self.default_text(&ty)
                ))),
            }
        }
        load_commands.append(&mut fx.out);
        load_commands.append(&mut load_user);

        if !tick_commands.is_empty() {
            let id = self.add_function("tick", Row::EMPTY);
            self.set_commands(id, tick_commands);
            self.program.tick.push(id);
        }
        if !load_commands.is_empty() {
            let id = self.add_function("load", Row::EMPTY);
            self.set_commands(id, load_commands);
            self.program.load.push(id);
        }
    }

    /// A `float` or `string` constant, as the checker folded it.
    fn const_value_at(&self, expr: &Expr) -> Option<expr::Value> {
        match self.checked.const_at(expr.span())? {
            Const::Float(value) => Some(expr::Value::Float(*value)),
            Const::Str(text) => Some(expr::Value::Str(text.clone())),
            Const::Int(_) => None,
        }
    }

    /// A `float` or `string` constant, as the checker folded it or as it
    /// folds in the current copy of a `const for`.
    fn const_value(&self, fx: &FnLower, expr: &Expr) -> Option<expr::Value> {
        if let Some(value) = self.const_value_at(expr) {
            return Some(value);
        }
        match self.fold_in(fx, expr).ok()? {
            Const::Float(value) => Some(expr::Value::Float(value)),
            Const::Str(text) => Some(expr::Value::Str(text)),
            Const::Int(_) => None,
        }
    }

    /// An `int` or `bool` constant, as the checker folded it or as it
    /// folds in the current copy of a `const for`.
    pub(crate) fn const_int(&self, fx: &FnLower, expr: &Expr) -> Option<i32> {
        self.checked
            .const_int(expr.span())
            .or_else(|| match self.fold_in(fx, expr) {
                Ok(Const::Int(value)) => Some(value),
                _ => None,
            })
    }

    /// The value of a constant expression in a copy of a `const for` body
    /// (#18), from the copy's constants: what the checker, which reads the
    /// body once, could not fold. Outside unrolled code nothing folds here
    /// that the checker did not fold, so the output of a program without
    /// `const for` does not depend on this.
    ///
    /// An expression of constants that has no value in this copy (an
    /// overflow, a division by zero, a result that is not finite) is an
    /// error of the copy, whatever position it stands in: it is recorded,
    /// and `block` reports it in place of whatever the statement lowered
    /// to, never as a run-time value.
    fn fold_in(&self, fx: &FnLower, expr: &Expr) -> Result<Const, EvalError> {
        let result = self.fold_raw(fx, expr);
        if let Err(EvalError::Invalid(span, message)) = &result {
            let mut failed = self.fold_errors.borrow_mut();
            if !failed.iter().any(|(s, m)| s == span && m == message) {
                failed.push((*span, message.clone()));
            }
        }
        result
    }

    /// `fold_in` without recording a failure.
    fn fold_raw(&self, fx: &FnLower, expr: &Expr) -> Result<Const, EvalError> {
        if fx.unrolling == 0 {
            return Err(EvalError::Unknown);
        }
        let symbols = &self.checked.symbols;
        seam_check::eval(
            expr,
            // As the checker's `const_eval` resolves a name: a local, then
            // a global constant (a constant wins over a field of the same
            // name there too).
            &|name| match fx.lookup(name) {
                Some(Var::Const(value)) => Some(Const::Int(*value)),
                Some(Var::ConstFloat(value)) => Some(Const::Float(*value)),
                Some(Var::ConstStr(text)) => Some(Const::Str(text.clone())),
                Some(_) => None,
                None => symbols.const_named(name).and_then(|c| c.value.clone()),
            },
            &|prefix, variant| {
                if fx.lookup(prefix).is_some() {
                    return None;
                }
                let id = symbols.enum_named(prefix)?;
                symbols.enum_info(id).value(variant).map(Const::Int)
            },
            &|span| self.checked.builtin_at(span),
        )
    }

    /// The value of an expression in a constant position: as the checker
    /// folded it, or as it folds in the current copy; an error when it has
    /// none, such as a division by zero in this copy.
    fn const_here(&mut self, fx: &FnLower, expr: &Expr) -> Lowered<Const> {
        if let Some(value) = self.checked.const_at(expr.span()) {
            return Ok(value.clone());
        }
        match self.fold_raw(fx, expr) {
            Ok(value) => Ok(value),
            Err(EvalError::Invalid(span, message)) => Err(self.error(span, message, "here")),
            Err(EvalError::Unknown) => {
                Err(self.error(expr.span(), "this constant has no value here", "here"))
            }
        }
    }

    /// The value a score of `ty` starts with when no initializer is given:
    /// 0, or an enum's first variant (design 3.4).
    fn default_int(&self, ty: &Ty) -> i32 {
        match ty {
            Ty::Enum(id) => self
                .checked
                .symbols
                .enum_info(*id)
                .variants
                .first()
                .map_or(0, |(_, value)| *value),
            _ => 0,
        }
    }

    /// The SNBT an `nbt` place of `ty` starts with when no initializer is
    /// given: the type's zero, or an enum's first variant.
    fn default_text(&self, ty: &Ty) -> String {
        match ty {
            Ty::Enum(_) => self.default_int(ty).to_string(),
            _ => nbt::zero_of(ty).to_owned(),
        }
    }

    /// The `nbt` place a name denotes: an `nbt` local or an `nbt` global.
    fn nbt_of_name(&self, fx: &FnLower, name: &str) -> Option<(nbt::Nbt, Ty)> {
        match fx.lookup(name) {
            Some(Var::Nbt(place, ty)) => return Some((place.clone(), ty.clone())),
            Some(_) => return None,
            None => {}
        }
        let global = self.checked.symbols.global_named(name)?;
        (global.location == Location::Nbt).then(|| {
            (
                nbt::Nbt {
                    storage: self.storage.clone(),
                    path: format!("g.{name}"),
                },
                global.ty.clone(),
            )
        })
    }

    /// The text of a vanilla command with its splices filled (design 3.11):
    /// an entity splice becomes its selector (`@s`, a query, or a scoped tag
    /// around the command for a captured entity), a constant its text, a
    /// value the place that holds it, a temporary when it has to be
    /// computed first. In a text component argument (#16) a splice becomes
    /// a component instead: an object in component position, and a
    /// double-quoted string with a splice that needs one becomes a
    /// component array. The commands returned run after the command.
    fn splice(
        &mut self,
        fx: &mut FnLower,
        command: &CommandText,
        span: Span,
    ) -> Lowered<(String, Vec<Command>)> {
        let text_start = (span.end as usize).saturating_sub(command.text.len());
        let mut out = String::new();
        let mut after = Vec::new();
        let mut from = 0;
        let mut index = 0;
        while index < command.splices.len() {
            let splice = &command.splices[index];
            let form = self.checked.text_splices.get(&splice.expr.span()).cloned();
            if let Some(TextForm::Quoted { string }) = &form {
                // Every splice of the same quoted string, as one group: the
                // string becomes an array when one of them needs a
                // component; constants and `dyn` splices alone keep it text.
                let end = index
                    + command.splices[index..]
                        .iter()
                        .take_while(|other| {
                            matches!(
                                self.checked.text_splices.get(&other.expr.span()),
                                Some(TextForm::Quoted { string: s }) if s == string
                            )
                        })
                        .count();
                if (index..end).any(|i| self.needs_component(fx, &command.splices[i])) {
                    out.push_str(&command.text[from..string.start]);
                    let at = Span::new(text_start + string.start, text_start + string.end);
                    let array = self.text_array(fx, command, string, index..end, at, &mut after)?;
                    out.push_str(&array);
                    from = string.end;
                    index = end;
                    continue;
                }
            }
            out.push_str(&command.text[from..splice.start]);
            let mode = match form {
                Some(TextForm::Component) => SpliceMode::Component,
                _ => SpliceMode::Text,
            };
            match self.render_splice(fx, splice, index, mode, &mut after)? {
                // Inside the JSON string of a text component, the text is
                // escaped as JSON (`"` as `\"`).
                Rendered::Text(text) if matches!(form, Some(TextForm::Quoted { .. })) => {
                    let quoted = serde_json::Value::String(text).to_string();
                    out.push_str(&quoted[1..quoted.len() - 1]);
                }
                // Inside a quoted SNBT string, as that string's text (#128).
                Rendered::Text(text) => {
                    let before: Vec<_> = command.splices[..index]
                        .iter()
                        .map(|s| s.start..s.end)
                        .collect();
                    match seam_mc::snbt::quote_at(&command.text, splice.start, &before) {
                        Some((quote, _)) if !splice.dynamic => {
                            out.push_str(&seam_mc::snbt::escape(&text, quote));
                        }
                        _ => out.push_str(&text),
                    }
                }
                Rendered::Component(value) => out.push_str(&value.to_string()),
            }
            from = splice.end;
            index += 1;
        }
        out.push_str(&command.text[from..]);
        self.recheck_copy(fx, command, &out, span)?;
        Ok((out, after))
    }

    /// Whether a splice has to become a component to display its value: a
    /// run-time value or an entity; a constant folds and a `dyn` splice is
    /// text for the macro.
    fn needs_component(&self, fx: &FnLower, splice: &Splice) -> bool {
        !splice.dynamic
            && !self.checked.consts.contains_key(&splice.expr.span())
            && self.fold_in(fx, &splice.expr).is_err()
    }

    /// A double-quoted string of a text component with splices in it, as a
    /// component array: the text between the splices decoded as JSON and
    /// written back by serde_json, the constants folded into it, each
    /// value as its component (design 3.11, #16).
    fn text_array(
        &mut self,
        fx: &mut FnLower,
        command: &CommandText,
        string: &std::ops::Range<usize>,
        splices: std::ops::Range<usize>,
        at: Span,
        after: &mut Vec<Command>,
    ) -> Lowered<String> {
        let mut parts: Vec<serde_json::Value> = Vec::new();
        let mut pending = String::new();
        let mut from = string.start + 1;
        for index in splices {
            let splice = &command.splices[index];
            pending.push_str(&self.decode_text(&command.text[from..splice.start], at)?);
            match self.render_splice(fx, splice, index, SpliceMode::Quoted, after)? {
                Rendered::Text(text) => pending.push_str(&text),
                Rendered::Component(value) => {
                    if !pending.is_empty() {
                        parts.push(json!(std::mem::take(&mut pending)));
                    }
                    parts.push(value);
                }
            }
            from = splice.end;
        }
        pending.push_str(&self.decode_text(&command.text[from..string.end - 1], at)?);
        if !pending.is_empty() {
            parts.push(json!(pending));
        }
        Ok(serde_json::Value::Array(parts).to_string())
    }

    /// The text between two splices of a quoted string, its JSON escapes
    /// decoded.
    fn decode_text(&mut self, raw: &str, at: Span) -> Lowered<String> {
        serde_json::from_str::<String>(&format!("\"{raw}\"")).map_err(|error| {
            self.errors.push(
                Diagnostic::error(format!("the quoted text is not a JSON string: {error}"))
                    .with_label(at, "this string")
                    .with_help(
                        "a text component's string takes the JSON escapes: `\\\"`, `\\\\`, `\\n`",
                    ),
            );
            Failed
        })
    }

    /// One splice, as text or as a component. The commands that reach a
    /// captured entity are emitted before; the removal of its tag is
    /// pushed to `after`.
    fn render_splice(
        &mut self,
        fx: &mut FnLower,
        splice: &Splice,
        index: usize,
        mode: SpliceMode,
        after: &mut Vec<Command>,
    ) -> Lowered<Rendered> {
        let text_or_component = |text: String| match mode {
            SpliceMode::Component => Rendered::Component(json!({"text": text})),
            _ => Rendered::Text(text),
        };
        let score_or_component = |score: Score| match mode {
            SpliceMode::Text => Rendered::Text(score.render()),
            _ => Rendered::Component(
                json!({"score": {"name": score.holder, "objective": score.objective}}),
            ),
        };
        if splice.dynamic {
            // The value becomes an argument of the statement's macro, and
            // the text names it (3.6).
            let key = format!("a{index}");
            let arg = match self.value(fx, &splice.expr)? {
                expr::Value::Const(value) => MacroArg::Literal(value.to_string()),
                expr::Value::Score(score) => MacroArg::Score(score),
                expr::Value::Test(test) => {
                    let temp = fx.temp();
                    self.store_test(fx, &temp, &test);
                    MacroArg::Score(temp)
                }
                expr::Value::Nbt(place, _) => MacroArg::Nbt(place),
                expr::Value::Float(value) => MacroArg::Literal(format!("{}f", snbt::float(value))),
                expr::Value::Str(text) => MacroArg::Literal(snbt::string(&text)),
            };
            fx.macro_arg(&key, arg);
            return Ok(text_or_component(format!("$({key})")));
        }
        let entity = matches!(
            self.checked.types.get(&splice.expr.span()),
            Some(Ty::Entity(..))
        );
        if entity {
            let selector = match self.world(fx, &splice.expr)? {
                expr::World::Executor => "@s".to_owned(),
                expr::World::Selector(selector) => selector,
                expr::World::Relation(_) => {
                    return Err(self.error(
                        splice.expr.span(),
                        "a relation has no selector to splice; bind it with `if let` first",
                        "here",
                    ));
                }
                expr::World::Capture { modifiers, .. } => {
                    // The captured entity is found by its id and tagged for
                    // the one command.
                    let tag = self.scoped(&format!("sel{index}"));
                    let mut mark = Command::raw(format!("tag @s add {tag}"));
                    mark.modifiers = modifiers;
                    fx.emit(mark);
                    after.push(Command::raw(format!("tag @e[tag={tag}] remove {tag}")));
                    format!("@e[tag={tag},limit=1]")
                }
            };
            return Ok(match mode {
                SpliceMode::Text => Rendered::Text(selector),
                _ => Rendered::Component(json!({"selector": selector})),
            });
        }
        // A constant the checker folded is its text, `float` arithmetic
        // and built-ins included (#18).
        let value = match self.checked.const_at(splice.expr.span()) {
            Some(Const::Int(value)) => expr::Value::Const(*value),
            Some(Const::Float(value)) => expr::Value::Float(*value),
            Some(Const::Str(text)) => expr::Value::Str(text.clone()),
            None => self.value(fx, &splice.expr)?,
        };
        Ok(match value {
            expr::Value::Const(value) => text_or_component(value.to_string()),
            // The shortest digits of the `f32`, never an exponent (#18).
            expr::Value::Float(value) => text_or_component(snbt::float32(value as f32)),
            expr::Value::Str(text) => text_or_component(text),
            expr::Value::Score(score) => score_or_component(score),
            expr::Value::Test(test) => {
                let temp = fx.temp();
                self.store_test(fx, &temp, &test);
                score_or_component(temp)
            }
            // A `storage` component shows the tag as SNBT writes it: a
            // float with its `f`, a string with its quotes unless the
            // component interprets it, which shows the text plainly
            // (measured, `tools/scenarios/text.txt`).
            expr::Value::Nbt(place, ty) => match mode {
                SpliceMode::Text => Rendered::Text(place.render()),
                _ if ty == Ty::Str => Rendered::Component(
                    json!({"storage": place.storage, "nbt": place.path, "interpret": true}),
                ),
                _ => Rendered::Component(json!({"storage": place.storage, "nbt": place.path})),
            },
        })
    }

    /// `<ns>:seam/e/$(<key>)`: the record of the entity `world` names, in
    /// the macro the current statement becomes (3.4): the executor's id
    /// is the argument `id0`, a capture's register its own argument.
    fn record_of(&mut self, fx: &mut FnLower, world: &expr::World, span: Span) -> Lowered<String> {
        if !fx.in_macro {
            return Err(self.unsupported(span, "an `nbt` field of an entity here"));
        }
        let key = match world {
            expr::World::Executor => {
                let id = Score::new("@s", self.scoped("id"));
                self.objectives.insert(id.objective.clone());
                fx.macro_arg("id0", MacroArg::Id(id));
                "id0".to_owned()
            }
            expr::World::Capture { register, .. } => {
                let key = register
                    .holder
                    .rsplit('$')
                    .next()
                    .unwrap_or("cap")
                    .to_owned();
                fx.macro_arg(&key, MacroArg::Score(register.clone()));
                key
            }
            expr::World::Selector(_) | expr::World::Relation(_) => {
                return Err(self.error(
                    span,
                    "an `nbt` field is read through `this` or a bound name",
                    "here",
                ));
            }
        };
        Ok(format!("{}:seam/e/$({key})", self.program.namespace))
    }

    /// A hash of the program, for `_rt/rebuild` (3.8): FNV-1a over the
    /// syntax tree, so that any change to the program changes it.
    fn build_id(&self) -> String {
        // Hashed in the shape the module had before `namespace` became
        // optional (D38), so that a program's build id did not change with
        // the compiler; a program without a namespace never gets here.
        let namespace = self.module.namespace.as_ref();
        let text = match namespace {
            Some(namespace) => format!(
                "Module {{ namespace: {namespace:?}, items: {:?} }}",
                self.module.items
            ),
            None => format!("{:?}", self.module),
        };
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in text.bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        format!("{hash:016x}")
    }

    /// `<class>/drop`: removes the executor's record, one `data remove` per
    /// `nbt` field of the class and its ancestors, through the macro
    /// `<class>/drop.m0` that names the record by the executor's id; an
    /// entity without an id has no record and skips the macro. With `sweep
    /// every`, every field the sweep knows and the id's index entry too
    /// (D49). `None` for a class without `nbt` fields, and for a player's,
    /// whose record outlives a death (design 3.4, D30). Created the first
    /// time a `kill` of the executor needs it.
    fn drop_function(&mut self, class: ClassId) -> Option<FnId> {
        if self.is_player(class) {
            return None;
        }
        let symbols = &self.checked.symbols;
        let mut fields: Vec<String> = symbols
            .classes
            .ancestors(class)
            .iter()
            .rev()
            .flat_map(|c| {
                symbols
                    .class(*c)
                    .fields
                    .iter()
                    .filter(|field| field.kind == FieldKind::Nbt)
                    .map(|field| field.name.clone())
            })
            .collect();
        if fields.is_empty() {
            return None;
        }
        if self.sweep.is_some() {
            // The whole record: the drop also takes the id out of the
            // sweep's index, after which nothing would delete the fields
            // of another class the entity was attached to (D49).
            for field in self.swept_fields() {
                if !fields.contains(&field) {
                    fields.push(field);
                }
            }
            fields.push(periodic::INDEXED.to_owned());
        }
        if let Some(id) = self.drops.get(&class) {
            return Some(*id);
        }
        let class_path = symbols.class(class).name.to_lowercase();
        let row = Row {
            this: This::Entity(class),
            at: At::None,
            dim: In::Any,
        };
        let id_score = Score::new("@s", self.scoped("id"));
        self.objectives.insert(id_score.objective.clone());
        let prefix = format!("{class_path}.drop.m0");
        let macro_id = self.add_function(format!("{class_path}/drop.m0"), row.clone());
        let record = format!("{}:seam/e/$(id0)", self.program.namespace);
        let mut lines: Vec<Command> = fields
            .iter()
            .map(|name| {
                let mut line = Command::raw(format!("data remove storage {record} {name}"));
                line.macro_line = true;
                line
            })
            .collect();
        if self.sweep.is_some() {
            // Out of the sweep's index too, or the id would cost a missed
            // lookup every visit until the grace runs out (D49).
            let mut line = Command::raw(format!(
                "data remove storage {} ids[{{id:$(id0)}}]",
                self.storage
            ));
            line.macro_line = true;
            lines.push(line);
        }
        self.set_commands(macro_id, lines);
        let id = self.add_function(format!("{class_path}/drop"), row);
        let commands = vec![
            Command::raw(format!(
                "execute store result storage {} {prefix}.id0 int 1 run scoreboard players get {}",
                self.args_storage,
                id_score.render()
            )),
            Command::new(Body::CallWith(
                macro_id,
                format!("{} {prefix}", self.args_storage),
            ))
            .with(Modifier::If(contract::set_cond(&id_score))),
        ];
        self.set_commands(id, commands);
        self.drops.insert(class, id);
        Some(id)
    }

    /// `_rt/id`: the next id from the counter `#$id` into the executor's
    /// `<ns>.id` score (design 3.3); created the first time it is needed.
    fn id_function(&mut self) -> FnId {
        if let Some(id) = self.runtime_id {
            return id;
        }
        let counter = self.register("#$id");
        let score = Score::new("@s", self.scoped("id"));
        self.objectives.insert(score.objective.clone());
        let id = self.add_function("_rt/id", Row::EMPTY);
        self.set_commands(
            id,
            vec![
                expr::add(&counter, 1),
                expr::operation(&score, "=", &counter),
            ],
        );
        self.runtime_id = Some(id);
        id
    }

    /// `@e[type=<vanilla>,tag=<ns>.<Class>]`: every entity of a class;
    /// `@a` for `Player`, `@e` for `Entity`.
    fn class_query(&self, class: ClassId) -> String {
        if class == self.checked.symbols.player() {
            return "@a".to_owned();
        }
        let parts = self.class_parts(class, true);
        if parts.is_empty() {
            "@e".to_owned()
        } else {
            format!("@e[{}]", parts.join(","))
        }
    }
}

/// `execute store result score <score> run time query gametime`: the game
/// time, which the `schedule` queue runs on and which persists with the
/// world. A coroutine stamps its `wake` with it when it starts to wait, and
/// the scheduled wake and poll functions read it into `#now` before the
/// comparison, so that both sides see the same clock whichever phase of the
/// tick started the wait. A `#now` kept by `tick` was one behind for a wait
/// started from the tick function, and a counter reset by `load` broke every
/// wait across a `/reload`.
fn game_time_into(score: &Score) -> String {
    format!(
        "execute store result score {} run time query gametime",
        score.render()
    )
}

/// `execute <modifiers> run <body>` over a list of commands: one command is
/// inlined, more become a sub-function.
fn wrap(
    lowerer: &mut Lowerer,
    fx: &mut FnLower,
    modifiers: Vec<Modifier>,
    commands: Vec<Command>,
    row: Row,
) {
    match commands.len() {
        0 => {}
        1 => {
            let mut command = commands.into_iter().next().expect("one command");
            if modifiers.is_empty() {
                fx.emit(command);
                return;
            }
            let mut all = modifiers;
            all.append(&mut command.modifiers);
            command.modifiers = all;
            fx.emit(command);
        }
        _ => {
            let id = lowerer.sub(fx, row, commands);
            let mut command = Command::new(Body::Call(id));
            command.modifiers = modifiers;
            fx.emit(command);
        }
    }
}

impl Lowerer<'_> {
    /// `data/<ns>/advancement/on/<event>_<n>.json` for every handler
    /// (events; D39): hidden (no `display`, no `parent`), one criterion
    /// with the event's trigger and the filter as its conditions, the
    /// reward function `<ns>:on/<event>_<n>`. The shapes were read off the
    /// 26.3 server (`tools/scenarios/facts-events-9.txt`): a condition is
    /// one loot condition object keyed by `type`; an entity is filtered by
    /// `entity_properties` over `entity_type` and `entity_tags`; a block
    /// by `location_check` over `block.blocks`.
    fn handler_resources(&mut self) {
        let symbols = self.checked.symbols.clone();
        let namespace = self.program.namespace.clone();
        for (index, meta) in symbols.handler_meta.iter().enumerate() {
            if meta.scanned() {
                continue;
            }
            let path = symbols.handlers[index].name.clone();
            let mut conditions = serde_json::Map::new();
            if meta.class != symbols.player()
                && let Some(player) = self.entity_condition(&symbols, meta.class)
            {
                conditions.insert("player".to_owned(), player);
            }
            match &meta.target {
                HandlerTarget::None
                | HandlerTarget::Criterion(_)
                | HandlerTarget::Trigger { .. }
                | HandlerTarget::Change { .. } => {}
                HandlerTarget::Class(other) => {
                    if let Some(condition) = self.entity_condition(&symbols, *other) {
                        if meta.event == "hurt" {
                            // `entity_hurt_player` names the attacker inside
                            // its damage predicate.
                            let predicate = condition["predicate"].clone();
                            conditions.insert(
                                "damage".to_owned(),
                                serde_json::json!({ "source_entity": predicate }),
                            );
                        } else {
                            conditions.insert("entity".to_owned(), condition);
                        }
                    }
                }
                HandlerTarget::Resource { id, tag } => {
                    let name = if *tag { format!("#{id}") } else { id.clone() };
                    match meta.event.as_str() {
                        "consume" => {
                            conditions
                                .insert("item".to_owned(), serde_json::json!({ "items": name }));
                        }
                        "place" | "use_on" => {
                            conditions.insert(
                                "location".to_owned(),
                                serde_json::json!({
                                    "type": "minecraft:location_check",
                                    "predicate": { "block": { "blocks": name } }
                                }),
                            );
                        }
                        "dimension" => {
                            conditions.insert("to".to_owned(), serde_json::Value::String(name));
                        }
                        _ => {}
                    }
                }
                HandlerTarget::Advancement {
                    conditions: raw, ..
                } => {
                    if let Some((text, span)) = raw {
                        match serde_json::from_str::<serde_json::Value>(text) {
                            Ok(serde_json::Value::Object(map)) => conditions.extend(map),
                            Ok(_) => {
                                self.errors.push(
                                    Diagnostic::error("the conditions of an advancement trigger are a JSON object")
                                        .with_label(*span, "not an object"),
                                );
                            }
                            Err(error) => {
                                self.errors.push(
                                    Diagnostic::error(format!(
                                        "the conditions are not valid JSON: {error}"
                                    ))
                                    .with_label(*span, "here"),
                                );
                            }
                        }
                    }
                }
            }
            let mut criterion = serde_json::Map::new();
            criterion.insert(
                "trigger".to_owned(),
                serde_json::Value::String(meta.trigger.clone()),
            );
            if !conditions.is_empty() {
                criterion.insert(
                    "conditions".to_owned(),
                    serde_json::Value::Object(conditions),
                );
            }
            let advancement = serde_json::json!({
                "criteria": { "k": serde_json::Value::Object(criterion) },
                "rewards": { "function": format!("{namespace}:{path}") }
            });
            let file = format!("data/{namespace}/advancement/{path}.json");
            let text = format!(
                "{}\n",
                serde_json::to_string_pretty(&advancement).expect("json values serialize")
            );
            self.program.resources.insert(file, text);
        }
    }

    /// `entity_properties` over a class: its vanilla type, when it has one,
    /// and its class tag, unless it is built in. `None` when the class
    /// constrains nothing (`Entity`).
    fn entity_condition(&self, symbols: &Symbols, class: ClassId) -> Option<serde_json::Value> {
        let mut predicate = serde_json::Map::new();
        if let Some(vanilla) = symbols.vanilla_type(class) {
            predicate.insert(
                "entity_type".to_owned(),
                serde_json::Value::String(vanilla.to_owned()),
            );
        }
        if !symbols.class(class).builtin {
            let tag = self.scoped(symbols.classes.name(class));
            predicate.insert(
                "entity_tags".to_owned(),
                serde_json::json!({ "all_of": [tag] }),
            );
        } else if class == symbols.player() {
            predicate.insert(
                "entity_type".to_owned(),
                serde_json::Value::String("minecraft:player".to_owned()),
            );
        }
        if predicate.is_empty() {
            return None;
        }
        Some(serde_json::json!({
            "type": "minecraft:entity_properties",
            "entity": "this",
            "predicate": serde_json::Value::Object(predicate)
        }))
    }
}
