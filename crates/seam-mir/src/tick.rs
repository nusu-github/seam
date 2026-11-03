//! `seam cost --tick` (spec 3.9, D43): what one tick costs in total, and what
//! each event costs when it happens. It adds up `chain_cost` by entry point.
//! A chain is what the game limits; the world's entity count does not appear
//! in one, so the scans that grow with it are counted apart.

use std::collections::BTreeMap;

use crate::cost::{Cost, CostError, chain_cost, commands_cost, declared_marker, world_scans};
use crate::mir::{Body, FnId, Program};

/// The ids one run of `_rt/sweep` looks up, each a world scan when missing
/// (spec 3.3, D49).
pub const SWEEP_BATCH: u64 = 32;

/// The limit the game starts with, `max_command_sequence_length`.
pub const DEFAULT_CHAIN_LIMIT: u64 = 65536;

/// One row of the per-tick table: its label, its cost, and the period it is
/// amortized over.
struct Row {
    label: String,
    cost: Result<Cost, CostError>,
    scans: Result<Cost, CostError>,
    period: Option<u64>,
    note: &'static str,
}

fn function_row(program: &Program, id: FnId, period: Option<u64>, note: &'static str) -> Row {
    let path = &program.function(id).path;
    let label = match period {
        Some(ticks) => format!("{path} ({ticks}t)"),
        None => path.clone(),
    };
    Row {
        label,
        cost: chain_cost(program, id),
        scans: world_scans(program, id),
        period,
        note,
    }
}

/// `<ns>:tick`, split into the rows a reader asks about: the scan of the
/// events, the `on change` lines, and the user's blocks with the call.
fn tick_rows(program: &Program, id: FnId) -> Vec<Row> {
    let commands = &program.function(id).commands;
    let generated = program.tick_generated.min(commands.len());
    let (scans, user) = commands.split_at(generated);
    let mut rows = Vec::new();
    let is_event_scan = |command: &crate::mir::Command| matches!(&command.body, Body::Call(callee) if program.function(*callee).path == "_ev/scan");
    let (events, changes) = match scans.first() {
        Some(first) if is_event_scan(first) => scans.split_at(1),
        _ => scans.split_at(0),
    };
    if !events.is_empty() {
        rows.push(Row {
            label: "_ev/scan".to_owned(),
            cost: commands_cost(program, events),
            scans: commands_scans(program, events),
            period: None,
            note: "",
        });
    }
    if !changes.is_empty() {
        rows.push(Row {
            label: "on change".to_owned(),
            cost: commands_cost(program, changes),
            scans: commands_scans(program, changes),
            period: None,
            note: "",
        });
    }
    let mut cost = commands_cost(program, user);
    if let Ok(cost) = &mut cost {
        cost.add(&Cost::constant(1));
    }
    rows.push(Row {
        label: program.function(id).path.clone(),
        cost,
        scans: commands_scans(program, user),
        period: None,
        note: "",
    });
    rows
}

fn commands_scans(program: &Program, commands: &[crate::mir::Command]) -> Result<Cost, CostError> {
    crate::cost::commands_scans(program, commands)
}

fn show(cost: &Result<Cost, CostError>) -> String {
    match cost {
        Ok(cost) => cost.to_string(),
        Err(_) => "unbounded".to_owned(),
    }
}

/// `(cost) / period`, or the cost itself, without the marker.
fn amortized_formula(cost: &Cost, period: u64) -> String {
    if period == 1 {
        cost.formula()
    } else if cost.terms.is_empty() && cost.unknown == 0 {
        format!("{} / {period}", cost.constant)
    } else {
        format!("({}) / {period}", cost.formula())
    }
}

/// The amortized formula, then the marker of its declared bounds.
fn amortized(cost: &Cost, period: u64) -> String {
    format!(
        "{}{}",
        amortized_formula(cost, period),
        declared_marker(&cost.declared)
    )
}

/// A sum of an integer part and amortized parts, in order, with the `assume`
/// bounds substituted when given; `open` follows the sum, and one marker
/// names the declared bounds of all its parts.
fn total_text(
    whole: &Cost,
    parts: &[(Cost, u64)],
    bounds: Option<&BTreeMap<String, u64>>,
    open: &str,
) -> String {
    let apply = |cost: &Cost| bounds.map_or_else(|| cost.clone(), |b| cost.substitute(b));
    let mut text = apply(whole).formula();
    let mut declared = whole.declared.clone();
    for (cost, period) in parts {
        text.push_str(" + ");
        text.push_str(&amortized_formula(&apply(cost), *period));
        declared.extend(cost.declared.iter().cloned());
    }
    text.push_str(open);
    text.push_str(&declared_marker(&declared));
    text
}

