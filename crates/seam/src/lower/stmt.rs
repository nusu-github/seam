//! Statements: assignments, forks, loops, context blocks and constructors.
//! Coroutines are in `coroutine`.

use std::collections::HashSet;

use super::contract::set_cond;
use super::coroutine::names_in_block;
use super::expr::{CallMode, Place, Value, World, add, operation, set};
use super::Marks;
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

    pub(super) fn stmt(&mut self, fx: &mut FnLower, stmt: &Stmt) -> Lowered<()> {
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
                    self.note_objective(&register);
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
                        World::Capture(_) => {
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
                self.call(fx, callee, args, *span, CallMode::Plain, None)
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
                        self.propagate(fx, marks);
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
                // The bound body runs for one entity, so a `return` may
                // leave it (D18): the flag is checked after the call.
                let marks = fx.marks();
                let then_commands = self.fork_body(fx, name, class, then)?;
                match otherwise {
                    None => {
                        self.fork(fx, modifiers, then_commands, class, *at, false);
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
                if self.profile == Profile::Debug
                    && let World::Selector(selector) = &world
                {
                    self.fork_assume_checks(fx, selector)?;
                }
                let mut modifiers = world.modifiers();
                if *at {
                    modifiers.push(Modifier::At("@s".to_owned()));
                }
                let class = self.class_of(query);
                let marks = fx.marks();
                let commands = self.fork_body(fx, name, class, body)?;
                // A `continue` in the body raises the flag and leaves the
                // body function; each iteration starts with the flag
                // cleared, and the fork clears it when it is done.
                let continues = fx.continues > marks.continues;
                self.fork(fx, modifiers, commands, class, *at, continues);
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
                let bound = match self.const_int(Some(fx), to) {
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
                commands.extend(lowered?);
                commands.extend(checks?);
                let row = Row {
                    this: This::Entity(id),
                    at: At::This,
                    dim: In::Any,
                };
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
                commands.extend(lowered?);
                commands.extend(checks?);
                let row = Row {
                    this: This::Entity(id),
                    ..self.row_here(fx)
                };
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
                self.call(fx, callee, args, *span, mode, None)
            }
            Stmt::Command(command, span) => {
                let (text, after) = self.splice(fx, command, *span)?;
                fx.emit(Command::raw(text));
                for command in after {
                    fx.emit(command);
                }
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
    /// After a block's call: leave this function too when the block
    /// raised a flag that the function cannot consume here (design 3.5).
    fn propagate(&mut self, fx: &mut FnLower, marks: Marks) {
        if fx.returns > marks.returns {
            let command = self.return_propagation(fx);
            fx.emit(command);
        }
        if fx.continues > marks.continues {
            fx.emit(
                Command::new(Body::Return(1))
                    .with(Modifier::If(matches_one(&fx.continued_flag()))),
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
                        op: crate::mir::CmpOp::Eq,
                        other_holder: register.holder.clone(),
                        other_objective: register.objective.clone(),
                    }),
                ];
                (name, Var::Capture { register, modifiers })
            })
            .collect()
    }

    /// `execute as ... run <body>`, with loop-invariant register sets hoisted
    /// in front of the fork so that a one-command body can be inlined. With
    /// `clear_continue`, the body starts by clearing the continue flag,
    /// after the hoisting, so that each iteration starts afresh.
    fn fork(
        &mut self,
        fx: &mut FnLower,
        modifiers: Vec<Modifier>,
        mut commands: Vec<Command>,
        class: ClassId,
        at: bool,
        clear_continue: bool,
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
        if clear_continue {
            commands.insert(0, set(&fx.continued_flag(), 0));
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
                    if self.profile == Profile::Debug {
                        // `x op= v` is `x = x op v`, watched like any
                        // other arithmetic.
                        let combined = Expr::Binary {
                            op,
                            lhs: Box::new(place.clone()),
                            rhs: Box::new(value.clone()),
                            span: value.span(),
                        };
                        return self.lower_into(fx, &target, &combined);
                    }
                    let right = self.value(fx, value)?;
                    self.apply(fx, &target, op, right)
                }
            },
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
                            let cond = Cond::ScoreMatches {
                                holder: score.holder.clone(),
                                objective: score.objective.clone(),
                                range: "1".to_owned(),
                            };
                            vec![
                                add_tag.with(Modifier::If(cond.clone())),
                                remove_tag.with(Modifier::Unless(cond)),
                            ]
                        }
                        Value::Test(_) => unreachable!("stored above"),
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
                        let op = match op {
                            AssignOp::Add => BinaryOp::Add,
                            AssignOp::Sub => BinaryOp::Sub,
                            AssignOp::Mul => BinaryOp::Mul,
                            AssignOp::Div => BinaryOp::Div,
                            _ => BinaryOp::Rem,
                        };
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
    // A flag is set only when the body runs: a `return`, `continue` or
    // `break` inside the body must not fire when the fork matches nothing.
    let flag = [".$ret", ".$returned", ".$continued", ".$broke"]
        .iter()
        .any(|suffix| holder.ends_with(suffix));
    if holder.starts_with('#')
        && !flag
        && !objective.is_empty()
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

pub(super) fn matches_one(score: &Score) -> Cond {
    Cond::ScoreMatches {
        holder: score.holder.clone(),
        objective: score.objective.clone(),
        range: "1".to_owned(),
    }
}

pub(super) fn matches_zero(score: &Score) -> Cond {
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
