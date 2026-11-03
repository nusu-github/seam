//! Expression typing: values, selectors, fields, calls and built-ins.

use super::symbols::{BUILTIN_FUNCTIONS, RELATIONS};
use super::*;
use seam_base::ctx::check_call;
use seam_base::types::Multiplicity;
use seam_mc::selector::{DIMENSION_KEYS, FLOAT_KEYS, INT_KEYS, POINT_KEYS, VANILLA_KEYS};

/// Whether `expr` is a selector that matches only entities in the dimension
/// it runs in: an entity it binds is in that dimension, so `at b` stays
/// there (3.2). A relation, a spliced query or an unbounded selector may
/// lead anywhere.
pub(super) fn bounds_dimension(expr: &Expr) -> bool {
    let Expr::Selector { args, .. } = expr else {
        return false;
    };
    args.iter().any(|arg| match arg {
        SelectorArg::Compare { key, .. }
        | SelectorArg::Between { key, .. }
        | SelectorArg::Vanilla { key, .. } => DIMENSION_KEYS.contains(&key.name.as_str()),
        _ => false,
    })
}

impl Checker {
    /// Type an expression and remember the type.
    pub(super) fn expr(&mut self, cx: &mut FnCtx, row: &Row, expr: &Expr) -> Option<Ty> {
        let ty = self.expr_inner(cx, row, expr);
        if let Some(ty) = &ty {
            self.types.insert(expr.span(), ty.clone());
            if let Some(value) = self.fold(cx, expr) {
                self.consts.insert(expr.span(), value);
            }
        }
        ty
    }

    /// The constant value of an expression, if it folds: a `const` local
    /// by its binding, a global `const` by its declaration.
    pub(super) fn fold(&self, cx: &FnCtx, expr: &Expr) -> Option<Const> {
        fold(
            expr,
            &|name| match cx.lookup(name) {
                Some(Binding::Local { value, .. }) => value.clone(),
                Some(Binding::World { .. }) => None,
                None => self.symbols.const_named(name).and_then(|c| c.value.clone()),
            },
            &|prefix, variant| self.variant_value(cx, prefix, variant),
        )
    }

    /// The value of an expression in a constant position (#18): a `const`
    /// initializer, a `const for` bound, a `const if` condition, a
    /// constant splice or selector argument. Folded by the shared
    /// evaluator, recorded at its span for the lowering; an expression
    /// with no value (an overflow, a result that is not finite) is an
    /// error. `None` too when it reads a constant whose value is known only
    /// per copy of a `const for`; the lowering folds it then.
    pub(super) fn const_eval(&mut self, cx: &FnCtx, expr: &Expr) -> Option<Const> {
        let result = eval(
            expr,
            &|name| match cx.lookup(name) {
                Some(Binding::Local { value, .. }) => value.clone(),
                Some(Binding::World { .. }) => None,
                None => self.symbols.const_named(name).and_then(|c| c.value.clone()),
            },
            &|prefix, variant| self.variant_value(cx, prefix, variant),
            &|span| match self.calls.get(&span) {
                Some(CallTarget::Builtin(name)) => Some(*name),
                _ => None,
            },
        );
        match result {
            Ok(value) => {
                self.consts.insert(expr.span(), value.clone());
                Some(value)
            }
            Err(EvalError::Invalid(span, message)) => {
                self.error_at(span, message, "here");
                None
            }
            Err(EvalError::Unknown) => None,
        }
    }

    /// A selector argument or a splice that is a constant: folded by
    /// `const_eval` unless the general folding already has its value.
    pub(super) fn fold_constant(&mut self, cx: &FnCtx, expr: &Expr) {
        if !self.consts.contains_key(&expr.span()) && self.is_constant(cx, expr) {
            self.const_eval(cx, expr);
        }
    }

    /// The value of `Enum.Variant`, when `prefix` names an enum that no
    /// binding in scope shadows and `variant` is one of its variants.
    pub(super) fn variant_value(&self, cx: &FnCtx, prefix: &str, variant: &str) -> Option<Const> {
        if cx.lookup(prefix).is_some() {
            return None;
        }
        let id = self.symbols.enum_named(prefix)?;
        self.symbols.enum_info(id).value(variant).map(Const::Int)
    }

    /// Type an expression and require a type.
    pub(super) fn expect_type(
        &mut self,
        cx: &mut FnCtx,
        row: &Row,
        expr: &Expr,
        expected: &Ty,
        what: &str,
    ) {
        if let Some(ty) = self.expr(cx, row, expr)
            && ty != *expected
        {
            let (wanted, given) = (self.render(expected), self.render(&ty));
            self.error_at(
                expr.span(),
                format!("{what} needs `{wanted}`, but this is `{given}`"),
                format!("`{given}`"),
            );
        }
    }

    fn expr_inner(&mut self, cx: &mut FnCtx, row: &Row, expr: &Expr) -> Option<Ty> {
        match expr {
            Expr::Int(value, span) => {
                if i32::try_from(*value).is_err() {
                    self.error_at(*span, "an integer literal must fit in 32 bits", "too large");
                    return None;
                }
                Some(Ty::Int)
            }
            Expr::Float(..) => Some(Ty::Float),
            Expr::Bool(..) => Some(Ty::Bool),
            Expr::Str(..) => Some(Ty::Str),
            Expr::This(span) => self.this_type(cx, row, *span),
            Expr::Extern { tag, id, span } => {
                let shown = if *tag { format!("#{id}") } else { id.clone() };
                self.error_at(
                    *span,
                    format!("`{shown}` is a function of another pack, not a value"),
                    "not called",
                );
                None
            }
            Expr::Name(ident) => self.name(cx, row, ident),
            Expr::Selector { var, args, span } => self.selector(cx, row, *var, args, *span),
            Expr::Field { base, name } => self.field(cx, row, base, name),
            Expr::Index { base, index, span } => {
                // `rel[Class]`: a relation narrowed to a class (design 3.3,
                // D18); the multiplicity is the relation's.
                if let Expr::Name(ident) = &**index
                    && let Some(class) = self.symbols.class_named(&ident.name)
                {
                    return match self.expr(cx, row, base)? {
                        Ty::Entity(
                            _,
                            multiplicity @ (Multiplicity::Optional | Multiplicity::Many),
                        ) => Some(Ty::Entity(class, multiplicity)),
                        other => {
                            let given = self.render(&other);
                            self.error(
                                Diagnostic::error(format!(
                                    "`[{}]` narrows a relation, but this is `{given}`",
                                    ident.name
                                ))
                                .with_label(*span, "here")
                                .with_help(
                                    "narrow `this.attacker`, `this.vehicle` or another relation",
                                ),
                            );
                            None
                        }
                    };
                }
                self.error_at(
                    *span,
                    "indexing is reserved for a version with list types",
                    "not available",
                );
                None
            }
            Expr::Call { callee, args, span } => {
                self.call(cx, row, callee, args, *span, CallMode::Plain)
            }
            Expr::Unary {
                op,
                expr: inner,
                span,
            } => {
                let ty = self.expr(cx, row, inner)?;
                match op {
                    UnaryOp::Neg if ty.is_numeric() => Some(ty),
                    UnaryOp::Not if ty == Ty::Bool => Some(ty),
                    UnaryOp::Neg => {
                        let given = self.render(&ty);
                        self.error_at(
                            *span,
                            format!("`-` needs a number, but this is `{given}`"),
                            "here",
                        );
                        None
                    }
                    UnaryOp::Not => {
                        let given = self.render(&ty);
                        self.error_at(
                            *span,
                            format!("`!` needs a `bool`, but this is `{given}`"),
                            "here",
                        );
                        None
                    }
                }
            }
            Expr::Binary { op, lhs, rhs, span } => {
                let left = self.expr(cx, row, lhs);
                let right = self.expr(cx, row, rhs);
                let (left, right) = (left?, right?);
                self.binary(*op, left, right, *span)
            }
            Expr::Old(inner, span) => {
                if let Some(field) = self.watched_field(cx) {
                    let names_it = match &**inner {
                        // Not a local of the same name, which hides the field.
                        Expr::Name(name) => name.name == field && cx.lookup(&name.name).is_none(),
                        Expr::Field { base, name } => {
                            matches!(&**base, Expr::This(_)) && name.name == field
                        }
                        _ => false,
                    };
                    if !names_it {
                        self.error_at(
                            *span,
                            format!(
                                "in `on change {field}`, `old` reads `{field}`: only its previous value is kept"
                            ),
                            "here",
                        );
                    } else if cx.fork_depth > 0 || cx.binding_depth > 0 {
                        self.error_at(
                            *span,
                            format!(
                                "`old({field})` is the previous value of the handler's own entity, and another entity is the executor here"
                            ),
                            "here",
                        );
                    }
                } else if cx.clause != Clause::Ensures {
                    self.error_at(
                        *span,
                        "`old` is only allowed in `ensures` and in `on change`",
                        "here",
                    );
                }
                self.expr(cx, row, inner)
            }
            Expr::Dyn(inner, _) => self.expr(cx, row, inner),
            Expr::CommandResult {
                success,
                command,
                span,
            } => {
                self.command(cx, row, command, *span);
                Some(if *success { Ty::Bool } else { Ty::Int })
            }
        }
    }

    /// The field of the `on change` handler being checked.
    fn watched_field(&self, cx: &FnCtx) -> Option<String> {
        let Some(FnRef::Handler(index)) = cx.reference else {
            return None;
        };
        match &self.symbols.handler_meta[index].target {
            HandlerTarget::Change { field } => Some(field.clone()),
            _ => None,
        }
    }

