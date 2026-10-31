//! Recursion (design 3.5, D4): the call graph's cycles, and the NBT stack
//! that a call inside a cycle uses.
//!
//! Registers are fixed per function, so a call that may re-enter the
//! caller would clobber them. Around every call that stays inside a
//! strongly connected component of the call graph, the caller pushes a
//! frame onto the list `frames` of the storage `<namespace>:seam/stack`, saves its
//! registers into it (parameters, locals and the temporaries used so far,
//! except the register that receives the result), makes the call, restores
//! them and pops the frame. The callee never touches the stack, so an early
//! `return` leaves it balanced. Calls between functions of different
//! components, and calls into functions outside any cycle, stay plain.

use std::collections::HashMap;

use super::*;

impl Lowerer<'_> {
    /// The strongly connected components of the call graph with more than
    /// one function or a self-call, as a component number per function.
    pub(super) fn call_cycles(&self) -> HashMap<FnRef, usize> {
        let symbols = &self.checked.symbols;
        let mut nodes: Vec<FnRef> = Vec::new();
        let mut bodies: Vec<(&FnDecl, Option<ClassId>)> = Vec::new();
        for item in &self.module.items {
            match item {
                Item::Entity(decl) => {
                    if let Some(class) = symbols.class_named(&decl.name.name) {
                        for (index, method) in decl.methods.iter().enumerate() {
                            if index < symbols.class(class).methods.len() {
                                nodes.push(FnRef::Method(class, index));
                                bodies.push((method, Some(class)));
                            }
                        }
                    }
                }
                Item::Fn(decl) => {
                    if let Some(index) = symbols.free_fn_named(&decl.name.name) {
                        nodes.push(FnRef::Free(index));
                        bodies.push((decl, None));
                    }
                }
                _ => {}
            }
        }
        let index_of: HashMap<FnRef, usize> =
            nodes.iter().enumerate().map(|(i, r)| (*r, i)).collect();
        let mut edges: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
        for (from, (decl, class)) in bodies.iter().enumerate() {
            let mut callees = Vec::new();
            self.callees_in_block(&decl.body.stmts, *class, &mut callees);
            for callee in callees {
                if let Some(&to) = index_of.get(&callee) {
                    edges[from].push(to);
                }
            }
        }
        let mut tarjan = Tarjan {
            edges: &edges,
            index: vec![None; nodes.len()],
            low: vec![0; nodes.len()],
            on_stack: vec![false; nodes.len()],
            stack: Vec::new(),
            next: 0,
            components: Vec::new(),
        };
        for v in 0..nodes.len() {
            if tarjan.index[v].is_none() {
                tarjan.visit(v);
            }
        }
        let mut cycles = HashMap::new();
        for (number, component) in tarjan.components.iter().enumerate() {
            let cyclic =
                component.len() > 1 || component.first().is_some_and(|&v| edges[v].contains(&v));
            if cyclic {
                for &v in component {
                    cycles.insert(nodes[v], number);
                }
            }
        }
        cycles
    }

    /// Whether a call from `caller` to `callee` stays inside one cycle.
    pub(super) fn same_cycle(&self, caller: FnRef, callee: FnRef) -> bool {
        match (self.cycles.get(&caller), self.cycles.get(&callee)) {
            (Some(a), Some(b)) => a == b,
            _ => false,
        }
    }

    pub(super) fn callees_in_block(
        &self,
        stmts: &[Stmt],
        class: Option<ClassId>,
        out: &mut Vec<FnRef>,
    ) {
        for stmt in stmts {
            self.callees_in_stmt(stmt, class, out);
        }
    }

    fn callees_in_stmt(&self, stmt: &Stmt, class: Option<ClassId>, out: &mut Vec<FnRef>) {
        match stmt {
            Stmt::Local { init, .. } | Stmt::Let { init, .. } => {
                self.callees_in_expr(init, class, out)
            }
            Stmt::Assign { place, value, .. } => {
                self.callees_in_expr(place, class, out);
                self.callees_in_expr(value, class, out);
            }
            Stmt::Expr(expr)
            | Stmt::Start(expr)
            | Stmt::AwaitUntil(expr)
            | Stmt::AwaitCall(expr) => self.callees_in_expr(expr, class, out),
            Stmt::Cancel(_) => {}
            Stmt::If {
                cond,
                then,
                otherwise,
            } => {
                self.callees_in_expr(cond, class, out);
                self.callees_in_block(&then.stmts, class, out);
                if let Some(block) = otherwise {
                    self.callees_in_block(&block.stmts, class, out);
                }
            }
            Stmt::IfLet {
                value,
                then,
                otherwise,
                ..
            } => {
                self.callees_in_expr(value, class, out);
                let bound = self.class_of_expr(value);
                self.callees_in_block(&then.stmts, bound, out);
                if let Some(block) = otherwise {
                    self.callees_in_block(&block.stmts, class, out);
                }
            }
            Stmt::ForQuery { query, body, .. } => {
                self.callees_in_expr(query, class, out);
                let bound = self.class_of_expr(query);
                self.callees_in_block(&body.stmts, bound, out);
            }
            Stmt::ForRange { from, to, body, .. } => {
                self.callees_in_expr(from, class, out);
                self.callees_in_expr(to, class, out);
                self.callees_in_block(&body.stmts, class, out);
            }
            Stmt::While { cond, body } => {
                self.callees_in_expr(cond, class, out);
                self.callees_in_block(&body.stmts, class, out);
            }
            Stmt::AtThis(body)
            | Stmt::Positioned(_, body)
            | Stmt::In(_, body)
            | Stmt::Anchored(_, body) => self.callees_in_block(&body.stmts, class, out),
            Stmt::Summon {
                class: name, body, ..
            }
            | Stmt::Attach {
                class: name, body, ..
            } => {
                if let Some(block) = body {
                    let summoned = self.checked.symbols.class_named(&name.name);
                    self.callees_in_block(&block.stmts, summoned, out);
                }
            }
            Stmt::Return(value, _) => {
                if let Some(expr) = value {
                    self.callees_in_expr(expr, class, out);
                }
            }
            Stmt::Command(command, _) => {
                for splice in &command.splices {
                    self.callees_in_expr(&splice.expr, class, out);
                }
            }
            Stmt::AwaitTime(..)
            | Stmt::Unchecked(..)
            | Stmt::Break(_)
            | Stmt::Continue(_)
            | Stmt::Detach { .. } => {}
        }
    }

    fn callees_in_expr(&self, expr: &Expr, class: Option<ClassId>, out: &mut Vec<FnRef>) {
        let symbols = &self.checked.symbols;
        match expr {
            Expr::Call { callee, args, .. } => {
                match &**callee {
                    Expr::Name(ident) => {
                        let method = class.and_then(|c| symbols.method(c, &ident.name));
                        if let Some(reference) =
                            method.or_else(|| symbols.free_fn_named(&ident.name).map(FnRef::Free))
                        {
                            out.push(reference);
                        }
                    }
                    Expr::Field { base, name } => {
                        if let Some(target) = self.class_of_expr(base)
                            && let Some(reference) = symbols.method(target, &name.name)
                        {
                            out.push(reference);
                        }
                        self.callees_in_expr(base, class, out);
                    }
                    other => self.callees_in_expr(other, class, out),
                }
                for arg in args {
                    self.callees_in_expr(arg, class, out);
                }
            }
            Expr::Field { base, .. } => self.callees_in_expr(base, class, out),
            Expr::Index { base, index, .. } => {
                self.callees_in_expr(base, class, out);
                self.callees_in_expr(index, class, out);
            }
            Expr::Unary { expr, .. } | Expr::Old(expr, _) | Expr::Dyn(expr, _) => {
                self.callees_in_expr(expr, class, out)
            }
            Expr::Binary { lhs, rhs, .. } => {
                self.callees_in_expr(lhs, class, out);
                self.callees_in_expr(rhs, class, out);
            }
            Expr::Selector { args, .. } => {
                for arg in args {
                    match arg {
                        SelectorArg::Compare { value, .. } => {
                            self.callees_in_expr(value, class, out)
                        }
                        SelectorArg::Between { low, high, .. } => {
                            self.callees_in_expr(low, class, out);
                            self.callees_in_expr(high, class, out);
                        }
                        _ => {}
                    }
                }
            }
            Expr::CommandResult { command, .. } => {
                for splice in &command.splices {
                    self.callees_in_expr(&splice.expr, class, out);
                }
            }
            Expr::Int(..)
            | Expr::Float(..)
            | Expr::Bool(..)
            | Expr::Str(..)
            | Expr::Name(_)
            | Expr::This(_) => {}
        }
    }

    /// The class of an entity expression, from the checker.
    fn class_of_expr(&self, expr: &Expr) -> Option<ClassId> {
        match self.checked.types.get(&expr.span()) {
            Some(crate::types::Ty::Entity(class, _)) => Some(*class),
            _ => None,
        }
    }
}

