//! Statement checking: scopes, assignments, the row at each statement, and
//! the rules of forks, context blocks, coroutines and constructors.

use super::expr::bounds_dimension;
use super::symbols::resolve_type;
use super::*;
use crate::types::Multiplicity;

impl Checker {
    /// Check a block in a new scope; returns the row that holds after it.
    pub(super) fn block(&mut self, cx: &mut FnCtx, row: Row, block: &Block) -> Row {
        cx.push();
        let mut row = row;
        for stmt in &block.stmts {
            row = self.stmt(cx, row, stmt);
        }
        cx.pop();
        row
    }

    fn stmt(&mut self, cx: &mut FnCtx, row: Row, stmt: &Stmt) -> Row {
        match stmt {
            Stmt::Local {
                location,
                name,
                ty,
                init,
            } => {
                self.local(cx, &row, *location, name, ty.as_ref(), init);
                row
            }
            Stmt::Let { name, init } => {
                self.let_stmt(cx, &row, name, init);
                row
            }
            Stmt::Assign { place, op, value } => {
                self.assign(cx, &row, place, *op, value);
                row
            }
            Stmt::Expr(expr) => {
                if !matches!(expr, Expr::Call { .. }) {
                    self.error(
                        Diagnostic::error("this expression does nothing")
                            .with_label(expr.span(), "unused value")
                            .with_help("assign it, or call a function"),
                    );
                }
                self.expr(cx, &row, expr);
                row
            }
            Stmt::If {
                cond,
                then,
                otherwise,
            } => {
                self.expect_type(cx, &row, cond, &Ty::Bool, "`if`");
                let after_then = self.block(cx, row.clone(), then);
                let after_else = match otherwise {
                    Some(block) => self.block(cx, row.clone(), block),
                    None => row.clone(),
                };
                meet(&after_then, &after_else)
            }
            Stmt::IfLet {
                name,
                value,
                at,
                then,
                otherwise,
            } => {
                self.binding_body(cx, &row, name, value, *at, then, Multiplicity::Optional);
                if let Some(block) = otherwise {
                    self.block(cx, row.clone(), block);
                }
                row
            }
            Stmt::ForQuery {
                name,
                query,
                at,
                body,
            } => {
                self.binding_body(cx, &row, name, query, *at, body, Multiplicity::Many);
                row
            }
            Stmt::ForRange {
                name,
                from,
                to,
                body,
            } => {
                self.expect_type(cx, &row, from, &Ty::Int, "a range bound");
                self.expect_type(cx, &row, to, &Ty::Int, "a range bound");
                cx.push();
                cx.declare(
                    &name.name,
                    Binding::Local {
                        ty: Ty::Int,
                        location: Location::Score,
                        assignable: false,
                    },
                );
                cx.loops.push(LoopEntry {
                    fork: false,
                    awaits: awaits(&body.stmts),
                });
                let after = self.block(cx, row.clone(), body);
                cx.loops.pop();
                cx.pop();
                meet(&row, &after)
            }
            Stmt::While { cond, body } => {
                self.expect_type(cx, &row, cond, &Ty::Bool, "`while`");
                cx.loops.push(LoopEntry {
                    fork: false,
                    awaits: awaits(&body.stmts),
                });
                let after = self.block(cx, row.clone(), body);
                cx.loops.pop();
                meet(&row, &after)
            }
            Stmt::Break(span) => {
                self.loop_exit(cx, *span, "break");
                row
            }
            Stmt::Continue(span) => {
                self.loop_exit(cx, *span, "continue");
                row
            }
            Stmt::Attach { class, body, span } => {
                self.attach(cx, &row, class, body.as_ref(), *span);
                row
            }
            Stmt::Detach { class, span } => {
                self.detach(cx, &row, class, *span);
                row
            }
            Stmt::AtThis(body) => {
                match row.enter_at_this() {
                    Some(inner) => {
                        cx.block_depth += 1;
                        self.block(cx, inner, body);
                        cx.block_depth -= 1;
                    }
                    None => self.error_at(
                        body.span,
                        format!("`at this` needs an executor, but `{}` has none", cx.name),
                        "block",
                    ),
                }
                row
            }
            Stmt::Positioned(coords, body) => {
                let relative = coords
                    .iter()
                    .any(|coord| !matches!(coord, Coord::Absolute(_)));
                if relative && row.at < At::Some {
                    self.error(
                        Diagnostic::error(format!(
                            "`positioned` with `~` or `^` needs a position, but `{}` has none",
                            cx.name
                        ))
                        .with_label(body.span, "block")
                        .with_help("use absolute coordinates, or a function that declares `at`"),
                    );
                }
                cx.block_depth += 1;
                self.block(cx, row.enter_at(), body);
                cx.block_depth -= 1;
                row
            }
            Stmt::In(dim, body) => {
                cx.block_depth += 1;
                self.block(cx, row.enter_in(dim.render()), body);
                cx.block_depth -= 1;
                row
            }
            Stmt::Anchored(_, body) => {
                if row.this == This::None {
                    self.error_at(
                        body.span,
                        format!("`anchored` needs an executor, but `{}` has none", cx.name),
                        "block",
                    );
                }
                cx.block_depth += 1;
                self.block(cx, row.clone(), body);
                cx.block_depth -= 1;
                row
            }
            Stmt::Summon { class, body, span } => {
                self.summon(cx, &row, class, body.as_ref(), *span);
                row
            }
            Stmt::Return(value, span) => {
                self.return_stmt(cx, &row, value.as_ref(), *span);
                row
            }
            Stmt::AwaitTime(_, span) => self.await_stmt(cx, row, *span, None),
            Stmt::AwaitUntil(cond) => {
                let span = cond.span();
                self.await_stmt(cx, row, span, Some(cond))
            }
            Stmt::AwaitCall(call) => {
                // The position rules of `await`, then the call as an
                // inlined coroutine.
                let after = self.await_stmt(cx, row.clone(), call.span(), None);
                self.call_stmt(cx, &row, call, CallMode::Await);
                after
            }
            Stmt::Start(call) => {
                self.call_stmt(cx, &row, call, CallMode::Start);
                row
            }
            Stmt::Cancel(call) => {
                self.call_stmt(cx, &row, call, CallMode::Cancel);
                row
            }
            Stmt::Command(command, span) => {
                self.command(cx, &row, command, *span);
                row
            }
            Stmt::Unchecked(..) => row,
        }
    }

