//! The `cost <= n` clause (design 3.7 and 3.9): the chain cost of the
//! lowered function, with every selector cardinality bounded by an
//! `assume count(<query>) <= k` clause of the same function, must not exceed
//! `n`. Release builds are checked; a debug build carries its wrappers and
//! is not what the budget is for.

use super::*;
use crate::cost::{CostError, chain_cost};

impl Lowerer<'_> {
    /// Check every function that declares a budget.
    pub(super) fn check_costs(&mut self) {
        let module = self.module;
        let symbols = &self.checked.symbols;
        let mut decls: Vec<(&FnDecl, FnRef)> = Vec::new();
        for item in &module.items {
            match item {
                Item::Entity(decl) => {
                    if let Some(class) = symbols.class_named(&decl.name.name) {
                        for (index, method) in decl.methods.iter().enumerate() {
                            decls.push((method, FnRef::Method(class, index)));
                        }
                    }
                }
                Item::Fn(decl) => {
                    if let Some(index) = symbols.free_fn_named(&decl.name.name) {
                        decls.push((decl, FnRef::Free(index)));
                    }
                }
                _ => {}
            }
        }
        for (decl, reference) in decls {
            let Some((budget, span)) = decl.cost else {
                continue;
            };
            let Some(&id) = self.fn_ids.get(&reference) else {
                continue;
            };
            let this = match symbols.function(reference).row.this {
                This::Entity(class) => Some(class),
                This::None => None,
            };
            self.check_cost(decl, id, this, budget, span);
        }
    }

    fn check_cost(
        &mut self,
        decl: &FnDecl,
        id: FnId,
        this: Option<ClassId>,
        budget: i64,
        span: Span,
    ) {
        let name = self.program.function(id).path.clone();
        if let Some((what, where_)) = self.opaque_command(decl, this) {
            self.errors.push(
                Diagnostic::error(format!(
                    "the cost of `{name}` is unknown: a vanilla command {what}"
                ))
                .with_label(span, "this budget cannot be checked")
                .with_label(where_, "this command")
                .with_help("call the function from Seam, or fork with `for`, so that the compiler sees the cost"),
            );
            return;
        }
        let cost = match chain_cost(&self.program, id) {
            Ok(cost) => cost,
            Err(CostError::Recursive(inner)) => {
                let through = self.program.function(inner).path.clone();
                self.errors.push(
                    Diagnostic::error(format!(
                        "the cost of `{name}` is unbounded: `{through}` loops or recurses without a bound"
                    ))
                    .with_label(span, "this budget cannot be checked")
                    .with_help("bound the loop, or remove the `cost` clause"),
                );
                return;
            }
        };
        let bounds = self.assumed_bounds(decl, &name, this);
        let mut total: i128 = i128::from(cost.constant);
        let mut unbounded: Vec<String> = Vec::new();
        for (key, coefficient) in &cost.terms {
            let mut product = i128::from(*coefficient);
            for selector in key {
                match bounds.get(selector) {
                    Some(bound) => product *= i128::from(*bound),
                    None => {
                        if !unbounded.contains(selector) {
                            unbounded.push(selector.clone());
                        }
                    }
                }
            }
            total += product;
        }
        if !unbounded.is_empty() {
            let list = unbounded
                .iter()
                .map(|selector| format!("|{selector}|"))
                .collect::<Vec<_>>()
                .join(", ");
            self.errors.push(
                Diagnostic::error(format!(
                    "the cost of `{name}` is {cost}, and nothing bounds {list}"
                ))
                .with_label(span, "this budget cannot be checked")
                .with_help("add `assume count(<query>) <= k` for each selector"),
            );
            return;
        }
        if total > i128::from(budget) {
            self.errors.push(
                Diagnostic::error(format!(
                    "`{name}` costs up to {total} commands per chain, more than its budget of {budget}"
                ))
                .with_label(span, format!("chain cost {cost} under the assumptions"))
                .with_help("raise the budget, tighten the assumptions, or shorten the function"),
            );
        }
    }

    /// The first vanilla command, in the function or anything it calls,
    /// whose cost the compiler cannot know: one that calls a `function`,
    /// whose lines are outside the program, or an `execute` that forks
    /// through `as`, `at`, `on` or `facing`, whose contexts are not in the
    /// cost. The command tree is not followed inside `execute` (3.11), so
    /// the words are matched as written.
    fn opaque_command(&self, decl: &FnDecl, this: Option<ClassId>) -> Option<(String, Span)> {
        let mut seen: Vec<FnRef> = Vec::new();
        let mut pending: Vec<(&FnDecl, Option<ClassId>)> = vec![(decl, this)];
        while let Some((decl, class)) = pending.pop() {
            if let Some(found) = opaque_in_block(&decl.body.stmts) {
                return Some(found);
            }
            let mut callees = Vec::new();
            self.callees_in_block(&decl.body.stmts, class, &mut callees);
            for callee in callees {
                if seen.contains(&callee) {
                    continue;
                }
                seen.push(callee);
                if let Some(callee_decl) = self.decl_of(callee) {
                    let callee_class = match callee {
                        FnRef::Method(class, _) => Some(class),
                        FnRef::Free(_) => None,
                    };
                    pending.push((callee_decl, callee_class));
                }
            }
        }
        None
    }

    /// `count(<query>) <= k` and its spellings in the function's `assume`
    /// clauses, keyed by the rendered selector.
    fn assumed_bounds(
        &mut self,
        decl: &FnDecl,
        path: &str,
        this: Option<ClassId>,
    ) -> HashMap<String, u64> {
        let fx = FnLower::new(path, this, &self.objective, &self.storage);
        let mut bounds = HashMap::new();
        for clause in &decl.assumes {
            self.collect_bounds(&fx, clause, &mut bounds);
        }
        bounds
    }

    fn collect_bounds(&mut self, fx: &FnLower, expr: &Expr, bounds: &mut HashMap<String, u64>) {
        let Expr::Binary { op, lhs, rhs, .. } = expr else {
            return;
        };
        if *op == BinaryOp::And {
            self.collect_bounds(fx, lhs, bounds);
            self.collect_bounds(fx, rhs, bounds);
            return;
        }
        // `count(q) OP k` or `k OP count(q)`, normalized to `count(q) OP k`.
        let (query, constant, op) = match (count_query(lhs), count_query(rhs)) {
            (Some(query), None) => (query, &**rhs, *op),
            (None, Some(query)) => {
                let flipped = match op {
                    BinaryOp::Lt => BinaryOp::Gt,
                    BinaryOp::Le => BinaryOp::Ge,
                    BinaryOp::Gt => BinaryOp::Lt,
                    BinaryOp::Ge => BinaryOp::Le,
                    other => *other,
                };
                (query, &**lhs, flipped)
            }
            _ => return,
        };
        let Some(value) = self.const_int(Some(fx), constant) else {
            return;
        };
        let bound = match op {
            BinaryOp::Le | BinaryOp::Eq => i64::from(value),
            BinaryOp::Lt => i64::from(value) - 1,
            _ => return,
        };
        let Expr::Selector { var, args, span } = query else {
            return;
        };
        let Ok(selector) = self.selector(fx, *var, args, *span) else {
            return;
        };
        bounds.insert(selector, u64::try_from(bound.max(0)).unwrap_or(0));
    }
}

