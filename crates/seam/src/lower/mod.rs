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
mod provider;
mod recursion;
mod selector;
mod stmt;

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::check::{Checked, FnInfo, FnRef};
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
    /// `<ns>.seam`: the objective of the registers and globals (3.10).
    objective: String,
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
    /// The register that holds the function's result: `#<function>.ret`,
    /// written by a `return` inside a block and by the body of a debug
    /// wrapper; `result` in `ensures` reads it.
    ret: Option<Score>,
    /// How many `return`s inside blocks were lowered: each sets
    /// `#<function>.returned`, which the enclosing functions check.
    returns: u32,
    /// The coroutine tag a `return` removes, so that the instance ends.
    finish_tag: Option<String>,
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
}

impl FnLower {
    fn new(path: &str, this: Option<ClassId>, objective: &str) -> Self {
        Self {
            path: path.to_owned(),
            prefix: path.replace('/', "."),
            objective: objective.to_owned(),
            this,
            out: Vec::new(),
            scopes: vec![HashMap::new()],
            temps: 0,
            subs: 0,
            depth: 0,
            olds: HashMap::new(),
            ret: None,
            returns: 0,
            finish_tag: None,
            entity_prefix: None,
            entity_names: HashSet::new(),
            reference: None,
            has_block_returns: false,
            ariths: 0,
            continues: 0,
            breaks: 0,
            caps: 0,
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
            _ => self.register(format!("#{}.{unique}", self.prefix)),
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
        let mut objectives = BTreeSet::new();
        objectives.insert(objective.clone());
        Self {
            module,
            checked,
            profile,
            program,
            objective,
            fn_ids: HashMap::new(),
            constructors: HashMap::new(),
            attachers: HashMap::new(),
            const_registers: BTreeSet::new(),
            objectives,
            invariant_reports: HashMap::new(),
            unset_reports: HashMap::new(),
            cycles: HashMap::new(),
            runtime_id: None,
            assume_checks: HashMap::new(),
            errors: Vec::new(),
        }
    }

    /// The declaration of a function, from the module.
    fn decl_of(&self, reference: FnRef) -> Option<&'a FnDecl> {
        let module: &'a Module = self.module;
        let symbols = &self.checked.symbols;
        match reference {
            FnRef::Method(class, index) => {
                let name = &symbols.class(class).name;
                module.items.iter().find_map(|item| match item {
                    Item::Entity(decl) if decl.name.name == *name => decl.methods.get(index),
                    _ => None,
                })
            }
            FnRef::Free(index) => {
                let name = &symbols.functions.get(index)?.name;
                module.items.iter().find_map(|item| match item {
                    Item::Fn(decl) if decl.name.name == *name => Some(decl),
                    _ => None,
                })
            }
        }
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
        let module = self.module;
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
                if field.kind != FieldKind::Tag {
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
        for item in &module.items {
            match item {
                Item::Entity(decl) => {
                    let Some(class) = symbols.class_named(&decl.name.name) else {
                        continue;
                    };
                    for (method_index, method) in decl.methods.iter().enumerate() {
                        let reference = FnRef::Method(class, method_index);
                        if self.fn_ids.contains_key(&reference) {
                            self.function(method, reference);
                        }
                    }
                }
                Item::Fn(decl) => {
                    if let Some(index) = symbols.free_fn_named(&decl.name.name) {
                        self.function(decl, FnRef::Free(index));
                    }
                }
                _ => {}
            }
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
        let mut fx = FnLower::new(&path, this, &self.objective);
        for (name, _) in &info.params {
            let register = fx.register(format!("#{}.{}", fx.prefix, name));
            fx.declare(name, Var::Score(register));
        }
        if info.ret.is_some() {
            fx.ret = Some(fx.register(format!("#{}.$ret", fx.prefix)));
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
        let module = self.module;
        let symbols = self.checked.symbols.clone();
        for (class, id) in self.constructors.clone() {
            let mut commands = Vec::new();
            let mut attach_commands = Vec::new();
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
                let decl = module.items.iter().find_map(|item| match item {
                    Item::Entity(decl) if decl.name.name == symbols.class(*c).name => Some(decl),
                    _ => None,
                });
                for field in &symbols.class(*c).fields {
                    if field.kind == FieldKind::Tag {
                        continue;
                    }
                    let default = decl
                        .and_then(|decl| decl.fields.iter().find(|f| f.name.name == field.name))
                        .and_then(|f| f.default.as_ref());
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
        let mut fx = FnLower::new("tick", None, &self.objective);
        for block in &tick_blocks {
            let _ = self.block(&mut fx, block);
        }
        let tick_commands = fx.finish();
        let mut fx = FnLower::new("load", None, &self.objective);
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
        let mut fx = FnLower::new("load", None, &self.objective);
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
    pub(crate) fn const_int(&self, fx: Option<&FnLower>, expr: &Expr) -> Option<i32> {
        match expr {
            Expr::Int(value, _) => i32::try_from(*value).ok(),
            Expr::Bool(value, _) => Some(i32::from(*value)),
            Expr::Name(ident) => {
                if let Some(Var::Const(value)) = fx.and_then(|fx| fx.lookup(&ident.name)) {
                    return Some(*value);
                }
                let constant = self.checked.symbols.const_named(&ident.name)?;
                let decl = self.module.items.iter().find_map(|item| match item {
                    Item::Const(decl) if decl.name.name == constant.name => Some(decl),
                    _ => None,
                })?;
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
            let text = if entity {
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
                    expr::World::Capture(modifiers) => {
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
                }
            };
            out.push_str(&text);
            from = splice.end;
        }
        out.push_str(&command.text[from..]);
        Ok((out, after))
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