    fn local(
        &mut self,
        cx: &mut FnCtx,
        row: &Row,
        location: Location,
        name: &Ident,
        ty: Option<&TypeExpr>,
        init: &Expr,
    ) {
        let init_ty = self.expr(cx, row, init);
        let declared = match ty {
            None => None,
            Some(ty) => match resolve_type(&self.symbols, ty) {
                Ok(ty) => Some(ty),
                Err(message) => {
                    self.error_at(name.span, message, "type");
                    None
                }
            },
        };
        let ty = match (declared, init_ty) {
            (Some(declared), Some(given)) => {
                if declared != given {
                    let (d, g) = (self.render(&declared), self.render(&given));
                    self.error_at(
                        init.span(),
                        format!(
                            "`{}` is declared `{d}`, but the initializer is `{g}`",
                            name.name
                        ),
                        "initializer",
                    );
                }
                declared
            }
            (Some(declared), None) => declared,
            (None, Some(given)) => given,
            (None, None) => Ty::Int,
        };
        if !ty.allowed_in(location) {
            let keyword = match location {
                Location::Score => "score",
                Location::Nbt => "nbt",
                Location::Const => "const",
            };
            let given = self.render(&ty);
            let mut diagnostic =
                Diagnostic::error(format!("`{given}` cannot live in a `{keyword}`"))
                    .with_label(name.span, "variable");
            if ty == Ty::Float && location == Location::Score {
                diagnostic = diagnostic.with_help(
                    "declare it with `nbt`, or convert with `int(...)` for a fixed-point score",
                );
            } else if matches!(ty, Ty::Entity(..)) {
                diagnostic =
                    diagnostic.with_help("entities are not values; name a query with `let`");
            }
            self.error(diagnostic);
        }
        if location == Location::Const && !self.is_constant(cx, init) {
            self.error_at(
                init.span(),
                "a `const` needs a constant initializer",
                "not constant",
            );
        }
        if cx.declared_here(&name.name) {
            self.error_at(
                name.span,
                format!("`{}` is already declared in this block", name.name),
                "second declaration",
            );
        }
        cx.declare(
            &name.name,
            Binding::Local {
                ty,
                location,
                assignable: location != Location::Const,
            },
        );
    }

