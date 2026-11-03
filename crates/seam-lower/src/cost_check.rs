//! The `cost <= n` clause (design 3.7 and 3.9): the chain cost of the
//! lowered function, with every selector cardinality bounded by an
//! `assume count(<query>) <= k` clause of the same function, must not exceed
//! `n`. Release builds are checked; a debug build carries its wrappers and
//! is not what the budget is for.

use super::*;
use seam_mir::cost::{CostError, chain_cost};

impl Lowerer<'_> {
    /// Check every function that declares a budget.
    pub(super) fn check_costs(&mut self) {
        let symbols = &self.checked.symbols;
        for (reference, decl) in self.declared_functions() {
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
            self.check_cost(decl, reference, id, this, budget, span);
        }
    }

    fn check_cost(
        &mut self,
        decl: &FnDecl,
        reference: FnRef,
        id: FnId,
        this: Option<ClassId>,
        budget: i64,
        span: Span,
    ) {
        let name = self.program.function(id).path.clone();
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
        if cost.unknown > 0 {
            let (what, where_) = match self.opaque_command(reference) {
                Some((what, where_)) => (what, Some(where_)),
                None => ("has a cost the compiler does not see".to_owned(), None),
            };
            let mut diagnostic = Diagnostic::error(format!(
                "the cost of `{name}` is unknown: a vanilla command {what}"
            ))
            .with_label(span, "this budget cannot be checked");
            if let Some(where_) = where_ {
                diagnostic = diagnostic.with_label(where_, "this command");
            }
            self.errors.push(diagnostic.with_help(
                "a function of another pack has no cost the compiler can count: keep the `cost` clause on functions that do not reach it",
            ));
            return;
        }
        let bounds = self.assumed_bounds(decl, &name, this);
        let mut total: i128 = i128::from(cost.constant);
        let mut unbounded: Vec<String> = Vec::new();
        for (key, coefficient) in &cost.terms {
            let mut product = i128::from(*coefficient);
            for selector in key {
                match seam_mir::cost::bound_of(&bounds, selector) {
                    Some(bound) => product *= i128::from(bound),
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
    /// whose cost the compiler cannot know, for the label of the error:
    /// a checked line that calls a `function` of another pack (the one
    /// thing the lowering keeps opaque, 3.11), or an unchecked line that
    /// calls or forks. The cost itself decides; this names the line.
    fn opaque_command(&self, reference: FnRef) -> Option<(String, Span)> {
        self.call_graph
            .reachable(reference)
            .into_iter()
            .find_map(|callee| self.opaque_in_block(&self.decl_of(callee).body.stmts))
    }

    /// The first command of a block, or of a block inside it, whose cost
    /// is unknown, with what makes it so.
    fn opaque_in_block(&self, stmts: &[Stmt]) -> Option<(String, Span)> {
        for stmt in stmts {
            let found = match stmt {
                Stmt::Command(command, span) => {
                    self.foreign_call(&command.text).map(|what| (what, *span))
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
                } => self.opaque_in_block(&then.stmts).or_else(|| {
                    otherwise
                        .as_ref()
                        .and_then(|block| self.opaque_in_block(&block.stmts))
                }),
                Stmt::Match { arms, .. } => arms
                    .iter()
                    .find_map(|arm| self.opaque_in_block(&arm.body.stmts)),
                Stmt::ConstIf {
                    then,
                    otherwise,
                    span,
                    ..
                } => match self.checked.const_branch(*span) {
                    Some(true) => self.opaque_in_block(&then.stmts),
                    Some(false) => otherwise
                        .as_ref()
                        .and_then(|block| self.opaque_in_block(&block.stmts)),
                    None => self.opaque_in_block(&then.stmts).or_else(|| {
                        otherwise
                            .as_ref()
                            .and_then(|block| self.opaque_in_block(&block.stmts))
                    }),
                },
                Stmt::ConstFor { body, .. } => self.opaque_in_block(&body.stmts),
                Stmt::ForQuery { body, .. }
                | Stmt::ForRange { body, .. }
                | Stmt::While { body, .. }
                | Stmt::AtThis(body)
                | Stmt::Positioned(_, body)
                | Stmt::In(_, body)
                | Stmt::Anchored(_, body) => self.opaque_in_block(&body.stmts),
                Stmt::Summon { body, .. } | Stmt::Attach { body, .. } => body
                    .as_ref()
                    .and_then(|block| self.opaque_in_block(&block.stmts)),
                _ => None,
            };
            if found.is_some() {
                return found;
            }
        }
        None
    }

    /// Whether a checked line calls a `function` of another pack: a
    /// `function` word followed by an id outside this namespace, or a tag.
    fn foreign_call(&self, text: &str) -> Option<String> {
        let own = format!("{}:", self.program.namespace);
        let words = seam_mc::command::words(text);
        words
            .windows(2)
            .any(|pair| pair[0].text == "function" && !pair[1].text.starts_with(&own))
            .then(|| "calls a `function` whose lines the compiler does not see".to_owned())
    }

    /// `count(<query>) <= k` and its spellings in the function's `assume`
    /// clauses, keyed by the rendered selector.
    pub(super) fn assumed_bounds(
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
        let Some(value) = self.const_int(fx, constant) else {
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

/// What makes an unchecked line's cost unknown.
fn opaque_text(text: &str) -> Option<String> {
    use seam_mc::command::Opaque;
    Some(match seam_mc::command::opaque(text)? {
        Opaque::Function => "calls a `function` whose lines the compiler does not see".to_owned(),
        Opaque::Fork(word) => {
            format!("forks through `execute {word}`, whose contexts the compiler does not count")
        }
    })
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
