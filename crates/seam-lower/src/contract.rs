//! Contract checks of debug builds (`docs/language/contracts.md`, `docs/internals.md` section 3.6).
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
//!
//! A method also checks on entry that every score field of its class chain
//! is set, since only an entity that `summon <Class>` did not make can lack
//! one, and an invariant check after the body is guarded by the same test
//! for the fields it reads, so that a method which discards `this` skips
//! it instead of misreporting.

use serde_json::json;

use super::expr::Value;
use super::*;
use seam_base::types::Ty;
use seam_mir::mir::Cond;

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
            || !self.score_fields_of(info).is_empty()
    }

    /// The score fields of a method's class and its ancestors, base first,
    /// each with its objective (D47).
    fn score_fields_of(&self, info: &FnInfo) -> Vec<(String, String)> {
        let Some(class) = info.class else {
            return Vec::new();
        };
        let symbols = &self.checked.symbols;
        let chain = symbols.classes.ancestors(class);
        let mut out = Vec::new();
        for c in chain.iter().rev() {
            for field in &symbols.class(*c).fields {
                if field.kind == FieldKind::Score {
                    out.push((field.name.clone(), field.physical.clone()));
                }
            }
        }
        out
    }

    /// The score fields of enum type of the class chain, base class first,
    /// with their objective and their enum.
    fn enum_fields_of(&self, class: ClassId) -> Vec<(String, String, EnumId)> {
        let symbols = &self.checked.symbols;
        let chain = symbols.classes.ancestors(class);
        let mut out = Vec::new();
        for c in chain.iter().rev() {
            for field in &symbols.class(*c).fields {
                if let (FieldKind::Score, Ty::Enum(id)) = (field.kind, &field.ty) {
                    out.push((field.name.clone(), field.physical.clone(), *id));
                }
            }
        }
        out
    }

    /// The invariants a method must keep: its class's and its ancestors',
    /// base class first, each with its index and the count in its class.
    fn invariants_of(&self, info: &FnInfo) -> Vec<(ClassId, usize, usize, &'a Expr)> {
        match info.class {
            Some(class) => self.invariants_of_class(class),
            None => Vec::new(),
        }
    }

    fn invariants_of_class(&self, class: ClassId) -> Vec<(ClassId, usize, usize, &'a Expr)> {
        let symbols = &self.checked.symbols;
        let chain = symbols.classes.ancestors(class);
        let mut out = Vec::new();
        for c in chain.iter().rev() {
            let decl = self.class_decl(*c);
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
            let commands = fx.finish();
            self.set_commands(id, commands);
            return Ok(());
        }
        // The body in its own function, so that a `return` in it still
        // reaches the exit checks.
        let path = fx.path.clone();
        let body_id = self.add_function(format!("{path}.body"), info.row.clone());
        // The `old()` registers are named first, so that a recursive call in
        // the body saves them too.
        let plan = self.snapshot_plan(fx, decl);
        for (key, register, _) in &plan {
            fx.olds.insert(key.clone(), register.clone());
        }
        let nbt_plan = self.nbt_snapshot_plan(fx, decl);
        for (key, place, ty, _) in &nbt_plan {
            fx.nbt_olds.insert(key.clone(), (place.clone(), ty.clone()));
        }
        let mut bx = FnLower::new(&path, fx.this, &self.objective, &self.storage);
        bx.path = format!("{path}.body");
        bx.scopes = fx.scopes.clone();
        bx.ret = fx.ret.clone();
        bx.ret_nbt = fx.ret_nbt.clone();
        bx.olds = fx.olds.clone();
        bx.nbt_olds = fx.nbt_olds.clone();
        bx.reference = fx.reference;
        bx.has_block_returns = fx.has_block_returns;
        self.block(&mut bx, &decl.body)?;
        let commands = bx.finish();
        self.set_commands(body_id, commands);
        // The body's arithmetic reports share the wrapper's names.
        fx.ariths = bx.ariths;

        // The wrapper.
        self.entry_checks(fx, decl, info)?;
        self.snapshots(fx, &plan)?;
        for (_, place, ty, inner) in &nbt_plan {
            self.lower_into_nbt(fx, place, ty, inner)?;
        }
        let mut call = Command::new(Body::Call(body_id));
        if let Some(ret) = &fx.ret {
            call.modifiers.push(Modifier::store_result(ret));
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
        self.unset_checks(fx, info)?;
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
            // A bound on a query holds at each evaluation of the query, not
            // only on entry: a body that summons breaks it halfway. Remember
            // the clause for the forks over the same selector.
            if let Some(reference) = fx.reference {
                let mut selectors = Vec::new();
                self.assumed_selectors(fx, expr, &mut selectors);
                for selector in selectors {
                    self.assume_checks
                        .entry(reference)
                        .or_default()
                        .push((selector, index, report));
                }
            }
        }
        Ok(())
    }

    /// The rendered selectors of the `count(<query>)` calls that an
    /// `assume` clause bounds.
    fn assumed_selectors(&mut self, fx: &FnLower, expr: &Expr, out: &mut Vec<String>) {
        let Expr::Binary { op, lhs, rhs, .. } = expr else {
            return;
        };
        if *op == BinaryOp::And {
            self.assumed_selectors(fx, lhs, out);
            self.assumed_selectors(fx, rhs, out);
            return;
        }
        for side in [&**lhs, &**rhs] {
            if let Some(Expr::Selector { var, args, span }) = super::cost_check::count_query(side)
                && let Ok(selector) = self.selector(fx, *var, args, *span)
            {
                out.push(selector);
            }
        }
    }

    /// In a debug build, the `assume count(<query>) <= k` checks of the
    /// function, right before a fork over the same query or a query that
    /// narrows it, whose count it bounds too.
    pub(super) fn fork_assume_checks(&mut self, fx: &mut FnLower, selector: &str) -> Lowered<()> {
        let Some(reference) = fx.reference else {
            return Ok(());
        };
        let decl = self.decl_of(reference);
        let checks: Vec<(usize, FnId)> = self
            .assume_checks
            .get(&reference)
            .map(|checks| {
                checks
                    .iter()
                    .filter(|(assumed, _, _)| seam_mc::selector::narrows(selector, assumed))
                    .map(|(_, index, report)| (*index, *report))
                    .collect()
            })
            .unwrap_or_default();
        for (index, report) in checks {
            self.contract_check(fx, &decl.assumes[index], report, false)?;
        }
        Ok(())
    }

    /// The invariants of a class right after its constructor ran, reported
    /// only: a default that violates an invariant is the program's mistake,
    /// and "invariants hold from birth" (design 3.3) is otherwise unchecked.
    pub(super) fn birth_checks(&mut self, fx: &mut FnLower, class: ClassId) -> Lowered<()> {
        for (class, index, total, expr) in self.invariants_of_class(class) {
            let report = self.invariant_report(class, index, total, expr)?;
            self.contract_check(fx, expr, report, false)?;
        }
        Ok(())
    }

    /// `_dbg/<function>.arith[.<n>]`: the report of a `compute` that failed
    /// in a debug build, printing the expression; the result stored was 0.
    pub(super) fn arith_report(&mut self, fx: &mut FnLower, expr: &Expr) -> Lowered<FnId> {
        let text = format!(
            "{} overflowed or divided by zero; the result is 0",
            render_expr(expr)
        );
        self.failed_compute_report(fx, text)
    }

    /// The report of a float result that is not finite (#40, D29): the
    /// `data modify` stored `0.0f` and the function went on.
    pub(super) fn float_report(&mut self, fx: &mut FnLower, expr: &Expr) -> Lowered<FnId> {
        let text = format!(
            "{} is not a finite number; 0.0 was stored",
            render_expr(expr)
        );
        self.failed_compute_report(fx, text)
    }

    /// The report of an `int(f)` whose `from_float` failed (#40, D29): the
    /// value was not finite or outside 32 bits, and the store left 0.
    pub(super) fn int_of_float_report(&mut self, fx: &mut FnLower, inner: &Expr) -> Lowered<FnId> {
        let text = format!(
            "int({}) has no int value (not finite, or outside 32 bits); the result is 0",
            render_expr(inner)
        );
        self.failed_compute_report(fx, text)
    }

    /// `_dbg/<function>.arith[.<n>]` with the given text after the
    /// function's path.
    fn failed_compute_report(&mut self, fx: &mut FnLower, text: String) -> Lowered<FnId> {
        let base = format!("_dbg/{}.arith", fx.prefix);
        let mut path = base.clone();
        if fx.ariths > 0 {
            path = format!("{base}.{}", fx.ariths);
        }
        // The states of a coroutine share a prefix and count from 0 each.
        while self.program.functions.iter().any(|f| f.path == path) {
            fx.ariths += 1;
            path = format!("{base}.{}", fx.ariths);
        }
        fx.ariths += 1;
        let row = Row {
            this: match fx.this {
                Some(class) => This::Entity(class),
                None => This::None,
            },
            at: At::None,
            dim: In::Any,
        };
        let id = self.add_function(path, row);
        let parts = vec![
            json!(""),
            json!({"text": "[seam] ", "color": "red"}),
            json!({"text": format!("{}: {text}", fx.path)}),
        ];
        let commands = vec![Command::raw(format!(
            "tellraw @a {}",
            serde_json::Value::Array(parts)
        ))];
        self.set_commands(id, commands);
        Ok(id)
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

    /// The invariants after the body or at a coroutine's resume, reporting
    /// only, and only while the fields they read are still set.
    pub(super) fn resume_checks(&mut self, fx: &mut FnLower, info: &FnInfo) -> Lowered<()> {
        for (class, index, total, expr) in self.invariants_of(info) {
            let report = self.invariant_report(class, index, total, expr)?;
            let guards = self.set_guards(fx, expr);
            self.guarded_check(fx, expr, report, guards)?;
        }
        Ok(())
    }

    /// On entry to a method: every score field of the class chain must be
    /// set, which only an entity that `summon <Class>` did not make can
    /// violate; the report names the class and shows the fields.
    fn unset_checks(&mut self, fx: &mut FnLower, info: &FnInfo) -> Lowered<()> {
        let fields = self.score_fields_of(info);
        if fields.is_empty() {
            return Ok(());
        }
        let class = info.class.expect("a method");
        let report = self.unset_report(class, &fields)?;
        for (_, objective) in &fields {
            let score = Score::new("@s", objective.clone());
            let command = Command::new(Body::ReturnRun(Box::new(Command::new(Body::Call(report)))))
                .with(Modifier::Unless(set_cond(&score)));
            fx.emit(command);
        }
        self.enum_checks(fx, class)
    }

    /// On entry, every enum field of the executor must hold a value inside
    /// the hull of its variants, `matches <min>..<max>` (design 3.7, D27):
    /// a value another pack or a command wrote. An enum whose values are
    /// not contiguous is checked against the hull only.
    fn enum_checks(&mut self, fx: &mut FnLower, class: ClassId) -> Lowered<()> {
        let fields = self.enum_fields_of(class);
        if fields.is_empty() {
            return Ok(());
        }
        let report = self.enum_report(class, &fields)?;
        for (_, objective, id) in &fields {
            let (low, high) = self.checked.symbols.enum_info(*id).hull();
            let score = Score::new("@s", objective.clone());
            let range = if low == high {
                low.to_string()
            } else {
                format!("{low}..{high}")
            };
            let command = Command::new(Body::ReturnRun(Box::new(Command::new(Body::Call(report)))))
                .with(Modifier::Unless(Cond::score_matches(&score, range)));
            fx.emit(command);
        }
        Ok(())
    }

    /// `_dbg/<class>.enum`, shared by the methods of the class.
    fn enum_report(
        &mut self,
        class: ClassId,
        fields: &[(String, String, EnumId)],
    ) -> Lowered<FnId> {
        if let Some(id) = self.enum_reports.get(&class) {
            return Ok(*id);
        }
        let name = self.checked.symbols.class(class).name.clone();
        let path = format!("_dbg/{}.enum", name.to_lowercase());
        let row = Row {
            this: This::Entity(class),
            at: At::None,
            dim: In::Any,
        };
        let id = self.add_function(path, row);
        let mut parts = vec![
            json!(""),
            json!({"text": "[seam] ", "color": "red"}),
            json!({"text": format!("{name}: an enum field holds a value outside its variants")}),
        ];
        for (index, (field, objective, enum_id)) in fields.iter().enumerate() {
            let separator = if index == 0 { ": " } else { ", " };
            let enum_name = self.checked.symbols.enum_info(*enum_id).name.clone();
            parts.push(json!({"text": format!("{separator}{field}: {enum_name} = ")}));
            parts.push(json!({"score": {"name": "@s", "objective": objective}}));
        }
        let commands = vec![
            Command::raw(format!("tellraw @a {}", serde_json::Value::Array(parts))),
            Command::new(Body::ReturnFail),
        ];
        self.set_commands(id, commands);
        self.enum_reports.insert(class, id);
        Ok(id)
    }

    /// `if score @s f = @s f` for every score field of the executor that
    /// the expression reads.
    fn set_guards(&self, fx: &FnLower, expr: &Expr) -> Vec<Modifier> {
        let mut guards = Vec::new();
        let mut names: Vec<String> = Vec::new();
        field_names(expr, &mut names);
        for name in names {
            let Some(class) = fx.this else {
                continue;
            };
            let Some(field) = self.checked.symbols.field(class, &name) else {
                continue;
            };
            if field.kind == FieldKind::Score {
                guards.push(Modifier::If(set_cond(&Score::new(
                    "@s",
                    field.physical.clone(),
                ))));
            }
        }
        guards
    }

    /// A reporting check with guards in front of the refutation.
    fn guarded_check(
        &mut self,
        fx: &mut FnLower,
        expr: &Expr,
        report: FnId,
        guards: Vec<Modifier>,
    ) -> Lowered<()> {
        let test = self.refute(fx, expr)?;
        let mut command = Command::new(Body::Call(report));
        command.modifiers = guards;
        command.modifiers.extend(test.modifiers());
        fx.emit(command);
        Ok(())
    }

    /// `_dbg/<class>.unset`, shared by the methods of the class.
    fn unset_report(&mut self, class: ClassId, fields: &[(String, String)]) -> Lowered<FnId> {
        if let Some(id) = self.unset_reports.get(&class) {
            return Ok(*id);
        }
        let name = self.checked.symbols.class(class).name.clone();
        let path = format!("_dbg/{}.unset", name.to_lowercase());
        let row = Row {
            this: This::Entity(class),
            at: At::None,
            dim: In::Any,
        };
        let id = self.add_function(path, row);
        let mut parts = vec![
            json!(""),
            json!({"text": "[seam] ", "color": "red"}),
            json!({"text": format!("{name}: a score field of this entity is unset; `summon {name}` sets them")}),
        ];
        for (index, (field, objective)) in fields.iter().enumerate() {
            let separator = if index == 0 { ": " } else { ", " };
            parts.push(json!({"text": format!("{separator}{field} = ")}));
            parts.push(json!({"score": {"name": "@s", "objective": objective}}));
        }
        let commands = vec![
            Command::raw(format!("tellraw @a {}", serde_json::Value::Array(parts))),
            Command::new(Body::ReturnFail),
        ];
        self.set_commands(id, commands);
        self.unset_reports.insert(class, id);
        Ok(id)
    }

    /// `execute unless <clause> run [return run] function <report>`
    pub(super) fn contract_check(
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

    /// The registers of every `old(e)` of the `ensures` clauses:
    /// `#<function>.$old.<name>` for a name or a field of `this`,
    /// `#<function>.$old<n>` for any other expression.
    fn snapshot_plan<'e>(&self, fx: &FnLower, decl: &'e FnDecl) -> Vec<(String, Score, &'e Expr)> {
        let mut operands = Vec::new();
        for clause in &decl.ensures {
            olds(clause, &mut operands);
        }
        let mut plan: Vec<(String, Score, &Expr)> = Vec::new();
        let mut counter = 0;
        for inner in operands {
            let key = render_expr(inner);
            if plan.iter().any(|(k, _, _)| *k == key) {
                continue;
            }
            if matches!(
                self.checked.types.get(&inner.span()),
                Some(Ty::Float | Ty::Str)
            ) {
                // In storage: `nbt_snapshot_plan`.
                continue;
            }
            let name = match inner {
                Expr::Name(ident) => format!("$old.{}", ident.name),
                Expr::Field { base, name } if matches!(**base, Expr::This(_)) => {
                    format!("$old.{}", name.name)
                }
                _ => {
                    let n = counter;
                    counter += 1;
                    format!("$old{n}")
                }
            };
            plan.push((key, fx.register(format!("#{}.{name}", fx.prefix)), inner));
        }
        plan
    }

    /// The `old()` operands of `float` or string type: a place
    /// `f.<function>.$old.<name>` in storage each.
    fn nbt_snapshot_plan<'e>(
        &self,
        fx: &FnLower,
        decl: &'e FnDecl,
    ) -> Vec<(String, super::nbt::Nbt, Ty, &'e Expr)> {
        let mut operands = Vec::new();
        for clause in &decl.ensures {
            olds(clause, &mut operands);
        }
        let mut plan: Vec<(String, super::nbt::Nbt, Ty, &Expr)> = Vec::new();
        let mut counter = 0;
        for inner in operands {
            let key = render_expr(inner);
            if plan.iter().any(|(k, _, _, _)| *k == key) {
                continue;
            }
            let ty = match self.checked.types.get(&inner.span()) {
                Some(ty @ (Ty::Float | Ty::Str)) => ty.clone(),
                _ => continue,
            };
            let name = match inner {
                Expr::Name(ident) => format!("$old.{}", ident.name),
                Expr::Field { base, name } if matches!(**base, Expr::This(_)) => {
                    format!("$old.{}", name.name)
                }
                _ => {
                    let n = counter;
                    counter += 1;
                    format!("$old{n}")
                }
            };
            plan.push((key, fx.nbt_local(&name), ty, inner));
        }
        plan
    }

    /// The snapshots themselves, before the body runs.
    fn snapshots(&mut self, fx: &mut FnLower, plan: &[(String, Score, &Expr)]) -> Lowered<()> {
        for (_, register, inner) in plan {
            self.lower_into(fx, register, inner)?;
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
        let mut rx = FnLower::new(&path, fx.this, &self.objective, &self.storage);
        rx.scopes = fx.scopes.clone();
        rx.olds = fx.olds.clone();
        rx.nbt_olds = fx.nbt_olds.clone();
        rx.ret = fx.ret.clone();
        rx.ret_nbt = fx.ret_nbt.clone();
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
        let rx = FnLower::new(&path, Some(class), &self.objective, &self.storage);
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
        // An enum value is printed as its number, then named by one line
        // per variant that matches (design 3.7, D27).
        let mut enums: Vec<(String, Score, EnumId)> = Vec::new();
        for sub in values(expr) {
            let label = render_expr(sub);
            if mentioned.contains(&label) {
                continue;
            }
            let enum_id = match self.checked.types.get(&sub.span()) {
                Some(Ty::Int | Ty::Bool) => None,
                Some(Ty::Enum(id)) => Some(*id),
                _ => continue,
            };
            let Value::Score(score) = self.value(&mut rx, sub)? else {
                continue;
            };
            let separator = if mentioned.is_empty() { ": " } else { ", " };
            mentioned.push(label.clone());
            parts.push(json!({"text": format!("{separator}{label} = ")}));
            parts.push(json!({"score": {"name": score.holder, "objective": score.objective}}));
            if let Some(id) = enum_id {
                enums.push((label, score, id));
            }
        }
        rx.emit(Command::raw(format!(
            "tellraw @a {}",
            serde_json::Value::Array(parts)
        )));
        for (label, score, id) in enums {
            let info = self.checked.symbols.enum_info(id).clone();
            for (variant, value) in &info.variants {
                let text = json!([{"text": format!("  {label} = {}.{variant}", info.name)}]);
                rx.emit(
                    Command::raw(format!("tellraw @a {text}"))
                        .with(Modifier::If(Cond::score_matches(&score, value.to_string()))),
                );
            }
        }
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
        Expr::Float(value, _) => seam_mc::snbt::float(*value),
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
        Expr::Extern { tag, id, .. } => format!("{}{id}", if *tag { "#" } else { "" }),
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
        | Expr::Selector { .. }
        | Expr::Extern { .. } => {}
    }
}

