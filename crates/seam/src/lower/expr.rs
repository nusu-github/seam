//! Expressions: values, conditions, destination-driven arithmetic, calls.

use super::nbt::Nbt;
use super::*;
use crate::mir::{CmpOp, Cond};
use crate::syntax::ast::{BinaryOp, UnaryOp};
use crate::types::Ty;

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
    Command::raw(format!(
        "scoreboard players set {} {value}",
        target.render()
    ))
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
    Cond::ScoreMatches {
        holder: score.holder.clone(),
        objective: score.objective.clone(),
        range: range.into(),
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

/// Whether an expression reads the place `score`, conservatively by name.
fn reads(expr: &Expr, score: &Score) -> bool {
    match expr {
        Expr::Name(ident) => {
            score.holder.ends_with(&format!(".{}", ident.name)) || score.objective == ident.name
        }
        Expr::Field { base, name } => score.objective == name.name || reads(base, score),
        Expr::Unary { expr, .. } | Expr::Old(expr, _) | Expr::Dyn(expr, _) => reads(expr, score),
        Expr::Binary { lhs, rhs, .. } => reads(lhs, score) || reads(rhs, score),
        Expr::Call { args, .. } => args.iter().any(|arg| reads(arg, score)),
        Expr::Index { base, index, .. } => reads(base, score) || reads(index, score),
        Expr::CommandResult { .. } | Expr::Selector { .. } => true,
        _ => false,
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
    pub(super) fn this_field(&self, fx: &FnLower, name: &str) -> Option<crate::check::FieldInfo> {
        fx.this
            .and_then(|class| self.checked.symbols.field(class, name).cloned())
    }

    /// Lower an expression to a value.
    pub(super) fn value(&mut self, fx: &mut FnLower, expr: &Expr) -> Lowered<Value> {
        if let Some(value) = self.const_int(Some(fx), expr) {
            return Ok(Value::Const(value));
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
            Expr::Field { base, name } => {
                let Some(field) = self.field_of(fx, base, name)? else {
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
                            modifiers.insert(
                                0,
                                Modifier::StoreSuccessScore {
                                    holder: temp.holder.clone(),
                                    objective: temp.objective.clone(),
                                },
                            );
                            modifiers
                                .push(Modifier::If(Cond::Entity(format!("@s[tag={}]", name.name))));
                            let text = modifiers
                                .iter()
                                .map(render_modifier)
                                .collect::<Vec<_>>()
                                .join(" ");
                            fx.emit(Command::raw(format!("execute {text}")));
                            Value::Test(Test::single(matches(&temp, "1")))
                        }
                        _ => {
                            let mut read =
                                Command::raw(format!("scoreboard players get @s {}", name.name));
                            read.modifiers.push(Modifier::StoreResultScore {
                                holder: temp.holder.clone(),
                                objective: temp.objective.clone(),
                            });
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
                        name.name
                    )))),
                    _ => Value::Score(Score::new(selector, name.name.clone())),
                })
            }
            Expr::Index { span, .. } => Err(self.unsupported(*span, "indexing")),
            Expr::Call { callee, args, span } => {
                if self.is_float(expr) && self.is_builtin(fx, callee) {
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
                    ident.name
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
                _ => Value::Score(Score::new("@s", ident.name.clone())),
            });
        }
        if let Some((place, ty)) = self.nbt_of_name(fx, &ident.name) {
            return Ok(Value::Nbt(place, ty));
        }
        if self.checked.symbols.global_named(&ident.name).is_some() {
            return Ok(Value::Score(fx.register(format!("#{}", ident.name))));
        }
        if let Some(value) = self.const_int(Some(fx), &Expr::Name(ident.clone())) {
            return Ok(Value::Const(value));
        }
        if let Some(value) = self.const_value(Some(fx), &Expr::Name(ident.clone())) {
            return Ok(value);
        }
        Err(self.unsupported(ident.span, "this name"))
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
    fn field_of(
        &mut self,
        fx: &FnLower,
        base: &Expr,
        name: &Ident,
    ) -> Lowered<Option<crate::check::FieldInfo>> {
        let class = match self.checked.types.get(&base.span()) {
            Some(crate::types::Ty::Entity(class, _)) => *class,
            _ => fx.this.unwrap_or(self.checked.symbols.entity()),
        };
        if crate::check::RELATIONS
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
                if !crate::check::RELATIONS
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
        match self.value(fx, expr)? {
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
                Err(self.error(expr.span(), "not an `int` or `bool` value", "here"))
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
        let mut modifiers = vec![Modifier::StoreSuccessScore {
            holder: target.holder.clone(),
            objective: target.objective.clone(),
        }];
        modifiers.extend(test.modifiers());
        // `execute store ... if ...` has no `run` part, so it is rendered as text.
        let text = modifiers
            .iter()
            .map(render_modifier)
            .collect::<Vec<_>>()
            .join(" ");
        fx.emit(Command::raw(format!("execute {text}")));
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
        if let Some(value) = self.const_int(Some(fx), expr) {
            fx.emit(set(target, value));
            return Ok(());
        }
        if self.profile == Profile::Debug && super::provider::is_arithmetic(expr, fx) {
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
        let symbols = &self.checked.symbols;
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
                if !reads(rhs, target) {
                    self.lower_into(fx, target, lhs)?;
                    let right = self.value(fx, rhs)?;
                    return self.apply(fx, target, *op, right);
                }
                let value = self.value(fx, expr)?;
                self.assign_value(fx, target, value)
            }
            Expr::Call {
                callee: callee_expr,
                args,
                ..
            } if matches!(&**callee_expr, Expr::Name(name) if (name.name == "max" || name.name == "min") && fx.lookup(&name.name).is_none())
                && args.len() == 2 =>
            {
                let Expr::Name(name) = &**callee_expr else {
                    unreachable!()
                };
                let is_max = name.name == "max";
                if reads(&args[1], target) {
                    let value = self.value(fx, expr)?;
                    return self.assign_value(fx, target, value);
                }
                self.lower_into(fx, target, &args[0])?;
                let bound = self.value(fx, &args[1])?;
                let bound = self.int_value(fx, bound, args[1].span())?;
                match bound {
                    Value::Const(bound) => {
                        let range = if is_max {
                            format!("..{}", bound - 1)
                        } else {
                            format!("{}..", bound + 1)
                        };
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
            Expr::Call {
                callee: callee_expr,
                args,
                ..
            } if matches!(&**callee_expr, Expr::Name(name) if name.name == "abs" && fx.lookup(&name.name).is_none())
                && args.len() == 1 =>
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
            Expr::Call { callee, args, span } if !self.is_builtin(fx, callee) => self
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
        if !success && text.split_whitespace().any(|word| word == "function") {
            fx.emit(set(target, 0));
        }
        let modifier = if success {
            Modifier::StoreSuccessScore {
                holder: target.holder.clone(),
                objective: target.objective.clone(),
            }
        } else {
            Modifier::StoreResultScore {
                holder: target.holder.clone(),
                objective: target.objective.clone(),
            }
        };
        fx.emit(Command::raw(text).with(modifier));
        for command in after {
            fx.emit(command);
        }
        Ok(())
    }

    pub(super) fn is_builtin(&self, fx: &FnLower, callee: &Expr) -> bool {
        matches!(callee, Expr::Name(name) if fx.lookup(&name.name).is_none() && crate::check::BUILTIN_FUNCTIONS.contains(&name.name.as_str()))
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
                            .then(|| Score::new("@s", ident.name.clone()));
                    }
                    self.checked
                        .symbols
                        .global_named(&ident.name)
                        .map(|g| fx.register(format!("#{}", g.name)))
                }
            },
            Expr::Field { base, name } => {
                let world = self.world(fx, base).ok()?;
                let selector = world.selector()?;
                let field = self.field_of(fx, base, name).ok()??;
                (field.kind != FieldKind::Tag).then(|| Score::new(selector, name.name.clone()))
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
                            tag: ident.name.clone(),
                        },
                        FieldKind::Nbt => {
                            let storage = self.record_of(fx, &World::Executor, ident.span)?;
                            Place::Nbt(
                                Nbt {
                                    storage,
                                    path: ident.name.clone(),
                                },
                                field.ty,
                            )
                        }
                        _ => Place::Score(Score::new("@s", ident.name.clone())),
                    });
                }
                if let Some((place, ty)) = self.nbt_of_name(fx, &ident.name) {
                    return Ok(Place::Nbt(place, ty));
                }
                if self.checked.symbols.global_named(&ident.name).is_some() {
                    return Ok(Place::Score(fx.register(format!("#{}", ident.name))));
                }
                Err(self.error(ident.span, format!("unknown name `{}`", ident.name), "here"))
            }
            Expr::Field { base, name } => {
                let Some(field) = self.field_of(fx, base, name)? else {
                    return Err(self.error(name.span, "a relation cannot be assigned", "here"));
                };
                if field.kind == FieldKind::Nbt {
                    let world = self.world(fx, base)?;
                    let storage = self.record_of(fx, &world, base.span())?;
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
                        field: name.name.clone(),
                        tag: field.kind == FieldKind::Tag,
                    });
                }
                let selector = self.entity_selector(fx, base)?;
                Ok(match field.kind {
                    FieldKind::Tag => Place::Tag {
                        selector,
                        tag: name.name.clone(),
                    },
                    _ => Place::Score(Score::new(selector, name.name.clone())),
                })
            }
            other => Err(self.error(other.span(), "not assignable", "here")),
        }
    }

    /// A boolean expression as conditions.
    pub(super) fn test(&mut self, fx: &mut FnLower, expr: &Expr) -> Lowered<Test> {
        if let Some(value) = self.const_int(Some(fx), expr) {
            return Ok(if value != 0 {
                Test::default()
            } else {
                let temp = fx.temp();
                fx.emit(set(&temp, 0));
                Test::single(matches(&temp, "1"))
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
                    && (super::provider::is_arithmetic(lhs, fx)
                        || super::provider::is_arithmetic(rhs, fx))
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
                    && left.ops + right.ops >= 1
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
            Expr::Call { callee, args, span } if matches!(&**callee, Expr::Name(name) if name.name == "exists" && fx.lookup(&name.name).is_none()) =>
            {
                let [query] = args.as_slice() else {
                    return Err(self.error(*span, "`exists` takes one query", "here"));
                };
                match self.world(fx, query)? {
                    World::Selector(selector) => Ok(Test::single(Cond::Entity(selector))),
                    World::Relation(chain) => {
                        // `execute on a on b if entity @s` has no direct test form; store it.
                        let temp = fx.temp();
                        let mut modifiers = vec![Modifier::StoreSuccessScore {
                            holder: temp.holder.clone(),
                            objective: temp.objective.clone(),
                        }];
                        modifiers.extend(chain.iter().map(Hop::modifier));
                        modifiers.push(Modifier::If(Cond::Entity("@s".to_owned())));
                        let text = modifiers
                            .iter()
                            .map(render_modifier)
                            .collect::<Vec<_>>()
                            .join(" ");
                        fx.emit(Command::raw(format!("execute {text}")));
                        Ok(Test::single(matches(&temp, "1")))
                    }
                    World::Executor => Ok(Test::single(Cond::Entity("@s".to_owned()))),
                    World::Capture { modifiers, .. } => {
                        let temp = fx.temp();
                        let mut all = vec![Modifier::StoreSuccessScore {
                            holder: temp.holder.clone(),
                            objective: temp.objective.clone(),
                        }];
                        all.extend(modifiers);
                        all.push(Modifier::If(Cond::Entity("@s".to_owned())));
                        let text = all
                            .iter()
                            .map(render_modifier)
                            .collect::<Vec<_>>()
                            .join(" ");
                        fx.emit(Command::raw(format!("execute {text}")));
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
                        let temp = fx.temp();
                        fx.emit(set(&temp, 0));
                        Test::single(matches(&temp, "1"))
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
            (Value::Score(score), Value::Const(value)) => Ok(range_test(&score, op, value)),
            (Value::Const(value), Value::Score(score)) => {
                Ok(range_test(&score, flipped(op), value))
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
                Ok(range_test(&temp, op, b))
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
        let symbols = self.checked.symbols.clone();
        let (reference, world) = match callee {
            Expr::Name(ident) => {
                let method = fx.this.and_then(|class| symbols.method(class, &ident.name));
                let reference =
                    method.or_else(|| symbols.free_fn_named(&ident.name).map(FnRef::Free));
                let Some(reference) = reference else {
                    return Err(self.error(
                        ident.span,
                        format!("unknown function `{}`", ident.name),
                        "here",
                    ));
                };
                (reference, World::Executor)
            }
            Expr::Field { base, name } => {
                let class = match self.checked.types.get(&base.span()) {
                    Some(crate::types::Ty::Entity(class, _)) => *class,
                    _ => return Err(self.error(name.span, "method call on a non-entity", "here")),
                };
                let Some(reference) = symbols.method(class, &name.name) else {
                    return Err(self.error(
                        name.span,
                        format!("unknown method `{}`", name.name),
                        "here",
                    ));
                };
                (reference, self.world(fx, base)?)
            }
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
        let storage = format!("{}:seam/stack", self.program.namespace);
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
        if let Some(target) = store
            && result.is_none()
        {
            command.modifiers.insert(
                0,
                Modifier::StoreResultScore {
                    holder: target.holder.clone(),
                    objective: target.objective.clone(),
                },
            );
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
        if let Expr::Name(name) = callee
            && fx.lookup(&name.name).is_none()
            && crate::check::BUILTIN_FUNCTIONS.contains(&name.name.as_str())
        {
            return self.builtin_value(fx, &name.name, args, span);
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
                fx.emit(
                    Command::raw(format!(
                        "compute default integer {{type:\"minecraft:from_float\",input:{provider}}}"
                    ))
                    .with(Modifier::StoreResultScore {
                        holder: temp.holder.clone(),
                        objective: temp.objective.clone(),
                    }),
                );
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

fn range_test(score: &Score, op: BinaryOp, value: i32) -> Test {
    let value = value as i64;
    match op {
        BinaryOp::Eq => Test::single(matches(score, value.to_string())),
        BinaryOp::Ne => Test {
            conds: vec![(matches(score, value.to_string()), true)],
        },
        BinaryOp::Lt => Test::single(matches(score, format!("..{}", value - 1))),
        BinaryOp::Le => Test::single(matches(score, format!("..{value}"))),
        BinaryOp::Gt => Test::single(matches(score, format!("{}..", value + 1))),
        _ => Test::single(matches(score, format!("{value}.."))),
    }
}

pub(super) fn render_modifier(modifier: &Modifier) -> String {
    match modifier {
        Modifier::As(selector) => format!("as {selector}"),
        Modifier::At(selector) => format!("at {selector}"),
        Modifier::On(relation) => format!("on {relation}"),
        Modifier::Positioned(position) => format!("positioned {position}"),
        Modifier::In(dimension) => format!("in {dimension}"),
        Modifier::Anchored(anchor) => format!("anchored {anchor}"),
        Modifier::Summon(entity) => format!("summon {entity}"),
        Modifier::If(cond) => format!("if {}", render_cond(cond)),
        Modifier::Unless(cond) => format!("unless {}", render_cond(cond)),
        Modifier::StoreResultScore { holder, objective } => {
            format!("store result score {holder} {objective}")
        }
        Modifier::StoreSuccessScore { holder, objective } => {
            format!("store success score {holder} {objective}")
        }
    }
}

fn render_cond(cond: &Cond) -> String {
    match cond {
        Cond::ScoreMatches {
            holder,
            objective,
            range,
        } => format!("score {holder} {objective} matches {range}"),
        Cond::ScoreCmp {
            holder,
            objective,
            op,
            other_holder,
            other_objective,
        } => {
            format!(
                "score {holder} {objective} {} {other_holder} {other_objective}",
                op.as_str()
            )
        }
        Cond::Entity(selector) => format!("entity {selector}"),
        Cond::Predicate(id) => format!("predicate {id}"),
        Cond::Function(id) => format!("function {id}"),
        Cond::Raw(text) => text.clone(),
    }
}
