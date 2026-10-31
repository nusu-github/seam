//! Coroutines (`async fn`, design 3.8): the state machine of a function
//! whose body awaits, with `await` allowed inside `if`, `while` and
//! integer-range `for`.
//!
//! The body is cut at every statement that contains an `await`. What
//! follows that statement in its block becomes a continuation function,
//! which ends by calling the continuation of the enclosing block, and so on
//! up to the end of the function, which removes the instance's tag. An
//! `await` sets the program counter to its resume target, stamps `wake`
//! with the game time, schedules the wake or poll function and ends: its
//! resume target is the continuation of the statements after it, or a small
//! function that rechecks an `until` condition (and, in debug builds, the
//! invariants) before continuing. A conditional statement that contains an
//! `await` runs its chosen branch and nothing after it in the same
//! function: both branches end by calling the continuation. A loop that
//! awaits is a head function that tests the condition and either runs the
//! body, whose continuation is the head again, or continues after the loop.
//!
//! Locals that are used after an `await`, or anywhere in a loop that
//! awaits, are per-entity scores in objectives `co.<function>.<name>`, and
//! the parameters among them are copied there when the coroutine starts;
//! everything else stays in the function's registers.

use std::collections::HashSet;

use super::expr::{add, operation, set};
use super::stmt::{matches_one, matches_zero};
use super::*;
use crate::mir::Cond;

/// What every function of one coroutine shares.
struct Co<'d> {
    /// The class of the instances; `None` for a global coroutine, a
    /// singleton whose state lives in registers (3.8).
    owner: Option<ClassId>,
    info: &'d FnInfo,
    base: String,
    prefix: String,
    /// What ends the instance: the tag's removal, or the flag's clearing.
    finish: Command,
    pc: Score,
    wake: Score,
    wake_id: FnId,
    poll_id: FnId,
    resumed_row: Row,
    /// The resume targets, by program counter minus one.
    targets: Vec<FnId>,
    continuations: u32,
    /// The highest temporary used by any function of the coroutine, so that
    /// a temporary live across a call is never reused by the callee.
    temps: u32,
}