/// Whether a `return` sits inside a block of the function, so that the
/// block-return flag is in use.
pub(super) fn returns_inside_blocks(stmts: &[Stmt], nested: bool) -> bool {
    stmts.iter().any(|stmt| match stmt {
        Stmt::Return(..) => nested,
        Stmt::If {
            then, otherwise, ..
        }
        | Stmt::IfLet {
            then, otherwise, ..
        } => {
            returns_inside_blocks(&then.stmts, true)
                || otherwise
                    .as_ref()
                    .is_some_and(|b| returns_inside_blocks(&b.stmts, true))
        }
        Stmt::ForQuery { body, .. }
        | Stmt::ForRange { body, .. }
        | Stmt::While { body, .. }
        | Stmt::AtThis(body)
        | Stmt::Positioned(_, body)
        | Stmt::In(_, body)
        | Stmt::Anchored(_, body) => returns_inside_blocks(&body.stmts, true),
        Stmt::Summon { body, .. } | Stmt::Attach { body, .. } => body
            .as_ref()
            .is_some_and(|b| returns_inside_blocks(&b.stmts, true)),
        _ => false,
    })
}

struct Tarjan<'g> {
    edges: &'g [Vec<usize>],
    index: Vec<Option<usize>>,
    low: Vec<usize>,
    on_stack: Vec<bool>,
    stack: Vec<usize>,
    next: usize,
    components: Vec<Vec<usize>>,
}

impl Tarjan<'_> {
    fn visit(&mut self, v: usize) {
        self.index[v] = Some(self.next);
        self.low[v] = self.next;
        self.next += 1;
        self.stack.push(v);
        self.on_stack[v] = true;
        for &w in &self.edges[v] {
            match self.index[w] {
                None => {
                    self.visit(w);
                    self.low[v] = self.low[v].min(self.low[w]);
                }
                Some(index) if self.on_stack[w] => {
                    self.low[v] = self.low[v].min(index);
                }
                _ => {}
            }
        }
        if Some(self.low[v]) == self.index[v] {
            let mut component = Vec::new();
            loop {
                let w = self.stack.pop().expect("tarjan stack");
                self.on_stack[w] = false;
                component.push(w);
                if w == v {
                    break;
                }
            }
            self.components.push(component);
        }
    }
}
