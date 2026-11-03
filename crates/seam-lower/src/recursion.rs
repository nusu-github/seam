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

use petgraph::algo::tarjan_scc;
use petgraph::graph::{DiGraph, NodeIndex};
use petgraph::visit::Dfs;

use super::*;

/// The call graph of the program: a node per declared function, an edge
/// per call that the checker resolved.
#[derive(Debug, Default)]
pub(super) struct CallGraph {
    pub graph: DiGraph<FnRef, ()>,
    pub index: HashMap<FnRef, NodeIndex>,
}

impl CallGraph {
    /// Every function reachable from `from` through calls, `from` first,
    /// in depth-first order.
    pub fn reachable(&self, from: FnRef) -> Vec<FnRef> {
        let mut out = Vec::new();
        let mut dfs = Dfs::new(&self.graph, self.index[&from]);
        while let Some(node) = dfs.next(&self.graph) {
            out.push(self.graph[node]);
        }
        out
    }

    /// The strongly connected components with more than one function or a
    /// self-call, as a component number per function.
    pub fn cycles(&self) -> HashMap<FnRef, usize> {
        let mut cycles = HashMap::new();
        for (number, component) in tarjan_scc(&self.graph).into_iter().enumerate() {
            let cyclic = component.len() > 1
                || component
                    .first()
                    .is_some_and(|&v| self.graph.contains_edge(v, v));
            if cyclic {
                for v in component {
                    cycles.insert(self.graph[v], number);
                }
            }
        }
        cycles
    }
}

impl Lowerer<'_> {
    /// The call graph, from one walk over every function body.
    pub(super) fn build_call_graph(&self) -> CallGraph {
        let declared = self.declared_functions();
        let mut graph = DiGraph::new();
        let mut index = HashMap::new();
        for (reference, _) in &declared {
            index.insert(*reference, graph.add_node(*reference));
        }
        for (reference, decl) in &declared {
            let mut callees = Vec::new();
            self.callees_in_block(&decl.body.stmts, &mut callees);
            for callee in callees {
                if let Some(&to) = index.get(&callee) {
                    graph.update_edge(index[reference], to, ());
                }
            }
        }
        CallGraph { graph, index }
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
            Stmt::Match {
                scrutinee, arms, ..
            } => {
                self.callees_in_expr(scrutinee, out);
                for arm in arms {
                    self.callees_in_block(&arm.body.stmts, out);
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
            // The kept branch when the checker chose it, both otherwise.
            Stmt::ConstIf {
                then,
                otherwise,
                span,
                ..
            } => {
                if self.checked.const_branch(*span) != Some(false) {
                    self.callees_in_block(&then.stmts, out);
                }
                if let Some(block) = otherwise
                    && self.checked.const_branch(*span) != Some(true)
                {
                    self.callees_in_block(&block.stmts, out);
                }
            }
            Stmt::ConstFor { body, .. } => self.callees_in_block(&body.stmts, out),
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
                // A `function` of this program named in the line is a call
                // too (design 3.11), so that recursion through it gets its
                // frames.
                for path in
                    seam_mc::command::own_function_calls(&command.text, &self.program.namespace)
                {
                    if let Some(reference) = self.checked.symbols.function_at_path(&path) {
                        out.push(reference);
                    }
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
            | Expr::This(_)
            | Expr::Extern { .. } => {}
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
        Stmt::Match { arms, .. } => arms
            .iter()
            .any(|arm| returns_inside_blocks(&arm.body.stmts, true)),
        // Unrolled and chosen inline: a `return` there is where it stands.
        Stmt::ConstIf {
            then, otherwise, ..
        } => {
            returns_inside_blocks(&then.stmts, nested)
                || otherwise
                    .as_ref()
                    .is_some_and(|b| returns_inside_blocks(&b.stmts, nested))
        }
        Stmt::ConstFor { body, .. } => returns_inside_blocks(&body.stmts, nested),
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
