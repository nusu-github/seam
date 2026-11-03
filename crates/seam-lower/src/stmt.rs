//! Statements: assignments, forks, loops, context blocks and constructors.
//! Coroutines are in `coroutine`.

use std::collections::HashSet;

use super::contract::set_cond;
use super::expr::{CallMode, Place, Value, World, add, below, operation, set};
use super::*;
use super::{MacroArg, Marks};
use seam_base::types::Ty;
use seam_mc::execute::{Fork, Subcommand};
use seam_mc::parse::Part;
use seam_mir::mir::Cond;
use seam_syntax::ast::AssignOp;
use seam_syntax::names::names_in_block;

/// Whether a vanilla line could write the score `name`: it names it as a
/// word of its own (`scoreboard players set @s phase 5`,
/// `execute store result score @s phase run ...`), or its `in "..."`
/// objective, or calls a `function`, whose lines are not seen here.
fn command_may_write(text: &str, name: &str, objective: Option<&str>) -> bool {
    seam_mc::command::words(text)
        .iter()
        .any(|word| word.text == name || Some(word.text) == objective || word.text == "function")
}

/// The variable or field a place expression names: `x`, `hp`, `this.hp`
/// and `b.hp` all name their last identifier.
fn place_name(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Name(ident) => Some(&ident.name),
        Expr::Field { name, .. } => Some(&name.name),
        _ => None,
    }
}

/// `score matches low..high`, or `matches low` for one value.
fn matches_range(score: &Score, low: i32, high: i32) -> Cond {
    let range = if low == high {
        low.to_string()
    } else {
        format!("{low}..{high}")
    };
    Cond::score_matches(score, range)
}

/// Inclusive intervals sorted and joined where they touch or overlap.
fn merged(mut intervals: Vec<(i32, i32)>) -> Vec<(i32, i32)> {
    intervals.sort_unstable();
    let mut out: Vec<(i32, i32)> = Vec::new();
    for (low, high) in intervals {
        match out.last_mut() {
            Some((_, last)) if i64::from(low) <= i64::from(*last) + 1 => {
                *last = (*last).max(high);
            }
            _ => out.push((low, high)),
        }
    }
    out
}

/// A line the compiler does not take apart, emitted as written: an
/// unchecked line (syntax 6.2), or a macro line the tree rejects. Marked
/// opaque when the compiler cannot count what it runs: a `function` call
/// whose lines it does not see, or an `execute` that forks (design 3.11,
/// #47). The cost model then prints `+ ?`.
pub(super) fn unchecked_line(text: String) -> Command {
    let opaque = seam_mc::command::opaque(&text).is_some();
    let mut command = Command::raw(text);
    command.opaque = opaque;
    command
}

