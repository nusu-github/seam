//! Contract checks of debug builds (`docs/design.md` section 3.7).
//!
//! A function with contracts becomes a wrapper around its body, which moves
//! to `<path>.body`. The wrapper checks `requires` and the class invariants
//! on entry and aborts the call with `return run function <report>`, checks
//! `assume`, snapshots the `old()` operands, calls the body (storing its
//! result for `result` and for the caller), then checks `ensures` and the
//! invariants again, reporting only. A function with entry checks only keeps
//! its body in place. Report functions live under `_dbg/`: they print the
//! clause and the values it mentions with `tellraw @a` and end with
//! `return fail`, so that an aborted call fails at its call site too.

use serde_json::json;

use super::expr::Value;
use super::*;
use crate::types::Ty;

/// The clause a check comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Requires,
    Ensures,
    Assume,
}

impl Kind {
    fn keyword(self) -> &'static str {
        match self {
            Kind::Requires => "requires",
            Kind::Ensures => "ensures",
            Kind::Assume => "assume",
        }
    }
}

impl<'a> Lowerer<'a> {
    /// Whether a debug build has anything to check for this function.
    pub(super) fn has_contracts(&self, decl: &FnDecl, info: &FnInfo) -> bool {
        !decl.requires.is_empty()
            || !decl.ensures.is_empty()
            || !decl.assumes.is_empty()
            || !self.invariants_of(info).is_empty()
    }

    /// The invariants a method must keep: its class's and its ancestors',
    /// base class first, each with its index and the count in its class.
    fn invariants_of(&self, info: &FnInfo) -> Vec<(ClassId, usize, usize, &'a Expr)> {
        let Some(class) = info.class else {
            return Vec::new();
        };
        let module: &'a Module = self.module;
        let symbols = &self.checked.symbols;
        let mut chain = Vec::new();
        let mut current = Some(class);
        while let Some(c) = current {
            chain.push(c);
            current = symbols.classes.parent(c);
        }
        let mut out = Vec::new();
        for c in chain.iter().rev() {
            let name = &symbols.class(*c).name;
            let decl = module.items.iter().find_map(|item| match item {
                Item::Entity(decl) if decl.name.name == *name => Some(decl),
                _ => None,
            });
            if let Some(decl) = decl {
                let total = decl.invariants.len();
                for (index, expr) in decl.invariants.iter().enumerate() {
                    out.push((*c, index, total, expr));
                }
            }
        }
        out
    }

    /// The debug build of a function with contracts (design 3.7).
    pub(super) fn contracted(
        &mut self,
        fx: &mut FnLower,
        decl: &FnDecl,
        info: &FnInfo,
        id: FnId,
    ) -> Lowered<()> {
        if decl.ensures.is_empty() && self.invariants_of(info).is_empty() {
            // Entry checks only: the body stays in place.
            self.entry_checks(fx, decl, info)?;
            self.block(fx, &decl.body)?;
            let commands = std::mem::take(&mut fx.out);
            self.set_commands(id, commands);
            return Ok(());
        }
        // The body in its own function, so that a `return` in it still
        // reaches the exit checks.
        let path = fx.path.clone();
        let body_id = self.add_function(format!("{path}.body"), info.row.clone());
        let mut bx = FnLower::new(&path, fx.this);
        bx.path = format!("{path}.body");
        bx.scopes = fx.scopes.clone();
        self.block(&mut bx, &decl.body)?;
        let commands = std::mem::take(&mut bx.out);
        self.set_commands(body_id, commands);

        // The wrapper.
        if info.ret.is_some() {
            fx.ret = Some(Score::register(format!("#{}.ret", fx.prefix)));
        }
        self.entry_checks(fx, decl, info)?;
        self.snapshots(fx, decl)?;
        let mut call = Command::new(Body::Call(body_id));
        if let Some(ret) = &fx.ret {
            call.modifiers.push(Modifier::StoreResultScore {
                holder: ret.holder.clone(),
                objective: ret.objective.clone(),
            });
        }
        fx.emit(call);
        self.exit_checks(fx, decl, info)?;
        if let Some(ret) = fx.ret.clone() {
            fx.emit(Command::new(Body::ReturnRun(Box::new(Command::raw(
                format!("scoreboard players get {}", ret.render()),
            )))));
        }
        let commands = std::mem::take(&mut fx.out);
        self.set_commands(id, commands);
        Ok(())
    }

