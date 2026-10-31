//! Statements: assignments, forks, loops, context blocks, constructors and
//! coroutines.

use super::expr::{CallMode, Place, Value, World, add, operation, set};
use super::*;
use crate::mir::Cond;
use crate::syntax::ast::{AssignOp, BinaryOp};

impl Lowerer<'_> {
    pub(super) fn block(&mut self, fx: &mut FnLower, block: &Block) -> Lowered<()> {
        fx.push();
        let mut result = Ok(());
        for stmt in &block.stmts {
            if let Err(Failed) = self.stmt(fx, stmt) {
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

    fn stmt(&mut self, fx: &mut FnLower, stmt: &Stmt) -> Lowered<()> {
        match stmt {
            Stmt::Local {
                location,
                name,
                ty: _,
                init,
            } => match location {
                Location::Const => {
                    let Some(value) = self.const_int(Some(fx), init) else {
                        return Err(self.unsupported(init.span(), "a non-integer constant"));
                    };
                    fx.declare(&name.name, Var::Const(value));
                    Ok(())
                }
                Location::Score => {
                    let register = fx.local(&name.name);
                    self.lower_into(fx, &register, init)?;
                    fx.declare(&name.name, Var::Score(register));
                    Ok(())
                }
                Location::Nbt => Err(self.unsupported(name.span, "an `nbt` local")),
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
                if let Expr::Name(name) = &**callee
                    && name.name == "swap"
                    && fx.lookup("swap").is_none()
                {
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
                if self.is_builtin_name(fx, callee) {
                    self.value(fx, expr)?;
                    return Ok(());
                }
                let command = self.call(fx, callee, args, *span, CallMode::Plain)?;
                fx.emit(command);
                Ok(())
            }
            Stmt::If {
                cond,
                then,
                otherwise,
            } => {
                let test = self.test(fx, cond)?;
                let before = fx.returns;
                let then_commands = self.body(fx, then)?;
                match otherwise {
                    None => {
                        let row = self.row_here(fx);
                        wrap(self, fx, test.modifiers(), then_commands, row);
                        self.propagate_return(fx, before);
                        Ok(())
                    }
                    Some(otherwise) => {
                        let else_commands = self.body(fx, otherwise)?;
                        let flag = fx.temp();
                        let text = format!(
                            "execute store success score {} {}",
                            flag.render(),
                            test.modifiers()
                                .iter()
                                .map(super::expr::render_modifier)
                                .collect::<Vec<_>>()
                                .join(" ")
                        );
                        if test.conds.is_empty() {
                            fx.emit(set(&flag, 1));
                        } else {
                            fx.emit(Command::raw(text));
                        }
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
                        self.propagate_return(fx, before);
                        Ok(())
                    }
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
                let then_commands = self.fork_body(fx, name, class, then)?;
                match otherwise {
                    None => {
                        self.fork(fx, modifiers, then_commands, class, *at);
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
                        let else_commands = self.body(fx, otherwise)?;
                        let row = self.row_here(fx);
                        wrap(
                            self,
                            fx,
                            vec![Modifier::If(matches_zero(&flag))],
                            else_commands,
                            row,
                        );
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
                let mut modifiers = world.modifiers();
                if *at {
                    modifiers.push(Modifier::At("@s".to_owned()));
                }
                let class = self.class_of(query);
                let commands = self.fork_body(fx, name, class, body)?;
                self.fork(fx, modifiers, commands, class, *at);
                Ok(())
            }
            Stmt::ForRange {
                name,
                from,
                to,
                body,
            } => {
                let counter = fx.local(&name.name);
                self.lower_into(fx, &counter, from)?;
                let bound = match self.const_int(Some(fx), to) {
                    Some(value) => Value::Const(value),
                    None => Value::Score(self.score(fx, to)?),
                };
                fx.push();
                fx.declare(&name.name, Var::Score(counter.clone()));
                let before = fx.returns;
                let (result, mut commands) = fx.capture(|fx| self.block(fx, body));
                fx.pop();
                result?;
                let condition = match &bound {
                    Value::Const(value) => Cond::ScoreMatches {
                        holder: counter.holder.clone(),
                        objective: counter.objective.clone(),
                        range: format!("..{}", *value as i64 - 1),
                    },
                    Value::Score(score) => Cond::ScoreCmp {
                        holder: counter.holder.clone(),
                        objective: counter.objective.clone(),
                        op: crate::mir::CmpOp::Lt,
                        other_holder: score.holder.clone(),
                        other_objective: score.objective.clone(),
                    },
                    Value::Test(_) => return Err(Failed),
                };
                let row = self.row_here(fx);
                let path = format!("{}.{}", fx.path, fx.subs);
                fx.subs += 1;
                let id = self.add_function(path, row);
                commands.push(add(&counter, 1));
                commands.push(Command::new(Body::Call(id)).with(Modifier::If(condition.clone())));
                self.set_commands(id, commands);
                fx.emit(Command::new(Body::Call(id)).with(Modifier::If(condition)));
                self.propagate_return(fx, before);
                Ok(())
            }
            Stmt::While { cond, body } => {
                let row = self.row_here(fx);
                let path = format!("{}.{}", fx.path, fx.subs);
                fx.subs += 1;
                let id = self.add_function(path, row);
                let before = fx.returns;
                let (result, mut commands) = fx.capture(|fx| self.block(fx, body));
                result?;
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
                self.propagate_return(fx, before);
                Ok(())
            }
            Stmt::AtThis(body) => {
                let before = fx.returns;
                let commands = self.body(fx, body)?;
                let row = Row {
                    at: At::This,
                    ..self.row_here(fx)
                };
                wrap(self, fx, vec![Modifier::At("@s".to_owned())], commands, row);
                self.propagate_return(fx, before);
                Ok(())
            }
            Stmt::Positioned(coords, body) => {
                let before = fx.returns;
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
                self.propagate_return(fx, before);
                Ok(())
            }
            Stmt::In(dim, body) => {
                let before = fx.returns;
                let commands = self.body(fx, body)?;
                let row = Row {
                    dim: In::Dim(dim.render()),
                    ..self.row_here(fx)
                };
                wrap(self, fx, vec![Modifier::In(dim.render())], commands, row);
                self.propagate_return(fx, before);
                Ok(())
            }
            Stmt::Anchored(anchor, body) => {
                let before = fx.returns;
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
                self.propagate_return(fx, before);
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
                if let Some(body) = body {
                    let saved_this = fx.this;
                    fx.this = Some(id);
                    let lowered = self.body(fx, body);
                    fx.this = saved_this;
                    commands.extend(lowered?);
                }
                let row = Row {
                    this: This::Entity(id),
                    at: At::This,
                    dim: In::Any,
                };
                wrap(self, fx, vec![Modifier::Summon(vanilla)], commands, row);
                Ok(())
            }
            Stmt::Return(value, span) => {
                if let Some(tag) = fx.finish_tag.clone() {
                    fx.emit(Command::raw(format!("tag @s remove {tag}")));
                }
                if fx.depth > 0 {
                    // Inside a block that became a function: store the value,
                    // raise the flag, leave this function; the enclosing ones
                    // check the flag right after their call (design 3.5).
                    if let Some(expr) = value {
                        let Some(ret) = fx.ret.clone() else {
                            return Err(self.error(
                                *span,
                                "`return` with a value needs a return type",
                                "here",
                            ));
                        };
                        self.lower_into(fx, &ret, expr)?;
                    }
                    fx.emit(set(&fx.returned_flag(), 1));
                    fx.emit(Command::new(Body::Return(1)));
                    fx.returns += 1;
                    return Ok(());
                }
                match value {
                    None => fx.emit(Command::new(Body::Return(0))),
                    Some(expr) => match self.value(fx, expr)? {
                        Value::Const(value) => fx.emit(Command::new(Body::Return(value))),
                        Value::Score(score) => fx.emit(Command::new(Body::ReturnRun(Box::new(
                            Command::raw(format!("scoreboard players get {}", score.render())),
                        )))),
                        Value::Test(test) => {
                            let temp = fx.temp();
                            let text = format!(
                                "execute store success score {} {}",
                                temp.render(),
                                test.modifiers()
                                    .iter()
                                    .map(super::expr::render_modifier)
                                    .collect::<Vec<_>>()
                                    .join(" ")
                            );
                            fx.emit(Command::raw(text));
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
            Stmt::Start(call) | Stmt::Cancel(call) => {
                let mode = if matches!(stmt, Stmt::Start(_)) {
                    CallMode::Start
                } else {
                    CallMode::Cancel
                };
                let Expr::Call { callee, args, span } = call else {
                    return Err(Failed);
                };
                let command = self.call(fx, callee, args, *span, mode)?;
                fx.emit(command);
                Ok(())
            }
            Stmt::Command(text, span) => {
                let text = self.splice(fx, text, *span)?;
                fx.emit(Command::raw(text));
                Ok(())
            }
            Stmt::Unchecked(lines, _) => {
                for line in lines {
                    fx.emit(Command::raw(line.clone()));
                }
                Ok(())
            }
        }
    }

    fn is_builtin_name(&self, fx: &FnLower, callee: &Expr) -> bool {
        matches!(callee, Expr::Name(name) if fx.lookup(&name.name).is_none() && crate::check::BUILTIN_FUNCTIONS.contains(&name.name.as_str()))
    }

    /// After a block that may have executed a `return` inside: leave this
    /// function too, with the stored value when there is one.
    fn propagate_return(&mut self, fx: &mut FnLower, returns_before: u32) {
        if fx.returns == returns_before {
            return;
        }
        let body = match &fx.ret {
            Some(ret) => Body::ReturnRun(Box::new(Command::raw(format!(
                "scoreboard players get {}",
                ret.render()
            )))),
            None => Body::Return(1),
        };
        fx.emit(Command::new(body).with(Modifier::If(matches_one(&fx.returned_flag()))));
    }

    /// The row of a sub-function created here: the executor's class, and a
    /// position when the function has one. Only the header comment uses it.
    fn row_here(&self, fx: &FnLower) -> Row {
        Row {
            this: fx.this.map_or(This::None, This::Entity),
            at: At::None,
            dim: In::Any,
        }
    }

    /// The class of an entity expression, from the checker.
    fn class_of(&self, expr: &Expr) -> ClassId {
        match self.checked.types.get(&expr.span()) {
            Some(crate::types::Ty::Entity(class, _)) => *class,
            _ => self.checked.symbols.entity(),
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
        let saved_this = fx.this;
        fx.this = Some(class);
        fx.push();
        fx.declare(&name.name, Var::Alias);
        let result = self.body(fx, body);
        fx.pop();
        fx.this = saved_this;
        result
    }

    /// `execute as ... run <body>`, with loop-invariant register sets hoisted
    /// in front of the fork so that a one-command body can be inlined.
    fn fork(
        &mut self,
        fx: &mut FnLower,
        modifiers: Vec<Modifier>,
        mut commands: Vec<Command>,
        class: ClassId,
        at: bool,
    ) {
        let mut hoisted = Vec::new();
        while let Some(first) = commands.first() {
            let Some(register) = const_register_set(first) else {
                break;
            };
            let written_later = commands[1..]
                .iter()
                .any(|command| writes(command, &register));
            if written_later {
                break;
            }
            hoisted.push(commands.remove(0));
        }
        for command in hoisted {
            fx.emit(command);
        }
        let row = Row {
            this: This::Entity(class),
            at: if at { At::This } else { At::Some },
            dim: In::Any,
        };
        wrap(self, fx, modifiers, commands, row);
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
                    let op = match op {
                        AssignOp::Add => BinaryOp::Add,
                        AssignOp::Sub => BinaryOp::Sub,
                        AssignOp::Mul => BinaryOp::Mul,
                        AssignOp::Div => BinaryOp::Div,
                        _ => BinaryOp::Rem,
                    };
                    let right = self.value(fx, value)?;
                    self.apply(fx, &target, op, right)
                }
            },
            Place::Tag { selector, tag } => {
                if op != AssignOp::Set {
                    return Err(self.error(value.span(), "a tag takes `=` only", "here"));
                }
                match self.value(fx, value)? {
                    Value::Const(0) => {
                        fx.emit(Command::raw(format!("tag {selector} remove {tag}")))
                    }
                    Value::Const(_) => fx.emit(Command::raw(format!("tag {selector} add {tag}"))),
                    Value::Score(score) => {
                        let cond = Cond::ScoreMatches {
                            holder: score.holder.clone(),
                            objective: score.objective.clone(),
                            range: "1".to_owned(),
                        };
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

    /// An `async fn`: the state machine of design 3.8, segments split at the
    /// top-level `await`s.
    pub(super) fn coroutine(
        &mut self,
        fx: &mut FnLower,
        decl: &FnDecl,
        info: &FnInfo,
        start: FnId,
    ) -> Lowered<()> {
        let owner = match info.row.this {
            This::Entity(class) => class,
            This::None => return Err(self.unsupported(decl.name.span, "a global coroutine")),
        };
        // Split at awaits.
        let mut segments: Vec<(Vec<&Stmt>, Option<&Stmt>)> = vec![(Vec::new(), None)];
        for stmt in &decl.body.stmts {
            match stmt {
                Stmt::AwaitTime(..) | Stmt::AwaitUntil(_) => {
                    segments.last_mut().expect("one segment").1 = Some(stmt);
                    segments.push((Vec::new(), None));
                }
                other => segments.last_mut().expect("one segment").0.push(other),
            }
        }
        if segments.len() == 1 {
            // No await: an ordinary function, with its entry checks when debugging.
            if self.profile == Profile::Debug {
                self.entry_checks(fx, decl, info)?;
            }
            fx.finish_tag = Some(format!("co.{}", fx.prefix));
            self.block(fx, &decl.body)?;
            let commands = fx.finish();
            self.set_commands(start, commands);
            return Ok(());
        }
        let symbols = self.checked.symbols.clone();
        let base = fx.path.clone();
        let prefix = fx.prefix.clone();
        let tag = format!("co.{prefix}");
        let pc = Score::new("@s", format!("co.{prefix}.pc"));
        let wake = Score::new("@s", format!("co.{prefix}.wake"));
        let now = Score::register("#now");
        self.objectives.insert(pc.objective.clone());
        self.objectives.insert(wake.objective.clone());
        let scan = {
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
                parts.push(format!("tag={}", class_info.name));
            }
            parts.push(format!("tag={tag}"));
            format!("@{var}[{}]", parts.join(","))
        };
        let resumed_row = Row {
            this: This::Entity(owner),
            at: At::This,
            dim: In::Any,
        };
        let wake_id = self.add_function(format!("{base}.wake"), Row::EMPTY);
        let poll_id = self.add_function(format!("{base}.poll"), Row::EMPTY);
        let resume_id = self.add_function(format!("{base}.resume"), resumed_row.clone());
        let segment_count = segments.len();
        let segment_ids: Vec<FnId> = (0..segment_count)
            .map(|index| {
                if index == 0 {
                    start
                } else {
                    self.add_function(format!("{base}.s{index}"), resumed_row.clone())
                }
            })
            .collect();
        for id in [wake_id, poll_id] {
            let guard = Cond::ScoreCmp {
                holder: wake.holder.clone(),
                objective: wake.objective.clone(),
                op: crate::mir::CmpOp::Le,
                other_holder: now.holder.clone(),
                other_objective: now.objective.clone(),
            };
            let command = Command::new(Body::Call(resume_id))
                .with(Modifier::As(scan.clone()))
                .with(Modifier::At("@s".to_owned()))
                .with(Modifier::If(guard));
            self.set_commands(id, vec![Command::raw(game_time_into(&now)), command]);
        }
        let dispatch: Vec<Command> = (1..segment_count)
            .map(|index| {
                let cond = Cond::ScoreMatches {
                    holder: pc.holder.clone(),
                    objective: pc.objective.clone(),
                    range: index.to_string(),
                };
                Command::new(Body::ReturnRun(Box::new(Command::new(Body::Call(
                    segment_ids[index],
                )))))
                .with(Modifier::If(cond))
            })
            .collect();
        self.set_commands(resume_id, dispatch);

        let mut previous_until: Option<&Expr> = None;
        for (index, (stmts, awaited)) in segments.iter().enumerate() {
            let id = segment_ids[index];
            let path = self.program.function(id).path.clone();
            let mut sx = FnLower::new(&path, Some(owner));
            sx.prefix = prefix.clone();
            sx.finish_tag = Some(tag.clone());
            sx.temps = fx.temps;
            for (name, _) in &info.params {
                sx.declare(
                    name,
                    Var::Score(Score::register(format!("#{prefix}.{name}"))),
                );
            }
            if index == 0 {
                if self.profile == Profile::Debug {
                    self.entry_checks(&mut sx, decl, info)?;
                }
                sx.emit(Command::raw(format!("tag @s add {tag}")));
            } else if self.profile == Profile::Debug {
                self.resume_checks(&mut sx, info)?;
            }
            if let Some(cond) = previous_until {
                // Re-check the condition; if it still fails, wait another tick.
                let wait_id = self.add_function(format!("{path}_wait"), resumed_row.clone());
                self.set_commands(
                    wait_id,
                    vec![
                        Command::raw(game_time_into(&wake)),
                        add(&wake, 1),
                        Command::raw(format!(
                            "schedule function {} 1t replace",
                            self.resource(poll_id)
                        )),
                    ],
                );
                let modifiers = self.refute(&mut sx, cond)?.modifiers();
                let mut retry =
                    Command::new(Body::ReturnRun(Box::new(Command::new(Body::Call(wait_id)))));
                retry.modifiers = modifiers;
                sx.emit(retry);
            }
            sx.push();
            for stmt in stmts {
                self.stmt(&mut sx, stmt)?;
            }
            sx.pop();
            match awaited {
                Some(Stmt::AwaitTime(ticks, _)) => {
                    sx.emit(set(&pc, index as i32 + 1));
                    sx.emit(Command::raw(game_time_into(&wake)));
                    sx.emit(add(&wake, *ticks as i32));
                    sx.emit(Command::raw(format!(
                        "schedule function {} {ticks}t append",
                        self.resource(wake_id)
                    )));
                    previous_until = None;
                }
                Some(Stmt::AwaitUntil(cond)) => {
                    sx.emit(set(&pc, index as i32 + 1));
                    sx.emit(Command::raw(game_time_into(&wake)));
                    sx.emit(add(&wake, 1));
                    sx.emit(Command::raw(format!(
                        "schedule function {} 1t replace",
                        self.resource(poll_id)
                    )));
                    previous_until = Some(cond);
                }
                Some(_) => unreachable!("only awaits split segments"),
                None => {
                    sx.emit(Command::raw(format!("tag @s remove {tag}")));
                }
            }
            fx.temps = sx.temps;
            let commands = sx.finish();
            self.set_commands(id, commands);
        }
        Ok(())
    }
}

/// `scoreboard players set #register seam <int>`: the register it writes.
fn const_register_set(command: &Command) -> Option<String> {
    if !command.modifiers.is_empty() {
        return None;
    }
    let Body::Raw(text) = &command.body else {
        return None;
    };
    let mut words = text.split_whitespace();
    if words.next() != Some("scoreboard")
        || words.next() != Some("players")
        || words.next() != Some("set")
    {
        return None;
    }
    let holder = words.next()?;
    let objective = words.next()?;
    let value = words.next()?;
    if holder.starts_with('#')
        && objective == OBJECTIVE
        && value.parse::<i64>().is_ok()
        && words.next().is_none()
    {
        Some(holder.to_owned())
    } else {
        None
    }
}

/// Whether a command mentions the register at all (conservative).
fn writes(command: &Command, register: &str) -> bool {
    match &command.body {
        Body::Raw(text) => text.split_whitespace().any(|word| word == register),
        Body::ReturnRun(inner) => writes(inner, register),
        Body::Call(_) | Body::Return(_) | Body::ReturnFail => false,
    }
}

fn matches_one(score: &Score) -> Cond {
    Cond::ScoreMatches {
        holder: score.holder.clone(),
        objective: score.objective.clone(),
        range: "1".to_owned(),
    }
}

fn matches_zero(score: &Score) -> Cond {
    Cond::ScoreMatches {
        holder: score.holder.clone(),
        objective: score.objective.clone(),
        range: "0".to_owned(),
    }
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
