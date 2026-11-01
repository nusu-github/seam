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
        let mut nodes: Vec<FnRef> = Vec::new();
        let mut bodies: Vec<&FnDecl> = Vec::new();
        for (reference, decl) in self.declared_functions() {
            nodes.push(reference);
            bodies.push(decl);
        }
        let index_of: HashMap<FnRef, usize> =
            nodes.iter().enumerate().map(|(i, r)| (*r, i)).collect();
        let mut edges: Vec<Vec<usize>> = vec![Vec::new(); nodes.len()];
        for (from, decl) in bodies.iter().enumerate() {
            let mut callees = Vec::new();
            self.callees_in_block(&decl.body.stmts, &mut callees);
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

    pub(super) fn callees_in_block(&self, stmts: &[Stmt], out: &mut Vec<FnRef>) {
        for stmt in stmts {
            self.callees_in_stmt(stmt, out);
        }
    }

    fn callees_in_stmt(&self, stmt: &Stmt, out: &mut Vec<FnRef>) {
        match stmt {
            Stmt::Local { init, .. } | Stmt::Let { init, .. } => self.callees_in_expr(init, out),
            Stmt::Assign { place, value, .. } => {
                self.callees_in_expr(place, out);
                self.callees_in_expr(value, out);
            }
            Stmt::Expr(expr)
            | Stmt::Start(expr)
            | Stmt::AwaitUntil(expr)
            | Stmt::AwaitCall(expr) => self.callees_in_expr(expr, out),
            Stmt::Cancel(_) => {}
            Stmt::If {
                cond,
                then,
                otherwise,
            } => {
                self.callees_in_expr(cond, out);
                self.callees_in_block(&then.stmts, out);
                if let Some(block) = otherwise {
                    self.callees_in_block(&block.stmts, out);
                }
            }
            Stmt::IfLet {
                value,
                then,
                otherwise,
                ..
            } => {
                self.callees_in_expr(value, out);
                self.callees_in_block(&then.stmts, out);
                if let Some(block) = otherwise {
                    self.callees_in_block(&block.stmts, out);
                }
            }
            Stmt::ForQuery { query, body, .. } => {
                self.callees_in_expr(query, out);
                self.callees_in_block(&body.stmts, out);
            }
            Stmt::ForRange { from, to, body, .. } => {
                self.callees_in_expr(from, out);
                self.callees_in_expr(to, out);
                self.callees_in_block(&body.stmts, out);
            }
            Stmt::While { cond, body } => {
                self.callees_in_expr(cond, out);
                self.callees_in_block(&body.stmts, out);
            }
            Stmt::AtThis(body)
            | Stmt::Positioned(_, body)
            | Stmt::In(_, body)
            | Stmt::Anchored(_, body) => self.callees_in_block(&body.stmts, out),
            Stmt::Summon { body, .. } | Stmt::Attach { body, .. } => {
                if let Some(block) = body {
                    self.callees_in_block(&block.stmts, out);
                }
            }
            Stmt::Return(value, _) => {
                if let Some(expr) = value {
                    self.callees_in_expr(expr, out);
                }
            }
            Stmt::Command(command, _) => {
                for splice in &command.splices {
                    self.callees_in_expr(&splice.expr, out);
                }
            }
            Stmt::AwaitTime(..)
            | Stmt::Unchecked(..)
            | Stmt::Break(_)
            | Stmt::Continue(_)
            | Stmt::Detach { .. } => {}
        }
    }

    fn callees_in_expr(&self, expr: &Expr, out: &mut Vec<FnRef>) {
        match expr {
            Expr::Call { callee, args, span } => {
                if let Some(reference) = self.checked.fn_at(*span) {
                    out.push(reference);
                }
                match &**callee {
                    Expr::Name(_) => {}
                    Expr::Field { base, .. } => self.callees_in_expr(base, out),
                    other => self.callees_in_expr(other, out),
                }
                for arg in args {
                    self.callees_in_expr(arg, out);
                }
            }
            Expr::Field { base, .. } => self.callees_in_expr(base, out),
            Expr::Index { base, index, .. } => {
                self.callees_in_expr(base, out);
                self.callees_in_expr(index, out);
            }
            Expr::Unary { expr, .. } | Expr::Old(expr, _) | Expr::Dyn(expr, _) => {
                self.callees_in_expr(expr, out)
            }
            Expr::Binary { lhs, rhs, .. } => {
                self.callees_in_expr(lhs, out);
                self.callees_in_expr(rhs, out);
            }
            Expr::Selector { args, .. } => {
                for arg in args {
                    match arg {
                        SelectorArg::Compare { value, .. } => self.callees_in_expr(value, out),
                        SelectorArg::Between { low, high, .. } => {
                            self.callees_in_expr(low, out);
                            self.callees_in_expr(high, out);
                        }
                        _ => {}
                    }
                }
            }
            Expr::CommandResult { command, .. } => {
                for splice in &command.splices {
                    self.callees_in_expr(&splice.expr, out);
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