    fn binary(&mut self, op: BinaryOp, left: Ty, right: Ty, span: Span) -> Option<Ty> {
        let symbol = match op {
            BinaryOp::Add => "+",
            BinaryOp::Sub => "-",
            BinaryOp::Mul => "*",
            BinaryOp::Div => "/",
            BinaryOp::Rem => "%",
            BinaryOp::Eq => "==",
            BinaryOp::Ne => "!=",
            BinaryOp::Lt => "<",
            BinaryOp::Le => "<=",
            BinaryOp::Gt => ">",
            BinaryOp::Ge => ">=",
            BinaryOp::And => "&&",
            BinaryOp::Or => "||",
        };
        let ok = match op {
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Rem => {
                (left == right && left.is_numeric()).then(|| left.clone())
            }
            BinaryOp::Eq | BinaryOp::Ne => (left == right
                && matches!(left, Ty::Int | Ty::Float | Ty::Bool | Ty::Str | Ty::Enum(_)))
            .then_some(Ty::Bool),
            BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                (left == right && left.is_numeric()).then_some(Ty::Bool)
            }
            BinaryOp::And | BinaryOp::Or => {
                (left == Ty::Bool && right == Ty::Bool).then_some(Ty::Bool)
            }
        };
        if ok.is_none() {
            let (l, r) = (self.render(&left), self.render(&right));
            let mut diagnostic =
                Diagnostic::error(format!("`{symbol}` cannot combine `{l}` and `{r}`"))
                    .with_label(span, "here");
            if left.is_numeric() && right.is_numeric() {
                diagnostic =
                    diagnostic.with_help("convert one side with `float(...)` or `int(...)`");
            } else if matches!(left, Ty::Enum(_)) || matches!(right, Ty::Enum(_)) {
                diagnostic = diagnostic.with_help(
                    "an enum takes `==`, `!=` and `match`; `int(e)` gives its value for arithmetic",
                );
            }
            self.error(diagnostic);
        }
        ok
    }

    fn this_type(&mut self, cx: &FnCtx, row: &Row, span: Span) -> Option<Ty> {
        match row.this {
            This::Entity(class) => Some(Ty::Entity(class, Multiplicity::One)),
            This::None => {
                self.error(
                    Diagnostic::error(format!(
                        "`this` needs an executor, but `{}` has none",
                        cx.name
                    ))
                    .with_label(span, "no executor here")
                    .with_help(
                        "declare `as Class` on the function, or use it inside `for b in q { ... }`",
                    ),
                );
                None
            }
        }
    }

    fn name(&mut self, cx: &mut FnCtx, row: &Row, ident: &Ident) -> Option<Ty> {
        if let Some(binding) = cx.lookup(&ident.name).cloned() {
            return Some(match binding {
                Binding::Local { ty, .. } | Binding::World { ty, .. } => ty,
            });
        }
        match ident.name.as_str() {
            "result" => {
                if cx.clause != Clause::Ensures {
                    self.error_at(ident.span, "`result` is only allowed in `ensures`", "here");
                    return None;
                }
                return match cx.ret.clone() {
                    Some(ty) => Some(ty),
                    None => {
                        self.error_at(
                            ident.span,
                            format!("`{}` returns nothing, so there is no `result`", cx.name),
                            "here",
                        );
                        None
                    }
                };
            }
            "alive" => {
                if cx.clause != Clause::Requires {
                    self.error_at(ident.span, "`alive` is only allowed in `requires`", "here");
                    return None;
                }
                if row.this == This::None {
                    self.error_at(ident.span, "`alive` needs an executor", "here");
                }
                return Some(Ty::Bool);
            }
            _ => {}
        }
        // A field of the current executor's class, written without `this.`.
        if let This::Entity(class) = row.this
            && let Some(field) = self.symbols.field(class, &ident.name).cloned()
        {
            self.note_field(cx, &field, ident.span);
            return Some(field.ty);
        }
        if let Some(global) = self.symbols.global_named(&ident.name).cloned() {
            return Some(global.ty);
        }
        if let Some(constant) = self.symbols.const_named(&ident.name).cloned() {
            return Some(constant.ty);
        }
        if self.symbols.class_named(&ident.name).is_some() {
            self.error(
                Diagnostic::error(format!("`{}` is a class, not a value", ident.name))
                    .with_label(ident.span, "class")
                    .with_help(format!("query its entities with `@e[{}]`", ident.name)),
            );
            return None;
        }
        if let Some(id) = self.symbols.enum_named(&ident.name) {
            let first = self
                .symbols
                .enum_info(id)
                .variants
                .first()
                .map(|(variant, _)| variant.clone())
                .unwrap_or_default();
            self.error(
                Diagnostic::error(format!("`{}` is an enum, not a value", ident.name))
                    .with_label(ident.span, "enum")
                    .with_help(format!("name a variant: `{}.{first}`", ident.name)),
            );
            return None;
        }
        // A bare variant name is for `match` arms and selector comparisons,
        // where the enum is known; anywhere else it is written in full.
        let owners = self.symbols.enums_with_variant(&ident.name);
        if let Some(info) = owners.first() {
            let name = info.name.clone();
            self.error(
                Diagnostic::error(format!("unknown name `{}`", ident.name))
                    .with_label(ident.span, "unknown")
                    .with_help(format!(
                        "`{0}` is a variant of `{name}`: write `{name}.{0}` (the bare name is for `match` arms and selector comparisons)",
                        ident.name
                    )),
            );
            return None;
        }
        let is_function = self.symbols.free_fn_named(&ident.name).is_some()
            || BUILTIN_FUNCTIONS.contains(&ident.name.as_str())
            || matches!(row.this, This::Entity(class) if self.symbols.method(class, &ident.name).is_some());
        if is_function {
            self.error_at(
                ident.span,
                format!(
                    "`{}` is a function; call it with `{}(...)`",
                    ident.name, ident.name
                ),
                "function",
            );
            return None;
        }
        let mut diagnostic = Diagnostic::error(format!("unknown name `{}`", ident.name))
            .with_label(ident.span, "unknown");
        if let This::None = row.this
            && self
                .symbols
                .info
                .iter()
                .any(|class| class.fields.iter().any(|f| f.name == ident.name))
        {
            diagnostic = diagnostic.with_help("fields are read through their entity: `this.hp` inside a method, or `b.hp` after binding `b`");
        }
        self.error(diagnostic);
        None
    }

    fn field(&mut self, cx: &mut FnCtx, row: &Row, base: &Expr, name: &Ident) -> Option<Ty> {
        // `Phase.Idle`: a variant of an enum that nothing in scope shadows.
        if let Expr::Name(prefix) = base
            && cx.lookup(&prefix.name).is_none()
            && let Some(id) = self.symbols.enum_named(&prefix.name)
        {
            let info = self.symbols.enum_info(id);
            if info.value(&name.name).is_some() {
                return Some(Ty::Enum(id));
            }
            let mut diagnostic = Diagnostic::error(format!(
                "`{}` is not a variant of `{}`",
                name.name, prefix.name
            ))
            .with_label(name.span, "unknown variant");
            if let Some(candidate) = seam_mc::distance::nearest(
                &name.name,
                info.variants.iter().map(|(variant, _)| variant.as_str()),
                3,
            ) {
                diagnostic =
                    diagnostic.with_help(format!("did you mean `{}.{candidate}`?", prefix.name));
            }
            self.error(diagnostic);
            return None;
        }
        let base_ty = self.expr(cx, row, base)?;
        let Ty::Entity(class, multiplicity) = base_ty else {
            let given = self.render(&base_ty);
            self.error_at(
                name.span,
                format!(
                    "`{}` is read from a `{given}`, which is not an entity",
                    name.name
                ),
                "field",
            );
            return None;
        };
        if let Some((_, relation)) = RELATIONS
            .iter()
            .find(|(relation, _)| *relation == name.name)
        {
            let result = if multiplicity == Multiplicity::Many || *relation == Multiplicity::Many {
                Multiplicity::Many
            } else {
                Multiplicity::Optional
            };
            return Some(Ty::Entity(self.symbols.entity(), result));
        }
        if multiplicity != Multiplicity::One {
            let what = if multiplicity == Multiplicity::Many {
                "a query"
            } else {
                "an optional entity"
            };
            let help = if multiplicity == Multiplicity::Many {
                "bind it: `for b in ... { b.field }`"
            } else {
                "bind it: `if let b = ... { b.field }`"
            };
            self.error(
                Diagnostic::error(format!("cannot read `{}` of {what}", name.name))
                    .with_label(name.span, "field")
                    .with_help(help),
            );
            return None;
        }
        match self.symbols.field(class, &name.name).cloned() {
            Some(field) => {
                self.note_field(cx, &field, name.span);
                Some(field.ty)
            }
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

    /// Whether an expression denotes the current executor.
    pub(super) fn is_executor(&self, cx: &FnCtx, expr: &Expr) -> bool {
        match expr {
            Expr::This(_) => true,
            Expr::Name(ident) => {
                matches!(cx.lookup(&ident.name), Some(Binding::World { executor: Some(id), .. }) if *id == cx.executor)
            }
            _ => false,
        }
    }

    pub(super) fn call(
        &mut self,
        cx: &mut FnCtx,
        row: &Row,
        callee: &Expr,
        args: &[Expr],
        span: Span,
        mode: CallMode,
    ) -> Option<Ty> {
        // Built-ins are plain names that nothing in scope shadows.
        if let Expr::Name(ident) = callee
            && cx.lookup(&ident.name).is_none()
            && let Some(builtin) = BUILTIN_FUNCTIONS
                .iter()
                .find(|builtin| **builtin == ident.name)
        {
            self.calls.insert(span, CallTarget::Builtin(builtin));
            if mode != CallMode::Plain {
                self.error_at(
                    span,
                    "`start`, `cancel` and `await` need an async function",
                    "built-in",
                );
            }
            return self.builtin(cx, row, &ident.name, args, span);
        }
        if let Expr::Extern { tag, id, .. } = callee {
            return self.extern_call(cx, row, *tag, id, args, span, mode);
        }
        // Whether the callee runs as the executor itself: a plain name, or
        // a method of the bound name that is the executor.
        let mut on_executor = true;
        let (reference, effective_row, receiver_name) = match callee {
            Expr::Name(ident) => {
                let method = match row.this {
                    This::Entity(class) => self.symbols.method(class, &ident.name),
                    This::None => None,
                };
                let reference =
                    method.or_else(|| self.symbols.free_fn_named(&ident.name).map(FnRef::Free));
                let Some(reference) = reference else {
                    self.error_at(
                        ident.span,
                        format!("unknown function `{}`", ident.name),
                        "unknown",
                    );
                    for arg in args {
                        self.expr(cx, row, arg);
                    }
                    return None;
                };
                (reference, row.clone(), None)
            }
            Expr::Field { base, name } => {
                let base_ty = self.expr(cx, row, base)?;
                let Ty::Entity(class, multiplicity) = base_ty else {
                    let given = self.render(&base_ty);
                    self.error_at(
                        name.span,
                        format!(
                            "`{}` is called on a `{given}`, which is not an entity",
                            name.name
                        ),
                        "method",
                    );
                    return None;
                };
                let Some(reference) = self.symbols.method(class, &name.name) else {
                    let class_name = self.class_name(class);
                    self.error_at(
                        name.span,
                        format!("`{class_name}` has no method `{}`", name.name),
                        "unknown method",
                    );
                    for arg in args {
                        self.expr(cx, row, arg);
                    }
                    return None;
                };
                on_executor = multiplicity == Multiplicity::One && self.is_executor(cx, base);
                let effective = if on_executor {
                    row.clone()
                } else {
                    row.enter_as(class)
                };
                (reference, effective, Some(multiplicity))
            }
            _ => {
                self.error_at(span, "only functions and methods can be called", "call");
                return None;
            }
        };
        self.calls.insert(span, CallTarget::Fn(reference));
        // `start` and `await` run the coroutine up to its first wait in
        // this chain; `cancel` runs none of it.
        match mode {
            CallMode::Plain => self.note_call(cx, reference, false),
            CallMode::Start | CallMode::Await => self.note_call(cx, reference, true),
            CallMode::Cancel => {}
        }
        let info = self.symbols.function(reference).clone();
        match mode {
            CallMode::Plain if info.is_async => {
                self.error(
                    Diagnostic::error(format!(
                        "`{}` is async and cannot be called directly",
                        info.name
                    ))
                    .with_label(span, "call")
                    .with_help(format!(
                        "start it as a coroutine, `start {0}(...)`, or inline it into an async function, `await {0}(...)`",
                        info.name
                    )),
                );
            }
            CallMode::Start | CallMode::Cancel | CallMode::Await if !info.is_async => {
                let verb = match mode {
                    CallMode::Start => "start",
                    CallMode::Cancel => "cancel",
                    _ => "await",
                };
                self.error_at(
                    span,
                    format!(
                        "`{verb}` needs an async function, but `{}` is not async",
                        info.name
                    ),
                    "call",
                );
            }
            CallMode::Await if !on_executor => {
                self.error(
                    Diagnostic::error(format!(
                        "`await` runs `{}` as the coroutine's owner, not as another entity",
                        info.name
                    ))
                    .with_label(span, "awaited on another entity")
                    .with_help(format!(
                        "to run it on that entity, start it there: `start b.{}(...)`",
                        info.name
                    )),
                );
            }
            CallMode::Await => {
                if let Some(from) = cx.reference {
                    self.await_edges.push((from, reference, span));
                }
            }
            _ => {}
        }
        if mode == CallMode::Cancel && !args.is_empty() {
            // The instance is the owner's one; nothing runs to take them.
            self.warn(
                Diagnostic::warning(format!(
                    "`cancel` does not use the arguments of `{}`",
                    info.name
                ))
                .with_label(span, "arguments not used")
                .with_help(format!("write `cancel {}`", info.name)),
            );
        } else if mode != CallMode::Cancel && args.len() != info.params.len() {
            self.error_at(
                span,
                format!(
                    "`{}` takes {} argument(s), but {} were given",
                    info.name,
                    info.params.len(),
                    args.len()
                ),
                "call",
            );
        }
        for (index, arg) in args.iter().enumerate() {
            let ty = self.expr(cx, row, arg);
            if let (Some(ty), Some((param, expected))) = (ty, info.params.get(index))
                && ty != *expected
            {
                let (wanted, given) = (self.render(expected), self.render(&ty));
                self.error_at(
                    arg.span(),
                    format!("argument `{param}` needs `{wanted}`, but this is `{given}`"),
                    "argument",
                );
            }
        }
        // A coroutine that declares `at this` is started and called with
        // `execute at @s` added by the lowering (#80), so its caller needs
        // only the executor; an `await f()` inlines the body and must have
        // the position itself.
        let mut need = info.row.clone();
        if info.is_async && info.row.at == At::This && mode != CallMode::Await {
            need.at = At::None;
        }
        let mismatches = check_call(&self.symbols.classes, &effective_row, &need);
        self.report_mismatches(&info.name, None, &mismatches, span, &cx.name, receiver_name);
        if need.at != At::None && mismatches.is_empty() {
            self.stale_position(
                cx,
                span,
                &format!(
                    "`{}` runs at the position taken when `at this` was entered",
                    info.name
                ),
            );
        }
        Some(info.ret.clone().unwrap_or(Ty::Unit))
    }

    /// A call of an `extern fn` (spec 3.11, D47): checked against its
    /// declared row as a call of a Seam function is; never async.
    #[allow(clippy::too_many_arguments)]
    fn extern_call(
        &mut self,
        cx: &mut FnCtx,
        row: &Row,
        tag: bool,
        id: &str,
        args: &[Expr],
        span: Span,
        mode: CallMode,
    ) -> Option<Ty> {
        let id = if tag { format!("#{id}") } else { id.to_owned() };
        for arg in args {
            self.expr(cx, row, arg);
        }
        let Some(index) = self.symbols.extern_named(&id) else {
            self.error(
                Diagnostic::error(format!("`{id}` is not declared"))
                    .with_label(span, "unknown function")
                    .with_note("a function of another pack is called by name only after an `extern fn` declares its row")
                    .with_help(format!(
                        "declare it, `extern fn {id}() [row] [cost <= N]`, or call it unchecked with `function {id}`"
                    )),
            );
            return None;
        };
        self.calls.insert(span, CallTarget::Extern(index));
        let info = self.symbols.externs[index].clone();
        if mode != CallMode::Plain {
            self.error(
                Diagnostic::error(format!(
                    "`{id}` is an `extern fn`, which is never async"
                ))
                .with_label(span, "call")
                .with_label(info.span, "declared here by `extern fn`")
                .with_note("a `schedule` inside another pack's function is invisible to the coroutines of spec 3.8"),
            );
        }
        if !args.is_empty() {
            self.error_at(span, format!("`{id}` takes no arguments"), "call");
        }
        let mismatches = check_call(&self.symbols.classes, row, &info.row);
        self.report_mismatches(&id, Some(info.span), &mismatches, span, &cx.name, None);
        if info.row.at != At::None && mismatches.is_empty() {
            self.stale_position(
                cx,
                span,
                &format!("`{id}` runs at the position taken when `at this` was entered"),
            );
        }
        Some(info.ret.unwrap_or(Ty::Unit))
    }

    /// The errors of a call whose row is not provided. `declared` is the
    /// span of the `extern fn` that asserts the callee's row, if it is one.
    fn report_mismatches(
        &mut self,
        name: &str,
        declared: Option<Span>,
        mismatches: &[Mismatch],
        span: Span,
        site: &str,
        receiver: Option<Multiplicity>,
    ) {
        for mismatch in mismatches {
            let diagnostic = match mismatch {
                Mismatch::This { needed, had } => {
                    let needed_name = self.class_name(*needed);
                    let message = match had {
                        This::None => format!("`{name}` requires an executor of class `{needed_name}`, but `{site}` has none"),
                        This::Entity(had) => format!(
                            "`{name}` requires an executor of class `{needed_name}`, but the executor here is a `{}`",
                            self.class_name(*had)
                        ),
                    };
                    Diagnostic::error(message)
                        .with_label(span, "called here")
                        .with_help(format!("call it from a method of `{needed_name}`, or inside `for b in @e[{needed_name}] {{ ... }}`"))
                }
                Mismatch::At { needed: At::This, had: At::Some } => {
                    let help = match receiver {
                        Some(Multiplicity::Many) => format!("iterate with the entity's position: `for b in ... at b {{ b.{name}() }}`"),
                        Some(Multiplicity::Optional) => format!("bind with the entity's position: `if let b = ... at b {{ b.{name}() }}`"),
                        _ => "use `for b in q at b { ... }` or `at this { ... }`".to_owned(),
                    };
                    Diagnostic::error(format!("`{name}` requires the executor's own position, but the position here belongs to something else"))
                        .with_label(span, "called here")
                        .with_note(format!("`{name}` declares `at this`"))
                        .with_help(help)
                }
                Mismatch::At { needed: At::This, .. } => {
                    Diagnostic::error(format!("`{name}` requires the executor's own position, but `{site}` has none"))
                        .with_label(span, "called here")
                        .with_note(format!("`{name}` declares `at this`"))
                        .with_help("use `for b in q at b { ... }` or `at this { ... }`")
                }
                Mismatch::At { .. } => Diagnostic::error(format!("`{name}` requires a position, but `{site}` has none"))
                    .with_label(span, "called here")
                    .with_note(format!("`{name}` declares `at` in its signature"))
                    .with_help(format!("give it one: `for p in @a at p {{ {name}() }}`, `at this {{ ... }}` or `positioned ... {{ ... }}`")),
                Mismatch::In { .. } => {
                    Diagnostic::error(format!("`{name}` {}", mismatch.describe(&self.symbols.classes))).with_label(span, "called here")
                }
            };
            let diagnostic = match declared {
                Some(declared) => diagnostic.with_label(declared, "declared here by `extern fn`"),
                None => diagnostic,
            };
            self.error(diagnostic);
        }
    }

    fn builtin(
        &mut self,
        cx: &mut FnCtx,
        row: &Row,
        name: &str,
        args: &[Expr],
        span: Span,
    ) -> Option<Ty> {
        let types: Vec<Option<Ty>> = args.iter().map(|arg| self.expr(cx, row, arg)).collect();
        let arity = |this: &mut Self, n: usize| -> bool {
            if args.len() != n {
                this.error_at(
                    span,
                    format!(
                        "`{name}` takes {n} argument(s), but {} were given",
                        args.len()
                    ),
                    "call",
                );
                false
            } else {
                true
            }
        };
        let numeric_pair = |this: &mut Self| -> Option<Ty> {
            if !arity(this, 2) {
                return None;
            }
            match (&types[0], &types[1]) {
                (Some(a), Some(b)) if a == b && a.is_numeric() => Some(a.clone()),
                (Some(a), Some(b)) => {
                    let (l, r) = (this.render(a), this.render(b));
                    this.error_at(span, format!("`{name}` needs two numbers of the same type, but these are `{l}` and `{r}`"), "call");
                    None
                }
                _ => None,
            }
        };
        let float_fn = |this: &mut Self, n: usize| -> Option<Ty> {
            if !arity(this, n) {
                return None;
            }
            for ty in types.iter().flatten() {
                if *ty != Ty::Float {
                    let given = this.render(ty);
                    this.error_at(
                        span,
                        format!("`{name}` works on `float`, but this is `{given}`"),
                        "call",
                    );
                    return None;
                }
            }
            Some(Ty::Float)
        };
        match name {
            "count" | "exists" => {
                if !arity(self, 1) {
                    return None;
                }
                match &types[0] {
                    Some(Ty::Entity(_, Multiplicity::Many | Multiplicity::Optional)) => {
                        Some(if name == "count" { Ty::Int } else { Ty::Bool })
                    }
                    Some(other) => {
                        let given = self.render(other);
                        self.error_at(
                            span,
                            format!("`{name}` needs a query, but this is `{given}`"),
                            "call",
                        );
                        None
                    }
                    None => None,
                }
            }
            "min" | "max" => numeric_pair(self),
            "wrapping_add" | "wrapping_sub" | "wrapping_mul" => {
                let ty = numeric_pair(self)?;
                if ty != Ty::Int {
                    self.error_at(span, format!("`{name}` works on `int`"), "call");
                    return None;
                }
                Some(Ty::Int)
            }
            "len" => {
                if !arity(self, 1) {
                    return None;
                }
                match &types[0] {
                    Some(Ty::Str) => Some(Ty::Int),
                    Some(other) => {
                        let given = self.render(other);
                        self.error_at(
                            span,
                            format!("`len` takes a string, but this is `{given}`"),
                            "call",
                        );
                        None
                    }
                    None => None,
                }
            }
            "abs" => {
                if !arity(self, 1) {
                    return None;
                }
                match &types[0] {
                    Some(ty) if ty.is_numeric() => Some(ty.clone()),
                    Some(other) => {
                        let given = self.render(other);
                        self.error_at(
                            span,
                            format!("`abs` needs a number, but this is `{given}`"),
                            "call",
                        );
                        None
                    }
                    None => None,
                }
            }
            "float" => {
                if !arity(self, 1) {
                    return None;
                }
                match &types[0] {
                    Some(Ty::Int) => Some(Ty::Float),
                    Some(other) => {
                        let given = self.render(other);
                        self.error_at(
                            span,
                            format!("`float` converts an `int`, but this is `{given}`"),
                            "call",
                        );
                        None
                    }
                    None => None,
                }
            }
            "int" => {
                if !arity(self, 1) {
                    return None;
                }
                match &types[0] {
                    Some(Ty::Float | Ty::Enum(_)) => Some(Ty::Int),
                    Some(other) => {
                        let given = self.render(other);
                        self.error_at(
                            span,
                            format!("`int` converts a `float` or an enum, but this is `{given}`"),
                            "call",
                        );
                        None
                    }
                    None => None,
                }
            }
            "sqrt" | "sin" | "cos" | "floor" | "ceil" | "round" | "truncate" => float_fn(self, 1),
            "pow" => float_fn(self, 2),
            "avg" => {
                if args.is_empty() {
                    self.error_at(span, "`avg` needs at least one argument", "call");
                    return None;
                }
                float_fn(self, args.len())
            }
            "swap" => {
                if !arity(self, 2) {
                    return None;
                }
                if let (Some(a), Some(b)) = (&types[0], &types[1])
                    && a != b
                {
                    let (l, r) = (self.render(a), self.render(b));
                    self.error_at(span, format!("`swap` needs two values of the same type, but these are `{l}` and `{r}`"), "call");
                }
                Some(Ty::Unit)
            }
            _ => None,
        }
    }

    fn selector(
        &mut self,
        cx: &mut FnCtx,
        row: &Row,
        var: char,
        args: &[SelectorArg],
        span: Span,
    ) -> Option<Ty> {
        let mut needs_at: Option<&'static str> = None;
        // `distance` and `dx`/`dy`/`dz` measure from the execution position
        // unless the selector gives its own origin with all of `x`, `y`,
        // `z` (#88); decided after every argument is seen.
        let mut spatial = false;
        let mut origin = [false; 3];
        let mut limit_one = false;
        let base_class = match var {
            's' => match row.this {
                This::Entity(class) => class,
                This::None => {
                    self.error(
                        Diagnostic::error(format!("`@s` needs an executor, but `{}` has none", cx.name))
                            .with_label(span, "`@s`")
                            .with_help("declare `as Class` on the function, or use it inside `for b in q { ... }`"),
                    );
                    return None;
                }
            },
            'a' | 'p' | 'r' => self.symbols.player(),
            'e' | 'n' => self.symbols.entity(),
            other => {
                self.error_at(span, format!("unknown selector `@{other}`"), "selector");
                return None;
            }
        };
        if let Some(reason) = seam_mc::selector::variable_needs_position(var) {
            needs_at = Some(reason);
        }
        let mut class = None;
        for arg in args {
            if let SelectorArg::Name(ident) = arg
                && let Some(id) = self.symbols.class_named(&ident.name)
            {
                if class.is_some() {
                    self.error_at(
                        ident.span,
                        "a selector names at most one class",
                        "second class",
                    );
                }
                class = Some(id);
            }
        }
        let class = class.unwrap_or(base_class);
        for arg in args {
            match arg {
                SelectorArg::Name(ident) => {
                    if self.symbols.class_named(&ident.name).is_some() {
                        continue;
                    }
                    match self.symbols.field(class, &ident.name).cloned() {
                        Some(field) if field.kind == FieldKind::Tag => {}
                        Some(field) if field.kind == FieldKind::Nbt => {
                            self.nbt_in_selector(&ident.name, ident.span);
                        }
                        Some(_) => {
                            self.error_at(
                                ident.span,
                                format!(
                                    "`{}` is a score field; compare it, as in `{} <= 100`",
                                    ident.name, ident.name
                                ),
                                "score",
                            );
                        }
                        None => {
                            let class_name = self.class_name(class);
                            self.error(
                                Diagnostic::error(format!(
                                    "`{}` is neither a class nor a tag field of `{class_name}`",
                                    ident.name
                                ))
                                .with_label(ident.span, "unknown")
                                .with_help("a vanilla argument is written `key = value`"),
                            );
                        }
                    }
                }
                SelectorArg::Not(ident) => match self.symbols.field(class, &ident.name).cloned() {
                    Some(field) if field.kind == FieldKind::Tag => {}
                    _ => {
                        let class_name = self.class_name(class);
                        self.error_at(
                            ident.span,
                            format!("`!{}` needs a tag field of `{class_name}`", ident.name),
                            "not a tag",
                        );
                    }
                },
                SelectorArg::Compare { key, op, value }
                    if POINT_KEYS.contains(&key.name.as_str()) =>
                {
                    if *op != BinaryOp::Eq {
                        self.error_at(
                            key.span,
                            format!(
                                "`{}` takes one number, as in `{} = 0`; the game has no range here",
                                key.name, key.name
                            ),
                            "range",
                        );
                    }
                    let value_ty = self.expr(cx, row, value);
                    self.fold_constant(cx, value);
                    self.point_key(cx, key, value, value_ty, &mut spatial, &mut origin);
                }
                SelectorArg::Compare { key, op, value } => {
                    let value_ty = self.selector_value(cx, row, class, key, value);
                    self.fold_constant(cx, value);
                    self.selector_key(class, key, Some(*op), &[value_ty], &mut spatial);
                }
                SelectorArg::Between {
                    low,
                    low_op,
                    key,
                    high_op,
                    high,
                } => {
                    let low_ty = self.expr(cx, row, low);
                    let high_ty = self.expr(cx, row, high);
                    self.fold_constant(cx, low);
                    self.fold_constant(cx, high);
                    if !matches!(low_op, BinaryOp::Lt | BinaryOp::Le)
                        || !matches!(high_op, BinaryOp::Lt | BinaryOp::Le)
                    {
                        self.error_at(
                            key.span,
                            "a double comparison reads from low to high: `5 <= distance <= 10`",
                            "here",
                        );
                    }
                    let op = if matches!(low_op, BinaryOp::Lt) || matches!(high_op, BinaryOp::Lt) {
                        BinaryOp::Lt
                    } else {
                        BinaryOp::Le
                    };
                    if POINT_KEYS.contains(&key.name.as_str()) {
                        self.error_at(
                            key.span,
                            format!(
                                "`{}` takes one number, as in `{} = 0`; the game has no range here",
                                key.name, key.name
                            ),
                            "range",
                        );
                    } else {
                        self.selector_key(class, key, Some(op), &[low_ty, high_ty], &mut spatial);
                    }
                }
                SelectorArg::Vanilla { key, value } => match key.name.as_str() {
                    "limit" => {
                        // A number of at least 1, or a constant `int`
                        // naming one (#18: `limit = N`, `limit = i`).
                        let known = match value {
                            SelValue::Int(n) => Some(*n),
                            SelValue::Name(ident) => {
                                let name = Expr::Name(ident.clone());
                                let ty = self.expr(cx, row, &name);
                                if ty.is_some()
                                    && (ty != Some(Ty::Int) || !self.is_constant(cx, &name))
                                {
                                    self.error_at(
                                        ident.span,
                                        "`limit` takes an `int` constant, as in `limit = 1` or `limit = N`",
                                        "not a constant `int`",
                                    );
                                }
                                match self.consts.get(&ident.span) {
                                    Some(Const::Int(n)) => Some(i64::from(*n)),
                                    _ => None,
                                }
                            }
                            _ => {
                                self.error_at(key.span, "`limit` takes a number", "value");
                                None
                            }
                        };
                        // The game reads it with `StringReader.readInt`.
                        if let Some(n) = known
                            && n < 1
                        {
                            self.error_at(key.span, "`limit` is at least 1", "value");
                        } else if let Some(n) = known
                            && n > i64::from(i32::MAX)
                        {
                            self.error_at(key.span, "`limit` is at most 2147483647", "value");
                        }
                        if known == Some(1) {
                            limit_one = true;
                        }
                    }
                    "sort" => {
                        if let SelValue::Name(name) = value
                            && let Some(reason) = seam_mc::selector::sort_needs_position(&name.name)
                        {
                            needs_at.get_or_insert(reason);
                        }
                    }
                    "nbt" => self.selector_nbt(cx, class, args, key.span),
                    other if VANILLA_KEYS.contains(&other) => {}
                    other if POINT_KEYS.contains(&other) => {
                        // `x = 0`, `x = -32.5`, `x = X0`: a literal, or a
                        // constant typed as the expression it names.
                        let value_ty = match value {
                            SelValue::Int(_) => Some(Ty::Int),
                            SelValue::Float(_) => Some(Ty::Float),
                            SelValue::Name(ident) => {
                                let expr = Expr::Name(ident.clone());
                                self.expr(cx, row, &expr)
                            }
                            _ => {
                                self.error_at(
                                    key.span,
                                    format!("`{other}` takes a number or a constant, as in `{other} = 0` or `{other} = X0`"),
                                    "value",
                                );
                                None
                            }
                        };
                        if let SelValue::Name(ident) = value
                            && value_ty.is_some()
                            && !self.is_constant(cx, &Expr::Name(ident.clone()))
                        {
                            self.error_at(
                                ident.span,
                                format!("`{}` is not a constant; a selector's `{other}` is fixed at compile time", ident.name),
                                "not constant",
                            );
                        }
                        if let Some(ty) = &value_ty
                            && !ty.is_numeric()
                        {
                            let given = self.render(ty);
                            self.error_at(
                                key.span,
                                format!("`{other}` takes a number, but this is `{given}`"),
                                "value",
                            );
                        }
                        self.note_origin(other, &mut spatial, &mut origin);
                    }
                    other if FLOAT_KEYS.contains(&other) || INT_KEYS.contains(&other) => {
                        self.error_at(
                            key.span,
                            format!("`{other}` is written as a comparison, as in `{other} <= 10`"),
                            "range",
                        );
                    }
                    other => {
                        self.error_at(
                            key.span,
                            format!("unknown selector argument `{other}`"),
                            "unknown",
                        );
                    }
                },
            }
        }
        if let Some(reason) = seam_mc::selector::extent_needs_position(spatial, origin) {
            needs_at.get_or_insert(reason);
        }
        if let Some(reason) = needs_at {
            if row.at < At::Some {
                self.error(
                    Diagnostic::error(format!("this selector needs a position, but `{}` has none", cx.name))
                        .with_label(span, "selector")
                        .with_note(reason)
                        .with_help("use it inside `for p in @a at p { ... }`, `at this { ... }` or a function that declares `at`"),
                );
            } else {
                self.stale_position(
                    cx,
                    span,
                    "measured from the position taken when `at this` was entered",
                );
            }
        }
        let multiplicity = match var {
            's' if args.is_empty() => Multiplicity::One,
            's' | 'p' | 'n' | 'r' => Multiplicity::Optional,
            _ if limit_one => Multiplicity::Optional,
            _ => Multiplicity::Many,
        };
        Some(Ty::Entity(class, multiplicity))
    }

    /// A point key of a selector (#88): `x`, `y`, `z` set the origin, the
    /// extents only mark the selector spatial. The value must be numeric
    /// and constant; the lowering reads its folded value.
    fn point_key(
        &mut self,
        cx: &mut FnCtx,
        key: &Ident,
        value: &Expr,
        value_ty: Option<Ty>,
        spatial: &mut bool,
        origin: &mut [bool; 3],
    ) {
        if let Some(ty) = &value_ty
            && !ty.is_numeric()
        {
            let given = self.render(ty);
            self.error_at(
                key.span,
                format!("`{}` takes a number, but this is `{given}`", key.name),
                "value",
            );
        } else if value_ty.is_some() && !self.is_constant(cx, value) {
            self.error_at(
                value.span(),
                format!(
                    "a selector's `{}` is fixed at compile time; this is not a constant",
                    key.name
                ),
                "not constant",
            );
        }
        self.note_origin(&key.name, spatial, origin);
    }

    fn note_origin(&self, key: &str, spatial: &mut bool, origin: &mut [bool; 3]) {
        match key {
            "x" => origin[0] = true,
            "y" => origin[1] = true,
            "z" => origin[2] = true,
            _ => *spatial = true,
        }
    }

    /// The value a score field is compared with in a selector: a bare
    /// variant name, when the field is an enum and the name one of its
    /// variants, is that variant (its value folded for the lowering);
    /// anything else is an expression.
    fn selector_value(
        &mut self,
        cx: &mut FnCtx,
        row: &Row,
        class: ClassId,
        key: &Ident,
        value: &Expr,
    ) -> Option<Ty> {
        if let Expr::Name(ident) = value
            && cx.lookup(&ident.name).is_none()
            && let Some(field) = self.symbols.field(class, &key.name)
            && let Ty::Enum(id) = field.ty
            && let Some(variant) = self.symbols.enum_info(id).value(&ident.name)
        {
            self.types.insert(value.span(), Ty::Enum(id));
            self.consts.insert(value.span(), Const::Int(variant));
            return Some(Ty::Enum(id));
        }
        self.expr(cx, row, value)
    }

    /// A numeric selector key: a score field of the class, or a vanilla key.
    fn selector_key(
        &mut self,
        class: ClassId,
        key: &Ident,
        op: Option<BinaryOp>,
        values: &[Option<Ty>],
        spatial: &mut bool,
    ) {
        let name = key.name.as_str();
        if let Some(field) = self.symbols.field(class, name).cloned() {
            if field.kind == FieldKind::Tag {
                self.error_at(
                    key.span,
                    format!("`{name}` is a tag; write it bare or as `!{name}`"),
                    "tag",
                );
                return;
            }
            if field.kind == FieldKind::Nbt {
                self.nbt_in_selector(name, key.span);
                return;
            }
            if op == Some(BinaryOp::Ne) {
                self.error_at(
                    key.span,
                    "`!=` is not available on scores: vanilla has no negated score range",
                    "here",
                );
            }
            if let Ty::Enum(_) = field.ty {
                if op != Some(BinaryOp::Eq) {
                    self.error_at(
                        key.span,
                        format!(
                            "`{name}` is an enum field, which a selector compares with `==` only"
                        ),
                        "here",
                    );
                }
                for ty in values.iter().flatten() {
                    if *ty != field.ty {
                        let (wanted, given) = (self.render(&field.ty), self.render(ty));
                        self.error_at(
                            key.span,
                            format!(
                                "`{name}` is compared with a `{wanted}`, but this is `{given}`"
                            ),
                            "score",
                        );
                    }
                }
                return;
            }
            for ty in values.iter().flatten() {
                if *ty != Ty::Int {
                    let given = self.render(ty);
                    self.error_at(
                        key.span,
                        format!("`{name}` is compared with an `int`, but this is `{given}`"),
                        "score",
                    );
                }
            }
            return;
        }
        if FLOAT_KEYS.contains(&name) {
            if matches!(op, Some(BinaryOp::Lt | BinaryOp::Gt)) {
                self.error_at(key.span, format!("`<` and `>` are not available on `{name}`, whose ranges are closed; use `<=` and `>=`"), "here");
            }
            if op == Some(BinaryOp::Ne) {
                self.error_at(
                    key.span,
                    format!("`!=` is not available on `{name}`"),
                    "here",
                );
            }
            for ty in values.iter().flatten() {
                if !ty.is_numeric() {
                    let given = self.render(ty);
                    self.error_at(
                        key.span,
                        format!("`{name}` is compared with a number, but this is `{given}`"),
                        "range",
                    );
                }
            }
            if name == "distance" {
                *spatial = true;
            }
            return;
        }
        if INT_KEYS.contains(&name) {
            for ty in values.iter().flatten() {
                if *ty != Ty::Int {
                    let given = self.render(ty);
                    self.error_at(
                        key.span,
                        format!("`{name}` is compared with an `int`, but this is `{given}`"),
                        "range",
                    );
                }
            }
            return;
        }
        let class_name = self.class_name(class);
        self.error(
            Diagnostic::error(format!("`{name}` is neither a score field of `{class_name}` nor a numeric vanilla argument"))
                .with_label(key.span, "unknown")
                .with_help("numeric vanilla arguments: distance, x, y, z, dx, dy, dz, x_rotation, y_rotation, level"),
        );
    }

    /// A vanilla command: each `${...}` splice, which names an entity (its
    /// selector) or a value (its place, or a temporary that holds it), then
    /// the line against the command tree, which gives its row requirement
    /// and the functions it calls; see design 3.11.
    pub(super) fn command(&mut self, cx: &mut FnCtx, row: &Row, command: &CommandText, span: Span) {
        let mut types = Vec::with_capacity(command.splices.len());
        for splice in &command.splices {
            let ty = self.expr(cx, row, &splice.expr);
            types.push(ty.clone());
            // A constant splice is its value's text (#18).
            if !splice.dynamic && !matches!(ty, Some(Ty::Entity(..) | Ty::Unit) | None) {
                self.fold_constant(cx, &splice.expr);
            }
            match ty {
                Some(Ty::Unit) => self.error_at(
                    splice.expr.span(),
                    "this call returns nothing, so there is no value to splice",
                    "no value",
                ),
                Some(Ty::Entity(..)) if splice.dynamic => self.error(
                    Diagnostic::error("`dyn` splices a value, but this is an entity")
                        .with_label(splice.expr.span(), "entity")
                        .with_help("without `dyn`, `${name}` splices the entity's selector"),
                ),
                Some(Ty::Entity(..)) | None => {}
                // A run-time value inside quoted text is checked once the
                // line is parsed: a text component displays it, any other
                // argument would show its place (`text_forms`).
                Some(_) => {}
            }
        }
        self.command_syntax(cx, row, command, &types, span);
    }

    /// The command read against the command tree (design 3.11, #13). Each
    /// `${...}` splice stands in as a placeholder shaped like what it lowers
    /// to (a selector, a `holder objective` pair, a `storage id path`
    /// triple, a constant's text, or one unread word for `dyn`), so that the
    /// arity and the multiplicity are checked while the placeholder's own
    /// content is not; the error's range is mapped back to the source. A
    /// line that parses is then read for its row requirement and for the
    /// functions of this program it names.
    fn command_syntax(
        &mut self,
        cx: &mut FnCtx,
        row: &Row,
        command: &CommandText,
        types: &[Option<Ty>],
        span: Span,
    ) {
        let mut built = self.placed_text(cx, row, command, types, false);
        let mut result = seam_mc::parse::parse(&built.text, &built.unchecked);
        // A string constant in component position is a string there (#129):
        // `tellraw @a ${S}` with a space in `S`. The line is read again with
        // such constants quoted, and that reading stands when they all lie
        // in a component argument, where the lowering writes a component.
        if result.is_err() {
            let quoted = self.placed_text(cx, row, command, types, true);
            if !quoted.quoted.is_empty()
                && let Ok(parsed) = seam_mc::parse::parse(&quoted.text, &quoted.unchecked)
                && quoted.quoted.iter().all(|range| {
                    parsed.args().any(|arg| {
                        arg.parser == "minecraft:component"
                            && arg.range.start <= range.start
                            && range.end <= arg.range.end
                    })
                })
            {
                built = quoted;
                result = Ok(parsed);
            }
        }
        let PlacedText {
            text,
            placed,
            per_copy,
            ..
        } = built;
        let text_start = (span.end as usize).saturating_sub(command.text.len());
        let error = match result {
            Ok(parsed) => {
                let spliced: Vec<std::ops::Range<usize>> =
                    placed.iter().map(|(new, _)| new.clone()).collect();
                // The splices that stand for entities: the NBT scan reads a
                // constant's text as it reads the line's own.
                let entities: Vec<std::ops::Range<usize>> = placed
                    .iter()
                    .zip(types)
                    .filter(|(_, ty)| matches!(ty, Some(Ty::Entity(..))))
                    .map(|((new, _), _)| new.clone())
                    .collect();
                let needs =
                    seam_mc::command::needs_with_entities(&text, &parsed, &spliced, &entities);
                let span_of = |range: &std::ops::Range<usize>| {
                    let range = source_range(&placed, range.clone());
                    Span::new(text_start + range.start, text_start + range.end)
                };
                self.command_needs(cx, row, &command.text, &needs, span_of);
                // A function id that holds a per-copy constant is not known
                // here, so neither its existence nor the call graph could
                // be checked: refused.
                let mut calls = needs.calls.clone();
                calls.retain(|call| {
                    let open = per_copy
                        .iter()
                        .any(|r| r.start < call.range.end && call.range.start < r.end);
                    if open {
                        self.error(
                            Diagnostic::error(
                                "a `function` id cannot hold a constant of a `const for`",
                            )
                            .with_label(span_of(&call.range), "known only per copy")
                            .with_note("the function each copy calls must be known when the body is checked, for its row, its cost and the calls it makes")
                            .with_help("name each function, as in `const if i == 1 { f1() }`"),
                        );
                    }
                    !open
                });
                self.command_calls(cx, row, &text, &calls, span_of);
                let spliced_type = |range: &std::ops::Range<usize>| {
                    placed
                        .iter()
                        .position(|(new, _)| new.start <= range.start && range.start < new.end)
                        .and_then(|index| types[index].clone())
                };
                self.command_nbt(cx, row.this, &text, &needs.nbt, spliced_type, span_of);
                self.text_forms(cx, command, &text, &parsed, &placed, span_of);
                // The line moved the executor (#20): the statements after
                // it, in every enclosing block whose position is the
                // executor's own, still run at the position taken before
                // the move.
                if let Some(moved) = &needs.moves {
                    cx.record_move(Moved {
                        span: span_of(&moved.range),
                        command: moved.command,
                    });
                }
                return;
            }
            Err(error) => error,
        };
        // Inside a placeholder the message names the splice as written.
        let message = match placed
            .iter()
            .find(|(new, _)| error.range.start >= new.start && error.range.start < new.end)
        {
            Some((new, old)) => name_splice(
                &error.message,
                &text[new.clone()],
                &command.text[old.clone()],
            ),
            None => error.message,
        };
        let range = source_range(&placed, error.range);
        let mut diagnostic = Diagnostic::error(message).with_label(
            Span::new(text_start + range.start, text_start + range.end),
            "here",
        );
        if let Some(note) = error.note {
            diagnostic = diagnostic.with_note(note);
        }
        if let Some(help) = error.help {
            diagnostic = diagnostic.with_help(help);
        }
        self.error(diagnostic);
    }

    /// The text the tree reads for a command line, each splice replaced by
    /// its placeholder (see `command_syntax`); with `quote_strings`, a
    /// string constant outside quotes is a quoted string.
    fn placed_text(
        &self,
        cx: &FnCtx,
        row: &Row,
        command: &CommandText,
        types: &[Option<Ty>],
        quote_strings: bool,
    ) -> PlacedText {
        let mut text = String::new();
        let mut placed: Vec<(std::ops::Range<usize>, std::ops::Range<usize>)> = Vec::new();
        let mut unchecked = Vec::new();
        let mut quoted = Vec::new();
        // The placeholders of constants known only per copy of a `const
        // for` (#18).
        let mut per_copy = Vec::new();
        let mut from = 0;
        for (splice, ty) in command.splices.iter().zip(types) {
            text.push_str(&command.text[from..splice.start]);
            let start = text.len();
            let (mut placeholder, checked) = self.placeholder(cx, row, splice, ty.as_ref());
            // A string constant inside a quoted string is escaped for it,
            // as the lowering writes it (#128); outside one, it is quoted
            // when `quote_strings` asks.
            if matches!(self.consts.get(&splice.expr.span()), Some(Const::Str(_)))
                && !splice.dynamic
            {
                let skip: Vec<_> = placed.iter().map(|(new, _)| new.clone()).collect();
                match seam_mc::snbt::quote_at(&text, start, &skip) {
                    Some((quote, _)) => placeholder = seam_mc::snbt::escape(&placeholder, quote),
                    None if quote_strings => {
                        placeholder = seam_mc::snbt::string(&placeholder);
                        quoted.push(start..start + placeholder.len());
                    }
                    None => {}
                }
            }
            text.push_str(&placeholder);
            if !checked {
                unchecked.push(start..text.len());
            }
            if !splice.dynamic
                && !matches!(ty, Some(Ty::Entity(..) | Ty::Unit) | None)
                && !self.consts.contains_key(&splice.expr.span())
                && self.is_constant(cx, &splice.expr)
            {
                per_copy.push(start..text.len());
            }
            placed.push((start..text.len(), splice.start..splice.end));
            from = splice.end;
        }
        text.push_str(&command.text[from..]);
        PlacedText {
            text,
            placed,
            unchecked,
            per_copy,
            quoted,
        }
    }

    /// What a splice stands for in the text the tree reads, and whether that
    /// text is to be checked.
    fn placeholder(
        &self,
        cx: &FnCtx,
        row: &Row,
        splice: &Splice,
        ty: Option<&Ty>,
    ) -> (String, bool) {
        if splice.dynamic {
            return ("$seam_splice".to_owned(), false);
        }
        match ty {
            Some(Ty::Entity(_, Multiplicity::Many)) => return ("@e".to_owned(), true),
            Some(Ty::Entity(..)) => return ("@s".to_owned(), true),
            Some(Ty::Unit) | None => return ("$seam_splice".to_owned(), false),
            _ => {}
        }
        if let Some(value) = self.consts.get(&splice.expr.span()) {
            let text = match value {
                Const::Int(n) => n.to_string(),
                Const::Float(f) => seam_mc::snbt::float32(*f as f32),
                Const::Str(s) => s.clone(),
            };
            return (text, true);
        }
        // A constant known only per copy of a `const for`: a number of its
        // type, read by shape only, since a bound of the argument may hold
        // for every copy but not for the number put here; the lowering
        // reads each copy's line against the tree.
        if self.is_constant(cx, &splice.expr) {
            return match ty {
                Some(Ty::Float) => ("0.0".to_owned(), false),
                Some(Ty::Str) => ("$seam_splice".to_owned(), false),
                _ => ("0".to_owned(), false),
            };
        }
        let location = match ty {
            Some(Ty::Float | Ty::Str) => Location::Nbt,
            _ => self
                .place_location(cx, row, &splice.expr)
                .unwrap_or(Location::Score),
        };
        let text = match location {
            Location::Nbt => "storage seam:splice x",
            _ => "#seam.splice seam.splice",
        };
        (text.to_owned(), true)
    }

    /// The location of a named place: a local, a global, or a field of the
    /// executor or of a bound entity.
    fn place_location(&self, cx: &FnCtx, row: &Row, expr: &Expr) -> Option<Location> {
        let field_location = |class: ClassId, name: &str| {
            self.symbols
                .field(class, name)
                .map(|field| match field.kind {
                    FieldKind::Nbt => Location::Nbt,
                    _ => Location::Score,
                })
        };
        match expr {
            Expr::Name(ident) => match cx.lookup(&ident.name) {
                Some(Binding::Local { location, .. }) => Some(*location),
                Some(Binding::World { .. }) => None,
                None => match self.symbols.global_named(&ident.name) {
                    Some(global) => Some(global.location),
                    None => match row.this {
                        This::Entity(class) => field_location(class, &ident.name),
                        This::None => None,
                    },
                },
            },
            Expr::Field { base, name } => match self.types.get(&base.span()) {
                Some(Ty::Entity(class, _)) => field_location(*class, &name.name),
                _ => None,
            },
            _ => None,
        }
    }

    /// The row requirement of a vanilla command line (design 3.11): what
    /// its arguments need beyond what its own `execute` prefix provides.
    /// The label points at the word that raised the requirement; `span_of`
    /// maps a range of the parsed text to the source.
    fn command_needs(
        &mut self,
        cx: &mut FnCtx,
        row: &Row,
        command: &str,
        needs: &seam_mc::command::Needs,
        span_of: impl Fn(&std::ops::Range<usize>) -> Span,
    ) {
        let shown = shorten(command);
        if let Some(need) = &needs.this
            && row.this == This::None
        {
            self.error(
                Diagnostic::error(format!(
                    "`{shown}` needs an executor, but `{}` has none",
                    cx.name
                ))
                .with_label(span_of(&need.range), need.reason)
                .with_help(
                    "declare `as Class` on the function, or run it inside `for b in q { ... }`",
                ),
            );
        }
        if let Some(need) = &needs.at {
            if row.at == At::None {
                self.error(
                    Diagnostic::error(format!("`{shown}` needs a position, but `{}` has none", cx.name))
                        .with_label(span_of(&need.range), "needs a position")
                        .with_note(need.reason)
                        .with_help("run it inside `for p in @a at p { ... }`, `at this { ... }` or a function that declares `at`"),
                );
            } else {
                self.stale_position(
                    cx,
                    span_of(&need.range),
                    "measured from the position taken when `at this` was entered",
                );
            }
        }
    }

    /// A statement that is the vanilla line `function <id>` alone, where
    /// `<id>` is a declared `extern fn`: it runs the same function with no
    /// row check and an unknown cost, so it warns (spec 3.11, D47). `<id>()`
    /// is that line with the checks; any other line that names `<id>` (an
    /// `execute` prefix, macro arguments, `schedule`, `result of`) would
    /// mean something else written as a call, and does not warn.
    pub(super) fn bare_extern_line(&mut self, command: &CommandText, span: Span) {
        if !command.splices.is_empty() {
            return;
        }
        let words: Vec<&str> = command.text.split_whitespace().collect();
        let ["function", id] = words.as_slice() else {
            return;
        };
        let Some(index) = self.symbols.extern_named(id) else {
            return;
        };
        let declared = self.symbols.externs[index].span;
        let text_start = (span.end as usize).saturating_sub(command.text.len());
        let offset = command.text.rfind(*id).unwrap_or(0);
        let id_span = Span::new(text_start + offset, text_start + offset + id.len());
        self.warn(
            Diagnostic::warning(format!(
                "`function {id}` calls a declared `extern fn` without its checks"
            ))
            .with_label(id_span, "unchecked call")
            .with_label(declared, "declared here by `extern fn`")
            .with_note("the line runs the function, but the declared row is not checked here and the line's cost is unknown (`+ ?`)")
            .with_help(format!(
                "call it as `{id}()`: the same command, checked against the row and counted with the declared cost"
            )),
        );
    }

    /// The `function` arguments of a vanilla command that name a function
    /// of this program (design 3.11): each must be declared, since the
    /// compiler owns the program's function directory, and its row must be
    /// provided where it runs, by the function's own row or by the line's
    /// `execute` prefix. Other namespaces and `#tags` are other packs' and
    /// pass.
    fn command_calls(
        &mut self,
        cx: &mut FnCtx,
        row: &Row,
        text: &str,
        calls: &[seam_mc::command::Call],
        span_of: impl Fn(&std::ops::Range<usize>) -> Span,
    ) {
        for call in calls {
            let id = &text[call.range.clone()];
            let Some(path) = id
                .strip_prefix(self.namespace.as_str())
                .and_then(|rest| rest.strip_prefix(':'))
            else {
                continue;
            };
            let span = span_of(&call.range);
            let Some(reference) = self.symbols.function_at_path(path) else {
                let paths = self.symbols.function_paths();
                let mut diagnostic =
                    Diagnostic::error(format!("`{id}` names no function of this program"))
                        .with_label(span, "unknown function")
                        .with_note(format!(
                            "the compiler owns `data/{}/function/`, so a function there is one the program declares",
                            self.namespace
                        ));
                if let Some(candidate) =
                    seam_mc::distance::nearest(path, paths.iter().map(String::as_str), 3)
                {
                    diagnostic = diagnostic
                        .with_help(format!("did you mean `{}:{candidate}`?", self.namespace));
                }
                self.error(diagnostic);
                continue;
            };
            // A coroutine's start function runs its first segment only.
            let is_async = self.symbols.function(reference).is_async;
            self.note_call(cx, reference, is_async);
            let callee = self.symbols.function(reference);
            let callee_row = callee.row.clone();
            let shown = match callee.class {
                Some(class) => format!("{}.{}", self.class_name(class), callee.name),
                None => callee.name.clone(),
            };
            // What the function runs with: what the prefix provides, or the
            // function's own row; nothing when `schedule` runs it apart.
            let (has_this, has_at) = if call.detached {
                (false, false)
            } else {
                (
                    call.this || row.this != This::None,
                    call.at || row.at != At::None,
                )
            };
            let apart = if call.detached {
                "it runs apart from this line, as the server, with neither".to_owned()
            } else {
                format!("`{}` has none", cx.name)
            };
            if let This::Entity(class) = callee_row.this
                && !has_this
            {
                let class_name = self.class_name(class);
                self.error(
                    Diagnostic::error(format!(
                        "`function {id}` needs an executor: `{shown}` is declared `as {class_name}`, but {apart}"
                    ))
                    .with_label(span, format!("runs as a {class_name}"))
                    .with_help(format!(
                        "run it under `execute as <selector>`, or call `{shown}()` from a function that declares `as {class_name}`"
                    )),
                );
            }
            if callee_row.at != At::None && !has_at {
                self.error(
                    Diagnostic::error(format!(
                        "`function {id}` needs a position: `{shown}` is declared `at`, but {apart}"
                    ))
                    .with_label(span, "runs at a position")
                    .with_help(
                        "run it under `execute at <selector>` or `positioned`, or inside `at this { ... }`",
                    ),
                );
            } else if callee_row.at != At::None && !call.at && !call.detached {
                self.stale_position(
                    cx,
                    span,
                    &format!("`{shown}` runs at the position taken when `at this` was entered"),
                );
            }
        }
    }

    /// Where each splice stands (design 3.11, #16). Inside a text component
    /// argument it becomes a component, in component position
    /// (`["", ${hp}]`) or inside a double-quoted string that stands where
    /// a component is read (`"HP: ${hp}"`, #127), which the lowering reads
    /// from `text_splices`; in a field that takes a plain string (`text`)
    /// a run-time value is an error; inside a
    /// single-quoted string it is an error, since only JSON text is
    /// interpolated. Inside quoted text of any other argument a run-time
    /// value is an error: its place would land as text for the player to
    /// read. A constant folds to its text and an entity to its selector,
    /// which a string takes.
    fn text_forms(
        &mut self,
        cx: &FnCtx,
        command: &CommandText,
        text: &str,
        parsed: &seam_mc::parse::Parsed,
        placed: &[(std::ops::Range<usize>, std::ops::Range<usize>)],
        span_of: impl Fn(&std::ops::Range<usize>) -> Span,
    ) {
        let components: Vec<std::ops::Range<usize>> = parsed
            .args()
            .filter(|arg| arg.parser == "minecraft:component")
            .map(|arg| arg.range.clone())
            .collect();
        let skip: Vec<std::ops::Range<usize>> = placed.iter().map(|(new, _)| new.clone()).collect();
        for (splice, (new, _)) in command.splices.iter().zip(placed) {
            let ty = self.types.get(&splice.expr.span());
            let component = components
                .iter()
                .find(|c| c.start <= new.start && new.end <= c.end);
            let quote = seam_mc::snbt::quote_at(text, new.start, &skip);
            // A field that takes a plain string, such as `text` (#127).
            let plain = component.is_some_and(|c| {
                let inner: Vec<_> = skip
                    .iter()
                    .filter(|r| c.start <= r.start && r.end <= c.end)
                    .map(|r| r.start - c.start..r.end - c.start)
                    .collect();
                matches!(quote, Some((b'"', open))
                    if !seam_mc::command::component_position(&text[c.clone()], open - c.start, &inner))
            });
            if component.is_some() && !plain {
                match quote {
                    Some((b'"', open)) => match string_end(text, new.end, &skip) {
                        Some(close) => {
                            let string = source_range(placed, open..close + 1);
                            self.text_splices
                                .insert(splice.expr.span(), TextForm::Quoted { string });
                        }
                        None => self.error(
                            Diagnostic::error("the quoted text around `${...}` is not closed")
                                .with_label(span_of(&(open..open + 1)), "opened here"),
                        ),
                    },
                    Some(_) => self.error(
                        Diagnostic::error(
                            "`${...}` inside a single-quoted string is not interpolated",
                        )
                        .with_label(splice.expr.span(), "here")
                        .with_help("write the text with double quotes: a JSON string"),
                    ),
                    None => {
                        self.text_splices
                            .insert(splice.expr.span(), TextForm::Component);
                    }
                }
                continue;
            }
            if quote.is_some()
                && !splice.dynamic
                && !self.is_constant(cx, &splice.expr)
                && matches!(ty, Some(ty) if !matches!(ty, Ty::Entity(..) | Ty::Unit))
            {
                let shown = match &splice.expr {
                    Expr::Name(ident) => format!("`{}`", ident.name),
                    Expr::Field { name, .. } => format!("`{}`", name.name),
                    _ => "the expression".to_owned(),
                };
                if plain {
                    self.error(
                        Diagnostic::error(
                            "a run-time value cannot be spliced into this string of a text component",
                        )
                        .with_label(splice.expr.span(), "a run-time value")
                        .with_note("the game reads this field as a plain string, which cannot hold the component that displays the value")
                        .with_help(r#"move the value into a component of `extra`, as in `{"text":"HP ","extra":[${hp}]}`, or write `dyn ${...}`"#),
                    );
                    continue;
                }
                self.error(
                    Diagnostic::error(
                        "`${...}` inside quoted text splices the place of the value, not the value",
                    )
                    .with_label(splice.expr.span(), "a run-time value")
                    .with_note(format!(
                        "the string would hold the place of {shown}, a score holder and an objective, where the value was meant"
                    ))
                    .with_help(
                        "`${...}` inside text displays a value only in a text component argument (`tellraw`, `title`, `bossbar ... name`, ...); here write `dyn ${...}`, or an unchecked line",
                    ),
                );
            }
        }
    }

    /// Whether an expression is a compile-time constant.
    pub(super) fn is_constant(&self, cx: &FnCtx, expr: &Expr) -> bool {
        match expr {
            Expr::Int(..) | Expr::Float(..) | Expr::Bool(..) | Expr::Str(..) => true,
            Expr::Name(ident) => match cx.lookup(&ident.name) {
                Some(Binding::Local {
                    location: Location::Const,
                    ..
                }) => true,
                Some(_) => false,
                None => self.symbols.const_named(&ident.name).is_some(),
            },
            // `Phase.Idle`
            Expr::Field { base, name } => match &**base {
                Expr::Name(prefix) => self.variant_value(cx, &prefix.name, &name.name).is_some(),
                _ => false,
            },
            Expr::Unary { expr: inner, .. } => self.is_constant(cx, inner),
            Expr::Binary { lhs, rhs, .. } => self.is_constant(cx, lhs) && self.is_constant(cx, rhs),
            // A built-in that folds, on constants (syntax 7).
            Expr::Call { callee, args, span } => {
                let builtin = match self.calls.get(span) {
                    Some(CallTarget::Builtin(name)) => Some(*name),
                    Some(CallTarget::Fn(_) | CallTarget::Extern(_)) => None,
                    // Not typed yet: a plain name of a built-in.
                    None => match &**callee {
                        Expr::Name(name) if cx.lookup(&name.name).is_none() => {
                            FOLDING_BUILTINS.iter().copied().find(|b| *b == name.name)
                        }
                        _ => None,
                    },
                };
                builtin.is_some_and(|name| FOLDING_BUILTINS.contains(&name))
                    && args.iter().all(|arg| self.is_constant(cx, arg))
            }
            _ => false,
        }
    }
}

/// The built-ins that fold on constant arguments (syntax 7).
const FOLDING_BUILTINS: &[&str] = &[
    "abs", "avg", "ceil", "cos", "float", "floor", "int", "max", "min", "pow", "round", "sin",
    "sqrt", "truncate",
];

/// A command's text for a message: cut after 39 characters.
fn shorten(command: &str) -> String {
    if command.chars().count() > 40 {
        format!("{}…", command.chars().take(39).collect::<String>())
    } else {
        command.to_owned()
    }
}

/// A diagnostic's message with the placeholder of a splice, or any part of
/// it, replaced by the splice as the source writes it.
fn name_splice(message: &str, placeholder: &str, source: &str) -> String {
    let mut message = message.replace(placeholder, source);
    for fragment in [
        "#seam.splice",
        "seam.splice",
        "storage seam:splice x",
        "seam:splice",
        "$seam_splice",
    ] {
        message = message.replace(fragment, source);
    }
    message
}

/// A byte range of the text with placeholders, as a range of the command's
/// own text: inside a placeholder it is the splice, elsewhere the same
/// bytes shifted by the placeholders before them.
fn source_range(
    placed: &[(std::ops::Range<usize>, std::ops::Range<usize>)],
    range: std::ops::Range<usize>,
) -> std::ops::Range<usize> {
    for (new, old) in placed {
        if range.start >= new.start && range.start < new.end {
            return old.clone();
        }
    }
    let shift = |position: usize| -> usize {
        let mut shifted = position as isize;
        for (new, old) in placed {
            if new.end <= position {
                shifted += old.len() as isize - new.len() as isize;
            }
        }
        shifted.max(0) as usize
    };
    shift(range.start)..shift(range.end)
}

/// A command line as the tree reads it, from `Checker::placed_text`.
struct PlacedText {
    text: String,
    /// Each placeholder's range in `text`, with its splice's range in the
    /// command.
    placed: Vec<(std::ops::Range<usize>, std::ops::Range<usize>)>,
    /// The placeholders whose text is not read.
    unchecked: Vec<std::ops::Range<usize>>,
    /// The placeholders of constants known only per copy of a `const for`.
    per_copy: Vec<std::ops::Range<usize>>,
    /// The string constants quoted by `quote_strings`.
    quoted: Vec<std::ops::Range<usize>>,
}

/// The index of the double quote that closes the string open at `from`,
/// the `skip` ranges not read.
fn string_end(text: &str, from: usize, skip: &[std::ops::Range<usize>]) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut i = from;
    while i < bytes.len() {
        if let Some(range) = skip.iter().find(|r| r.start <= i && i < r.end) {
            i = range.end;
            continue;
        }
        match bytes[i] {
            b'\\' => i += 1,
            b'"' => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}