/// `score <s> = <s>`: true exactly when the score is set.
pub(super) fn set_cond(score: &Score) -> seam_mir::mir::Cond {
    seam_mir::mir::Cond::ScoreCmp {
        holder: score.holder.clone(),
        objective: score.objective.clone(),
        op: seam_mir::mir::CmpOp::Eq,
        other_holder: score.holder.clone(),
        other_objective: score.objective.clone(),
    }
}

/// The bare names and `this.<name>` fields an expression reads.
fn field_names(expr: &Expr, out: &mut Vec<String>) {
    match expr {
        Expr::Name(ident) => {
            if !out.contains(&ident.name) {
                out.push(ident.name.clone());
            }
        }
        Expr::Field { base, name } if matches!(**base, Expr::This(_)) => {
            if !out.contains(&name.name) {
                out.push(name.name.clone());
            }
        }
        Expr::Field { base, .. } => field_names(base, out),
        Expr::Unary { expr: inner, .. } | Expr::Old(inner, _) | Expr::Dyn(inner, _) => {
            field_names(inner, out)
        }
        Expr::Binary { lhs, rhs, .. } => {
            field_names(lhs, out);
            field_names(rhs, out);
        }
        Expr::Call { args, .. } => {
            for arg in args {
                field_names(arg, out);
            }
        }
        Expr::Index { base, index, .. } => {
            field_names(base, out);
            field_names(index, out);
        }
        _ => {}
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
    use seam_base::source::Span;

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