    fn let_stmt(&mut self, cx: &mut FnCtx, row: &Row, name: &Ident, init: &Expr) {
        let Some(ty) = self.expr(cx, row, init) else {
            return;
        };
        if !matches!(ty, Ty::Entity(..)) {
            let given = self.render(&ty);
            self.error(
                Diagnostic::error(format!(
                    "`let` names a world-side value, but this is `{given}`"
                ))
                .with_label(init.span(), "data")
                .with_help(format!(
                    "write `score {0} = ...`, `nbt {0} = ...` or `const {0} = ...`",
                    name.name
                )),
            );
            return;
        }
        let executor = match init {
            Expr::This(_) => Some(cx.executor),
            Expr::Name(ident) => match cx.lookup(&ident.name) {
                Some(Binding::World { executor, .. }) => *executor,
                _ => None,
            },
            _ => None,
        };
        if cx.declared_here(&name.name) {
            self.error_at(
                name.span,
                format!("`{}` is already declared in this block", name.name),
                "second declaration",
            );
        }
        cx.declare(&name.name, Binding::World { ty, executor });
    }

    /// The type and location of an assignable place.
    fn place(&mut self, cx: &mut FnCtx, row: &Row, place: &Expr) -> Option<(Ty, Location)> {
        match place {
            Expr::Name(ident) => {
                if let Some(binding) = cx.lookup(&ident.name).cloned() {
                    return match binding {
                        Binding::Local {
                            ty,
                            location,
                            assignable: true,
                        } => Some((ty, location)),
                        Binding::Local {
                            location: Location::Const,
                            ..
                        } => {
                            self.error_at(
                                ident.span,
                                format!("`{}` is a constant and cannot be assigned", ident.name),
                                "constant",
                            );
                            None
                        }
                        Binding::Local { .. } => {
                            self.error_at(
                                ident.span,
                                format!("`{}` is a parameter and cannot be assigned", ident.name),
                                "parameter",
                            );
                            None
                        }
                        Binding::World { .. } => {
                            self.error_at(
                                ident.span,
                                format!(
                                    "`{}` names a world-side value and cannot be assigned",
                                    ident.name
                                ),
                                "name",
                            );
                            None
                        }
                    };
                }
                if let This::Entity(class) = row.this
                    && let Some(field) = self.symbols.field(class, &ident.name).cloned()
                {
                    return Some((field.ty, field_location(field.kind)));
                }
                if let Some(global) = self.symbols.global_named(&ident.name).cloned() {
                    return Some((global.ty, global.location));
                }
                if self.symbols.const_named(&ident.name).is_some() {
                    self.error_at(
                        ident.span,
                        format!("`{}` is a constant and cannot be assigned", ident.name),
                        "constant",
                    );
                    return None;
                }
                self.error_at(
                    ident.span,
                    format!("unknown name `{}`", ident.name),
                    "unknown",
                );
                None
            }
            Expr::Field { base, name } => {
                let base_ty = self.expr(cx, row, base)?;
                let Ty::Entity(class, Multiplicity::One) = base_ty else {
                    self.error(
                        Diagnostic::error(format!(
                            "`{}` can only be assigned on one entity",
                            name.name
                        ))
                        .with_label(name.span, "field")
                        .with_help("bind the entity first with `for` or `if let`"),
                    );
                    return None;
                };
                match self.symbols.field(class, &name.name).cloned() {
                    Some(field) => Some((field.ty, field_location(field.kind))),
                    None => {
                        let class_name = self.class_name(class);
                        self.error_at(
                            name.span,
                            format!("`{class_name}` has no field `{}`", name.name),
                            "unknown field",
                        );
                        None
                    }
                }
            }
            other => {
                self.error_at(
                    other.span(),
                    "cannot assign to this expression",
                    "not a place",
                );
                None
            }
        }
    }