impl Lowerer<'_> {
    /// An `async fn`: the state machine of design 3.8.
    pub(super) fn coroutine(
        &mut self,
        fx: &mut FnLower,
        decl: &FnDecl,
        info: &FnInfo,
        start: FnId,
    ) -> Lowered<()> {
        let owner = match info.row.this {
            This::Entity(class) => Some(class),
            This::None => None,
        };
        let prefix = fx.prefix.clone();
        // An entity's instance is its tag; a global coroutine is a singleton
        // whose state lives in registers, with a running flag (3.8).
        let tag = owner.map(|_| self.scoped(&format!("co.{prefix}")));
        let running = fx.register(format!("#{prefix}.$running"));
        let finish = match &tag {
            Some(tag) => Command::raw(format!("tag @s remove {tag}")),
            None => set(&running, 0),
        };
        let cancel_all = match &tag {
            Some(tag) => Command::raw(format!("tag @e[tag={tag}] remove {tag}")),
            None => set(&running, 0),
        };
        self.coroutine_resets.push(cancel_all);
        if !block_awaits(&decl.body.stmts) {
            // No await: an ordinary function, with its entry checks when debugging.
            if self.profile == Profile::Debug {
                self.entry_checks(fx, decl, info)?;
            }
            fx.finish = Some(finish);
            self.block(fx, &decl.body)?;
            let commands = fx.finish();
            self.set_commands(start, commands);
            return Ok(());
        }
        let symbols = self.checked.symbols.clone();
        let (pc, wake) = match owner {
            Some(_) => {
                let pc = Score::new("@s", self.scoped(&format!("co.{prefix}.pc")));
                let wake = Score::new("@s", self.scoped(&format!("co.{prefix}.wake")));
                self.objectives.insert(pc.objective.clone());
                self.objectives.insert(wake.objective.clone());
                (pc, wake)
            }
            None => (
                fx.register(format!("#{prefix}.$pc")),
                fx.register(format!("#{prefix}.$wake")),
            ),
        };
        let now = fx.register("#$now");
        let scan = owner.map(|owner| {
            let class_info = symbols.class(owner);
            let mut parts = Vec::new();
            let var = if symbols.classes.is_subclass(owner, symbols.player()) {
                'a'
            } else {
                'e'
            };
            if var == 'e'
                && let Some(vanilla) = symbols.vanilla_type(owner)
            {
                parts.push(format!(
                    "type={}",
                    vanilla.strip_prefix("minecraft:").unwrap_or(vanilla)
                ));
            }
            if !class_info.builtin {
                parts.push(format!("tag={}", self.scoped(&class_info.name)));
            }
            parts.push(format!("tag={}", tag.as_deref().unwrap_or_default()));
            format!("@{var}[{}]", parts.join(","))
        });
        let resumed_row = Row {
            this: owner.map_or(This::None, This::Entity),
            at: if owner.is_some() { At::This } else { At::None },
            dim: In::Any,
        };
        let base = fx.path.clone();
        let wake_id = self.add_function(format!("{base}.wake"), Row::EMPTY);
        let poll_id = self.add_function(format!("{base}.poll"), Row::EMPTY);
        let resume_id = self.add_function(format!("{base}.resume"), resumed_row.clone());
        for id in [wake_id, poll_id] {
            let guard = Cond::ScoreCmp {
                holder: wake.holder.clone(),
                objective: wake.objective.clone(),
                op: crate::mir::CmpOp::Le,
                other_holder: now.holder.clone(),
                other_objective: now.objective.clone(),
            };
            let command = match &scan {
                Some(scan) => Command::new(Body::Call(resume_id))
                    .with(Modifier::As(scan.clone()))
                    .with(Modifier::At("@s".to_owned()))
                    .with(Modifier::If(guard)),
                None => Command::new(Body::Call(resume_id))
                    .with(Modifier::If(matches_one(&running)))
                    .with(Modifier::If(guard)),
            };
            self.set_commands(id, vec![Command::raw(game_time_into(&now)), command]);
        }

        let mut entity_names = HashSet::new();
        if owner.is_some() {
            names_after_await(&decl.body.stmts, false, &mut entity_names);
        }
        let mut co = Co {
            owner,
            info,
            base,
            prefix: prefix.clone(),
            finish: finish.clone(),
            pc,
            wake,
            wake_id,
            poll_id,
            resumed_row,
            targets: Vec::new(),
            continuations: 0,
            temps: fx.temps,
        };

        // The start function: entry checks, the tag or the flag, the
        // parameters that live per entity, then the body up to its first
        // await.
        fx.finish = Some(finish);
        if let Some(tag) = &tag {
            fx.entity_prefix = Some(self.scoped(&format!("co.{prefix}")));
            fx.entity_names = entity_names;
            if self.profile == Profile::Debug {
                self.entry_checks(fx, decl, info)?;
            }
            fx.emit(Command::raw(format!("tag @s add {tag}")));
        } else {
            if self.profile == Profile::Debug {
                self.entry_checks(fx, decl, info)?;
            }
            fx.emit(set(&running, 1));
        }
        for (name, _) in &info.params {
            if fx.entity_names.contains(name) {
                let register = fx.register(format!("#{prefix}.{name}"));
                let stored = Score::new("@s", self.scoped(&format!("co.{prefix}.{name}")));
                self.objectives.insert(stored.objective.clone());
                fx.emit(operation(&stored, "=", &register));
                fx.declare(name, Var::Score(stored));
            }
        }
        co.temps = fx.temps;
        self.co_list(&mut co, fx, &decl.body.stmts, None)?;
        let commands = fx.finish();
        self.set_commands(start, commands);

        let dispatch: Vec<Command> = co
            .targets
            .iter()
            .enumerate()
            .map(|(index, target)| {
                Command::new(Body::ReturnRun(Box::new(Command::new(Body::Call(*target))))).with(
                    Modifier::If(Cond::ScoreMatches {
                        holder: co.pc.holder.clone(),
                        objective: co.pc.objective.clone(),
                        range: (index + 1).to_string(),
                    }),
                )
            })
            .collect();
        self.set_commands(resume_id, dispatch);
        Ok(())
    }

    /// A list of statements into `fx`, ending with the continuation: the
    /// statements up to the first one that awaits, then that statement with
    /// everything after it moved into a continuation function.
    fn co_list(
        &mut self,
        co: &mut Co,
        fx: &mut FnLower,
        stmts: &[Stmt],
        cont: Option<FnId>,
    ) -> Lowered<()> {
        let Some(split) = stmts.iter().position(stmt_awaits) else {
            for stmt in stmts {
                self.stmt(fx, stmt)?;
            }
            let next = self.co_continue(co, cont);
            fx.emit(next);
            return Ok(());
        };
        for stmt in &stmts[..split] {
            self.stmt(fx, stmt)?;
        }
        let post = &stmts[split + 1..];
        match &stmts[split] {
            Stmt::AwaitTime(ticks, _) => {
                let pc = self.co_target(co, fx, post, cont, None)?;
                fx.emit(set(&co.pc, pc));
                fx.emit(Command::raw(game_time_into(&co.wake)));
                fx.emit(add(&co.wake, *ticks as i32));
                fx.emit(Command::raw(format!(
                    "schedule function {} {ticks}t append",
                    self.resource(co.wake_id)
                )));
                Ok(())
            }
            Stmt::AwaitUntil(cond) => {
                let pc = self.co_target(co, fx, post, cont, Some(cond))?;
                fx.emit(set(&co.pc, pc));
                self.co_poll_next_tick(co, fx);
                Ok(())
            }
            Stmt::If {
                cond,
                then,
                otherwise,
            } => {
                let test = self.test(fx, cond)?;
                let flag = fx.temp();
                self.store_test(fx, &flag, &test);
                co.temps = co.temps.max(fx.temps);
                let after = self.co_rest(co, fx, post, cont)?;
                let then_fn = self.co_block(co, fx, &then.stmts, after)?;
                fx.emit(Command::new(Body::Call(then_fn)).with(Modifier::If(matches_one(&flag))));
                let otherwise_command = match otherwise {
                    Some(block) => {
                        Command::new(Body::Call(self.co_block(co, fx, &block.stmts, after)?))
                    }
                    None => self.co_continue(co, after),
                };
                fx.emit(otherwise_command.with(Modifier::If(matches_zero(&flag))));
                Ok(())
            }
            Stmt::While { cond, body } => {
                let after = self.co_rest(co, fx, post, cont)?;
                let row = self.row_here(fx);
                let path = format!("{}.{}", fx.path, fx.subs);
                fx.subs += 1;
                let (head, mut hx) = self.co_fn(co, fx, path, row);
                let test = self.test(&mut hx, cond)?;
                let flag = hx.temp();
                self.store_test(&mut hx, &flag, &test);
                co.temps = co.temps.max(hx.temps);
                let body_fn = self.co_block(co, &mut hx, &body.stmts, Some(head))?;
                hx.emit(Command::new(Body::Call(body_fn)).with(Modifier::If(matches_one(&flag))));
                let leave = self.co_continue(co, after);
                hx.emit(leave.with(Modifier::If(matches_zero(&flag))));
                self.co_finish(co, head, hx, fx);
                fx.emit(Command::new(Body::Call(head)));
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
                let condition = match self.const_int(Some(fx), to) {
                    Some(value) => Cond::ScoreMatches {
                        holder: counter.holder.clone(),
                        objective: counter.objective.clone(),
                        range: format!("..{}", i64::from(value) - 1),
                    },
                    None => {
                        // The bound outlives awaits too.
                        let bound = match co.owner {
                            Some(_) => Score::new(
                                "@s",
                                self.scoped(&format!("co.{}.{}.bound", co.prefix, name.name)),
                            ),
                            None => fx.register(format!("#{}.$bound.{}", co.prefix, name.name)),
                        };
                        self.note_objective(&bound);
                        self.lower_into(fx, &bound, to)?;
                        Cond::ScoreCmp {
                            holder: counter.holder.clone(),
                            objective: counter.objective.clone(),
                            op: crate::mir::CmpOp::Lt,
                            other_holder: bound.holder.clone(),
                            other_objective: bound.objective.clone(),
                        }
                    }
                };
                co.temps = co.temps.max(fx.temps);
                let after = self.co_rest(co, fx, post, cont)?;
                let row = self.row_here(fx);
                let path = format!("{}.{}", fx.path, fx.subs);
                fx.subs += 1;
                let (head, mut hx) = self.co_fn(co, fx, path, row.clone());
                hx.push();
                hx.declare(&name.name, Var::Score(counter.clone()));
                let step_path = format!("{}.{}", hx.path, hx.subs);
                hx.subs += 1;
                let (step, mut ix) = self.co_fn(co, &hx, step_path, row);
                ix.emit(add(&counter, 1));
                ix.emit(Command::new(Body::Call(head)));
                self.co_finish(co, step, ix, &mut hx);
                let body_fn = self.co_block(co, &mut hx, &body.stmts, Some(step))?;
                hx.pop();
                hx.emit(Command::new(Body::Call(body_fn)).with(Modifier::If(condition.clone())));
                let leave = self.co_continue(co, after);
                hx.emit(leave.with(Modifier::Unless(condition)));
                self.co_finish(co, head, hx, fx);
                fx.emit(Command::new(Body::Call(head)));
                Ok(())
            }
            other => Err(self.unsupported(block_span(other), "`await` inside this kind of block")),
        }
    }

    /// The continuation of `post` with `cont` after it: `cont` itself when
    /// `post` is empty, else a new `.k<n>` function.
    fn co_rest(
        &mut self,
        co: &mut Co,
        fx: &mut FnLower,
        post: &[Stmt],
        cont: Option<FnId>,
    ) -> Lowered<Option<FnId>> {
        if post.is_empty() {
            return Ok(cont);
        }
        co.continuations += 1;
        let path = format!("{}.k{}", co.base, co.continuations);
        let row = self.row_here(fx);
        let (id, mut kx) = self.co_fn(co, fx, path, row);
        self.co_list(co, &mut kx, post, cont)?;
        self.co_finish(co, id, kx, fx);
        Ok(Some(id))
    }

    /// The resume target of an await, registered under a new program
    /// counter: the continuation of `post`, with the invariant checks of a
    /// debug build and the recheck of an `until` condition in front of it.
    /// Without any of those, an empty `post` resumes straight into `cont`.
    fn co_target(
        &mut self,
        co: &mut Co,
        fx: &mut FnLower,
        post: &[Stmt],
        cont: Option<FnId>,
        until: Option<&Expr>,
    ) -> Lowered<i32> {
        let prelude = until.is_some() || self.profile == Profile::Debug;
        if post.is_empty()
            && !prelude
            && let Some(next) = cont
        {
            co.targets.push(next);
            return Ok(co.targets.len() as i32);
        }
        let pc = co.targets.len() as i32 + 1;
        let path = format!("{}.s{pc}", co.base);
        let (id, mut kx) = self.co_fn(co, fx, path.clone(), co.resumed_row.clone());
        co.targets.push(id);
        if self.profile == Profile::Debug {
            self.resume_checks(&mut kx, co.info)?;
        }
        if let Some(cond) = until {
            // Still false: wait another tick.
            let wait = self.add_function(format!("{path}_wait"), co.resumed_row.clone());
            let mut wx = FnLower::new(&path, co.owner, &self.objective, &self.storage);
            self.co_poll_next_tick(co, &mut wx);
            self.set_commands(wait, wx.out);
            let modifiers = self.refute(&mut kx, cond)?.modifiers();
            let mut retry = Command::new(Body::ReturnRun(Box::new(Command::new(Body::Call(wait)))));
            retry.modifiers = modifiers;
            kx.emit(retry);
        }
        self.co_list(co, &mut kx, post, cont)?;
        self.co_finish(co, id, kx, fx);
        Ok(pc)
    }

    /// A block of a coroutine function as a function of its own, ending in
    /// `cont`.
    fn co_block(
        &mut self,
        co: &mut Co,
        parent: &mut FnLower,
        stmts: &[Stmt],
        cont: Option<FnId>,
    ) -> Lowered<FnId> {
        let path = format!("{}.{}", parent.path, parent.subs);
        parent.subs += 1;
        let row = self.row_here(parent);
        let (id, mut bx) = self.co_fn(co, parent, path, row);
        bx.push();
        self.co_list(co, &mut bx, stmts, cont)?;
        bx.pop();
        self.co_finish(co, id, bx, parent);
        Ok(id)
    }

    /// A new function of the coroutine, seeing the parent's scopes.
    fn co_fn(&mut self, co: &Co, parent: &FnLower, path: String, row: Row) -> (FnId, FnLower) {
        let id = self.add_function(path.clone(), row);
        let mut kx = FnLower::new(&path, co.owner, &self.objective, &self.storage);
        kx.prefix = co.prefix.clone();
        kx.scopes = parent.scopes.clone();
        kx.temps = co.temps.max(parent.temps);
        kx.finish = Some(co.finish.clone());
        kx.entity_prefix = parent.entity_prefix.clone();
        kx.entity_names = parent.entity_names.clone();
        kx.reference = parent.reference;
        kx.has_block_returns = parent.has_block_returns;
        (id, kx)
    }

    /// Store a finished function and carry its temporaries forward.
    fn co_finish(&mut self, co: &mut Co, id: FnId, mut kx: FnLower, parent: &mut FnLower) {
        let commands = kx.finish();
        self.set_commands(id, commands);
        co.temps = co.temps.max(kx.temps);
        parent.temps = parent.temps.max(co.temps);
    }

    /// What runs when a list of statements completes: the continuation, or
    /// the end of the instance.
    fn co_continue(&self, co: &Co, cont: Option<FnId>) -> Command {
        match cont {
            Some(next) => Command::new(Body::Call(next)),
            None => co.finish.clone(),
        }
    }

    /// Wake up next tick through the shared poll.
    fn co_poll_next_tick(&self, co: &Co, fx: &mut FnLower) {
        fx.emit(Command::raw(game_time_into(&co.wake)));
        fx.emit(add(&co.wake, 1));
        fx.emit(Command::raw(format!(
            "schedule function {} 1t replace",
            self.resource(co.poll_id)
        )));
    }
}