    /// `requires` and the invariants, aborting the call; `assume`, reporting.
    pub(super) fn entry_checks(
        &mut self,
        fx: &mut FnLower,
        decl: &FnDecl,
        info: &FnInfo,
    ) -> Lowered<()> {
        for (index, expr) in decl.requires.iter().enumerate() {
            let report =
                self.clause_report(fx, Kind::Requires, index, decl.requires.len(), expr, info)?;
            self.contract_check(fx, expr, report, true)?;
        }
        for (class, index, total, expr) in self.invariants_of(info) {
            let report = self.invariant_report(class, index, total, expr)?;
            self.contract_check(fx, expr, report, true)?;
        }
        for (index, expr) in decl.assumes.iter().enumerate() {
            let report =
                self.clause_report(fx, Kind::Assume, index, decl.assumes.len(), expr, info)?;
            self.contract_check(fx, expr, report, false)?;
        }
        Ok(())
    }

    /// `ensures` and the invariants, reporting only: the call has happened.
    pub(super) fn exit_checks(
        &mut self,
        fx: &mut FnLower,
        decl: &FnDecl,
        info: &FnInfo,
    ) -> Lowered<()> {
        for (index, expr) in decl.ensures.iter().enumerate() {
            let report =
                self.clause_report(fx, Kind::Ensures, index, decl.ensures.len(), expr, info)?;
            self.contract_check(fx, expr, report, false)?;
        }
        self.resume_checks(fx, info)
    }

    /// The invariants at a coroutine's resume, reporting only.
    pub(super) fn resume_checks(&mut self, fx: &mut FnLower, info: &FnInfo) -> Lowered<()> {
        for (class, index, total, expr) in self.invariants_of(info) {
            let report = self.invariant_report(class, index, total, expr)?;
            self.contract_check(fx, expr, report, false)?;
        }
        Ok(())
    }

    /// `execute unless <clause> run [return run] function <report>`
    fn contract_check(
        &mut self,
        fx: &mut FnLower,
        expr: &Expr,
        report: FnId,
        abort: bool,
    ) -> Lowered<()> {
        let test = self.refute(fx, expr)?;
        let call = Command::new(Body::Call(report));
        let mut command = if abort {
            Command::new(Body::ReturnRun(Box::new(call)))
        } else {
            call
        };
        command.modifiers = test.modifiers();
        fx.emit(command);
        Ok(())
    }

    /// Snapshots of every `old(e)` of the `ensures` clauses, into
    /// `#<function>.old.<name>` for a name or a field of `this`, and into
    /// `#<function>.old<n>` for any other expression.
    pub(super) fn snapshots(&mut self, fx: &mut FnLower, decl: &FnDecl) -> Lowered<()> {
        let mut operands = Vec::new();
        for clause in &decl.ensures {
            olds(clause, &mut operands);
        }
        let mut counter = 0;
        for inner in operands {
            let key = render_expr(inner);
            if fx.olds.contains_key(&key) {
                continue;
            }
            let name = match inner {
                Expr::Name(ident) => format!("old.{}", ident.name),
                Expr::Field { base, name } if matches!(**base, Expr::This(_)) => {
                    format!("old.{}", name.name)
                }
                _ => {
                    let n = counter;
                    counter += 1;
                    format!("old{n}")
                }
            };
            let register = Score::register(format!("#{}.{name}", fx.prefix));
            self.lower_into(fx, &register, inner)?;
            fx.olds.insert(key, register);
        }
        Ok(())
    }

    /// The report function of a clause: `_dbg/<function>.<clause>`, with
    /// `.<n>` when the function has several clauses of that kind.
    fn clause_report(
        &mut self,
        fx: &FnLower,
        kind: Kind,
        index: usize,
        total: usize,
        expr: &Expr,
        info: &FnInfo,
    ) -> Lowered<FnId> {
        let mut suffix = kind.keyword().to_owned();
        if total > 1 {
            suffix.push_str(&format!(".{index}"));
        }
        let path = format!("_dbg/{}.{suffix}", fx.prefix);
        let headline = format!("{}: {} {}", fx.path, kind.keyword(), render_expr(expr));
        let mut rx = FnLower::new(&path, fx.this);
        rx.scopes = fx.scopes.clone();
        rx.olds = fx.olds.clone();
        rx.ret = fx.ret.clone();
        self.report(path, info.row.clone(), headline, expr, rx)
    }