    fn assign(&mut self, cx: &mut FnCtx, row: &Row, place: &Expr, op: AssignOp, value: &Expr) {
        let target = self.place(cx, row, place);
        let value_ty = self.expr(cx, row, value);
        let (Some((ty, _)), Some(value_ty)) = (target, value_ty) else {
            return;
        };
        if ty != value_ty {
            let (wanted, given) = (self.render(&ty), self.render(&value_ty));
            self.error_at(
                value.span(),
                format!("cannot assign `{given}` to a `{wanted}`"),
                "value",
            );
            return;
        }
        if op != AssignOp::Set && !ty.is_numeric() {
            let given = self.render(&ty);
            self.error_at(
                value.span(),
                format!("arithmetic assignment needs a number, but this is `{given}`"),
                "value",
            );
        }
    }

    /// `for b in q [at b] { ... }` and `if let b = r [at b] { ... }`: the body
    /// runs as the bound entity.
    #[allow(clippy::too_many_arguments)]
    fn binding_body(
        &mut self,
        cx: &mut FnCtx,
        row: &Row,
        name: &Ident,
        value: &Expr,
        at: bool,
        body: &Block,
        expected: Multiplicity,
    ) {
        let what = if expected == Multiplicity::Many {
            "`for`"
        } else {
            "`if let`"
        };
        let class = match self.expr(cx, row, value) {
            Some(Ty::Entity(class, multiplicity)) => {
                if multiplicity != expected {
                    let diagnostic = match (expected, multiplicity) {
                        (Multiplicity::Optional, Multiplicity::Many) => Diagnostic::error(
                            "`if let` binds zero or one entity, but this is a query",
                        )
                        .with_help("iterate it with `for`, or add `limit = 1`"),
                        (Multiplicity::Many, Multiplicity::Optional) => Diagnostic::error(
                            "`for` iterates a query, but this is zero or one entity",
                        )
                        .with_help("bind it with `if let`"),
                        _ => Diagnostic::error(format!(
                            "{what} needs a query or a relation, not the executor itself"
                        )),
                    };
                    self.error(diagnostic.with_label(value.span(), "here"));
                }
                class
            }
            Some(other) => {
                let given = self.render(&other);
                self.error_at(
                    value.span(),
                    format!("{what} needs entities, but this is `{given}`"),
                    "here",
                );
                self.symbols.entity()
            }
            None => self.symbols.entity(),
        };
        let inner = if at {
            row.enter_as_at(class, bounds_dimension(value))
        } else {
            row.enter_as(class)
        };
        cx.push();
        let saved = cx.executor;
        let id = cx.enter_executor();
        cx.declare(
            &name.name,
            Binding::World {
                ty: Ty::Entity(class, Multiplicity::One),
                executor: Some(id),
            },
        );
        // A fork may run for several entities, so nothing leaves it; the
        // body of an `if let` runs for one, so a `return` may (D18).
        if expected == Multiplicity::Many {
            cx.fork_depth += 1;
            cx.loops.push(LoopEntry {
                fork: true,
                awaits: awaits(&body.stmts),
            });
            self.block(cx, inner, body);
            cx.loops.pop();
            cx.fork_depth -= 1;
        } else {
            cx.binding_depth += 1;
            self.block(cx, inner, body);
            cx.binding_depth -= 1;
        }
        cx.executor = saved;
        cx.pop();
    }

    /// `break` and `continue`: inside a loop; `break` not in a fork, whose
    /// other iterations run regardless; neither in a loop that awaits.
    fn loop_exit(&mut self, cx: &mut FnCtx, span: Span, word: &str) {
        let Some(entry) = cx.loops.last().copied() else {
            self.error(
                Diagnostic::error(format!("`{word}` is only allowed inside a loop"))
                    .with_label(span, "here"),
            );
            return;
        };
        if word == "break" && entry.fork {
            self.error(
                Diagnostic::error("`break` cannot stop a fork")
                    .with_label(span, "inside `for b in q { }`")
                    .with_note("the other entities' iterations run regardless of this one")
                    .with_help("`continue` skips the rest of this iteration; a flag score can skip the others"),
            );
            return;
        }
        if entry.awaits {
            self.error(
                Diagnostic::error(format!("`{word}` is not supported in a loop that awaits"))
                    .with_label(span, "here")
                    .with_note("the loop is split into continuations at each `await`"),
            );
        }
    }