/// Whether a statement contains an `await`, at any depth.
pub(super) fn stmt_awaits(stmt: &Stmt) -> bool {
    match stmt {
        Stmt::AwaitTime(..) | Stmt::AwaitUntil(_) => true,
        Stmt::If {
            then, otherwise, ..
        } => {
            block_awaits(&then.stmts) || otherwise.as_ref().is_some_and(|b| block_awaits(&b.stmts))
        }
        Stmt::IfLet {
            then, otherwise, ..
        } => {
            block_awaits(&then.stmts) || otherwise.as_ref().is_some_and(|b| block_awaits(&b.stmts))
        }
        Stmt::ForQuery { body, .. }
        | Stmt::ForRange { body, .. }
        | Stmt::While { body, .. }
        | Stmt::AtThis(body)
        | Stmt::Positioned(_, body)
        | Stmt::In(_, body)
        | Stmt::Anchored(_, body) => block_awaits(&body.stmts),
        Stmt::Summon { body, .. } | Stmt::Attach { body, .. } => {
            body.as_ref().is_some_and(|b| block_awaits(&b.stmts))
        }
        _ => false,
    }
}

pub(super) fn block_awaits(stmts: &[Stmt]) -> bool {
    stmts.iter().any(stmt_awaits)
}

/// A span for a block statement, for diagnostics.
fn block_span(stmt: &Stmt) -> Span {
    match stmt {
        Stmt::IfLet { name, .. } | Stmt::ForQuery { name, .. } => name.span,
        Stmt::AtThis(body)
        | Stmt::Positioned(_, body)
        | Stmt::In(_, body)
        | Stmt::Anchored(_, body) => body.span,
        Stmt::Summon { span, .. } => *span,
        Stmt::Return(_, span)
        | Stmt::AwaitTime(_, span)
        | Stmt::Command(_, span)
        | Stmt::Unchecked(_, span)
        | Stmt::Break(span)
        | Stmt::Continue(span)
        | Stmt::Attach { span, .. }
        | Stmt::Detach { span, .. } => *span,
        Stmt::If { cond, .. } | Stmt::While { cond, .. } => cond.span(),
        Stmt::ForRange { name, .. } => name.span,
        Stmt::Local { name, .. } | Stmt::Let { name, .. } => name.span,
        Stmt::Assign { value, .. } => value.span(),
        Stmt::Expr(expr) | Stmt::AwaitUntil(expr) | Stmt::Start(expr) | Stmt::Cancel(expr) => {
            expr.span()
        }
    }
}

