//! The names a coroutine body mentions after its first `await`, or anywhere
//! in a loop that awaits: what must survive a suspension. The checker uses
//! the set to reject storage-backed names there (spec 3.8), the lowering to
//! give the rest per-entity scores.

use crate::ast::*;
use std::collections::HashSet;

/// The names that must live per entity: those mentioned after the first
/// `await` of the function, or anywhere in a loop that awaits, including
/// the counter of such a loop. Returns whether an await was seen.
pub fn names_after_await(stmts: &[Stmt], mut after: bool, out: &mut HashSet<String>) -> bool {
    for stmt in stmts {
        match stmt {
            Stmt::AwaitTime(..) => after = true,
            Stmt::AwaitUntil(cond) => {
                // Rechecked at every resume.
                names_in_expr(cond, out);
                after = true;
            }
            Stmt::While { cond, body } => {
                if after || body.awaits() {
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
                if after || body.awaits() {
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
                if other.awaits() {
                    after = true;
                }
            }
        }
    }
    after
}

pub fn names_in_block(stmts: &[Stmt], out: &mut HashSet<String>) {
    for stmt in stmts {
        names_in_stmt(stmt, out);
    }
}

/// Every name an expression of the statement mentions, blocks included.
pub fn names_in_stmt(stmt: &Stmt, out: &mut HashSet<String>) {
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
        Stmt::Expr(expr)
        | Stmt::AwaitUntil(expr)
        | Stmt::AwaitCall(expr)
        | Stmt::Start(expr)
        | Stmt::Cancel(expr) => names_in_expr(expr, out),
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
        Stmt::Match {
            scrutinee, arms, ..
        } => {
            names_in_expr(scrutinee, out);
            for arm in arms {
                names_in_block(&arm.body.stmts, out);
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
        Stmt::ConstIf {
            cond,
            then,
            otherwise,
            ..
        } => {
            names_in_expr(cond, out);
            names_in_block(&then.stmts, out);
            if let Some(block) = otherwise {
                names_in_block(&block.stmts, out);
            }
        }
        Stmt::ConstFor {
            name,
            from,
            to,
            body,
            ..
        } => {
            out.insert(name.name.clone());
            names_in_expr(from, out);
            names_in_expr(to, out);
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

pub fn names_in_expr(expr: &Expr, out: &mut HashSet<String>) {
    let mut idents = Vec::new();
    idents_in_expr(expr, &mut idents);
    out.extend(idents.into_iter().map(|ident| ident.name));
}

/// Every name an expression mentions, with the span of each mention.
pub fn idents_in_expr(expr: &Expr, out: &mut Vec<Ident>) {
    match expr {
        Expr::Name(ident) => out.push(ident.clone()),
        Expr::Field { base, .. } => idents_in_expr(base, out),
        Expr::Index { base, index, .. } => {
            idents_in_expr(base, out);
            idents_in_expr(index, out);
        }
        Expr::Call { callee, args, .. } => {
            idents_in_expr(callee, out);
            for arg in args {
                idents_in_expr(arg, out);
            }
        }
        Expr::Unary { expr, .. } | Expr::Old(expr, _) | Expr::Dyn(expr, _) => {
            idents_in_expr(expr, out)
        }
        Expr::Binary { lhs, rhs, .. } => {
            idents_in_expr(lhs, out);
            idents_in_expr(rhs, out);
        }
        Expr::Selector { args, .. } => {
            for arg in args {
                match arg {
                    SelectorArg::Compare { value, .. } => idents_in_expr(value, out),
                    SelectorArg::Between { low, high, .. } => {
                        idents_in_expr(low, out);
                        idents_in_expr(high, out);
                    }
                    _ => {}
                }
            }
        }
        Expr::CommandResult { command, .. } => {
            for splice in &command.splices {
                idents_in_expr(&splice.expr, out);
            }
        }
        Expr::Int(..)
        | Expr::Float(..)
        | Expr::Bool(..)
        | Expr::Str(..)
        | Expr::This(_)
        | Expr::Extern { .. } => {}
    }
}
