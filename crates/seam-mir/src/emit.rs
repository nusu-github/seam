//! The data pack (`docs/internals.md` section 1, step 5).

use std::collections::BTreeMap;
use std::path::Path;

use crate::mir::{Body, Command, Cond, FnId, Function, Modifier, Program};

/// Data pack format of the Java Edition 26.3 release.
pub const PACK_FORMAT: (u32, u32) = (121, 0);

/// Files of a data pack, keyed by path relative to the pack root.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Datapack {
    pub files: BTreeMap<String, String>,
}

impl Datapack {
    pub fn write_to(&self, dir: &Path) -> std::io::Result<()> {
        for (path, content) in &self.files {
            let full = dir.join(path);
            if let Some(parent) = full.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(full, content)?;
        }
        Ok(())
    }

    /// Every file with a header line, for golden tests.
    pub fn dump(&self) -> String {
        let mut out = String::new();
        for (path, content) in &self.files {
            out.push_str("==> ");
            out.push_str(path);
            out.push_str(" <==\n");
            out.push_str(content);
            if !content.ends_with('\n') {
                out.push('\n');
            }
            out.push('\n');
        }
        out
    }
}

pub fn emit(program: &Program) -> Datapack {
    let mut files = BTreeMap::new();
    files.insert("pack.mcmeta".to_owned(), pack_mcmeta(program));
    for (index, function) in program.functions.iter().enumerate() {
        let path = format!(
            "data/{}/function/{}.mcfunction",
            program.namespace, function.path
        );
        files.insert(path, render_function(program, FnId(index), function));
    }
    if !program.tick.is_empty() {
        files.insert(
            "data/minecraft/tags/function/tick.json".to_owned(),
            function_tag(program, &program.tick),
        );
    }
    if !program.load.is_empty() {
        files.insert(
            "data/minecraft/tags/function/load.json".to_owned(),
            function_tag(program, &program.load),
        );
    }
    for (path, content) in &program.resources {
        files.insert(path.clone(), content.clone());
    }
    Datapack { files }
}

fn pack_mcmeta(program: &Program) -> String {
    let (major, minor) = PACK_FORMAT;
    let value = serde_json::json!({
        "pack": {
            "description": format!("{} (compiled by seam)", program.namespace),
            "min_format": [major, minor],
            "max_format": [major, minor],
        }
    });
    format!(
        "{}\n",
        serde_json::to_string_pretty(&value).expect("json values serialize")
    )
}

fn function_tag(program: &Program, ids: &[FnId]) -> String {
    let values: Vec<String> = ids.iter().map(|id| program.resource(*id)).collect();
    let value = serde_json::json!({ "values": values });
    format!(
        "{}\n",
        serde_json::to_string_pretty(&value).expect("json values serialize")
    )
}

pub fn render_function(program: &Program, id: FnId, function: &Function) -> String {
    let mut out = format!(
        "# {}  {}\n",
        program.resource(id),
        function.row.render(&program.classes)
    );
    for command in &function.commands {
        out.push_str(&render_command(program, command));
        out.push('\n');
    }
    out
}

pub fn render_command(program: &Program, command: &Command) -> String {
    let prefix = if command.macro_line { "$" } else { "" };
    let modifiers: Vec<String> = command
        .modifiers
        .iter()
        .map(|modifier| render_modifier(program, modifier))
        .collect();
    if let Body::None = command.body {
        return format!("{prefix}execute {}", modifiers.join(" "));
    }
    let body = render_body(program, &command.body);
    if command.modifiers.is_empty() {
        return format!("{prefix}{body}");
    }
    format!("{prefix}execute {} run {body}", modifiers.join(" "))
}