/// The report of `seam cost --tick`.
pub fn tick_report(program: &Program) -> String {
    let mut rows: Vec<Row> = Vec::new();
    for id in &program.tick {
        rows.extend(tick_rows(program, *id));
    }
    for (index, function) in program.functions.iter().enumerate() {
        let id = FnId(index);
        if function.path.ends_with(".wake") {
            rows.push(function_row(
                program,
                id,
                None,
                "coroutine, when a wake is due",
            ));
        } else if function.path.ends_with(".poll") {
            rows.push(function_row(
                program,
                id,
                None,
                "coroutine, while one waits on a condition",
            ));
        }
    }
    for (id, period) in &program.periodic {
        let path = &program.function(*id).path;
        if path == "_rt/sweep" {
            // A lookup by id has `limit=1`, which stops at a match; a missing
            // id has none, so its lookup walks every loaded entity (D49).
            let mut row = function_row(
                program,
                *id,
                Some(*period),
                "a world scan per missing id, 32 at most",
            );
            row.scans = Ok(Cost::constant(SWEEP_BATCH));
            rows.push(row);
        } else if path.ends_with(".every") {
            rows.push(function_row(
                program,
                *id,
                Some(*period),
                "`poll every`; the wake while an instance runs",
            ));
        } else {
            rows.push(function_row(program, *id, Some(*period), ""));
        }
    }
    let mut out = String::from("per tick\n");
    let width = rows
        .iter()
        .map(|row| row.label.len())
        .chain(program.events.iter().map(|(_, label)| label.len()))
        .max()
        .unwrap_or(0)
        .max("scans per tick".len());
    let mut whole = Cost::default();
    let mut parts: Vec<(Cost, u64)> = Vec::new();
    let mut scans = Cost::default();
    let mut scan_parts: Vec<(Cost, u64)> = Vec::new();
    let mut unbounded = false;
    for row in &rows {
        let shown = match (&row.cost, row.period) {
            (Ok(cost), Some(period)) => amortized(cost, period),
            (cost, _) => show(cost),
        };
        let note = if row.note.is_empty() {
            String::new()
        } else {
            format!("   ({})", row.note)
        };
        out.push_str(&format!("  {:<width$}  {shown}{note}\n", row.label));
        match (&row.cost, row.period) {
            (Ok(cost), Some(period)) if period > 1 => parts.push((cost.clone(), period)),
            (Ok(cost), _) => whole.add(cost),
            (Err(_), _) => unbounded = true,
        }
        match (&row.scans, row.period) {
            (Ok(cost), Some(period)) if period > 1 => {
                if cost.constant > 0 || !cost.terms.is_empty() || cost.unknown > 0 {
                    scan_parts.push((cost.clone(), period));
                }
            }
            (Ok(cost), _) => scans.add(cost),
            (Err(_), _) => unbounded = true,
        }
    }
    // A row that recurses has no number; what is printed is then a lower bound.
    let open = if unbounded { " + unbounded" } else { "" };
    let bounds = &program.assumes;
    out.push_str(&format!(
        "  {:<width$}  {}\n",
        "total",
        total_text(&whole, &parts, None, open)
    ));
    out.push_str(&format!(
        "  {:<width$}  {}\n",
        "scans per tick",
        total_text(&scans, &scan_parts, None, open)
    ));
    if !bounds.is_empty() {
        out.push_str(&format!(
            "  {:<width$}  {}\n",
            "with `assume`",
            total_text(&whole, &parts, Some(bounds), open)
        ));
    }
    let limit = program.chain_limit.unwrap_or(DEFAULT_CHAIN_LIMIT);
    let note = if program.chain_limit.is_some() {
        format!("{DEFAULT_CHAIN_LIMIT} by default")
    } else {
        "the default".to_owned()
    };
    out.push_str(&format!("  {:<width$}  {limit} ({note})\n", "chain limit"));
    let bound = whole.substitute(&program.assumes);
    if bound.constant > limit {
        out.push_str(&format!(
            "warning: {} commands in one tick is above the chain limit of {limit} in any one function, if they run in one\n",
            bound.constant
        ));
    }
    if !program.events.is_empty() {
        out.push_str("per event\n");
        let mut warnings = String::new();
        for (id, label) in &program.events {
            let cost = chain_cost(program, *id);
            out.push_str(&format!("  {label:<width$}  {}\n", show(&cost)));
            // An action handler's reward is a chain of its own, which the
            // limit cuts short after the game action is done (spec 3.12).
            match cost {
                Ok(cost) => {
                    let bound = cost.substitute(&program.assumes);
                    if bound.constant > limit {
                        warnings.push_str(&format!(
                            "warning: {label}: {} commands in one occurrence is above the chain limit of {limit}\n",
                            bound.constant
                        ));
                    }
                }
                Err(_) => warnings.push_str(&format!(
                    "note: {label}: one occurrence has no bound, so the chain limit of {limit} may cut it short\n"
                )),
            }
        }
        out.push_str(&warnings);
    }
    out
}