/// The first command of a block, or of a block inside it, whose cost is
/// unknown, with what makes it so.
fn opaque_in_block(stmts: &[Stmt]) -> Option<(String, Span)> {
    for stmt in stmts {
        let found = match stmt {
            Stmt::Command(command, span) => {
                opaque_text(&command.text).map(|what| (what, *span))
            }
            Stmt::Unchecked(lines, span) => lines
                .iter()
                .find_map(|line| opaque_text(line))
                .map(|what| (what, *span)),
            Stmt::If {
                then, otherwise, ..
            }
            | Stmt::IfLet {
                then, otherwise, ..
            } => opaque_in_block(&then.stmts).or_else(|| {
                otherwise
                    .as_ref()
                    .and_then(|block| opaque_in_block(&block.stmts))
            }),
            Stmt::ForQuery { body, .. }
            | Stmt::ForRange { body, .. }
            | Stmt::While { body, .. }
            | Stmt::AtThis(body)
            | Stmt::Positioned(_, body)
            | Stmt::In(_, body)
            | Stmt::Anchored(_, body) => opaque_in_block(&body.stmts),
            Stmt::Summon { body, .. } | Stmt::Attach { body, .. } => body
                .as_ref()
                .and_then(|block| opaque_in_block(&block.stmts)),
            _ => None,
        };
        if found.is_some() {
            return found;
        }
    }
    None
}

fn opaque_text(text: &str) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.contains(&"function") {
        return Some("calls a `function` whose lines the compiler does not see".to_owned());
    }
    if words.first() == Some(&"execute")
        && let Some(word) = words
            .iter()
            .find(|word| matches!(**word, "as" | "at" | "on" | "facing"))
    {
        return Some(format!(
            "forks through `execute {word}`, whose contexts the compiler does not count"
        ));
    }
    None
}

/// The query of a `count(<query>)` call.
pub(super) fn count_query(expr: &Expr) -> Option<&Expr> {
    match expr {
        Expr::Call { callee, args, .. }
            if matches!(&**callee, Expr::Name(name) if name.name == "count") && args.len() == 1 =>
        {
            Some(&args[0])
        }
        _ => None,
    }
}
