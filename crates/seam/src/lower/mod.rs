//! Lowering: from a checked module to the command graph (`docs/design.md`
//! section 4, steps 3 and 4). A [`Profile::Debug`] build adds the contract
//! wrappers of section 3.7 (`contract`).
//!
//! Every function body becomes a list of commands. Values live in scores:
//! parameters in `#<function>.<param> seam`, locals and temporaries in
//! `#<function>.<name> seam`, globals in `#<name> seam`, fields of the
//! executor in `@s <field>`. Fork bodies of one command are inlined into
//! the `execute` chain, longer ones become `<function>.<n>`. Coroutines
//! become the state machines of design 3.8.
//!
//! Not lowered yet, reported as errors: `nbt` and `float` values, strings,
//! `dyn`, captured executors, `await` inside forks and context blocks, and
//! global coroutines.

mod contract;
mod coroutine;
mod cost_check;
mod expr;
mod nbt;
mod provider;
mod recursion;
mod selector;
mod stmt;

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::check::{CallTarget, Checked, FnInfo, FnRef, VarInfo};
use crate::ctx::{At, ClassId, In, Row, This};
use crate::diag::Diagnostic;
use crate::mir::{Body, Command, FnId, Function, Modifier, Program};
use crate::source::Span;
use crate::syntax::ast::*;
use crate::types::{Location, Ty};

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

/// A score holder and objective.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Score {
    pub holder: String,
    pub objective: String,
}

impl Score {
    fn new(holder: impl Into<String>, objective: impl Into<String>) -> Self {
        Self {
            holder: holder.into(),
            objective: objective.into(),
        }
    }

    fn render(&self) -> String {
        format!("{} {}", self.holder, self.objective)
    }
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
    /// The register that holds the function's result: `#<function>.ret`,
    /// written by a `return` inside a block and by the body of a debug
    /// wrapper; `result` in `ensures` reads it.
    ret: Option<Score>,
    /// How many `return`s inside blocks were lowered: each sets
    /// `#<function>.returned`, which the enclosing functions check.
    returns: u32,
    /// The command that ends the coroutine instance, which a `return`
    /// runs: the tag's removal, or the clearing of a global's flag.
    finish: Option<Command>,
    /// In a coroutine with awaits: the objective prefix `co.<function>` of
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
    /// The report function of each class invariant, shared by its methods.
    invariant_reports: HashMap<(ClassId, usize), FnId>,
    /// The report function of each class for an unset score field.
    unset_reports: HashMap<ClassId, FnId>,
    /// The cycle of the call graph each recursive function belongs to.
    cycles: HashMap<FnRef, usize>,
    /// `_rt/id`: gives the executor an id score, once something needs one.
    runtime_id: Option<FnId>,
    /// One command per coroutine that cancels every instance of it, for
    /// `_rt/rebuild` when the program changed (3.8).
    coroutine_resets: Vec<Command>,
    /// Per function of a debug build, the `assume count(<query>) <= k`
    /// clauses to recheck where the query forks: the rendered selector, the
    /// clause's index among the function's `assume`s, and its report.
    assume_checks: HashMap<FnRef, Vec<(String, usize, FnId)>>,
    errors: Vec<Diagnostic>,
}

impl<'a> Lowerer<'a> {
    fn new(module: &'a Module, checked: &'a Checked, profile: Profile) -> Self {
        let program = Program::new(
            module.namespace.name.clone(),
            checked.symbols.classes.clone(),
        );
        let objective = format!("{}.seam", module.namespace.name);
        let storage = format!("{}:seam", module.namespace.name);
        let mut objectives = BTreeSet::new();
        objectives.insert(objective.clone());
        Self {
            module,
            checked,
            profile,
            program,
            objective,
            storage,
            args_storage: format!("{}:seam/args", module.namespace.name),
            fn_ids: HashMap::new(),
            constructors: HashMap::new(),
            attachers: HashMap::new(),
            const_registers: BTreeSet::new(),
            objectives,
            invariant_reports: HashMap::new(),
            unset_reports: HashMap::new(),
            cycles: HashMap::new(),
            runtime_id: None,
            coroutine_resets: Vec::new(),
            assume_checks: HashMap::new(),
            errors: Vec::new(),
        }
    }

    /// The declaration of a function, from the module.
    fn decl_of(&self, reference: FnRef) -> &'a FnDecl {
        let module: &'a Module = self.module;
        let info = self.checked.symbols.function(reference);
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

    /// The declaration of a constant, from the module.
    fn const_decl(&self, constant: &VarInfo) -> &'a ConstDecl {
        let module: &'a Module = self.module;
        match &module.items[constant.item] {
            Item::Const(decl) => decl,
            _ => unreachable!("the checker indexed the declaration of every constant"),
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
        // Stable: methods keep their order within their class.
        out.sort_by_key(|(item, _)| *item);
        out.into_iter()
            .map(|(_, reference)| (reference, self.decl_of(reference)))
            .collect()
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
                    self.objectives.insert(field.name.clone());
                }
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