/// The names that must live per entity: those mentioned after the first
/// `await` of the function, or anywhere in a loop that awaits, including
/// the counter of such a loop. Returns whether an await was seen.
fn names_after_await(stmts: &[Stmt], mut after: bool, out: &mut HashSet<String>) -> bool {
    for stmt in stmts {
        match stmt {
            Stmt::AwaitTime(..) => after = true,
            Stmt::AwaitUntil(cond) => {
                // Rechecked at every resume.
                names_in_expr(cond, out);
                after = true;
            }
            Stmt::While { cond, body } => {
                if after || block_awaits(&body.stmts) {
                    names_in_expr(cond, out);
                    names_in_block(&body.stmts, out);
                    after = true;
                }
            }
            Stmt::ForRange {
                name,
                from,
                to,
                body,
            } => {
                if after || block_awaits(&body.stmts) {
                    out.insert(name.name.clone());
                    names_in_expr(from, out);
                    names_in_expr(to, out);
                    names_in_block(&body.stmts, out);
                    after = true;
                }
            }
            Stmt::If {
                cond,
                then,
                otherwise,
            } => {
                if after {
                    names_in_expr(cond, out);
                }
                let after_then = names_after_await(&then.stmts, after, out);
                let after_else = match otherwise {
                    Some(block) => names_after_await(&block.stmts, after, out),
                    None => after,
                };
                after = after_then || after_else;
            }
            other => {
                if after {
                    names_in_stmt(other, out);
                }
                if stmt_awaits(other) {
                    after = true;
                }
            }
        }
    }
    after
}