    /// `attach T { ... }`: the executor becomes a `T` when its vanilla type
    /// matches and it is not one yet (design 3.3, D18). The body runs as
    /// the same entity, so the position is unchanged.
    fn attach(
        &mut self,
        cx: &mut FnCtx,
        row: &Row,
        class: &Ident,
        body: Option<&Block>,
        span: Span,
    ) {
        let Some(id) = self.symbols.class_named(&class.name) else {
            self.error_at(
                class.span,
                format!("unknown entity class `{}`", class.name),
                "unknown",
            );
            return;
        };
        let Some(vanilla) = self.symbols.vanilla_type(id).map(str::to_owned) else {
            self.error(
                Diagnostic::error(format!(
                    "`{}` has no vanilla entity type to match",
                    class.name
                ))
                .with_label(class.span, "class")
                .with_help(format!(
                    "give it or a parent a vanilla type: `entity {} : minecraft:marker`",
                    class.name
                )),
            );
            return;
        };
        match row.this {
            This::None => {
                self.error(
                    Diagnostic::error(format!(
                        "`attach` needs an executor, but `{}` has none",
                        cx.name
                    ))
                    .with_label(span, "here")
                    .with_help(format!(
                        "attach inside a binding: `for p in @a {{ attach {} }}`",
                        class.name
                    )),
                );
            }
            This::Entity(current) => {
                if let Some(have) = self.symbols.vanilla_type(current)
                    && have != vanilla
                {
                    let current_name = self.class_name(current);
                    self.error(
                        Diagnostic::error(format!(
                            "`attach {}` can never apply: the executor is a `{current_name}`, a `{have}`, and `{}` is a `{vanilla}`",
                            class.name, class.name
                        ))
                        .with_label(span, "here"),
                    );
                }
            }
        }
        let Some(body) = body else { return };
        let inner = Row {
            this: This::Entity(id),
            at: row.at,
            dim: row.dim.clone(),
        };
        cx.push();
        cx.block_depth += 1;
        self.block(cx, inner, body);
        cx.block_depth -= 1;
        cx.pop();
    }

    /// `detach T`: the executor stops being a `T`.
    fn detach(&mut self, cx: &mut FnCtx, row: &Row, class: &Ident, span: Span) {
        if self.symbols.class_named(&class.name).is_none() {
            self.error_at(
                class.span,
                format!("unknown entity class `{}`", class.name),
                "unknown",
            );
            return;
        }
        if row.this == This::None {
            self.error(
                Diagnostic::error(format!(
                    "`detach` needs an executor, but `{}` has none",
                    cx.name
                ))
                .with_label(span, "here"),
            );
        }
    }

    fn summon(
        &mut self,
        cx: &mut FnCtx,
        row: &Row,
        class: &Ident,
        body: Option<&Block>,
        span: Span,
    ) {
        let Some(id) = self.symbols.class_named(&class.name) else {
            self.error_at(
                class.span,
                format!("unknown entity class `{}`", class.name),
                "unknown",
            );
            return;
        };
        if self.symbols.vanilla_type(id).is_none() {
            self.error(
                Diagnostic::error(format!(
                    "`{}` has no vanilla entity type to summon",
                    class.name
                ))
                .with_label(class.span, "class")
                .with_help(format!(
                    "give it or a parent a vanilla type: `entity {} : minecraft:marker`",
                    class.name
                )),
            );
        }
        if row.at < At::Some {
            self.error(
                Diagnostic::error(format!("`summon` needs a position, but `{}` has none", cx.name))
                    .with_label(span, "here")
                    .with_help("declare `at` on the function, or summon inside `at this { ... }` or `positioned ... { ... }`"),
            );
        }
        let Some(body) = body else { return };
        let inner = Row {
            this: This::Entity(id),
            at: At::This,
            dim: row.dim.clone(),
        };
        cx.push();
        let saved = cx.executor;
        cx.enter_executor();
        cx.fork_depth += 1;
        self.block(cx, inner, body);
        cx.fork_depth -= 1;
        cx.executor = saved;
        cx.pop();
    }