        self.cycles = self.call_cycles();

        // Bodies.
        for (reference, decl) in self.declared_functions() {
            self.function(decl, reference);
        }
        self.constructor_bodies();
        self.entry_points();
        if self.profile == Profile::Release {
            self.check_costs();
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
        fx.has_block_returns = recursion::returns_inside_blocks(&decl.body.stmts, false);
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
        let _ = result;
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
            let mut current = Some(class);
            let mut chain = Vec::new();
            while let Some(c) = current {
                chain.push(c);
                current = symbols.classes.parent(c);
            }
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
                            Some(expr) => {
                                match (self.const_int(None, expr), self.const_value(None, expr)) {
                                    (Some(value), _) => value.to_string(),
                                    (None, Some(expr::Value::Float(value))) => {
                                        format!("{}f", nbt::render_float(value))
                                    }
                                    (None, Some(expr::Value::Str(text))) => nbt::snbt_string(&text),
                                    _ => {
                                        self.unsupported(
                                            expr.span(),
                                            "a non-constant field default",
                                        );
                                        nbt::zero_of(&field.ty).to_owned()
                                    }
                                }
                            }
                            None => nbt::zero_of(&field.ty).to_owned(),
                        };
                        nbt_defaults.push((field.name.clone(), text));
                        continue;
                    }
                    let value = match default {
                        Some(expr) => match self.const_int(None, expr) {
                            Some(value) => value,
                            None => {
                                self.unsupported(expr.span(), "a non-constant field default");
                                0
                            }
                        },
                        None => 0,
                    };
                    commands.push(Command::raw(format!(
                        "scoreboard players set @s {} {value}",
                        field.name
                    )));
                    attach_commands.push(Command::raw(format!(
                        "execute unless score @s {0} = @s {0} run scoreboard players set @s {0} {value}",
                        field.name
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
                    let lines: Vec<Command> = nbt_defaults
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
                        .collect();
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
        let tick_commands = fx.finish();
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
        for value in &self.const_registers {
            load_commands.push(Command::raw(format!(
                "scoreboard players set #$c{value} {} {value}",
                self.objective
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
                crate::mir::Cond::Raw(format!(
                    "data storage {} {{\"$build\":\"{build}\"}}",
                    self.storage
                )),
            )));
            load_commands.push(Command::raw(format!(
                "data modify storage {} $build set value \"{build}\"",
                self.storage
            )));
        }
        let globals: Vec<(String, Option<Expr>)> = module
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Global(decl) if decl.location == Location::Score => {
                    Some((decl.name.name.clone(), decl.init.clone()))
                }
                _ => None,
            })
            .collect();
        let mut fx = FnLower::new("load", None, &self.objective, &self.storage);
        for (name, init) in globals {
            let target = fx.register(format!("#{name}"));
            match init {
                // Only when unset, so that the state survives `/reload`.
                None => fx.emit(Command::raw(format!(
                    "execute unless score {0} = {0} run scoreboard players set {0} 0",
                    target.render()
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
                    nbt::zero_of(&ty)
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

    /// The value of a constant expression, if it is an integer constant.
    /// A `float` or `string` constant: a literal, or a `const` of one.
    fn const_value(&self, fx: Option<&FnLower>, expr: &Expr) -> Option<expr::Value> {
        match expr {
            Expr::Float(value, _) => Some(expr::Value::Float(*value)),
            Expr::Str(text, _) => Some(expr::Value::Str(text.clone())),
            Expr::Unary {
                op: UnaryOp::Neg,
                expr: inner,
                ..
            } => match self.const_value(fx, inner)? {
                expr::Value::Float(value) => Some(expr::Value::Float(-value)),
                _ => None,
            },
            Expr::Name(ident) => {
                match fx.and_then(|fx| fx.lookup(&ident.name)) {
                    Some(Var::ConstFloat(value)) => return Some(expr::Value::Float(*value)),
                    Some(Var::ConstStr(text)) => return Some(expr::Value::Str(text.clone())),
                    Some(_) => return None,
                    None => {}
                }
                let constant = self.checked.symbols.const_named(&ident.name)?;
                let decl = self.const_decl(constant);
                self.const_value(None, &decl.init)
            }
            _ => None,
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

    pub(crate) fn const_int(&self, fx: Option<&FnLower>, expr: &Expr) -> Option<i32> {
        match expr {
            Expr::Int(value, _) => i32::try_from(*value).ok(),
            Expr::Bool(value, _) => Some(i32::from(*value)),
            Expr::Name(ident) => {
                if let Some(Var::Const(value)) = fx.and_then(|fx| fx.lookup(&ident.name)) {
                    return Some(*value);
                }
                let constant = self.checked.symbols.const_named(&ident.name)?;
                let decl = self.const_decl(constant);
                self.const_int(None, &decl.init)
            }
            Expr::Unary {
                op: UnaryOp::Neg,
                expr: inner,
                ..
            } => self.const_int(fx, inner)?.checked_neg(),
            Expr::Unary {
                op: UnaryOp::Not,
                expr: inner,
                ..
            } => Some(i32::from(self.const_int(fx, inner)? == 0)),
            Expr::Binary { op, lhs, rhs, .. } => {
                let (l, r) = (self.const_int(fx, lhs)?, self.const_int(fx, rhs)?);
                match op {
                    BinaryOp::Add => l.checked_add(r),
                    BinaryOp::Sub => l.checked_sub(r),
                    BinaryOp::Mul => l.checked_mul(r),
                    BinaryOp::Div if r != 0 => {
                        Some(l.div_euclid(r) - i32::from(r < 0 && l.rem_euclid(r) != 0))
                    }
                    BinaryOp::Rem if r != 0 => Some(l - r * (l as i64).div_euclid(r as i64) as i32),
                    BinaryOp::Eq => Some(i32::from(l == r)),
                    BinaryOp::Ne => Some(i32::from(l != r)),
                    BinaryOp::Lt => Some(i32::from(l < r)),
                    BinaryOp::Le => Some(i32::from(l <= r)),
                    BinaryOp::Gt => Some(i32::from(l > r)),
                    BinaryOp::Ge => Some(i32::from(l >= r)),
                    BinaryOp::And => Some(i32::from(l != 0 && r != 0)),
                    BinaryOp::Or => Some(i32::from(l != 0 || r != 0)),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// `${NAME}` in a vanilla command: constants spliced in.
    /// The text of a vanilla command with its splices filled (design 3.11):
    /// an entity splice becomes its selector (`@s`, a query, or a scoped tag
    /// around the command for a captured entity), a constant its text, a
    /// value the place that holds it, a temporary when it has to be
    /// computed first. The commands returned run after the command.
    fn splice(
        &mut self,
        fx: &mut FnLower,
        command: &CommandText,
        span: Span,
    ) -> Lowered<(String, Vec<Command>)> {
        let _ = span;
        let mut out = String::new();
        let mut after = Vec::new();
        let mut from = 0;
        for (index, splice) in command.splices.iter().enumerate() {
            out.push_str(&command.text[from..splice.start]);
            let entity = matches!(
                self.checked.types.get(&splice.expr.span()),
                Some(Ty::Entity(..))
            );
            let text = if splice.dynamic {
                // The value becomes an argument of the statement's macro,
                // and the text names it (3.6).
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
                    expr::Value::Float(value) => {
                        MacroArg::Literal(format!("{}f", nbt::render_float(value)))
                    }
                    expr::Value::Str(text) => MacroArg::Literal(nbt::snbt_string(&text)),
                };
                fx.macro_arg(&key, arg);
                format!("$({key})")
            } else if entity {
                match self.world(fx, &splice.expr)? {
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
                        // The captured entity is found by its id and tagged
                        // for the one command.
                        let tag = self.scoped(&format!("sel{index}"));
                        let mut mark = Command::raw(format!("tag @s add {tag}"));
                        mark.modifiers = modifiers;
                        fx.emit(mark);
                        after.push(Command::raw(format!("tag @e[tag={tag}] remove {tag}")));
                        format!("@e[tag={tag},limit=1]")
                    }
                }
            } else {
                match self.value(fx, &splice.expr)? {
                    expr::Value::Const(value) => value.to_string(),
                    expr::Value::Score(score) => score.render(),
                    expr::Value::Test(test) => {
                        let temp = fx.temp();
                        self.store_test(fx, &temp, &test);
                        temp.render()
                    }
                    expr::Value::Nbt(place, _) => place.render(),
                    expr::Value::Float(value) => nbt::render_float(value),
                    expr::Value::Str(text) => text,
                }
            };
            out.push_str(&text);
            from = splice.end;
        }
        out.push_str(&command.text[from..]);
        Ok((out, after))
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
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in format!("{:?}", self.module).bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        format!("{hash:016x}")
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
        let symbols = &self.checked.symbols;
        if class == symbols.player() {
            return "@a".to_owned();
        }
        let info = symbols.class(class);
        let mut parts = Vec::new();
        if let Some(vanilla) = symbols.vanilla_type(class) {
            parts.push(format!(
                "type={}",
                vanilla.strip_prefix("minecraft:").unwrap_or(vanilla)
            ));
        }
        if !info.builtin {
            parts.push(format!("tag={}", self.scoped(&info.name)));
        }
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