pub(super) fn names_in_block(stmts: &[Stmt], out: &mut HashSet<String>) {
    for stmt in stmts {
        names_in_stmt(stmt, out);
    }
}

/// Every name an expression of the statement mentions, blocks included.
fn names_in_stmt(stmt: &Stmt, out: &mut HashSet<String>) {
    match stmt {
        Stmt::Local { name, init, .. } => {
            out.insert(name.name.clone());
            names_in_expr(init, out);
        }
        Stmt::Let { name, init } => {
            out.insert(name.name.clone());
            names_in_expr(init, out);
        }
        Stmt::Assign { place, value, .. } => {
            names_in_expr(place, out);
            names_in_expr(value, out);
        }
        Stmt::Expr(expr) | Stmt::AwaitUntil(expr) | Stmt::Start(expr) | Stmt::Cancel(expr) => {
            names_in_expr(expr, out)
        }
        Stmt::If {
            cond,
            then,
            otherwise,
        } => {
            names_in_expr(cond, out);
            names_in_block(&then.stmts, out);
            if let Some(block) = otherwise {
                names_in_block(&block.stmts, out);
            }
        }
        Stmt::IfLet {
            name,
            value,
            then,
            otherwise,
            ..
        } => {
            out.insert(name.name.clone());
            names_in_expr(value, out);
            names_in_block(&then.stmts, out);
            if let Some(block) = otherwise {
                names_in_block(&block.stmts, out);
            }
        }
        Stmt::ForQuery {
            name, query, body, ..
        } => {
            out.insert(name.name.clone());
            names_in_expr(query, out);
            names_in_block(&body.stmts, out);
        }
        Stmt::ForRange {
            name,
            from,
            to,
            body,
        } => {
            out.insert(name.name.clone());
            names_in_expr(from, out);
            names_in_expr(to, out);
            names_in_block(&body.stmts, out);
        }
        Stmt::While { cond, body } => {
            names_in_expr(cond, out);
            names_in_block(&body.stmts, out);
        }
        Stmt::AtThis(body)
        | Stmt::Positioned(_, body)
        | Stmt::In(_, body)
        | Stmt::Anchored(_, body) => names_in_block(&body.stmts, out),
        Stmt::Summon { body, .. } | Stmt::Attach { body, .. } => {
            if let Some(block) = body {
                names_in_block(&block.stmts, out);
            }
        }
        Stmt::Return(value, _) => {
            if let Some(expr) = value {
                names_in_expr(expr, out);
            }
        }
        Stmt::Command(command, _) => {
            for splice in &command.splices {
                names_in_expr(&splice.expr, out);
            }
        }
        Stmt::AwaitTime(..)
        | Stmt::Unchecked(..)
        | Stmt::Break(_)
        | Stmt::Continue(_)
        | Stmt::Detach { .. } => {}
    }
}