impl Lowerer<'_> {
    /// A vanilla command line, emitted as written after its splices and
    /// taken apart for the cost model (design 3.11): the subcommands of an
    /// `execute` become modifiers, so that its forks are counted, and a
    /// `function` of this program becomes a call, so that the callee is
    /// followed. A `function` of another pack stays opaque. A line the tree
    /// rejects (a macro line whose `$(...)` stands where a number goes) is
    /// kept whole, as an unchecked line is.
    pub(super) fn vanilla_line(&self, text: String) -> Command {
        match seam_mc::parse::parse(&text, &[]) {
            Ok(parsed) => self.structured(&text, &parsed.parts),
            Err(_) => unchecked_line(text),
        }
    }

    /// The command of `parts`, a whole line or what follows a `run`.
    fn structured(&self, line: &str, parts: &[Part]) -> Command {
        let text = &line[parts[0].range().start..parts[parts.len() - 1].range().end];
        let Some(chain) = seam_mc::execute::chain(parts) else {
            return self.plain(line, parts, text);
        };
        if chain.subcommands.is_empty() {
            // `execute run <command>`: nothing to count apart.
            return Command::raw(text);
        }
        let modifiers = chain
            .subcommands
            .iter()
            .map(|sub| self.modifier(line, sub))
            .collect();
        let mut command = Command::modifiers_only(modifiers);
        if let Some(rest) = chain.run {
            let inner = self.structured(line, rest);
            if inner.modifiers.is_empty() {
                command.body = inner.body;
                command.opaque = inner.opaque;
            } else {
                command.body = Body::Execute(Box::new(inner));
            }
        }
        command
    }

    /// One subcommand of a vanilla `execute` as a modifier.
    fn modifier(&self, line: &str, sub: &Subcommand) -> Modifier {
        let rest = sub.rest(line).to_owned();
        match (sub.keyword(), sub.second()) {
            ("as", _) => Modifier::As(rest),
            ("at", _) => Modifier::At(rest),
            ("on", _) => Modifier::On(rest),
            ("in", _) => Modifier::In(rest),
            ("anchored", _) => Modifier::Anchored(rest),
            ("summon", _) => Modifier::Summon(rest),
            ("positioned", None) => Modifier::Positioned(rest),
            ("if", _) => Modifier::If(self.cond(line, sub)),
            ("unless", _) => Modifier::Unless(self.cond(line, sub)),
            ("store", Some(kind)) if sub.parts.get(2).and_then(Part::literal) == Some("score") => {
                let mut args = sub.args();
                let holder = args.next().map(|a| line[a.range.clone()].to_owned());
                let objective = args.next().map(|a| line[a.range.clone()].to_owned());
                match (kind, holder, objective) {
                    ("result", Some(holder), Some(objective)) => {
                        Modifier::StoreResultScore { holder, objective }
                    }
                    ("success", Some(holder), Some(objective)) => {
                        Modifier::StoreSuccessScore { holder, objective }
                    }
                    _ => self.vanilla_modifier(line, sub),
                }
            }
            _ => self.vanilla_modifier(line, sub),
        }
    }

    fn vanilla_modifier(&self, line: &str, sub: &Subcommand) -> Modifier {
        let fork = sub.fork().map(|fork| match fork {
            Fork::Selector(arg) => line[arg.range.clone()].to_owned(),
            Fork::Passengers => "on passengers".to_owned(),
        });
        Modifier::Vanilla {
            text: sub.text(line).to_owned(),
            fork,
        }
    }

    /// The condition of an `if` or `unless`: a `function` of this program
    /// is followed, everything else is kept as written.
    fn cond(&self, line: &str, sub: &Subcommand) -> Cond {
        if sub.second() == Some("function")
            && let Some(arg) = sub.args().next()
            && sub.parts.len() == 3
            && let Some(id) = self.vanilla_callee(&line[arg.range.clone()])
        {
            return Cond::Call(id);
        }
        Cond::Raw(sub.rest(line).to_owned())
    }

    /// A command that is not an `execute`: a `function` of this program is
    /// a call, a `function` of another pack an opaque line, `return run` is
    /// followed into its command, anything else is kept as written.
    fn plain(&self, line: &str, parts: &[Part], text: &str) -> Command {
        match (parts[0].literal(), parts.get(1)) {
            (Some("function"), Some(Part::Arg(arg))) => {
                let Some(id) = self.vanilla_callee(&line[arg.range.clone()]) else {
                    let mut command = Command::raw(text);
                    command.opaque = true;
                    return command;
                };
                let after = line[arg.range.end..parts[parts.len() - 1].range().end].trim_start();
                Command::new(if after.is_empty() {
                    Body::Call(id)
                } else {
                    Body::CallArgs(id, after.to_owned())
                })
            }
            (Some("return"), Some(part)) if part.literal() == Some("run") && parts.len() > 2 => {
                Command::new(Body::ReturnRun(Box::new(
                    self.structured(line, &parts[2..]),
                )))
            }
            _ => Command::raw(text),
        }
    }

    /// The function of this program that a `function` argument names.
    fn vanilla_callee(&self, id: &str) -> Option<FnId> {
        let path = id
            .strip_prefix(self.program.namespace.as_str())?
            .strip_prefix(':')?;
        let reference = self.checked.symbols.function_at_path(path)?;
        self.fn_ids.get(&reference).copied()
    }

    pub(super) fn block(&mut self, fx: &mut FnLower, block: &Block) -> Lowered<()> {
        fx.push();
        let mut result = Ok(());
        for stmt in &block.stmts {
            let reported = self.errors.len();
            let lowered = self.stmt(fx, stmt);
            if fx.unrolling > 0 {
                // In a copy of a `const for`, the first failure ends the
                // copy (#18): a constant that did not fold is the error,
                // in place of what the statement lowered to, and what
                // follows would only report the same failure again.
                let failed = std::mem::take(&mut *self.fold_errors.borrow_mut());
                if !failed.is_empty() {
                    self.errors.truncate(reported);
                    for (span, message) in failed {
                        self.errors
                            .push(Diagnostic::error(message).with_label(span, "here"));
                    }
                    result = Err(Failed);
                    break;
                }
                if lowered.is_err() {
                    result = Err(Failed);
                    break;
                }
            } else if lowered.is_err() {
                result = Err(Failed);
            }
        }
        fx.pop();
        result
    }

    /// A block lowered into its own command list, in a new scope.
    fn body(&mut self, fx: &mut FnLower, block: &Block) -> Lowered<Vec<Command>> {
        let (result, commands) = fx.capture(|fx| self.block(fx, block));
        result.map(|()| commands)
    }

    /// A statement that touches an `nbt` field of an entity becomes a macro
    /// function (design 3.4): the record's storage names the entity's id
    /// as `$(id0)`, written into the macro's compound right before the
    /// call; the rest lowers as usual.
    pub(super) fn stmt(&mut self, fx: &mut FnLower, stmt: &Stmt) -> Lowered<()> {
        if !self.needs_macro(fx, stmt) {
            return self.stmt_inner(fx, stmt);
        }
        let marks = fx.marks();
        let saved_args = std::mem::take(&mut fx.macro_args);
        let was_in_macro = std::mem::replace(&mut fx.in_macro, true);
        let (result, commands) = fx.capture(|fx| self.stmt_inner(fx, stmt));
        fx.in_macro = was_in_macro;
        let args = std::mem::replace(&mut fx.macro_args, saved_args);
        result?;
        let commands: Vec<Command> = commands
            .into_iter()
            .map(|mut command| {
                command.macro_line = format!("{command:?}").contains("$(");
                command
            })
            .collect();
        let n = fx.macros;
        fx.macros += 1;
        let row = self.row_here(fx);
        let id = self.add_function(format!("{}.m{n}", fx.path), row);
        self.set_commands(id, commands);
        let compound = format!("{}.m{n}", fx.prefix);
        let mut given_id = false;
        for (key, arg) in args {
            let slot = format!("storage {} {compound}.{key}", self.args_storage);
            match arg {
                MacroArg::Id(score) => {
                    if score.holder == "@s" && !given_id {
                        let give = self.id_function();
                        fx.emit(
                            Command::new(Body::Call(give)).with(Modifier::Unless(set_cond(&score))),
                        );
                        given_id = true;
                    }
                    fx.emit(Command::raw(format!(
                        "execute store result {slot} int 1 run scoreboard players get {}",
                        score.render()
                    )));
                }
                MacroArg::Score(score) => fx.emit(Command::raw(format!(
                    "execute store result {slot} int 1 run scoreboard players get {}",
                    score.render()
                ))),
                MacroArg::Nbt(place) => fx.emit(Command::raw(format!(
                    "data modify {slot} set from {}",
                    place.render()
                ))),
                MacroArg::Literal(text) => {
                    fx.emit(Command::raw(format!("data modify {slot} set value {text}")))
                }
            }
        }
        fx.emit(Command::new(Body::CallWith(
            id,
            format!("{} {compound}", self.args_storage),
        )));
        self.propagate(fx, marks);
        Ok(())
    }

    /// Whether the statement's own expressions touch an `nbt` field of an
    /// entity (its bodies decide for themselves).
    fn needs_macro(&self, fx: &FnLower, stmt: &Stmt) -> bool {
        let mut exprs: Vec<&Expr> = Vec::new();
        match stmt {
            Stmt::Local { init, .. } | Stmt::Let { init, .. } => exprs.push(init),
            Stmt::Assign { place, value, .. } => {
                exprs.push(place);
                exprs.push(value);
            }
            Stmt::Expr(expr)
            | Stmt::If { cond: expr, .. }
            | Stmt::While { cond: expr, .. }
            | Stmt::Match {
                scrutinee: expr, ..
            } => exprs.push(expr),
            Stmt::IfLet { value, .. } => exprs.push(value),
            Stmt::ForQuery { query, .. } => exprs.push(query),
            Stmt::ForRange { from, to, .. } => {
                exprs.push(from);
                exprs.push(to);
            }
            Stmt::Return(Some(expr), _) => exprs.push(expr),
            Stmt::Command(command, _) => {
                if command.splices.iter().any(|splice| splice.dynamic) {
                    return true;
                }
                exprs.extend(command.splices.iter().map(|splice| &splice.expr))
            }
            _ => {}
        }
        exprs.iter().any(|expr| self.mentions_entity_nbt(fx, expr))
    }

    fn mentions_entity_nbt(&self, fx: &FnLower, expr: &Expr) -> bool {
        let nbt_field = |class: Option<ClassId>, name: &str| {
            class.is_some_and(|class| {
                self.checked
                    .symbols
                    .field(class, name)
                    .is_some_and(|field| field.kind == FieldKind::Nbt)
            })
        };
        match expr {
            Expr::Name(ident) => {
                fx.lookup(&ident.name).is_none() && nbt_field(fx.this, &ident.name)
            }
            Expr::Field { base, name } => {
                let class = match self.checked.types.get(&base.span()) {
                    Some(Ty::Entity(class, _)) => Some(*class),
                    _ => None,
                };
                nbt_field(class, &name.name) || self.mentions_entity_nbt(fx, base)
            }
            Expr::Unary { expr: inner, .. } | Expr::Old(inner, _) | Expr::Dyn(inner, _) => {
                self.mentions_entity_nbt(fx, inner)
            }
            Expr::Binary { lhs, rhs, .. } => {
                self.mentions_entity_nbt(fx, lhs) || self.mentions_entity_nbt(fx, rhs)
            }
            Expr::Index { base, index, .. } => {
                self.mentions_entity_nbt(fx, base) || self.mentions_entity_nbt(fx, index)
            }
            Expr::Call { callee, args, .. } => {
                self.mentions_entity_nbt(fx, callee)
                    || args.iter().any(|arg| self.mentions_entity_nbt(fx, arg))
            }
            Expr::CommandResult { command, .. } => command
                .splices
                .iter()
                .any(|splice| splice.dynamic || self.mentions_entity_nbt(fx, &splice.expr)),
            Expr::Selector { args, .. } => args.iter().any(|arg| match arg {
                SelectorArg::Compare { value, .. } => self.mentions_entity_nbt(fx, value),
                SelectorArg::Between { low, high, .. } => {
                    self.mentions_entity_nbt(fx, low) || self.mentions_entity_nbt(fx, high)
                }
                _ => false,
            }),
            Expr::Int(..)
            | Expr::Float(..)
            | Expr::Bool(..)
            | Expr::Str(..)
            | Expr::This(_)
            | Expr::Extern { .. } => false,
        }
    }

    fn stmt_inner(&mut self, fx: &mut FnLower, stmt: &Stmt) -> Lowered<()> {
        match stmt {
            Stmt::Local {
                location,
                name,
                ty: _,
                init,
            } => match location {
                Location::Const => {
                    // As the checker folded it, or per copy of a `const
                    // for` (#18).
                    let value = match self.checked.const_at(init.span()) {
                        Some(value) => value.clone(),
                        None if fx.unrolling > 0 => self.const_here(fx, init)?,
                        None => {
                            return Err(self.unsupported(init.span(), "a non-constant `const`"));
                        }
                    };
                    let var = match value {
                        Const::Int(value) => Var::Const(value),
                        Const::Float(value) => Var::ConstFloat(value),
                        Const::Str(text) => Var::ConstStr(text),
                    };
                    fx.declare(&name.name, var);
                    Ok(())
                }
                Location::Score => {
                    let register = fx.local(&name.name);
                    self.note_objective(&register);
                    self.lower_into(fx, &register, init)?;
                    fx.declare(&name.name, Var::Score(register));
                    Ok(())
                }
                Location::Nbt => {
                    let ty = match self.checked.types.get(&init.span()) {
                        Some(ty) => ty.clone(),
                        None => Ty::Int,
                    };
                    let place = fx.nbt_local(&name.name);
                    self.lower_into_nbt(fx, &place, &ty, init)?;
                    fx.declare(&name.name, Var::Nbt(place, ty));
                    Ok(())
                }
            },
            Stmt::Let { name, init } => {
                let var = match init {
                    Expr::This(_) => Var::Alias,
                    Expr::Name(ident) => match fx.lookup(&ident.name).cloned() {
                        Some(var) => var,
                        None => return Err(self.unsupported(ident.span, "this name")),
                    },
                    other => match self.world(fx, other)? {
                        World::Executor => Var::Alias,
                        World::Selector(selector) => Var::Query(selector),
                        World::Relation(chain) => Var::Relation(chain),
                        World::Capture { .. } => {
                            return Err(self.unsupported(other.span(), "this binding"));
                        }
                    },
                };
                fx.declare(&name.name, var);
                Ok(())
            }
            Stmt::Assign { place, op, value } => self.assign(fx, place, *op, value),
            Stmt::Expr(expr) => {
                let Expr::Call { callee, args, span } = expr else {
                    return Err(self.unsupported(expr.span(), "an expression statement"));
                };
                if self.builtin_at(*span) == Some("swap") {
                    let [a, b] = args.as_slice() else {
                        return Err(Failed);
                    };
                    let (Place::Score(a), Place::Score(b)) =
                        (self.place(fx, a)?, self.place(fx, b)?)
                    else {
                        return Err(self.unsupported(*span, "`swap` of tags"));
                    };
                    fx.emit(operation(&a, "><", &b));
                    return Ok(());
                }
                if self.builtin_at(*span).is_some() {
                    self.value(fx, expr)?;
                    return Ok(());
                }
                self.call(fx, callee, args, *span, CallMode::Plain, None)
                    .map(|_| ())
            }
            Stmt::If {
                cond,
                then,
                otherwise,
            } => {
                let test = self.test(fx, cond)?;
                let marks = fx.marks();
                let then_commands = self.body(fx, then)?;
                match otherwise {
                    None => {
                        let row = self.row_here(fx);
                        wrap(self, fx, test.modifiers(), then_commands, row);
                        self.propagate(fx, marks);
                        Ok(())
                    }
                    Some(otherwise) => {
                        let else_commands = self.body(fx, otherwise)?;
                        let flag = fx.temp();
                        self.store_test(fx, &flag, &test);
                        let row = self.row_here(fx);
                        wrap(
                            self,
                            fx,
                            vec![Modifier::If(matches_one(&flag))],
                            then_commands,
                            row.clone(),
                        );
                        wrap(
                            self,
                            fx,
                            vec![Modifier::If(matches_zero(&flag))],
                            else_commands,
                            row,
                        );
                        self.propagate(fx, marks);
                        Ok(())
                    }
                }
            }
            Stmt::Match {
                scrutinee,
                arms,
                span,
            } => self.match_stmt(fx, scrutinee, arms, *span),
            Stmt::ConstFor {
                name,
                from,
                to,
                body,
                span,
            } => self.const_for(fx, name, from, to, body, *span),
            Stmt::ConstIf {
                cond,
                then,
                otherwise,
                span,
            } => {
                let kept = match self.checked.const_branch(*span) {
                    Some(kept) => kept,
                    None => match self.const_here(fx, cond)? {
                        Const::Int(value) => value != 0,
                        _ => return Err(Failed),
                    },
                };
                match (kept, otherwise) {
                    (true, _) => self.block(fx, then),
                    (false, Some(block)) => self.block(fx, block),
                    (false, None) => Ok(()),
                }
            }
            Stmt::IfLet {
                name,
                value,
                at,
                then,
                otherwise,
            } => {
                let world = self.world(fx, value)?;
                let mut modifiers = world.modifiers();
                if *at {
                    modifiers.push(Modifier::At("@s".to_owned()));
                }
                let class = self.class_of(value);
                // The bound body runs for one entity, so a `return` may
                // leave it (D18): the flag is checked after the call.
                let marks = fx.marks();
                let then_commands = self.fork_body(fx, name, class, then)?;
                match otherwise {
                    None => {
                        self.fork(fx, modifiers, then_commands, class, *at, false, None)?;
                        self.propagate(fx, marks);
                        Ok(())
                    }
                    Some(otherwise) => {
                        let flag = fx.temp();
                        fx.emit(set(&flag, 0));
                        let mut then_commands = then_commands;
                        then_commands.insert(0, set(&flag, 1));
                        let row = Row {
                            this: This::Entity(class),
                            at: if *at { At::This } else { At::Some },
                            dim: In::Any,
                        };
                        wrap(self, fx, modifiers, then_commands, row);
                        // The `else` runs as the enclosing executor, so a
                        // `return` in it is allowed and raises the flag.
                        let else_commands = self.body(fx, otherwise)?;
                        let row = self.row_here(fx);
                        wrap(
                            self,
                            fx,
                            vec![Modifier::If(matches_zero(&flag))],
                            else_commands,
                            row,
                        );
                        self.propagate(fx, marks);
                        Ok(())
                    }
                }
            }
            Stmt::ForQuery {
                name,
                query,
                at,
                body,
            } => {
                let world = self.world(fx, query)?;
                let recheck = matches!(world, World::Selector(_));
                let mut modifiers = world.modifiers();
                if *at {
                    modifiers.push(Modifier::At("@s".to_owned()));
                }
                let class = self.class_of(query);
                let marks = fx.marks();
                let start = fx.out.len();
                let commands = self.fork_body(fx, name, class, body)?;
                // The captures the body wrote in front of the fork wait for
                // the recheck, whose clauses may call back into this function.
                let ahead = recheck.then(|| fx.out.split_off(start));
                // A `continue` in the body raises the flag and leaves the
                // body function; each iteration starts with the flag
                // cleared, and the fork clears it when it is done.
                let continues = fx.continues > marks.continues;
                self.fork(fx, modifiers, commands, class, *at, continues, ahead)?;
                if continues {
                    fx.emit(set(&fx.continued_flag(), 0));
                    fx.continues = marks.continues;
                }
                Ok(())
            }
            Stmt::ForRange {
                name,
                from,
                to,
                body,
            } => {
                let counter = fx.local(&name.name);
                self.note_objective(&counter);
                self.lower_into(fx, &counter, from)?;
                let bound = match self.const_int(fx, to) {
                    Some(value) => Value::Const(value),
                    None => Value::Score(self.score(fx, to)?),
                };
                fx.push();
                fx.declare(&name.name, Var::Score(counter.clone()));
                let marks = fx.marks();
                let (result, commands) = fx.capture(|fx| self.block(fx, body));
                fx.pop();
                result?;
                let mut commands = self.loop_body(fx, &marks, commands);
                let condition = match &bound {
                    Value::Const(value) => below(&counter, *value),
                    Value::Score(score) => Cond::ScoreCmp {
                        holder: counter.holder.clone(),
                        objective: counter.objective.clone(),
                        op: seam_mir::mir::CmpOp::Lt,
                        other_holder: score.holder.clone(),
                        other_objective: score.objective.clone(),
                    },
                    Value::Test(_) | Value::Nbt(..) | Value::Float(_) | Value::Str(_) => {
                        return Err(Failed);
                    }
                };
                let row = self.row_here(fx);
                let path = format!("{}.{}", fx.path, fx.subs);
                fx.subs += 1;
                let id = self.add_function(path, row);
                commands.push(add(&counter, 1));
                commands.push(Command::new(Body::Call(id)).with(Modifier::If(condition.clone())));
                self.set_commands(id, commands);
                fx.emit(Command::new(Body::Call(id)).with(Modifier::If(condition)));
                self.propagate(fx, marks);
                Ok(())
            }
            Stmt::While { cond, body } => {
                let row = self.row_here(fx);
                let path = format!("{}.{}", fx.path, fx.subs);
                fx.subs += 1;
                let id = self.add_function(path, row);
                let marks = fx.marks();
                let (result, commands) = fx.capture(|fx| self.block(fx, body));
                result?;
                let mut commands = self.loop_body(fx, &marks, commands);
                // The condition is evaluated in the loop function and at the entry.
                let (test_result, mut tail) = fx.capture(|fx| self.test(fx, cond));
                let tail_test = test_result?;
                commands.append(&mut tail);
                let mut repeat = Command::new(Body::Call(id));
                repeat.modifiers = tail_test.modifiers();
                commands.push(repeat);
                self.set_commands(id, commands);
                let entry_test = self.test(fx, cond)?;
                let mut entry = Command::new(Body::Call(id));
                entry.modifiers = entry_test.modifiers();
                fx.emit(entry);
                self.propagate(fx, marks);
                Ok(())
            }
            Stmt::AtThis(body) => {
                let marks = fx.marks();
                let commands = self.body(fx, body)?;
                let row = Row {
                    at: At::This,
                    ..self.row_here(fx)
                };
                wrap(self, fx, vec![Modifier::At("@s".to_owned())], commands, row);
                self.propagate(fx, marks);
                Ok(())
            }
            Stmt::Positioned(coords, body) => {
                let marks = fx.marks();
                let commands = self.body(fx, body)?;
                let position = coords
                    .iter()
                    .map(render_coord)
                    .collect::<Vec<_>>()
                    .join(" ");
                let row = Row {
                    at: At::Some,
                    ..self.row_here(fx)
                };
                wrap(
                    self,
                    fx,
                    vec![Modifier::Positioned(position)],
                    commands,
                    row,
                );
                self.propagate(fx, marks);
                Ok(())
            }
            Stmt::In(dim, body) => {
                let marks = fx.marks();
                let commands = self.body(fx, body)?;
                let row = Row {
                    dim: In::Dim(dim.render()),
                    ..self.row_here(fx)
                };
                wrap(self, fx, vec![Modifier::In(dim.render())], commands, row);
                self.propagate(fx, marks);
                Ok(())
            }
            Stmt::Anchored(anchor, body) => {
                let marks = fx.marks();
                let commands = self.body(fx, body)?;
                let anchor = match anchor {
                    Anchor::Eyes => "eyes",
                    Anchor::Feet => "feet",
                };
                let row = self.row_here(fx);
                wrap(
                    self,
                    fx,
                    vec![Modifier::Anchored(anchor.to_owned())],
                    commands,
                    row,
                );
                self.propagate(fx, marks);
                Ok(())
            }
            Stmt::Summon { class, body, span } => {
                let Some(id) = self.checked.symbols.class_named(&class.name) else {
                    return Err(Failed);
                };
                let Some(constructor) = self.constructors.get(&id).copied() else {
                    return Err(self.error(*span, "no constructor for this class", "here"));
                };
                let vanilla = self
                    .checked
                    .symbols
                    .vanilla_type(id)
                    .unwrap_or("minecraft:marker")
                    .to_owned();
                let vanilla = vanilla
                    .strip_prefix("minecraft:")
                    .unwrap_or(&vanilla)
                    .to_owned();
                let mut commands = vec![Command::new(Body::Call(constructor))];
                let captured = match body {
                    Some(body) => self.captures_for(fx, &body.stmts),
                    None => Vec::new(),
                };
                let saved_this = fx.this;
                fx.this = Some(id);
                fx.push();
                for (captured_name, var) in captured {
                    fx.declare(&captured_name, var);
                }
                let lowered = match body {
                    Some(body) => self.body(fx, body),
                    None => Ok(Vec::new()),
                };
                fx.pop();
                // A debug build checks the invariants once the entity is
                // built, so that "invariants hold from birth" is watched.
                let checks = if self.profile == Profile::Debug {
                    let (result, checks) = fx.capture(|fx| self.birth_checks(fx, id));
                    result.map(|()| checks)
                } else {
                    Ok(Vec::new())
                };
                fx.this = saved_this;
                let row = Row {
                    this: This::Entity(id),
                    at: At::This,
                    dim: In::Any,
                };
                // The block's writes are not a change. In a function of its
                // own, when there is a shadow, so that leaving the block early
                // does not skip the copy.
                let copies = self.shadow_copies(id, false);
                let lowered = lowered?;
                if copies.is_empty() || lowered.is_empty() {
                    commands.extend(lowered);
                } else {
                    let block = self.sub(fx, row.clone(), lowered);
                    commands.push(Command::new(Body::Call(block)));
                }
                commands.extend(checks?);
                commands.extend(copies);
                wrap(self, fx, vec![Modifier::Summon(vanilla)], commands, row);
                Ok(())
            }
            Stmt::Break(_) => {
                fx.emit(set(&fx.broke_flag(), 1));
                fx.emit(Command::new(Body::Return(1)));
                fx.breaks += 1;
                Ok(())
            }
            Stmt::Continue(_) => {
                fx.emit(set(&fx.continued_flag(), 1));
                fx.emit(Command::new(Body::Return(1)));
                fx.continues += 1;
                Ok(())
            }
            Stmt::Attach { class, body, span } => {
                let Some(id) = self.checked.symbols.class_named(&class.name) else {
                    return Err(Failed);
                };
                let Some(attacher) = self.attachers.get(&id).copied() else {
                    return Err(self.error(*span, "no vanilla type to attach to", "here"));
                };
                let vanilla = self
                    .checked
                    .symbols
                    .vanilla_type(id)
                    .unwrap_or("minecraft:marker")
                    .to_owned();
                let vanilla = vanilla
                    .strip_prefix("minecraft:")
                    .unwrap_or(&vanilla)
                    .to_owned();
                let marks = fx.marks();
                let mut commands = vec![Command::new(Body::Call(attacher))];
                let saved_this = fx.this;
                fx.this = Some(id);
                let lowered = match body {
                    Some(body) => self.body(fx, body),
                    None => Ok(Vec::new()),
                };
                let checks = if self.profile == Profile::Debug {
                    let (result, checks) = fx.capture(|fx| self.birth_checks(fx, id));
                    result.map(|()| checks)
                } else {
                    Ok(Vec::new())
                };
                fx.this = saved_this;
                let row = Row {
                    this: This::Entity(id),
                    ..self.row_here(fx)
                };
                let copies = self.shadow_copies(id, true);
                let lowered = lowered?;
                if copies.is_empty() || lowered.is_empty() {
                    commands.extend(lowered);
                } else {
                    let block = self.sub(fx, row.clone(), lowered);
                    commands.push(Command::new(Body::Call(block)));
                }
                commands.extend(checks?);
                commands.extend(copies);
                // Only an entity of the vanilla type that is not one yet.
                let modifiers = vec![
                    Modifier::If(Cond::Entity(format!("@s[type={vanilla}]"))),
                    Modifier::Unless(Cond::Entity(format!(
                        "@s[tag={}]",
                        self.scoped(&class.name)
                    ))),
                ];
                wrap(self, fx, modifiers, commands, row);
                self.propagate(fx, marks);
                Ok(())
            }
            Stmt::Detach { class, .. } => {
                let symbols = self.checked.symbols.clone();
                let Some(id) = symbols.class_named(&class.name) else {
                    return Err(Failed);
                };
                // The class and every class below it: an entity cannot keep
                // a subclass without the class.
                for (index, info) in symbols.info.iter().enumerate() {
                    let c = ClassId(index);
                    if !info.builtin && symbols.classes.is_subclass(c, id) {
                        fx.emit(Command::raw(format!(
                            "tag @s remove {}",
                            self.scoped(&info.name)
                        )));
                    }
                }
                Ok(())
            }
            Stmt::Return(value, span) => {
                if let Some(end) = fx.finish.clone() {
                    fx.emit(end);
                }
                if fx.depth > 0 {
                    // Inside a block that became a function: store the value,
                    // raise the flag, leave this function; the enclosing ones
                    // check the flag right after their call (design 3.5).
                    if let Some(expr) = value {
                        if let Some((place, ty)) = fx.ret_nbt.clone() {
                            self.lower_into_nbt(fx, &place, &ty, expr)?;
                        } else {
                            let Some(ret) = fx.ret.clone() else {
                                return Err(self.error(
                                    *span,
                                    "`return` with a value needs a return type",
                                    "here",
                                ));
                            };
                            self.lower_into(fx, &ret, expr)?;
                        }
                    }
                    fx.emit(set(&fx.returned_flag(), 1));
                    fx.emit(Command::new(Body::Return(1)));
                    fx.returns += 1;
                    return Ok(());
                }
                if let (Some(expr), Some((place, ty))) = (value, fx.ret_nbt.clone()) {
                    // A `float` or string result: into storage, then a plain
                    // `return 1` (3.5).
                    self.lower_into_nbt(fx, &place, &ty, expr)?;
                    fx.emit(Command::new(Body::Return(1)));
                    return Ok(());
                }
                if let Some(Expr::CommandResult {
                    success: false,
                    command,
                    span,
                }) = value
                {
                    // `return result of <command>` at the top of the function
                    // is the game's `return run <command>` (D33), unless the
                    // command needs commands after it (a capture's untagging)
                    // or calls a `function`, whose missing `return` would
                    // leave the result unset where `result of` presets 0.
                    let (text, after) = self.splice(fx, command, *span)?;
                    if after.is_empty() && !text.split_whitespace().any(|word| word == "function") {
                        let line = self.vanilla_line(text);
                        fx.emit(Command::new(Body::ReturnRun(Box::new(line))));
                        return Ok(());
                    }
                    let temp = fx.temp();
                    self.command_result_into(fx, &temp, false, command, *span)?;
                    fx.emit(Command::new(Body::ReturnRun(Box::new(Command::raw(
                        format!("scoreboard players get {}", temp.render()),
                    )))));
                    return Ok(());
                }
                match value {
                    None => fx.emit(Command::new(Body::Return(0))),
                    Some(expr) => match self.value(fx, expr)? {
                        Value::Const(value) => fx.emit(Command::new(Body::Return(value))),
                        Value::Score(score) => fx.emit(Command::new(Body::ReturnRun(Box::new(
                            Command::raw(format!("scoreboard players get {}", score.render())),
                        )))),
                        Value::Nbt(place, Ty::Int | Ty::Bool) => {
                            fx.emit(Command::new(Body::ReturnRun(Box::new(Command::raw(
                                format!("data get {}", place.render()),
                            )))));
                        }
                        Value::Nbt(..) | Value::Float(_) | Value::Str(_) => {
                            return Err(
                                self.unsupported(expr.span(), "returning a `float` or a string")
                            );
                        }
                        Value::Test(test) => {
                            let temp = fx.temp();
                            self.store_test(fx, &temp, &test);
                            fx.emit(Command::new(Body::ReturnRun(Box::new(Command::raw(
                                format!("scoreboard players get {}", temp.render()),
                            )))));
                        }
                    },
                }
                Ok(())
            }
            Stmt::AwaitTime(_, span) => Err(self.unsupported(*span, "`await` inside a block")),
            Stmt::AwaitUntil(cond) => Err(self.unsupported(cond.span(), "`await` inside a block")),
            Stmt::AwaitCall(call) => Err(self.unsupported(call.span(), "`await` inside a block")),
            Stmt::Start(call) | Stmt::Cancel(call) => {
                let mode = if matches!(stmt, Stmt::Start(_)) {
                    CallMode::Start
                } else {
                    CallMode::Cancel
                };
                match call {
                    Expr::Call { callee, args, span } => {
                        self.call(fx, callee, args, *span, mode, None).map(|_| ())
                    }
                    // `cancel f`, `cancel b.f` (#138).
                    Expr::Name(_) | Expr::Field { .. } if mode == CallMode::Cancel => self
                        .call(fx, call, &[], call.span(), mode, None)
                        .map(|_| ()),
                    _ => Err(Failed),
                }
            }
            Stmt::Command(command, span) => {
                let (text, after) = self.splice(fx, command, *span)?;
                // A `kill` of the executor drops its record first (design
                // 3.4, D30): the fields are static per class, so one
                // function per class removes them through a macro.
                if seam_mc::command::kills_executor(&text)
                    && let Some(class) = fx.this
                    && let Some(drop) = self.drop_function(class)
                {
                    fx.emit(Command::new(Body::Call(drop)));
                }
                // And ends the `poll every` instances it may run (D49).
                if seam_mc::command::kills_executor(&text)
                    && let Some(class) = fx.this
                {
                    for end in self.kill_ends(class) {
                        fx.emit(Command::new(Body::Call(end)));
                    }
                }
                let line = self.vanilla_line(text);
                fx.emit(line);
                for command in after {
                    fx.emit(command);
                }
                Ok(())
            }
            Stmt::Unchecked(lines, _) => {
                for line in lines {
                    fx.emit(unchecked_line(line.clone()));
                }
                Ok(())
            }
        }
    }

    /// `const for i in a..b { }` (spec 3.4, #18): the body once per value,
    /// each copy in a scope where `i` is that constant, inline in the
    /// current function. A copy that fails stops the unrolling, so that an
    /// error is reported once, with a note naming the copy. The copies of
    /// a nest of `const for` loops count together against `MAX_COPIES`.
    fn const_for(
        &mut self,
        fx: &mut FnLower,
        name: &Ident,
        from: &Expr,
        to: &Expr,
        body: &Block,
        span: Span,
    ) -> Lowered<()> {
        let (Const::Int(low), Const::Int(high)) =
            (self.const_here(fx, from)?, self.const_here(fx, to)?)
        else {
            return Err(Failed);
        };
        if fx.unrolling == 0 {
            fx.copies.clear();
        }
        fx.unrolling += 1;
        let mut result = Ok(());
        for value in low..high {
            // The copies of this body across the whole nest, counted as
            // they are made, so that a bound that depends on an outer
            // variable counts what it makes.
            let made = fx.copies.entry(span).or_insert(0);
            *made += 1;
            if *made > seam_check::MAX_COPIES {
                self.nest_limit = Some(self.errors.len());
                self.errors.push(
                    Diagnostic::error(format!(
                        "this `const for` makes more than {} copies of its body, counting the copies of the loops around it",
                        seam_check::MAX_COPIES
                    ))
                    .with_label(span, "unrolled")
                    .with_help("loop at run time with `for i in a..b`"),
                );
                result = Err(Failed);
                break;
            }
            let reported = self.errors.len();
            fx.push();
            fx.declare(&name.name, Var::Const(value));
            let copy = self.block(fx, body);
            fx.pop();
            if copy.is_err() {
                for (index, diagnostic) in self.errors.iter_mut().enumerate().skip(reported) {
                    if self.nest_limit != Some(index) {
                        diagnostic
                            .notes
                            .push(format!("in the copy where `{} = {value}`", name.name));
                    }
                }
                result = copy;
                break;
            }
        }
        fx.unrolling -= 1;
        result
    }

    /// A vanilla line of a copy of a `const for` body, read against the
    /// command tree once its splices hold the copy's constants: the checker
    /// read the line once, with a number standing for each of them. Every
    /// spliced line comes here: a statement, `result of`, `success of`.
    pub(super) fn recheck_copy(
        &mut self,
        fx: &FnLower,
        command: &CommandText,
        text: &str,
        span: Span,
    ) -> Lowered<()> {
        if fx.unrolling == 0 {
            return Ok(());
        }
        let per_copy = command.splices.iter().any(|splice| {
            !splice.dynamic
                && self.checked.const_at(splice.expr.span()).is_none()
                && self.fold_raw(fx, &splice.expr).is_ok()
        });
        if !per_copy {
            return Ok(());
        }
        // A macro's `$(...)` arguments (a `dyn` splice, an entity record)
        // are read by shape, as the checker reads a `dyn` placeholder.
        let mut unchecked = Vec::new();
        let mut from = 0;
        while let Some(start) = text[from..].find("$(").map(|at| from + at) {
            let end = text[start..]
                .find(')')
                .map_or(text.len(), |at| start + at + 1);
            unchecked.push(start..end);
            from = end;
        }
        match seam_mc::parse::parse(text, &unchecked) {
            Ok(_) => Ok(()),
            Err(error) => {
                let mut diagnostic = Diagnostic::error(error.message)
                    .with_label(span, "this line, with the copy's constants")
                    .with_note(format!("the line reads `{text}`"));
                if let Some(note) = error.note {
                    diagnostic = diagnostic.with_note(note);
                }
                if let Some(help) = error.help {
                    diagnostic = diagnostic.with_help(help);
                }
                self.errors.push(diagnostic);
                Err(Failed)
            }
        }
    }

    /// `match` (design 3.4, D27): one `execute if score <value> matches
    /// <range> run <body>` per contiguous run of an arm's values, the body
    /// inlined when it is one command and a sub-function otherwise, as an
    /// `if` body is; `_` is the `unless` chain over every listed range. A
    /// constant value is folded: only the arm it selects is lowered, in
    /// place. The value is read once: when an arm could change it (an
    /// assignment, a call of a declared function, a command), it is copied
    /// to a temporary first, so that the later arms still test the original.
    fn match_stmt(
        &mut self,
        fx: &mut FnLower,
        scrutinee: &Expr,
        arms: &[Arm],
        span: Span,
    ) -> Lowered<()> {
        let subject = match self.checked.types.get(&scrutinee.span()) {
            Some(Ty::Enum(id)) => Some(*id),
            _ => None,
        };
        let mut intervals: Vec<Vec<(i32, i32)>> = Vec::new();
        let mut wildcard: Option<usize> = None;
        for (index, arm) in arms.iter().enumerate() {
            let mut own = Vec::new();
            for pattern in &arm.patterns {
                match self.checked.symbols.pattern_interval(subject, pattern) {
                    Some(interval) => own.push(interval),
                    None => wildcard = Some(index),
                }
            }
            intervals.push(merged(own));
        }
        if let Some(value) = self.const_int(fx, scrutinee) {
            let chosen = (0..arms.len())
                .find(|index| {
                    intervals[*index]
                        .iter()
                        .any(|(low, high)| *low <= value && value <= *high)
                })
                .or(wildcard);
            return match chosen {
                Some(index) => self.block(fx, &arms[index].body),
                None => Ok(()),
            };
        }
        let marks = fx.marks();
        let score = match self.value(fx, scrutinee)? {
            expr::Value::Score(score) => score,
            expr::Value::Const(value) => {
                let temp = fx.temp();
                fx.emit(set(&temp, value));
                temp
            }
            expr::Value::Test(test) => {
                let temp = fx.temp();
                self.store_test(fx, &temp, &test);
                temp
            }
            expr::Value::Nbt(place, _) => self.nbt_into_score(fx, &place),
            expr::Value::Float(_) | expr::Value::Str(_) => {
                return Err(self.error(span, "`match` takes an `int` or an enum", "here"));
            }
        };
        // A place is read once: an arm that could write it makes the
        // chain test a copy. A computed value is a temporary already.
        let bound = (score.objective != self.objective)
            .then_some(score.objective.as_str())
            .filter(|objective| Some(*objective) != place_name(scrutinee));
        let written = place_name(scrutinee).is_some_and(|name| {
            arms.iter()
                .any(|arm| self.block_may_write(&arm.body, name, bound))
        });
        let score = if written {
            let temp = fx.temp();
            fx.emit(operation(&temp, "=", &score));
            temp
        } else {
            score
        };
        let row = self.row_here(fx);
        let all: Vec<(i32, i32)> = merged(intervals.iter().flatten().copied().collect());
        for (index, arm) in arms.iter().enumerate() {
            let commands = self.body(fx, &arm.body)?;
            if commands.is_empty() {
                continue;
            }
            let conditions: Vec<Vec<Modifier>> = if wildcard == Some(index) {
                vec![
                    all.iter()
                        .map(|(low, high)| Modifier::Unless(matches_range(&score, *low, *high)))
                        .collect(),
                ]
            } else {
                intervals[index]
                    .iter()
                    .map(|(low, high)| vec![Modifier::If(matches_range(&score, *low, *high))])
                    .collect()
            };
            self.guarded(fx, conditions, commands, row.clone());
        }
        self.propagate(fx, marks);
        Ok(())
    }

    /// A body under one of several alternative conditions: one command is
    /// written once per condition, as `wrap` inlines it; several become a
    /// sub-function called once per condition.
    fn guarded(
        &mut self,
        fx: &mut FnLower,
        conditions: Vec<Vec<Modifier>>,
        commands: Vec<Command>,
        row: Row,
    ) {
        if commands.len() == 1 || conditions.len() == 1 {
            for modifiers in conditions {
                wrap(self, fx, modifiers, commands.clone(), row.clone());
            }
            return;
        }
        let id = self.sub(fx, row, commands);
        for modifiers in conditions {
            let mut command = Command::new(Body::Call(id));
            command.modifiers = modifiers;
            fx.emit(command);
        }
    }

    /// Whether a block could change the variable or field `name` that the
    /// enclosing statement reads: an assignment to that name (through any
    /// entity), a `swap` of it, a call of a declared function, a vanilla
    /// command, a constructor or a class change, at any depth.
    /// `objective` is the objective of the place when it is bound with
    /// `in "..."` (D47), which a vanilla line names instead of `name`.
    fn block_may_write(&self, block: &Block, name: &str, objective: Option<&str>) -> bool {
        block.stmts.iter().any(|stmt| match stmt {
            Stmt::Assign { place, .. } => place_name(place) == Some(name),
            // A vanilla line writes a score by naming its objective, or
            // through a function it calls.
            Stmt::Command(command, _) => command_may_write(&command.text, name, objective),
            Stmt::Unchecked(lines, _) => lines
                .iter()
                .any(|line| command_may_write(line, name, objective)),
            Stmt::Summon { .. }
            | Stmt::Attach { .. }
            | Stmt::Detach { .. }
            | Stmt::Start(_)
            | Stmt::Cancel(_) => true,
            Stmt::Expr(expr) | Stmt::Return(Some(expr), _) => self.expr_may_write(expr, name),
            Stmt::Local { init, .. } => self.expr_may_write(init, name),
            Stmt::If {
                cond,
                then,
                otherwise,
            } => {
                self.expr_may_write(cond, name)
                    || self.block_may_write(then, name, objective)
                    || otherwise
                        .as_ref()
                        .is_some_and(|block| self.block_may_write(block, name, objective))
            }
            Stmt::IfLet {
                then, otherwise, ..
            } => {
                self.block_may_write(then, name, objective)
                    || otherwise
                        .as_ref()
                        .is_some_and(|block| self.block_may_write(block, name, objective))
            }
            Stmt::Match {
                scrutinee, arms, ..
            } => {
                self.expr_may_write(scrutinee, name)
                    || arms
                        .iter()
                        .any(|arm| self.block_may_write(&arm.body, name, objective))
            }
            Stmt::ConstIf {
                then, otherwise, ..
            } => {
                self.block_may_write(then, name, objective)
                    || otherwise
                        .as_ref()
                        .is_some_and(|block| self.block_may_write(block, name, objective))
            }
            Stmt::ConstFor { body, .. } => self.block_may_write(body, name, objective),
            Stmt::ForQuery { body, .. }
            | Stmt::ForRange { body, .. }
            | Stmt::While { body, .. }
            | Stmt::AtThis(body)
            | Stmt::Positioned(_, body)
            | Stmt::In(_, body)
            | Stmt::Anchored(_, body) => self.block_may_write(body, name, objective),
            Stmt::Let { .. }
            | Stmt::Return(None, _)
            | Stmt::Break(_)
            | Stmt::Continue(_)
            | Stmt::AwaitTime(..)
            | Stmt::AwaitUntil(_)
            | Stmt::AwaitCall(_) => false,
        })
    }

    /// Whether an expression calls a declared function, swaps `name`, or
    /// runs a command.
    fn expr_may_write(&self, expr: &Expr, name: &str) -> bool {
        match expr {
            Expr::Call { callee, args, span } => {
                // Another pack's function may write any score (D47).
                self.checked.fn_at(*span).is_some()
                    || self.checked.extern_at(*span).is_some()
                    || (matches!(&**callee, Expr::Name(callee) if callee.name == "swap")
                        && args.iter().any(|arg| place_name(arg) == Some(name)))
                    || self.expr_may_write(callee, name)
                    || args.iter().any(|arg| self.expr_may_write(arg, name))
            }
            Expr::CommandResult { .. } => true,
            Expr::Field { base, .. } => self.expr_may_write(base, name),
            Expr::Index { base, index, .. } => {
                self.expr_may_write(base, name) || self.expr_may_write(index, name)
            }
            Expr::Unary { expr: inner, .. } | Expr::Old(inner, _) | Expr::Dyn(inner, _) => {
                self.expr_may_write(inner, name)
            }
            Expr::Binary { lhs, rhs, .. } => {
                self.expr_may_write(lhs, name) || self.expr_may_write(rhs, name)
            }
            Expr::Int(..)
            | Expr::Float(..)
            | Expr::Bool(..)
            | Expr::Str(..)
            | Expr::Name(_)
            | Expr::This(_)
            | Expr::Selector { .. }
            | Expr::Extern { .. } => false,
        }
    }

    /// After a block that may have executed a `return` inside: leave this
    /// function too, with the stored value when there is one.
    /// After a block's call: leave this function too when the block
    /// raised a flag that the function cannot consume here (design 3.5).
    fn propagate(&mut self, fx: &mut FnLower, marks: Marks) {
        if fx.returns > marks.returns {
            let command = self.return_propagation(fx);
            fx.emit(command);
        }
        if fx.continues > marks.continues {
            fx.emit(
                Command::new(Body::Return(1)).with(Modifier::If(matches_one(&fx.continued_flag()))),
            );
        }
        if fx.breaks > marks.breaks {
            fx.emit(
                Command::new(Body::Return(1)).with(Modifier::If(matches_one(&fx.broke_flag()))),
            );
        }
    }

    /// `execute if score #<function>.$returned ... matches 1 run return ...`:
    /// the function's result when it has one.
    fn return_propagation(&self, fx: &FnLower) -> Command {
        let body = match &fx.ret {
            Some(ret) => Body::ReturnRun(Box::new(Command::raw(format!(
                "scoreboard players get {}",
                ret.render()
            )))),
            None => Body::Return(1),
        };
        Command::new(body).with(Modifier::If(matches_one(&fx.returned_flag())))
    }

    /// The commands of a loop function around a body that `continue`s or
    /// `break`s: the body in its own function, so that the `return 1` of
    /// the exit leaves the body and not the loop, then the flag checks. The
    /// loop consumes both flags; a `return` still propagates.
    fn loop_body(&mut self, fx: &mut FnLower, marks: &Marks, body: Vec<Command>) -> Vec<Command> {
        let continues = fx.continues > marks.continues;
        let breaks = fx.breaks > marks.breaks;
        if !continues && !breaks {
            return body;
        }
        let row = self.row_here(fx);
        let id = self.sub(fx, row, body);
        let mut commands = vec![Command::new(Body::Call(id))];
        if fx.returns > marks.returns {
            commands.push(self.return_propagation(fx));
        }
        if continues {
            commands.push(set(&fx.continued_flag(), 0));
        }
        if breaks {
            commands.push(
                Command::new(Body::ReturnRun(Box::new(set(&fx.broke_flag(), 0))))
                    .with(Modifier::If(matches_one(&fx.broke_flag()))),
            );
        }
        fx.continues = marks.continues;
        fx.breaks = marks.breaks;
        commands
    }

    /// The row of a sub-function created here: the executor's class, and a
    /// position when the function has one. Only the header comment uses it.
    pub(super) fn row_here(&self, fx: &FnLower) -> Row {
        Row {
            this: fx.this.map_or(This::None, This::Entity),
            at: At::None,
            dim: In::Any,
        }
    }

    /// The class of an entity expression, from the checker.
    fn class_of(&self, expr: &Expr) -> ClassId {
        match self.checked.types.get(&expr.span()) {
            Some(seam_base::types::Ty::Entity(class, _)) => *class,
            _ => unreachable!("the checker types every bound entity expression"),
        }
    }

    /// The body of a fork, lowered with the bound name as the executor.
    fn fork_body(
        &mut self,
        fx: &mut FnLower,
        name: &Ident,
        class: ClassId,
        body: &Block,
    ) -> Lowered<Vec<Command>> {
        let captured = self.captures_for(fx, &body.stmts);
        let saved_this = fx.this;
        fx.this = Some(class);
        fx.push();
        for (captured_name, var) in captured {
            fx.declare(&captured_name, var);
        }
        fx.declare(&name.name, Var::Alias);
        let result = self.body(fx, body);
        fx.pop();
        fx.this = saved_this;
        result
    }

    /// The outer aliases a body that runs as another entity uses: each is
    /// captured before the body by its id, `#<function>.$cap<n> = @s
    /// <ns>.id`, and the body reads it through a fork over its class
    /// filtered by the id (design 3.3). Emits the captures.
    fn captures_for(&mut self, fx: &mut FnLower, stmts: &[Stmt]) -> Vec<(String, Var)> {
        let mut used = HashSet::new();
        names_in_block(stmts, &mut used);
        let mut names: Vec<String> = used
            .into_iter()
            .filter(|name| matches!(fx.lookup(name), Some(Var::Alias)))
            .collect();
        names.sort();
        let Some(class) = fx.this else {
            return Vec::new();
        };
        if names.is_empty() {
            return Vec::new();
        }
        let query = self.class_query(class);
        let id = Score::new("@s", self.scoped("id"));
        self.objectives.insert(id.objective.clone());
        let give_id = self.id_function();
        fx.emit(Command::new(Body::Call(give_id)).with(Modifier::Unless(set_cond(&id))));
        names
            .into_iter()
            .map(|name| {
                let register = fx.register(format!("#{}.$cap{}", fx.prefix, fx.caps));
                fx.caps += 1;
                fx.emit(operation(&register, "=", &id));
                let modifiers = vec![
                    Modifier::As(query.clone()),
                    Modifier::If(Cond::ScoreCmp {
                        holder: "@s".to_owned(),
                        objective: id.objective.clone(),
                        op: seam_mir::mir::CmpOp::Eq,
                        other_holder: register.holder.clone(),
                        other_objective: register.objective.clone(),
                    }),
                ];
                (
                    name,
                    Var::Capture {
                        register,
                        modifiers,
                    },
                )
            })
            .collect()
    }

    /// `execute as ... run <body>`, with the constant arguments of a body
    /// that is one call hoisted in front of the fork, so that the call can be
    /// inlined. With `clear_continue`, the body starts by clearing the
    /// continue flag, after the hoisting, so that each iteration starts afresh.
    /// With `ahead`, the commands the body wrote in front of a fork over a
    /// selector, a debug build first checks the function's `assume` clauses
    /// on the fork's selector as the tests of a body of one command left it
    /// (the cost check bounds that selector), then writes `ahead` and the
    /// hoisted arguments, which a call in a clause could overwrite.
    #[allow(clippy::too_many_arguments)]
    fn fork(
        &mut self,
        fx: &mut FnLower,
        modifiers: Vec<Modifier>,
        mut commands: Vec<Command>,
        class: ClassId,
        at: bool,
        clear_continue: bool,
        ahead: Option<Vec<Command>>,
    ) -> Lowered<()> {
        let mut arguments = Vec::new();
        if self.only_sets_arguments(&commands) {
            let call = commands.split_off(commands.len() - 1);
            arguments = std::mem::replace(&mut commands, call);
        }
        if clear_continue {
            commands.insert(0, set(&fx.continued_flag(), 0));
        }
        let modifiers = match commands.as_mut_slice() {
            [command] => guard::narrow_fork(modifiers, command),
            _ => modifiers,
        };
        if let Some(ahead) = ahead {
            if self.profile == Profile::Debug
                && let Some(Modifier::As(selector)) = modifiers.first()
            {
                let selector = selector.clone();
                self.fork_assume_checks(fx, &selector)?;
            }
            for command in ahead {
                fx.emit(command);
            }
        }
        for command in arguments {
            fx.emit(command);
        }
        let row = Row {
            this: This::Entity(class),
            at: if at { At::This } else { At::Some },
            dim: In::Any,
        };
        wrap(self, fx, modifiers, commands, row);
        Ok(())
    }

    /// Whether `commands` are constant sets of the parameter registers of
    /// one function, then the call to it, and nothing else. Only then is a
    /// set safe outside a fork: it also runs when the fork matches nothing,
    /// which only a parameter register survives (a local or a global would
    /// change), and no iteration can overwrite it, since only a call writes
    /// a function's parameters, and a call that comes back to this function
    /// saves them on the stack (3.5).
    fn only_sets_arguments(&self, commands: &[Command]) -> bool {
        let Some((call, sets)) = commands.split_last() else {
            return false;
        };
        let Body::Call(id) = call.body else {
            return false;
        };
        let Some(reference) = self
            .fn_ids
            .iter()
            .find_map(|(reference, callee)| (*callee == id).then_some(*reference))
        else {
            return false;
        };
        let prefix = self.program.function(id).path.replace('/', ".");
        let info = self.checked.symbols.function(reference);
        !sets.is_empty()
            && sets.iter().all(|command| {
                const_register_set(command).is_some_and(|holder| {
                    info.params
                        .iter()
                        .any(|(name, _)| holder == format!("#{prefix}.{name}"))
                })
            })
    }

    fn assign(
        &mut self,
        fx: &mut FnLower,
        place: &Expr,
        op: AssignOp,
        value: &Expr,
    ) -> Lowered<()> {
        match self.place(fx, place)? {
            Place::Score(target) => match op {
                AssignOp::Set => self.lower_into(fx, &target, value),
                _ => {
                    let op = op.operator().expect("a compound assignment");
                    if self.profile == Profile::Debug {
                        // `x op= v` is `x = x op v`, watched like any
                        // other arithmetic.
                        let combined = Expr::Binary {
                            op,
                            lhs: Box::new(place.clone()),
                            rhs: Box::new(value.clone()),
                            // The span of the whole statement: no expression
                            // of the source has it, so the checker's tables
                            // hold nothing for the synthesized operation.
                            span: place.span().merge(value.span()),
                        };
                        return self.lower_into(fx, &target, &combined);
                    }
                    let right = self.value(fx, value)?;
                    self.apply(fx, &target, op, right)
                }
            },
            Place::Nbt(target, ty) => {
                if op == AssignOp::Set {
                    return self.lower_into_nbt(fx, &target, &ty, value);
                }
                let op = op.operator().expect("a compound assignment");
                match ty {
                    Ty::Float => {
                        // `x op= v` is `x = x op v`, one `compute`.
                        let combined = Expr::Binary {
                            op,
                            lhs: Box::new(place.clone()),
                            rhs: Box::new(value.clone()),
                            // The span of the whole statement: no expression
                            // of the source has it, so the checker's tables
                            // hold nothing for the synthesized operation.
                            span: place.span().merge(value.span()),
                        };
                        self.float_into(fx, &target, &combined)
                    }
                    Ty::Str => Err(self.error(
                        value.span(),
                        "a string takes `=` only; concatenation is not in this version",
                        "here",
                    )),
                    _ => {
                        // Through a register: read, apply, store back.
                        let temp = self.nbt_into_score(fx, &target);
                        let right = self.value(fx, value)?;
                        self.apply(fx, &temp, op, right)?;
                        fx.emit(Command::raw(format!(
                            "execute store result {} int 1 run scoreboard players get {}",
                            target.render(),
                            temp.render()
                        )));
                        Ok(())
                    }
                }
            }
            Place::Captured {
                modifiers,
                field,
                tag,
            } => {
                // The value is computed here, as this entity; only registers
                // and constants reach the forked write.
                let computed = match self.value(fx, value)? {
                    Value::Test(test) => {
                        let temp = fx.temp();
                        self.store_test(fx, &temp, &test);
                        Value::Score(temp)
                    }
                    // A score of this executor: `@s` means another entity
                    // inside the fork, so it moves into a register first.
                    Value::Score(score) if !score.holder.starts_with('#') => {
                        let temp = fx.temp();
                        fx.emit(operation(&temp, "=", &score));
                        Value::Score(temp)
                    }
                    Value::Nbt(place, Ty::Int | Ty::Bool) => {
                        Value::Score(self.nbt_into_score(fx, &place))
                    }
                    Value::Nbt(..) | Value::Float(_) | Value::Str(_) => {
                        return Err(self.unsupported(
                            value.span(),
                            "a `float` or string field of a captured entity",
                        ));
                    }
                    other => other,
                };
                if tag {
                    if op != AssignOp::Set {
                        return Err(self.error(value.span(), "a tag takes `=` only", "here"));
                    }
                    let (add_tag, remove_tag) = (
                        Command::raw(format!("tag @s add {field}")),
                        Command::raw(format!("tag @s remove {field}")),
                    );
                    let mut writes = match computed {
                        Value::Const(0) => vec![remove_tag],
                        Value::Const(_) => vec![add_tag],
                        Value::Score(score) => {
                            let cond = matches_one(&score);
                            vec![
                                add_tag.with(Modifier::If(cond.clone())),
                                remove_tag.with(Modifier::Unless(cond)),
                            ]
                        }
                        Value::Test(_) | Value::Nbt(..) | Value::Float(_) | Value::Str(_) => {
                            unreachable!("normalized above")
                        }
                    };
                    for write in &mut writes {
                        let mut all = modifiers.clone();
                        all.append(&mut write.modifiers);
                        write.modifiers = all;
                    }
                    for write in writes {
                        fx.emit(write);
                    }
                    return Ok(());
                }
                let target = Score::new("@s", field);
                let (result, writes) = fx.capture(|fx| match op {
                    AssignOp::Set => self.assign_value(fx, &target, computed),
                    _ => {
                        let op = op.operator().expect("a compound assignment");
                        self.apply(fx, &target, op, computed)
                    }
                });
                result?;
                for mut write in writes {
                    let mut all = modifiers.clone();
                    all.append(&mut write.modifiers);
                    write.modifiers = all;
                    fx.emit(write);
                }
                Ok(())
            }
            Place::Tag { selector, tag } => {
                if op != AssignOp::Set {
                    return Err(self.error(value.span(), "a tag takes `=` only", "here"));
                }
                let computed = self.value(fx, value)?;
                match self.int_value(fx, computed, value.span())? {
                    Value::Nbt(..) | Value::Float(_) | Value::Str(_) => {
                        unreachable!("normalized above")
                    }
                    Value::Const(0) => {
                        fx.emit(Command::raw(format!("tag {selector} remove {tag}")))
                    }
                    Value::Const(_) => fx.emit(Command::raw(format!("tag {selector} add {tag}"))),
                    Value::Score(score) => {
                        let cond = matches_one(&score);
                        fx.emit(
                            Command::raw(format!("tag {selector} add {tag}"))
                                .with(Modifier::If(cond.clone())),
                        );
                        fx.emit(
                            Command::raw(format!("tag {selector} remove {tag}"))
                                .with(Modifier::Unless(cond)),
                        );
                    }
                    Value::Test(test) => {
                        // The test is stored first: adding the tag could change it.
                        let temp = fx.temp();
                        self.store_test(fx, &temp, &test);
                        fx.emit(
                            Command::raw(format!("tag {selector} add {tag}"))
                                .with(Modifier::If(matches_one(&temp))),
                        );
                        fx.emit(
                            Command::raw(format!("tag {selector} remove {tag}"))
                                .with(Modifier::If(matches_zero(&temp))),
                        );
                    }
                }
                Ok(())
            }
        }
    }
}

/// `scoreboard players set #register seam <int>`: the register it writes.
fn const_register_set(command: &Command) -> Option<String> {
    match &command.body {
        Body::ScoreSet { holder, .. }
            if command.modifiers.is_empty() && holder.starts_with('#') =>
        {
            Some(holder.clone())
        }
        _ => None,
    }
}

pub(super) fn matches_one(score: &Score) -> Cond {
    Cond::score_matches(score, "1")
}

pub(super) fn matches_zero(score: &Score) -> Cond {
    Cond::score_matches(score, "0")
}

fn render_coord(coord: &Coord) -> String {
    let number = |value: f64| {
        if value == value.trunc() {
            format!("{}", value as i64)
        } else {
            value.to_string()
        }
    };
    match coord {
        Coord::Absolute(value) => number(*value),
        Coord::Relative(value) if *value == 0.0 => "~".to_owned(),
        Coord::Relative(value) => format!("~{}", number(*value)),
        Coord::Local(value) if *value == 0.0 => "^".to_owned(),
        Coord::Local(value) => format!("^{}", number(*value)),
    }
}