    /// The report function of a class invariant, shared by every method of
    /// the class: `_dbg/<class>.invariant`, with `.<n>` for several.
    fn invariant_report(
        &mut self,
        class: ClassId,
        index: usize,
        total: usize,
        expr: &Expr,
    ) -> Lowered<FnId> {
        if let Some(id) = self.invariant_reports.get(&(class, index)) {
            return Ok(*id);
        }
        let name = self.checked.symbols.class(class).name.clone();
        let mut suffix = "invariant".to_owned();
        if total > 1 {
            suffix.push_str(&format!(".{index}"));
        }
        let path = format!("_dbg/{}.{suffix}", name.to_lowercase());
        let headline = format!("{name}: invariant {}", render_expr(expr));
        let row = Row {
            this: This::Entity(class),
            at: At::None,
            dim: In::Any,
        };
        let rx = FnLower::new(&path, Some(class));
        let id = self.report(path, row, headline, expr, rx)?;
        self.invariant_reports.insert((class, index), id);
        Ok(id)
    }

    /// `tellraw @a` with the clause and the values it mentions, then
    /// `return fail`.
    fn report(
        &mut self,
        path: String,
        row: Row,
        headline: String,
        expr: &Expr,
        mut rx: FnLower,
    ) -> Lowered<FnId> {
        let id = self.add_function(path, row);
        let mut parts = vec![
            json!(""),
            json!({"text": "[seam] ", "color": "red"}),
            json!({"text": format!("{headline} failed")}),
        ];
        let mut mentioned: Vec<String> = Vec::new();
        for sub in values(expr) {
            let label = render_expr(sub);
            if mentioned.contains(&label) {
                continue;
            }
            if !matches!(
                self.checked.types.get(&sub.span()),
                Some(Ty::Int | Ty::Bool)
            ) {
                continue;
            }
            let Value::Score(score) = self.value(&mut rx, sub)? else {
                continue;
            };
            let separator = if mentioned.is_empty() { ": " } else { ", " };
            mentioned.push(label.clone());
            parts.push(json!({"text": format!("{separator}{label} = ")}));
            parts.push(json!({"score": {"name": score.holder, "objective": score.objective}}));
        }
        rx.emit(Command::raw(format!(
            "tellraw @a {}",
            serde_json::Value::Array(parts)
        )));
        rx.emit(Command::new(Body::ReturnFail));
        let commands = std::mem::take(&mut rx.out);
        self.set_commands(id, commands);
        Ok(id)
    }
}

/// An expression as the source would write it, for messages and for the
/// keys of `old()` snapshots.
pub(super) fn render_expr(expr: &Expr) -> String {
    render(expr, 0)
}

fn precedence(op: BinaryOp) -> u8 {
    match op {
        BinaryOp::Or => 1,
        BinaryOp::And => 2,
        BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
            3
        }
        BinaryOp::Add | BinaryOp::Sub => 4,
        BinaryOp::Mul | BinaryOp::Div | BinaryOp::Rem => 5,
    }
}

fn symbol(op: BinaryOp) -> &'static str {
    match op {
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
    }
}

/// `min` is the lowest precedence that may appear without parentheses.
fn render(expr: &Expr, min: u8) -> String {
    match expr {
        Expr::Int(value, _) => value.to_string(),
        Expr::Float(value, _) => value.to_string(),
        Expr::Bool(value, _) => value.to_string(),
        Expr::Str(text, _) => format!("{text:?}"),
        Expr::Name(ident) => ident.name.clone(),
        Expr::This(_) => "this".to_owned(),
        Expr::Selector { var, args, .. } => {
            let args: Vec<String> = args.iter().map(render_selector_arg).collect();
            if args.is_empty() {
                format!("@{var}")
            } else {
                format!("@{var}[{}]", args.join(", "))
            }
        }
        Expr::Field { base, name } => format!("{}.{}", render(base, 6), name.name),
        Expr::Index { base, index, .. } => format!("{}[{}]", render(base, 6), render(index, 0)),
        Expr::Call { callee, args, .. } => {
            let args: Vec<String> = args.iter().map(|arg| render(arg, 0)).collect();
            format!("{}({})", render(callee, 6), args.join(", "))
        }
        Expr::Unary { op, expr, .. } => {
            let sign = match op {
                UnaryOp::Neg => "-",
                UnaryOp::Not => "!",
            };
            format!("{sign}{}", render(expr, 6))
        }
        Expr::Binary { op, lhs, rhs, .. } => {
            let level = precedence(*op);
            let text = format!(
                "{} {} {}",
                render(lhs, level),
                symbol(*op),
                render(rhs, level + 1)
            );
            if level < min {
                format!("({text})")
            } else {
                text
            }
        }
        Expr::Old(inner, _) => format!("old({})", render(inner, 0)),
        Expr::Dyn(inner, _) => format!("dyn {}", render(inner, 6)),
        Expr::CommandResult {
            success, command, ..
        } => format!(
            "{} of {command}",
            if *success { "success" } else { "result" }
        ),
    }
}