fn names_in_expr(expr: &Expr, out: &mut HashSet<String>) {
    match expr {
        Expr::Name(ident) => {
            out.insert(ident.name.clone());
        }
        Expr::Field { base, .. } => names_in_expr(base, out),
        Expr::Index { base, index, .. } => {
            names_in_expr(base, out);
            names_in_expr(index, out);
        }
        Expr::Call { callee, args, .. } => {
            names_in_expr(callee, out);
            for arg in args {
                names_in_expr(arg, out);
            }
        }
        Expr::Unary { expr, .. } | Expr::Old(expr, _) | Expr::Dyn(expr, _) => {
            names_in_expr(expr, out)
        }
        Expr::Binary { lhs, rhs, .. } => {
            names_in_expr(lhs, out);
            names_in_expr(rhs, out);
        }
        Expr::Selector { args, .. } => {
            for arg in args {
                match arg {
                    SelectorArg::Compare { value, .. } => names_in_expr(value, out),
                    SelectorArg::Between { low, high, .. } => {
                        names_in_expr(low, out);
                        names_in_expr(high, out);
                    }
                    _ => {}
                }
            }
        }
        Expr::CommandResult { command, .. } => {
            for splice in &command.splices {
                names_in_expr(&splice.expr, out);
            }
        }
        Expr::Int(..) | Expr::Float(..) | Expr::Bool(..) | Expr::Str(..) | Expr::This(_) => {}
    }
}
