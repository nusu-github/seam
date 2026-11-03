//! Expressions: values, conditions, destination-driven arithmetic, calls.

use super::nbt::Nbt;
use super::*;
use seam_base::types::Ty;
use seam_mir::mir::{CmpOp, Cond};
use seam_syntax::ast::{BinaryOp, UnaryOp};

/// A lowered value.
#[derive(Clone, Debug)]
pub(super) enum Value {
    Const(i32),
    Score(Score),
    /// A boolean known as a condition.
    Test(Test),
    /// A value in NBT storage, of the given type (3.4).
    Nbt(Nbt, Ty),
    Float(f64),
    Str(String),
}

/// A conjunction of `execute if` / `unless` conditions.
#[derive(Clone, Debug, Default)]
pub(super) struct Test {
    pub conds: Vec<(Cond, bool)>,
}

impl Test {
    fn single(cond: Cond) -> Self {
        Test {
            conds: vec![(cond, false)],
        }
    }

    pub(super) fn modifiers(&self) -> Vec<Modifier> {
        self.conds
            .iter()
            .map(|(cond, negated)| {
                if *negated {
                    Modifier::Unless(cond.clone())
                } else {
                    Modifier::If(cond.clone())
                }
            })
            .collect()
    }

    pub(super) fn negated(mut self) -> Option<Self> {
        if self.conds.len() != 1 {
            return None;
        }
        self.conds[0].1 = !self.conds[0].1;
        Some(self)
    }
}

/// Where an assignment goes.
#[derive(Clone, Debug)]
pub(super) enum Place {
    Score(Score),
    /// A `tag` field of the entity the selector names.
    Tag {
        selector: String,
        tag: String,
    },
    /// A field of a captured entity, written through the fork that
    /// reaches it (design 3.3).
    Captured {
        modifiers: Vec<Modifier>,
        field: String,
        tag: bool,
    },
    /// A value in NBT storage, of the given type (3.4).
    Nbt(Nbt, Ty),
}

/// The `execute on` chain or selector an entity expression denotes.
#[derive(Clone, Debug)]
pub(super) enum World {
    Executor,
    Selector(String),
    Relation(Vec<Hop>),
    /// A captured outer executor: a fork over its class filtered by its id
    /// (design 3.3), and the register that holds the id.
    Capture {
        modifiers: Vec<Modifier>,
        register: Score,
    },
}

/// One step of a relation chain: `on <relation>`, or the class filter of
/// `rel[Class]`, `if entity @s[...]` (design 3.3).
#[derive(Clone, Debug)]
pub(super) enum Hop {
    On(String),
    If(String),
}

impl Hop {
    pub(super) fn modifier(&self) -> Modifier {
        match self {
            Hop::On(relation) => Modifier::On(relation.clone()),
            Hop::If(selector) => Modifier::If(Cond::Entity(selector.clone())),
        }
    }
}

impl World {
    pub(super) fn modifiers(&self) -> Vec<Modifier> {
        match self {
            World::Executor => Vec::new(),
            World::Selector(selector) => vec![Modifier::As(selector.clone())],
            World::Relation(chain) => chain.iter().map(Hop::modifier).collect(),
            World::Capture { modifiers, .. } => modifiers.clone(),
        }
    }

    /// The selector to name the entity directly, when there is one.
    pub(super) fn selector(&self) -> Option<String> {
        match self {
            World::Executor => Some("@s".to_owned()),
            World::Selector(selector) => Some(selector.clone()),
            World::Relation(_) | World::Capture { .. } => None,
        }
    }
}

/// How a call is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CallMode {
    Plain,
    Start,
    Cancel,
}

pub(super) fn set(target: &Score, value: i32) -> Command {
    Command::score_set(target, value)
}

pub(super) fn add(target: &Score, value: i32) -> Command {
    if value >= 0 {
        Command::raw(format!(
            "scoreboard players add {} {value}",
            target.render()
        ))
    } else {
        Command::raw(format!(
            "scoreboard players remove {} {}",
            target.render(),
            -(value as i64)
        ))
    }
}

pub(super) fn operation(target: &Score, op: &str, source: &Score) -> Command {
    Command::raw(format!(
        "scoreboard players operation {} {op} {}",
        target.render(),
        source.render()
    ))
}

pub(super) fn matches(score: &Score, range: impl Into<String>) -> Cond {
    Cond::score_matches(score, range)
}

/// `counter < value`, the test of an integer-range `for` with a constant
/// end. Below `-2147483648` lies no score, and vanilla refuses to read a
/// range that ends there, so that bound tests the counter against itself,
/// which never holds.
pub(super) fn below(counter: &Score, value: i32) -> Cond {
    match value {
        i32::MIN => compare(counter, CmpOp::Lt, counter),
        value => matches(counter, seam_mc::range::int(Cmp::Lt, value)),
    }
}

fn compare(left: &Score, op: CmpOp, right: &Score) -> Cond {
    Cond::ScoreCmp {
        holder: left.holder.clone(),
        objective: left.objective.clone(),
        op,
        other_holder: right.holder.clone(),
        other_objective: right.objective.clone(),
    }
}

fn contains_call(expr: &Expr) -> bool {
    match expr {
        Expr::Call { .. } | Expr::CommandResult { .. } => true,
        Expr::Unary { expr, .. } | Expr::Old(expr, _) | Expr::Dyn(expr, _) => contains_call(expr),
        Expr::Binary { lhs, rhs, .. } => contains_call(lhs) || contains_call(rhs),
        Expr::Field { base, .. } => contains_call(base),
        _ => false,
    }
}

/// Whether `expr` reads the name `name`.
fn mentions(expr: &Expr, name: &str) -> bool {
    match expr {
        Expr::Name(ident) => ident.name == name,
        Expr::Unary { expr, .. } | Expr::Old(expr, _) | Expr::Dyn(expr, _) => mentions(expr, name),
        Expr::Binary { lhs, rhs, .. } => mentions(lhs, name) || mentions(rhs, name),
        Expr::Field { base, .. } => mentions(base, name),
        Expr::Call { args, .. } => args.iter().any(|arg| mentions(arg, name)),
        _ => false,
    }
}