fn render_selector_arg(arg: &SelectorArg) -> String {
    match arg {
        SelectorArg::Name(ident) => ident.name.clone(),
        SelectorArg::Not(ident) => format!("!{}", ident.name),
        SelectorArg::Compare { key, op, value } => {
            format!("{} {} {}", key.name, symbol(*op), render(value, 0))
        }
        SelectorArg::Between {
            low,
            low_op,
            key,
            high_op,
            high,
        } => format!(
            "{} {} {} {} {}",
            render(low, 0),
            symbol(*low_op),
            key.name,
            symbol(*high_op),
            render(high, 0)
        ),
        SelectorArg::Vanilla { key, value } => {
            format!("{} = {}", key.name, render_sel_value(value))
        }
    }
}

fn render_sel_value(value: &SelValue) -> String {
    match value {
        SelValue::Name(ident) => ident.name.clone(),
        SelValue::Resource(resource) => resource.render(),
        SelValue::Int(value) => value.to_string(),
        SelValue::Float(value) => value.to_string(),
        SelValue::Str(text) => format!("{text:?}"),
        SelValue::Not(inner) => format!("!{}", render_sel_value(inner)),
        SelValue::Nbt(text) => text.clone(),
    }
}

/// The sub-expressions worth printing when a clause fails: names, fields,
/// `old()` operands, calls and command results, in order of appearance.
fn values(expr: &Expr) -> Vec<&Expr> {
    let mut out = Vec::new();
    collect_values(expr, &mut out);
    out
}

fn collect_values<'e>(expr: &'e Expr, out: &mut Vec<&'e Expr>) {
    match expr {
        Expr::Name(_) | Expr::Field { .. } | Expr::Old(..) | Expr::CommandResult { .. } => {
            out.push(expr)
        }
        Expr::Call { args, .. } => {
            out.push(expr);
            for arg in args {
                collect_values(arg, out);
            }
        }
        Expr::Unary { expr: inner, .. } | Expr::Dyn(inner, _) => collect_values(inner, out),
        Expr::Binary { lhs, rhs, .. } => {
            collect_values(lhs, out);
            collect_values(rhs, out);
        }
        Expr::Index { base, index, .. } => {
            collect_values(base, out);
            collect_values(index, out);
        }
        Expr::Int(..)
        | Expr::Float(..)
        | Expr::Bool(..)
        | Expr::Str(..)
        | Expr::This(_)
        | Expr::Selector { .. } => {}
    }
}

/// The operands of every `old()` in an expression.
fn olds<'e>(expr: &'e Expr, out: &mut Vec<&'e Expr>) {
    match expr {
        Expr::Old(inner, _) => out.push(inner),
        Expr::Unary { expr: inner, .. } | Expr::Dyn(inner, _) => olds(inner, out),
        Expr::Binary { lhs, rhs, .. } => {
            olds(lhs, out);
            olds(rhs, out);
        }
        Expr::Call { callee, args, .. } => {
            olds(callee, out);
            for arg in args {
                olds(arg, out);
            }
        }
        Expr::Field { base, .. } => olds(base, out),
        Expr::Index { base, index, .. } => {
            olds(base, out);
            olds(index, out);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Span;

    fn ident(name: &str) -> Ident {
        Ident {
            name: name.to_owned(),
            span: Span::default(),
        }
    }

    fn binary(op: BinaryOp, lhs: Expr, rhs: Expr) -> Expr {
        Expr::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
            span: Span::default(),
        }
    }

    #[test]
    fn renders_with_the_fewest_parentheses() {
        let hp = || Expr::Name(ident("hp"));
        let dmg = || Expr::Name(ident("dmg"));
        let zero = || Expr::Int(0, Span::default());
        let old_hp = || Expr::Old(Box::new(hp()), Span::default());
        let clause = binary(
            BinaryOp::Or,
            binary(BinaryOp::Eq, hp(), binary(BinaryOp::Sub, old_hp(), dmg())),
            binary(BinaryOp::Eq, hp(), zero()),
        );
        assert_eq!(render_expr(&clause), "hp == old(hp) - dmg || hp == 0");
        let nested = binary(
            BinaryOp::Mul,
            binary(BinaryOp::Add, hp(), dmg()),
            binary(BinaryOp::Sub, hp(), binary(BinaryOp::Sub, dmg(), zero())),
        );
        assert_eq!(render_expr(&nested), "(hp + dmg) * (hp - (dmg - 0))");
    }
}