    fn return_stmt(&mut self, cx: &mut FnCtx, row: &Row, value: Option<&Expr>, span: Span) {
        if cx.fork_depth > 0 {
            self.error(
                Diagnostic::error("`return` cannot leave a fork")
                    .with_label(span, "inside a body that runs as another entity")
                    .with_help("set a flag score in the body and `return` after the block"),
            );
        }
        match (cx.ret.clone(), value) {
            (Some(ty), Some(value)) => self.expect_type(cx, row, value, &ty, "the return value"),
            (Some(ty), None) => {
                let wanted = self.render(&ty);
                self.error_at(
                    span,
                    format!(
                        "`{}` returns `{wanted}`, so `return` needs a value",
                        cx.name
                    ),
                    "here",
                );
            }
            (None, Some(value)) => {
                self.expr(cx, row, value);
                self.error_at(
                    value.span(),
                    format!("`{}` returns nothing", cx.name),
                    "value",
                );
            }
            (None, None) => {}
        }
    }

    fn await_stmt(&mut self, cx: &mut FnCtx, row: Row, span: Span, cond: Option<&Expr>) -> Row {
        if !cx.is_async {
            self.error(
                Diagnostic::error(format!(
                    "`await` is only allowed in an `async fn`, and `{}` is not async",
                    cx.name
                ))
                .with_label(span, "here"),
            );
            if let Some(cond) = cond {
                self.expr(cx, &row, cond);
            }
            return row;
        }
        if cx.fork_depth > 0 || cx.binding_depth > 0 {
            self.error(
                Diagnostic::error("`await` is only allowed where `this` is the coroutine's owner")
                    .with_label(span, "inside a body that runs as another entity")
                    .with_help("to wait per entity, start a coroutine on it: `start b.phase2()`"),
            );
        }
        if cx.block_depth > 0 {
            self.error(
                Diagnostic::error("`await` cannot be inside `at this`, `positioned`, `in` or `anchored`")
                    .with_label(span, "here")
                    .with_note("the block's context does not survive the wait; after it, only the owner's own position is left"),
            );
        }
        if let Some(cond) = cond {
            self.expect_type(cx, &row, cond, &Ty::Bool, "`await until`");
        }
        cx.row_after_await()
    }

    fn call_stmt(&mut self, cx: &mut FnCtx, row: &Row, call: &Expr, mode: CallMode) {
        match call {
            Expr::Call { callee, args, span } => {
                self.call(cx, row, callee, args, *span, mode);
            }
            other => {
                self.error_at(other.span(), "expected a call", "not a call");
            }
        }
    }
}

/// Whether a block, or a block inside it, awaits.
fn awaits(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|stmt| match stmt {
        Stmt::AwaitTime(..) | Stmt::AwaitUntil(_) | Stmt::AwaitCall(_) => true,
        Stmt::If {
            then, otherwise, ..
        }
        | Stmt::IfLet {
            then, otherwise, ..
        } => awaits(&then.stmts) || otherwise.as_ref().is_some_and(|b| awaits(&b.stmts)),
        Stmt::ForQuery { body, .. }
        | Stmt::ForRange { body, .. }
        | Stmt::While { body, .. }
        | Stmt::AtThis(body)
        | Stmt::Positioned(_, body)
        | Stmt::In(_, body)
        | Stmt::Anchored(_, body) => awaits(&body.stmts),
        Stmt::Summon { body, .. } | Stmt::Attach { body, .. } => {
            body.as_ref().is_some_and(|b| awaits(&b.stmts))
        }
        _ => false,
    })
}

fn field_location(kind: FieldKind) -> Location {
    match kind {
        FieldKind::Score | FieldKind::Tag => Location::Score,
        FieldKind::Nbt => Location::Nbt,
    }
}