impl Lowerer<'_> {
    /// The field `name` of the executor's class, if it is one.
    pub(super) fn this_field(&self, fx: &FnLower, name: &str) -> Option<seam_check::FieldInfo> {
        fx.this
            .and_then(|class| self.checked.symbols.field(class, name).cloned())
    }

    /// Lower an expression to a value.
    pub(super) fn value(&mut self, fx: &mut FnLower, expr: &Expr) -> Lowered<Value> {
        // In a copy, a literal beyond the `f32` range is an error of the
        // copy, recorded by `fold_in` (#18).
        if fx.unrolling > 0 && matches!(expr, Expr::Float(..)) {
            let _ = self.fold_in(fx, expr);
        }
        if let Some(value) = self.const_int(fx, expr) {
            return Ok(Value::Const(value));
        }
        // In a copy of a `const for`, a `float` or string constant too.
        if let Some(value) = self.const_value(fx, expr)
            && fx.unrolling > 0
        {
            return Ok(value);
        }
        match expr {
            Expr::Int(value, span) => match i32::try_from(*value) {
                Ok(value) => Ok(Value::Const(value)),
                Err(_) => Err(self.error(*span, "literal out of range", "here")),
            },
            Expr::Bool(value, _) => Ok(Value::Const(i32::from(*value))),
            Expr::Float(value, _) => Ok(Value::Float(*value)),
            Expr::Str(text, _) => Ok(Value::Str(text.clone())),
            Expr::Name(ident) => self.name_value(fx, ident),
            Expr::This(span) | Expr::Selector { span, .. } => {
                Err(self.error(*span, "an entity is not a value", "here"))
            }
            Expr::Extern { span, .. } => {
                Err(self.error(*span, "a function is not a value", "here"))
            }
            Expr::Field { base, name } => {
                let Some(field) = self.field_of(base, name)? else {
                    return Err(self.error(name.span, "a relation is not a value", "here"));
                };
                let world = self.world(fx, base)?;
                if field.kind == FieldKind::Nbt {
                    let storage = self.record_of(fx, &world, base.span())?;
                    return Ok(Value::Nbt(
                        Nbt {
                            storage,
                            path: name.name.clone(),
                        },
                        field.ty,
                    ));
                }
                if let World::Capture { modifiers, .. } = world {
                    // Read through the fork that reaches the captured entity.
                    let temp = fx.temp();
                    let mut modifiers = modifiers;
                    return Ok(match field.kind {
                        FieldKind::Tag => {
                            modifiers.insert(0, Modifier::store_success(&temp));
                            modifiers.push(Modifier::If(Cond::Entity(format!(
                                "@s[tag={}]",
                                field.physical
                            ))));
                            fx.emit(Command::modifiers_only(modifiers));
                            Value::Test(Test::single(matches(&temp, "1")))
                        }
                        _ => {
                            let mut read = Command::raw(format!(
                                "scoreboard players get @s {}",
                                field.physical
                            ));
                            read.modifiers.push(Modifier::store_result(&temp));
                            read.modifiers.extend(modifiers);
                            fx.emit(read);
                            Value::Score(temp)
                        }
                    });
                }
                let selector = self.entity_selector(fx, base)?;
                Ok(match field.kind {
                    FieldKind::Tag => Value::Test(Test::single(Cond::Entity(format!(
                        "{selector}[tag={}]",
                        field.physical
                    )))),
                    _ => Value::Score(Score::new(selector, field.physical.clone())),
                })
            }
            Expr::Index { span, .. } => Err(self.unsupported(*span, "indexing")),
            Expr::Call { callee, args, span } => {
                if self.is_float(expr) && self.builtin_at(*span).is_some() {
                    let temp = fx.nbt_temp();
                    self.float_into(fx, &temp, expr)?;
                    return Ok(Value::Nbt(temp, Ty::Float));
                }
                self.call_value(fx, callee, args, *span)
            }
            Expr::Unary {
                op: UnaryOp::Neg,
                expr: inner,
                ..
            } => {
                if self.is_float(expr) {
                    let temp = fx.nbt_temp();
                    self.float_into(fx, &temp, expr)?;
                    return Ok(Value::Nbt(temp, Ty::Float));
                }
                let temp = fx.temp();
                self.lower_into(fx, &temp, inner)?;
                let minus_one = self.const_register(-1);
                fx.emit(operation(&temp, "*=", &minus_one));
                Ok(Value::Score(temp))
            }
            Expr::Unary {
                op: UnaryOp::Not,
                expr: inner,
                ..
            } => Ok(Value::Test(self.refute(fx, inner)?)),
            Expr::Binary { op, .. } => match op {
                BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Rem => {
                    if self.is_float(expr) {
                        let temp = fx.nbt_temp();
                        self.float_into(fx, &temp, expr)?;
                        return Ok(Value::Nbt(temp, Ty::Float));
                    }
                    let temp = fx.temp();
                    self.lower_into(fx, &temp, expr)?;
                    Ok(Value::Score(temp))
                }
                _ => Ok(Value::Test(self.test(fx, expr)?)),
            },
            Expr::Old(inner, span) => {
                if let Some(shadow) = &self.change_old {
                    return Ok(Value::Score(shadow.clone()));
                }
                let key = super::contract::render_expr(inner);
                if let Some((place, ty)) = fx.nbt_olds.get(&key) {
                    return Ok(Value::Nbt(place.clone(), ty.clone()));
                }
                match fx.olds.get(&key) {
                    Some(score) => Ok(Value::Score(score.clone())),
                    None => Err(self.error(
                        *span,
                        "`old` is only lowered inside an `ensures` wrapper",
                        "here",
                    )),
                }
            }
            Expr::Dyn(_, span) => Err(self.unsupported(*span, "`dyn`")),
            Expr::CommandResult {
                success,
                command,
                span,
            } => {
                let temp = fx.temp();
                self.command_result_into(fx, &temp, *success, command, *span)?;
                Ok(Value::Score(temp))
            }
        }
    }

    fn name_value(&mut self, fx: &mut FnLower, ident: &Ident) -> Lowered<Value> {
        if let Some(var) = fx.lookup(&ident.name).cloned() {
            return match var {
                Var::Score(score) => Ok(Value::Score(score)),
                Var::Const(value) => Ok(Value::Const(value)),
                Var::Nbt(place, ty) => Ok(Value::Nbt(place, ty)),
                Var::ConstFloat(value) => Ok(Value::Float(value)),
                Var::ConstStr(text) => Ok(Value::Str(text)),
                Var::Alias | Var::Query(_) | Var::Relation(_) | Var::Capture { .. } => {
                    Err(self.error(ident.span, "an entity is not a value", "here"))
                }
            };
        }
        // `result` and `alive` of the contract clauses (checker 3.7).
        if ident.name == "result"
            && let Some(ret) = &fx.ret
        {
            return Ok(Value::Score(ret.clone()));
        }
        if ident.name == "result"
            && let Some((place, ty)) = &fx.ret_nbt
        {
            return Ok(Value::Nbt(place.clone(), ty.clone()));
        }
        if ident.name == "alive" {
            return Ok(Value::Test(Test::single(Cond::Entity("@s".to_owned()))));
        }
        if let Some(field) = self.this_field(fx, &ident.name) {
            return Ok(match field.kind {
                FieldKind::Tag => Value::Test(Test::single(Cond::Entity(format!(
                    "@s[tag={}]",
                    field.physical
                )))),
                FieldKind::Nbt => {
                    let storage = self.record_of(fx, &World::Executor, ident.span)?;
                    Value::Nbt(
                        Nbt {
                            storage,
                            path: ident.name.clone(),
                        },
                        field.ty,
                    )
                }
                _ => Value::Score(Score::new("@s", field.physical.clone())),
            });
        }
        if let Some((place, ty)) = self.nbt_of_name(fx, &ident.name) {
            return Ok(Value::Nbt(place, ty));
        }
        if self.checked.symbols.global_named(&ident.name).is_some() {
            return Ok(Value::Score(self.global_score(fx, &ident.name)));
        }
        match self.checked.const_at(ident.span) {
            Some(Const::Int(value)) => return Ok(Value::Const(*value)),
            Some(Const::Float(value)) => return Ok(Value::Float(*value)),
            Some(Const::Str(text)) => return Ok(Value::Str(text.clone())),
            None => {}
        }
        Err(self.unsupported(ident.span, "this name"))
    }

    /// Whether an expression reads the place `score`, conservatively: a
    /// name by its place (a field or a global by its objective and holder,
    /// D47), and a call of a declared function or an `extern fn` as reading
    /// every score but the registers of this function.
    fn reads(&self, fx: &FnLower, expr: &Expr, score: &Score) -> bool {
        match expr {
            Expr::Name(ident) => {
                // A local is the place its scope gives it: a register, a
                // score of the coroutine's instance kept across an
                // `await`, a captured entity's id.
                let local = match fx.lookup(&ident.name) {
                    Some(
                        Var::Score(place)
                        | Var::Capture {
                            register: place, ..
                        },
                    ) => place == score,
                    _ => false,
                };
                local
                    || score.holder.ends_with(&format!(".{}", ident.name))
                    || score.objective == ident.name
                    || self
                        .this_field(fx, &ident.name)
                        .is_some_and(|field| field.physical == score.objective)
                    || (self.checked.symbols.global_named(&ident.name).is_some()
                        && self.global_score(fx, &ident.name) == *score)
            }
            Expr::Field { base, name } => {
                score.objective == name.name
                    || matches!(
                        self.checked.types.get(&base.span()),
                        Some(Ty::Entity(class, _))
                            if self.checked.symbols.field(*class, &name.name)
                                .is_some_and(|field| field.physical == score.objective)
                    )
                    || self.reads(fx, base, score)
            }
            Expr::Unary { expr, .. } | Expr::Old(expr, _) | Expr::Dyn(expr, _) => {
                self.reads(fx, expr, score)
            }
            Expr::Binary { lhs, rhs, .. } => {
                self.reads(fx, lhs, score) || self.reads(fx, rhs, score)
            }
            // A function of this program or of another pack may read any
            // score but the registers of this function (D47).
            Expr::Call { args, span, .. } => {
                ((self.checked.extern_at(*span).is_some() || self.checked.fn_at(*span).is_some())
                    && !self.own_register(fx, score))
                    || args.iter().any(|arg| self.reads(fx, arg, score))
            }
            Expr::Index { base, index, .. } => {
                self.reads(fx, base, score) || self.reads(fx, index, score)
            }
            Expr::CommandResult { .. } | Expr::Selector { .. } => true,
            _ => false,
        }
    }

    /// Whether `score` is a register of the function being lowered, a
    /// local or a temporary: a name of the compiler that no other pack
    /// reads (spec 3.10).
    fn own_register(&self, fx: &FnLower, score: &Score) -> bool {
        score.objective == self.objective && score.holder.starts_with(&format!("#{}.", fx.prefix))
    }

    /// The score of a `score` global: its `in "..."` binding (D47), or
    /// `#<name>` in the pack's objective.
    pub(super) fn global_score(&self, fx: &FnLower, name: &str) -> Score {
        match self
            .checked
            .symbols
            .global_named(name)
            .and_then(|global| global.physical.clone())
        {
            Some((holder, objective)) => Score::new(holder, objective),
            None => fx.register(format!("#{name}")),
        }
    }

    /// The selector that names the entity `base` denotes, for its fields.
    fn entity_selector(&mut self, fx: &mut FnLower, base: &Expr) -> Lowered<String> {
        match self.world(fx, base)? {
            World::Executor => Ok("@s".to_owned()),
            World::Selector(selector) => Ok(selector),
            World::Relation(_) => Err(self.unsupported(base.span(), "a field of a relation")),
            World::Capture { .. } => {
                Err(self.unsupported(base.span(), "this use of a captured entity"))
            }
        }
    }

    /// The field `name` of the class of `base`, or `None` for a relation.
    fn field_of(&mut self, base: &Expr, name: &Ident) -> Lowered<Option<seam_check::FieldInfo>> {
        let class = match self.checked.types.get(&base.span()) {
            Some(seam_base::types::Ty::Entity(class, _)) => *class,
            _ => {
                return Err(self.error(
                    base.span(),
                    "the checker recorded no entity type for this expression",
                    "here",
                ));
            }
        };
        if seam_check::RELATIONS
            .iter()
            .any(|(relation, _)| *relation == name.name)
        {
            return Ok(None);
        }
        match self.checked.symbols.field(class, &name.name).cloned() {
            Some(field) => Ok(Some(field)),
            None => Err(self.error(name.span, format!("unknown field `{}`", name.name), "here")),
        }
    }

    /// The entity an expression denotes, as the modifiers that reach it.
    pub(super) fn world(&mut self, fx: &mut FnLower, expr: &Expr) -> Lowered<World> {
        match expr {
            Expr::This(_) => Ok(World::Executor),
            Expr::Selector { var, args, span } => {
                Ok(World::Selector(self.selector(fx, *var, args, *span)?))
            }
            Expr::Name(ident) => match fx.lookup(&ident.name).cloned() {
                Some(Var::Alias) => Ok(World::Executor),
                Some(Var::Query(selector)) => Ok(World::Selector(selector)),
                Some(Var::Relation(chain)) => Ok(World::Relation(chain)),
                Some(Var::Capture {
                    modifiers,
                    register,
                }) => Ok(World::Capture {
                    modifiers,
                    register,
                }),
                _ => Err(self.unsupported(ident.span, "this entity name")),
            },
            Expr::Field { base, name } => {
                if !seam_check::RELATIONS
                    .iter()
                    .any(|(relation, _)| *relation == name.name)
                {
                    return Err(self.error(
                        name.span,
                        format!("`{}` is not an entity", name.name),
                        "here",
                    ));
                }
                match self.world(fx, base)? {
                    World::Executor => Ok(World::Relation(vec![Hop::On(name.name.clone())])),
                    World::Relation(mut chain) => {
                        chain.push(Hop::On(name.name.clone()));
                        Ok(World::Relation(chain))
                    }
                    World::Selector(_) | World::Capture { .. } => {
                        Err(self.unsupported(name.span, "a relation of this entity"))
                    }
                }
            }
            Expr::Index { base, index, span } => {
                // `rel[Class]`: the relation, then `if entity @s[<class>]`.
                let class = match &**index {
                    Expr::Name(ident) => self.checked.symbols.class_named(&ident.name),
                    _ => None,
                };
                let Some(class) = class else {
                    return Err(self.unsupported(*span, "indexing"));
                };
                match self.world(fx, base)? {
                    World::Relation(mut chain) => {
                        chain.push(Hop::If(self.class_filter(class)));
                        Ok(World::Relation(chain))
                    }
                    _ => Err(self.error(
                        *span,
                        "`[Class]` narrows a relation; a query names its class inside the selector",
                        "here",
                    )),
                }
            }
            other => Err(self.error(other.span(), "not an entity", "here")),
        }
    }

    /// A value as a score, materializing constants and conditions.
    pub(super) fn score(&mut self, fx: &mut FnLower, expr: &Expr) -> Lowered<Score> {
        let value = self.value(fx, expr)?;
        self.value_score(fx, value, expr.span())
    }

    /// A lowered `int` or `bool` value in a score: a register, or a
    /// temporary that holds it.
    pub(super) fn value_score(
        &mut self,
        fx: &mut FnLower,
        value: Value,
        span: Span,
    ) -> Lowered<Score> {
        match value {
            Value::Score(score) => Ok(score),
            Value::Const(value) => {
                let temp = fx.temp();
                fx.emit(set(&temp, value));
                Ok(temp)
            }
            Value::Test(test) => {
                let temp = fx.temp();
                self.store_test(fx, &temp, &test);
                Ok(temp)
            }
            Value::Nbt(place, Ty::Int | Ty::Bool) => Ok(self.nbt_into_score(fx, &place)),
            Value::Nbt(..) | Value::Float(_) | Value::Str(_) => {
                Err(self.error(span, "not an `int` or `bool` value", "here"))
            }
        }
    }

    /// Whether the checker typed an expression `float`.
    pub(super) fn is_float(&self, expr: &Expr) -> bool {
        matches!(self.checked.types.get(&expr.span()), Some(Ty::Float))
    }

    /// A value as a register or a constant: an `int` in NBT is read into a
    /// register first; a `float` or a string has no register.
    pub(super) fn int_value(
        &mut self,
        fx: &mut FnLower,
        value: Value,
        span: Span,
    ) -> Lowered<Value> {
        match value {
            Value::Nbt(place, Ty::Int | Ty::Bool) => {
                Ok(Value::Score(self.nbt_into_score(fx, &place)))
            }
            Value::Nbt(..) | Value::Float(_) | Value::Str(_) => {
                Err(self.error(span, "not an `int` or `bool` value", "here"))
            }
            other => Ok(other),
        }
    }

    /// `execute store success score <target> if ... if ...`
    pub(super) fn store_test(&self, fx: &mut FnLower, target: &Score, test: &Test) {
        if test.conds.is_empty() {
            fx.emit(set(target, 1));
            return;
        }
        let mut modifiers = vec![Modifier::store_success(target)];
        modifiers.extend(test.modifiers());
        fx.emit(Command::modifiers_only(modifiers));
    }

    /// Lower an expression straight into `target`: a constant as one `set`,
    /// pure arithmetic as one `compute` when its scoreboard lowering would
    /// take two or more commands (the weights of `bench/results.md`), the
    /// rest through scoreboard commands.
    pub(super) fn lower_into(
        &mut self,
        fx: &mut FnLower,
        target: &Score,
        expr: &Expr,
    ) -> Lowered<()> {
        if let Some(value) = self.const_int(fx, expr) {
            fx.emit(set(target, value));
            return Ok(());
        }
        if self.profile == Profile::Debug && self.is_arithmetic(expr) {
            // Every arithmetic operation runs inside one `compute` whose
            // failure is observed (design 3.4): a scoreboard operation
            // would wrap or leave the target unchanged without a trace.
            let provider = self.debug_provider(fx, expr)?;
            return self.checked_compute(fx, target, &provider, expr);
        }
        if let Some(provider) = self.provider(fx, expr) {
            let temps = fx.temps;
            let (result, trial) = fx.capture(|fx| self.lower_into_scores(fx, target, expr));
            result?;
            if trial.len() >= 2 {
                fx.temps = temps;
                fx.emit(Self::compute_into(target, &provider));
            } else {
                for command in trial {
                    fx.emit(command);
                }
            }
            return Ok(());
        }
        self.lower_into_scores(fx, target, expr)
    }

    /// `@s[type=<vanilla>,tag=<ns>.<Class>]`: the executor when it is a
    /// `<Class>`; `@s[type=player]` for `Player`, `@s` for `Entity`.
    pub(super) fn class_filter(&self, class: ClassId) -> String {
        let parts = self.class_parts(class, true);
        if parts.is_empty() {
            "@s".to_owned()
        } else {
            format!("@s[{}]", parts.join(","))
        }
    }

    /// The scoreboard lowering of an expression into `target`.
    fn lower_into_scores(&mut self, fx: &mut FnLower, target: &Score, expr: &Expr) -> Lowered<()> {
        match expr {
            Expr::Binary {
                op:
                    op @ (BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Rem),
                lhs,
                rhs,
                ..
            } => {
                let lhs_place = self.try_place_score(fx, lhs);
                if lhs_place.as_ref() == Some(target) {
                    let right = self.value(fx, rhs)?;
                    return self.apply(fx, target, *op, right);
                }
                if !self.reads(fx, rhs, target) {
                    self.lower_into(fx, target, lhs)?;
                    let right = self.value(fx, rhs)?;
                    return self.apply(fx, target, *op, right);
                }
                let value = self.value(fx, expr)?;
                self.assign_value(fx, target, value)
            }
            Expr::Call { args, span, .. }
                if matches!(self.builtin_at(*span), Some("max" | "min")) && args.len() == 2 =>
            {
                let is_max = self.builtin_at(*span) == Some("max");
                if self.reads(fx, &args[1], target) {
                    let value = self.value(fx, expr)?;
                    return self.assign_value(fx, target, value);
                }
                self.lower_into(fx, target, &args[0])?;
                let bound = self.value(fx, &args[1])?;
                let bound = self.int_value(fx, bound, args[1].span())?;
                match bound {
                    // `max(x, -2147483648)` and `min(x, 2147483647)` are `x`;
                    // their strict ranges would lie beyond the 32 bits.
                    Value::Const(i32::MIN) if is_max => {}
                    Value::Const(i32::MAX) if !is_max => {}
                    Value::Const(bound) => {
                        let cmp = if is_max { Cmp::Lt } else { Cmp::Gt };
                        let range = seam_mc::range::int(cmp, bound);
                        let mut command = set(target, bound);
                        command.modifiers.push(Modifier::If(matches(target, range)));
                        fx.emit(command);
                    }
                    Value::Score(score) => {
                        fx.emit(operation(target, if is_max { ">" } else { "<" }, &score))
                    }
                    Value::Test(_) | Value::Nbt(..) | Value::Float(_) | Value::Str(_) => {
                        return Err(self.error(
                            args[1].span(),
                            "`min` and `max` need numbers",
                            "here",
                        ));
                    }
                }
                Ok(())
            }
            Expr::Call { args, span, .. }
                if self.builtin_at(*span) == Some("abs") && args.len() == 1 =>
            {
                self.lower_into(fx, target, &args[0])?;
                let minus_one = self.const_register(-1);
                let mut command = operation(target, "*=", &minus_one);
                command
                    .modifiers
                    .push(Modifier::If(matches(target, "..-1")));
                fx.emit(command);
                Ok(())
            }
            Expr::Call { callee, args, span } if self.builtin_at(*span).is_none() => self
                .call(fx, callee, args, *span, CallMode::Plain, Some(target))
                .map(|_| ()),
            Expr::CommandResult {
                success,
                command,
                span,
            } => self.command_result_into(fx, target, *success, command, *span),
            _ => {
                let value = self.value(fx, expr)?;
                self.assign_value(fx, target, value)
            }
        }
    }

    /// `execute store result|success score <target> run <command>`. A
    /// `function` that ends without `return` has no result and leaves the
    /// store untouched (design 2.2), so a command that calls one sets the
    /// target to 0 first: `result of` then reads 0, not a stale value.
    pub(super) fn command_result_into(
        &mut self,
        fx: &mut FnLower,
        target: &Score,
        success: bool,
        command: &CommandText,
        span: Span,
    ) -> Lowered<()> {
        let (text, after) = self.splice(fx, command, span)?;
        // A function that does not `return` leaves the store untouched, so
        // its result is zeroed first; in a register of this function, as for
        // an `extern fn` call, so that the function reads a field or a
        // global as it was before the assignment (spec 3.11).
        let calls = !success && text.split_whitespace().any(|word| word == "function");
        let register = if calls && !self.own_register(fx, target) {
            fx.temp()
        } else {
            target.clone()
        };
        if calls {
            fx.emit(set(&register, 0));
        }
        let modifier = if success {
            Modifier::store_success(&register)
        } else {
            Modifier::store_result(&register)
        };
        let line = self.vanilla_line(text);
        // A chain is wrapped, not extended: the `store` goes before the
        // whole `execute`, as the line was written.
        let line = if line.modifiers.is_empty() {
            line
        } else {
            Command::new(Body::Execute(Box::new(line)))
        };
        fx.emit(line.with(modifier));
        if register != *target {
            fx.emit(operation(target, "=", &register));
        }
        for command in after {
            fx.emit(command);
        }
        Ok(())
    }

    /// `target = value`
    pub(super) fn assign_value(
        &mut self,
        fx: &mut FnLower,
        target: &Score,
        value: Value,
    ) -> Lowered<()> {
        match value {
            Value::Const(value) => fx.emit(set(target, value)),
            Value::Score(score) => {
                if score != *target {
                    fx.emit(operation(target, "=", &score));
                }
            }
            Value::Test(test) => self.store_test(fx, target, &test),
            Value::Nbt(place, Ty::Int | Ty::Bool) => fx.emit(Command::raw(format!(
                "execute store result score {} run data get {}",
                target.render(),
                place.render()
            ))),
            Value::Nbt(..) | Value::Float(_) | Value::Str(_) => return Err(Failed),
        }
        Ok(())
    }

    /// `target op= value`
    pub(super) fn apply(
        &mut self,
        fx: &mut FnLower,
        target: &Score,
        op: BinaryOp,
        value: Value,
    ) -> Lowered<()> {
        let symbol = match op {
            BinaryOp::Add => "+=",
            BinaryOp::Sub => "-=",
            BinaryOp::Mul => "*=",
            BinaryOp::Div => "/=",
            BinaryOp::Rem => "%=",
            _ => return Err(Failed),
        };
        let value = match value {
            Value::Nbt(place, Ty::Int | Ty::Bool) => Value::Score(self.nbt_into_score(fx, &place)),
            Value::Nbt(..) | Value::Float(_) | Value::Str(_) => return Err(Failed),
            other => other,
        };
        match value {
            Value::Const(value) => match op {
                BinaryOp::Add => fx.emit(add(target, value)),
                BinaryOp::Sub => fx.emit(add(target, value.checked_neg().unwrap_or(i32::MAX))),
                _ => {
                    let register = self.const_register(value);
                    fx.emit(operation(target, symbol, &register));
                }
            },
            Value::Score(score) => fx.emit(operation(target, symbol, &score)),
            Value::Test(test) => {
                let temp = fx.temp();
                self.store_test(fx, &temp, &test);
                fx.emit(operation(target, symbol, &temp));
            }
            Value::Nbt(..) | Value::Float(_) | Value::Str(_) => unreachable!("normalized above"),
        }
        Ok(())
    }

    /// The score an expression is a place for, without emitting anything.
    fn try_place_score(&mut self, fx: &mut FnLower, expr: &Expr) -> Option<Score> {
        match expr {
            Expr::Name(ident) => match fx.lookup(&ident.name).cloned() {
                Some(Var::Score(score)) => Some(score),
                Some(_) => None,
                None => {
                    if let Some(field) = self.this_field(fx, &ident.name) {
                        return (field.kind != FieldKind::Tag)
                            .then(|| Score::new("@s", field.physical.clone()));
                    }
                    self.checked
                        .symbols
                        .global_named(&ident.name)
                        .map(|g| self.global_score(fx, &g.name))
                }
            },
            Expr::Field { base, name } => {
                let world = self.world(fx, base).ok()?;
                let selector = world.selector()?;
                let field = self.field_of(base, name).ok()??;
                (field.kind != FieldKind::Tag).then(|| Score::new(selector, field.physical.clone()))
            }
            _ => None,
        }
    }

    /// The place an assignment writes.
    pub(super) fn place(&mut self, fx: &mut FnLower, expr: &Expr) -> Lowered<Place> {
        match expr {
            Expr::Name(ident) => {
                if let Some(var) = fx.lookup(&ident.name).cloned() {
                    return match var {
                        Var::Score(score) => Ok(Place::Score(score)),
                        Var::Nbt(place, ty) => Ok(Place::Nbt(place, ty)),
                        _ => Err(self.error(ident.span, "not assignable", "here")),
                    };
                }
                if let Some(field) = self.this_field(fx, &ident.name) {
                    return Ok(match field.kind {
                        FieldKind::Tag => Place::Tag {
                            selector: "@s".to_owned(),
                            tag: field.physical.clone(),
                        },
                        FieldKind::Nbt => {
                            let storage = self.record_of(fx, &World::Executor, ident.span)?;
                            // A write may start the record again (D49).
                            if let Some(line) = self.sweep_index(fx.this, &storage) {
                                fx.emit(line);
                            }
                            Place::Nbt(
                                Nbt {
                                    storage,
                                    path: ident.name.clone(),
                                },
                                field.ty,
                            )
                        }
                        _ => Place::Score(Score::new("@s", field.physical.clone())),
                    });
                }
                if let Some((place, ty)) = self.nbt_of_name(fx, &ident.name) {
                    return Ok(Place::Nbt(place, ty));
                }
                if self.checked.symbols.global_named(&ident.name).is_some() {
                    return Ok(Place::Score(self.global_score(fx, &ident.name)));
                }
                Err(self.error(ident.span, format!("unknown name `{}`", ident.name), "here"))
            }
            Expr::Field { base, name } => {
                let Some(field) = self.field_of(base, name)? else {
                    return Err(self.error(name.span, "a relation cannot be assigned", "here"));
                };
                if field.kind == FieldKind::Nbt {
                    let world = self.world(fx, base)?;
                    let storage = self.record_of(fx, &world, base.span())?;
                    let class = match self.checked.types.get(&base.span()) {
                        Some(Ty::Entity(class, _)) => Some(*class),
                        _ => None,
                    };
                    if let Some(line) = self.sweep_index(class, &storage) {
                        fx.emit(line);
                    }
                    return Ok(Place::Nbt(
                        Nbt {
                            storage,
                            path: name.name.clone(),
                        },
                        field.ty,
                    ));
                }
                if let World::Capture { modifiers, .. } = self.world(fx, base)? {
                    return Ok(Place::Captured {
                        modifiers,
                        field: field.physical.clone(),
                        tag: field.kind == FieldKind::Tag,
                    });
                }
                let selector = self.entity_selector(fx, base)?;
                Ok(match field.kind {
                    FieldKind::Tag => Place::Tag {
                        selector,
                        tag: field.physical.clone(),
                    },
                    _ => Place::Score(Score::new(selector, field.physical.clone())),
                })
            }
            other => Err(self.error(other.span(), "not assignable", "here")),
        }
    }

    /// A boolean expression as conditions.
    pub(super) fn test(&mut self, fx: &mut FnLower, expr: &Expr) -> Lowered<Test> {
        if let Some(value) = self.const_int(fx, expr) {
            return Ok(if value != 0 {
                Test::default()
            } else {
                never(fx)
            });
        }
        match expr {
            Expr::Binary {
                op: BinaryOp::And,
                lhs,
                rhs,
                ..
            } => {
                let mut left = self.test(fx, lhs)?;
                let right = self.test(fx, rhs)?;
                left.conds.extend(right.conds);
                Ok(left)
            }
            Expr::Binary {
                op: BinaryOp::Or,
                lhs,
                rhs,
                ..
            } => {
                let temp = fx.temp();
                fx.emit(set(&temp, 0));
                for side in [&**lhs, &**rhs] {
                    let test = self.test(fx, side)?;
                    let mut command = set(&temp, 1);
                    command.modifiers = test.modifiers();
                    fx.emit(command);
                }
                Ok(Test::single(matches(&temp, "1")))
            }
            Expr::Binary {
                op:
                    op @ (BinaryOp::Eq
                    | BinaryOp::Ne
                    | BinaryOp::Lt
                    | BinaryOp::Le
                    | BinaryOp::Gt
                    | BinaryOp::Ge),
                lhs,
                rhs,
                ..
            } => {
                if self.is_float(lhs) {
                    return self.float_comparison(fx, *op, lhs, rhs);
                }
                if matches!(self.checked.types.get(&lhs.span()), Some(Ty::Str)) {
                    return self.string_comparison(fx, *op, lhs, rhs);
                }
                if self.profile == Profile::Debug
                    && (self.is_arithmetic(lhs) || self.is_arithmetic(rhs))
                {
                    // A failing leaf inside a predicate would make it false
                    // without a trace: evaluate both sides first, where the
                    // `compute` is watched, then compare the scores.
                    let left = self.value(fx, lhs)?;
                    let right = self.value(fx, rhs)?;
                    return self.comparison(fx, *op, left, right);
                }
                // Arithmetic on either side: one inline predicate instead of
                // temporaries (bench/results.md).
                if let (Some(left), Some(right)) = (self.provider(fx, lhs), self.provider(fx, rhs))
                    && left.ops() + right.ops() >= 1
                    && let Some(predicate) = Self::predicate(*op, &left, &right)
                {
                    let cond = Cond::Predicate(predicate);
                    return Ok(Test {
                        conds: vec![(cond, *op == BinaryOp::Ne)],
                    });
                }
                let left = self.value(fx, lhs)?;
                let right = self.value(fx, rhs)?;
                self.comparison(fx, *op, left, right)
            }
            Expr::Unary {
                op: UnaryOp::Not,
                expr: inner,
                ..
            } => self.refute(fx, inner),
            Expr::Call { args, span, .. } if self.builtin_at(*span) == Some("exists") => {
                let [query] = args.as_slice() else {
                    return Err(self.error(*span, "`exists` takes one query", "here"));
                };
                match self.world(fx, query)? {
                    // One match decides it (#208).
                    World::Selector(selector) => Ok(Test::single(Cond::Entity(
                        seam_mc::selector::for_existence(&selector),
                    ))),
                    World::Relation(chain) => {
                        // `execute on a on b if entity @s` has no direct test form; store it.
                        let temp = fx.temp();
                        let mut modifiers = vec![Modifier::store_success(&temp)];
                        modifiers.extend(chain.iter().map(Hop::modifier));
                        modifiers.push(Modifier::If(Cond::Entity("@s".to_owned())));
                        fx.emit(Command::modifiers_only(modifiers));
                        Ok(Test::single(matches(&temp, "1")))
                    }
                    World::Executor => Ok(Test::single(Cond::Entity("@s".to_owned()))),
                    World::Capture { modifiers, .. } => {
                        let temp = fx.temp();
                        let mut all = vec![Modifier::store_success(&temp)];
                        all.extend(modifiers);
                        all.push(Modifier::If(Cond::Entity("@s".to_owned())));
                        fx.emit(Command::modifiers_only(all));
                        Ok(Test::single(matches(&temp, "1")))
                    }
                }
            }
            _ => {
                let value = self.value(fx, expr)?;
                match self.int_value(fx, value, expr.span())? {
                    Value::Test(test) => Ok(test),
                    Value::Score(score) => Ok(Test::single(matches(&score, "1"))),
                    Value::Const(value) => Ok(if value != 0 {
                        Test::default()
                    } else {
                        never(fx)
                    }),
                    Value::Nbt(..) | Value::Float(_) | Value::Str(_) => {
                        unreachable!("normalized above")
                    }
                }
            }
        }
    }

    /// Conditions that hold exactly when `expr` is false, for the contract
    /// checks and `await until`: `a || b` refutes as `unless a unless b`, a
    /// comparison flips, anything else is stored and tested for 0.
    pub(super) fn refute(&mut self, fx: &mut FnLower, expr: &Expr) -> Lowered<Test> {
        match expr {
            Expr::Binary {
                op: BinaryOp::Or,
                lhs,
                rhs,
                ..
            } => {
                let mut left = self.refute(fx, lhs)?;
                let right = self.refute(fx, rhs)?;
                left.conds.extend(right.conds);
                Ok(left)
            }
            Expr::Unary {
                op: UnaryOp::Not,
                expr: inner,
                ..
            } => self.test(fx, inner),
            _ => {
                let test = self.test(fx, expr)?;
                match test.clone().negated() {
                    Some(negated) => Ok(negated),
                    None => {
                        let temp = fx.temp();
                        self.store_test(fx, &temp, &test);
                        Ok(Test {
                            conds: vec![(matches(&temp, "1"), true)],
                        })
                    }
                }
            }
        }
    }

    fn comparison(
        &mut self,
        fx: &mut FnLower,
        op: BinaryOp,
        left: Value,
        right: Value,
    ) -> Lowered<Test> {
        let left = self.int_value(fx, left, Span::default())?;
        let right = self.int_value(fx, right, Span::default())?;
        let (left, right) = match (left, right) {
            (Value::Test(test), other) => {
                let temp = fx.temp();
                self.store_test(fx, &temp, &test);
                (Value::Score(temp), other)
            }
            (other, Value::Test(test)) => {
                let temp = fx.temp();
                self.store_test(fx, &temp, &test);
                (other, Value::Score(temp))
            }
            pair => pair,
        };
        let flipped = |op: BinaryOp| match op {
            BinaryOp::Lt => BinaryOp::Gt,
            BinaryOp::Le => BinaryOp::Ge,
            BinaryOp::Gt => BinaryOp::Lt,
            BinaryOp::Ge => BinaryOp::Le,
            other => other,
        };
        match (left, right) {
            (Value::Score(score), Value::Const(value)) => Ok(range_test(fx, &score, op, value)),
            (Value::Const(value), Value::Score(score)) => {
                Ok(range_test(fx, &score, flipped(op), value))
            }
            (Value::Score(a), Value::Score(b)) => Ok(match op {
                BinaryOp::Ne => Test {
                    conds: vec![(compare(&a, CmpOp::Eq, &b), true)],
                },
                _ => Test::single(compare(
                    &a,
                    match op {
                        BinaryOp::Eq => CmpOp::Eq,
                        BinaryOp::Lt => CmpOp::Lt,
                        BinaryOp::Le => CmpOp::Le,
                        BinaryOp::Gt => CmpOp::Gt,
                        _ => CmpOp::Ge,
                    },
                    &b,
                )),
            }),
            (Value::Const(a), Value::Const(b)) => {
                let temp = fx.temp();
                fx.emit(set(&temp, a));
                Ok(range_test(fx, &temp, op, b))
            }
            _ => Err(Failed),
        }
    }

    /// A call of a function or method: its arguments into the callee's
    /// registers, the `function` command with its result stored into
    /// `store`, and, for a call that stays inside a cycle of the call graph,
    /// the caller's registers saved around it on the NBT stack (`recursion`).
    pub(super) fn call(
        &mut self,
        fx: &mut FnLower,
        callee: &Expr,
        args: &[Expr],
        span: Span,
        mode: CallMode,
        store: Option<&Score>,
    ) -> Lowered<Option<(Nbt, Ty)>> {
        if let Some(info) = self.checked.extern_at(span) {
            // `function <id>`, stored when its result is used. A function
            // that does not `return` leaves the store untouched, so the
            // store's target is zeroed first. The other pack's function may
            // read any score, so the target is a register of this function
            // (a local or a temporary) and never a field or a global, which
            // gets the value after the call (spec 3.11, D47).
            let mut command = Command::new(Body::Foreign {
                id: info.id.clone(),
                declared: info.cost,
            });
            let Some(target) = store else {
                fx.emit(command);
                return Ok(None);
            };
            let own = self.own_register(fx, target);
            let register = if own { target.clone() } else { fx.temp() };
            fx.emit(set(&register, 0));
            command.modifiers.push(Modifier::store_result(&register));
            fx.emit(command);
            if !own {
                fx.emit(operation(target, "=", &register));
            }
            return Ok(None);
        }
        let symbols = self.checked.symbols.clone();
        let reference = self.fn_at(span)?;
        let world = match callee {
            Expr::Name(_) => World::Executor,
            Expr::Field { base, .. } => self.world(fx, base)?,
            other => return Err(self.error(other.span(), "not callable", "here")),
        };
        let info: FnInfo = symbols.function(reference).clone();
        let id = self.fn_ids[&reference];
        let callee_prefix = self.program.function(id).path.replace('/', ".");
        if mode == CallMode::Cancel {
            // An entity's instance is its tag; a global coroutine is a
            // singleton with a running flag (3.8).
            let mut command = if info.row.this == This::None {
                set(&fx.register(format!("#{callee_prefix}.$running")), 0)
            } else if let Some(end) = self.coroutine_end(reference) {
                // `poll every`: counted out of `$active` with its tag (D49).
                Command::new(Body::Call(end))
            } else {
                Command::raw(format!(
                    "tag @s remove {}",
                    self.scoped(&format!("co.{callee_prefix}"))
                ))
            };
            command.modifiers = world.modifiers();
            fx.emit(command);
            return Ok(None);
        }
        let framed = fx
            .reference
            .is_some_and(|caller| self.same_cycle(caller, reference));
        let storage = self.stack_storage();
        let saved = if framed {
            fx.live_registers(store)
        } else {
            Vec::new()
        };
        let saved_nbt = if framed { fx.live_nbt() } else { Vec::new() };
        if framed {
            fx.emit(Command::raw(format!(
                "data modify storage {storage} frames append value {{}}"
            )));
            for register in &saved {
                fx.emit(Command::raw(format!(
                    "execute store result storage {storage} frames[-1].\"{}\" int 1 run scoreboard players get {}",
                    register.holder,
                    register.render()
                )));
            }
            for place in &saved_nbt {
                fx.emit(Command::raw(format!(
                    "data modify storage {storage} frames[-1].\"{}\" set from {}",
                    place.path,
                    place.render()
                )));
            }
        }
        // Arguments: straight into the callee's registers (or storage places
        // for `float` and string parameters, 3.5), unless an argument itself
        // calls something, which would clobber them, or a function passes its
        // own parameters around, as `f(b, a)` inside `f(a, b)`, where writing
        // one before reading it would lose it: then into temporaries first.
        let reads_written = fx.reference == Some(reference)
            && args.iter().enumerate().any(|(index, arg)| {
                info.params[..index]
                    .iter()
                    .any(|(name, _)| mentions(arg, name))
            });
        let any_call = reads_written || args.iter().any(contains_call);
        let mut pending: Vec<(Score, Score)> = Vec::new();
        let mut pending_nbt: Vec<(Nbt, Nbt)> = Vec::new();
        for ((name, ty), arg) in info.params.iter().zip(args) {
            if matches!(ty, Ty::Float | Ty::Str) {
                let place = Nbt {
                    storage: fx.storage.clone(),
                    path: format!("f.{callee_prefix}.{name}"),
                };
                if any_call {
                    let temp = fx.nbt_temp();
                    self.lower_into_nbt(fx, &temp, ty, arg)?;
                    pending_nbt.push((place, temp));
                } else {
                    self.lower_into_nbt(fx, &place, ty, arg)?;
                }
            } else {
                let register = fx.register(format!("#{callee_prefix}.{name}"));
                if any_call {
                    let temp = fx.temp();
                    self.lower_into(fx, &temp, arg)?;
                    pending.push((register, temp));
                } else {
                    self.lower_into(fx, &register, arg)?;
                }
            }
        }
        for (register, temp) in &pending {
            fx.emit(operation(register, "=", temp));
        }
        for (place, temp) in &pending_nbt {
            fx.emit(Command::raw(format!(
                "data modify {} set from {}",
                place.render(),
                temp.render()
            )));
        }
        let _ = span;
        let result = info.ret.as_ref().and_then(|ty| {
            matches!(ty, Ty::Float | Ty::Str).then(|| {
                (
                    Nbt {
                        storage: fx.storage.clone(),
                        path: format!("f.{callee_prefix}.$ret"),
                    },
                    ty.clone(),
                )
            })
        });
        let mut command = Command::new(Body::Call(id));
        command.modifiers = world.modifiers();
        if info.is_async && info.row.at == At::This {
            // The coroutine's body starts with the row every resume has (#80).
            command.modifiers.push(Modifier::At("@s".to_owned()));
        }
        // A call whose result is used leaves the guard to the callee, whose
        // `return 0` gives the result a failed guard yields; a test here
        // would leave the target stale.
        if store.is_none()
            && let Some(tests) = self.checked.guard(reference)
        {
            command.modifiers.extend(guard::guard_conds(tests));
        }
        if let Some(target) = store
            && result.is_none()
        {
            command.modifiers.insert(0, Modifier::store_result(target));
        }
        fx.emit(command);
        if framed {
            for register in &saved {
                fx.emit(Command::raw(format!(
                    "execute store result score {} run data get storage {storage} frames[-1].\"{}\"",
                    register.render(),
                    register.holder
                )));
            }
            for place in &saved_nbt {
                fx.emit(Command::raw(format!(
                    "data modify {} set from storage {storage} frames[-1].\"{}\"",
                    place.render(),
                    place.path
                )));
            }
            fx.emit(Command::raw(format!(
                "data remove storage {storage} frames[-1]"
            )));
            if fx.has_block_returns {
                fx.emit(set(&fx.returned_flag(), 0));
            }
        }
        Ok(result)
    }

    /// A call used as a value: its result stored in a temporary.
    fn call_value(
        &mut self,
        fx: &mut FnLower,
        callee: &Expr,
        args: &[Expr],
        span: Span,
    ) -> Lowered<Value> {
        if let Some(name) = self.builtin_at(span) {
            return self.builtin_value(fx, name, args, span);
        }
        let temp = fx.temp();
        match self.call(fx, callee, args, span, CallMode::Plain, Some(&temp))? {
            Some((place, ty)) => Ok(Value::Nbt(place, ty)),
            None => Ok(Value::Score(temp)),
        }
    }

    fn builtin_value(
        &mut self,
        fx: &mut FnLower,
        name: &str,
        args: &[Expr],
        span: Span,
    ) -> Lowered<Value> {
        match name {
            "int" => {
                let [inner] = args else { return Err(Failed) };
                let provider = self.float_provider(fx, inner)?;
                let temp = fx.temp();
                let mut command = Command::raw(format!(
                    "compute default integer {}",
                    Provider::unary("from_float", provider).render()
                ))
                .with(Modifier::store_result(&temp));
                if self.profile == Profile::Debug {
                    // `from_float` fails for a value that is not finite or
                    // outside 32 bits, and the store leaves 0 (2.2); a
                    // debug build reports it (#40, D29).
                    let ok = fx.ok_flag();
                    let report = self.int_of_float_report(fx, inner)?;
                    command.modifiers.insert(0, Modifier::store_success(&ok));
                    fx.emit(command);
                    fx.emit(Command::new(Body::Call(report)).with(Modifier::If(matches(&ok, "0"))));
                } else {
                    fx.emit(command);
                }
                Ok(Value::Score(temp))
            }
            "len" => {
                let [text] = args else { return Err(Failed) };
                match self.value(fx, text)? {
                    Value::Str(text) => Ok(Value::Const(text.chars().count() as i32)),
                    Value::Nbt(place, Ty::Str) => Ok(Value::Score(self.nbt_into_score(fx, &place))),
                    _ => Err(self.error(span, "`len` takes a string", "here")),
                }
            }
            "count" => {
                let [query] = args else { return Err(Failed) };
                let World::Selector(selector) = self.world(fx, query)? else {
                    return Err(self.unsupported(query.span(), "`count` of a relation"));
                };
                let temp = fx.temp();
                let mut command = Command::raw(format!(
                    "execute store result score {} if entity {selector}",
                    temp.render()
                ));
                command.modifiers.clear();
                fx.emit(command);
                Ok(Value::Score(temp))
            }
            "exists" => Ok(Value::Test(self.test(
                fx,
                &Expr::Call {
                    callee: Box::new(Expr::Name(Ident {
                        name: "exists".to_owned(),
                        span,
                    })),
                    args: args.to_vec(),
                    span,
                },
            )?)),
            "max" | "min" | "abs" => {
                let temp = fx.temp();
                self.lower_into(
                    fx,
                    &temp,
                    &Expr::Call {
                        callee: Box::new(Expr::Name(Ident {
                            name: name.to_owned(),
                            span,
                        })),
                        args: args.to_vec(),
                        span,
                    },
                )?;
                Ok(Value::Score(temp))
            }
            "wrapping_add" | "wrapping_sub" | "wrapping_mul" => {
                let [a, b] = args else { return Err(Failed) };
                let temp = fx.temp();
                self.lower_into(fx, &temp, a)?;
                let right = self.value(fx, b)?;
                let op = match name {
                    "wrapping_add" => BinaryOp::Add,
                    "wrapping_sub" => BinaryOp::Sub,
                    _ => BinaryOp::Mul,
                };
                self.apply(fx, &temp, op, right)?;
                Ok(Value::Score(temp))
            }
            "swap" => Err(self.error(span, "`swap` is a statement, not a value", "here")),
            other => Err(self.unsupported(span, &format!("`{other}`"))),
        }
    }
}

/// A test that never holds, and whose negation always does: a temporary
/// set to 0, tested for 1.
fn never(fx: &mut FnLower) -> Test {
    let temp = fx.temp();
    fx.emit(set(&temp, 0));
    Test::single(matches(&temp, "1"))
}

/// `score op value` as `score ... matches`. No score lies beyond the 32 bits,
/// and vanilla refuses to read a range that does, so `hp > 2147483647` and
/// `hp < -2147483648` never hold.
fn range_test(fx: &mut FnLower, score: &Score, op: BinaryOp, value: i32) -> Test {
    let cmp = cmp_of(op).unwrap_or(Cmp::Ge);
    if matches!((cmp, value), (Cmp::Gt, i32::MAX) | (Cmp::Lt, i32::MIN)) {
        return never(fx);
    }
    Test {
        conds: vec![(
            matches(score, seam_mc::range::int(cmp, value)),
            cmp == Cmp::Ne,
        )],
    }
}