/// One `execute` subcommand as text.
pub fn render_modifier(program: &Program, modifier: &Modifier) -> String {
    match modifier {
        Modifier::As(selector) => format!("as {selector}"),
        Modifier::At(selector) => format!("at {selector}"),
        Modifier::On(relation) => format!("on {relation}"),
        Modifier::Positioned(position) => format!("positioned {position}"),
        Modifier::In(dimension) => format!("in {dimension}"),
        Modifier::Anchored(anchor) => format!("anchored {anchor}"),
        Modifier::Summon(entity) => format!("summon {entity}"),
        Modifier::If(cond) => format!("if {}", render_cond(program, cond)),
        Modifier::Unless(cond) => format!("unless {}", render_cond(program, cond)),
        Modifier::StoreResultScore { holder, objective } => {
            format!("store result score {holder} {objective}")
        }
        Modifier::StoreSuccessScore { holder, objective } => {
            format!("store success score {holder} {objective}")
        }
        Modifier::Vanilla { text, .. } => text.clone(),
    }
}

/// The condition of an `if` or `unless` as text.
pub fn render_cond(program: &Program, cond: &Cond) -> String {
    match cond {
        Cond::ScoreMatches {
            holder,
            objective,
            range,
        } => format!("score {holder} {objective} matches {range}"),
        Cond::ScoreCmp {
            holder,
            objective,
            op,
            other_holder,
            other_objective,
        } => {
            format!(
                "score {holder} {objective} {} {other_holder} {other_objective}",
                op.as_str()
            )
        }
        Cond::Entity(selector) => format!("entity {selector}"),
        Cond::Predicate(id) => format!("predicate {id}"),
        Cond::Function(id) => format!("function {id}"),
        Cond::Call(id) => format!("function {}", program.resource(*id)),
        Cond::Raw(text) => text.clone(),
    }
}

fn render_body(program: &Program, body: &Body) -> String {
    match body {
        Body::Raw(text) => text.clone(),
        Body::None => String::new(),
        Body::ScoreSet {
            holder,
            objective,
            value,
        } => format!("scoreboard players set {holder} {objective} {value}"),
        Body::Call(id) => format!("function {}", program.resource(*id)),
        Body::CallWith(id, with) => {
            format!("function {} with storage {with}", program.resource(*id))
        }
        Body::CallArgs(id, args) => format!("function {} {args}", program.resource(*id)),
        Body::Foreign { id, .. } => format!("function {id}"),
        Body::Execute(inner) => render_command(program, inner),
        Body::Return(value) => format!("return {value}"),
        Body::ReturnFail => "return fail".to_owned(),
        Body::ReturnRun(command) => format!("return run {}", render_command(program, command)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir::CmpOp;
    use seam_base::ctx::Classes;

    #[test]
    fn renders_execute_chains() {
        let program = Program::new("ns", Classes::new());
        let command = Command::raw("tag @s add enraged")
            .with(Modifier::As("@e[tag=Boss]".to_owned()))
            .with(Modifier::Unless(Cond::ScoreCmp {
                holder: "@s".to_owned(),
                objective: "hp".to_owned(),
                op: CmpOp::Ge,
                other_holder: "#t0".to_owned(),
                other_objective: "seam".to_owned(),
            }))
            .with(Modifier::If(Cond::Entity("@s[tag=alive]".to_owned())));
        assert_eq!(
            render_command(&program, &command),
            "execute as @e[tag=Boss] unless score @s hp >= #t0 seam if entity @s[tag=alive] run tag @s add enraged"
        );
        let plain = Command::new(Body::ReturnRun(Box::new(Command::raw(
            "scoreboard players get #x seam",
        ))));
        assert_eq!(
            render_command(&program, &plain),
            "return run scoreboard players get #x seam"
        );
        let no_run = Command::modifiers_only(vec![
            Modifier::StoreSuccessScore {
                holder: "#t0".to_owned(),
                objective: "seam".to_owned(),
            },
            Modifier::If(Cond::Entity("@s[tag=alive]".to_owned())),
        ]);
        assert_eq!(
            render_command(&program, &no_run),
            "execute store success score #t0 seam if entity @s[tag=alive]"
        );
    }
}
