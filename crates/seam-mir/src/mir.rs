//! The command graph (`docs/internals.md` section 1, step 3).
//!
//! A [`Program`] is a set of functions. Each [`Function`] is a list of
//! [`Command`]s, and each command carries its `execute` prefix as structured
//! [`Modifier`]s, so that the context a command runs in is explicit and the
//! cost model can see every fork. Bodies that the compiler does not need to
//! understand yet are kept as text ([`Body::Raw`]).

use seam_base::ctx::{Classes, Row};
use seam_mc::Score;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FnId(pub usize);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub namespace: String,
    pub classes: Classes,
    pub functions: Vec<Function>,
    /// Functions listed in `#minecraft:tick`.
    pub tick: Vec<FnId>,
    /// Functions listed in `#minecraft:load`.
    pub load: Vec<FnId>,
    /// Other files of the pack the compiler owns, by path below the pack
    /// root: the advancements of event handlers (`data/<ns>/advancement/on/`).
    pub resources: BTreeMap<String, String>,
    /// The periodic entries (`every/<k>`, `_rt/sweep`, the `.every` of a
    /// `poll every` coroutine) and their periods in ticks, for `seam cost
    /// --tick`.
    pub periodic: Vec<(FnId, u64)>,
    /// The classes with `nbt` fields whose records only a program `kill`
    /// deletes, because the program has no `sweep every`: `seam build`
    /// notes them (D49).
    pub unswept: Vec<String>,
    /// Every event handler and how it reads in the source.
    pub events: Vec<(FnId, String)>,
    /// How many commands at the start of `<ns>:tick` the compiler wrote: the
    /// call of `_ev/scan` and the `on change` lines.
    pub tick_generated: usize,
    /// The largest bound of every selector an `assume` names.
    pub assumes: BTreeMap<String, u64>,
    /// `--chain-limit`: the value `load` gives `max_command_sequence_length`.
    pub chain_limit: Option<u64>,
}

impl Program {
    pub fn new(namespace: impl Into<String>, classes: Classes) -> Self {
        Self {
            namespace: namespace.into(),
            classes,
            functions: Vec::new(),
            tick: Vec::new(),
            load: Vec::new(),
            resources: BTreeMap::new(),
            periodic: Vec::new(),
            unswept: Vec::new(),
            events: Vec::new(),
            tick_generated: 0,
            assumes: BTreeMap::new(),
            chain_limit: None,
        }
    }

    /// `--chain-limit N`: a function of its own, first in `#minecraft:load`. A
    /// chain reads the limit when it starts, and each function of a tag is a
    /// chain, so `load` then runs under the new limit too.
    pub fn set_chain_limit(&mut self, limit: u64) {
        self.chain_limit = Some(limit);
        let id = self.add_function(Function {
            path: "_rt/chain_limit".to_owned(),
            row: Row::EMPTY,
            commands: vec![Command::raw(format!(
                "gamerule max_command_sequence_length {limit}"
            ))],
        });
        self.load.insert(0, id);
    }

    pub fn add_function(&mut self, function: Function) -> FnId {
        self.functions.push(function);
        FnId(self.functions.len() - 1)
    }

    pub fn function(&self, id: FnId) -> &Function {
        &self.functions[id.0]
    }

    /// `ns:path`, as a `function` command names it.
    pub fn resource(&self, id: FnId) -> String {
        format!("{}:{}", self.namespace, self.function(id).path)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Function {
    /// Path below `data/<ns>/function/`, without the extension.
    pub path: String,
    pub row: Row,
    pub commands: Vec<Command>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub modifiers: Vec<Modifier>,
    pub body: Body,
    /// A macro line: written with a leading `$`, its `$(name)` parts
    /// substituted from the arguments of `function ... with` (3.6).
    pub macro_line: bool,
    /// A command whose cost the compiler cannot count (design 3.11): a
    /// `function` of another pack, whose lines it does not see, or a line
    /// it does not take apart (an unchecked line, a macro line the tree
    /// rejects). The cost model counts the line itself and marks the
    /// total unknown (#47).
    pub opaque: bool,
}

impl Command {
    pub fn new(body: Body) -> Self {
        Self {
            modifiers: Vec::new(),
            body,
            macro_line: false,
            opaque: false,
        }
    }

    pub fn raw(text: impl Into<String>) -> Self {
        Self::new(Body::Raw(text.into()))
    }

    /// An `execute` chain with no `run` part: the given modifiers are the
    /// whole command (see [`Body::None`]).
    pub fn modifiers_only(modifiers: Vec<Modifier>) -> Self {
        Self {
            modifiers,
            body: Body::None,
            macro_line: false,
            opaque: false,
        }
    }

    /// `scoreboard players set <score> <value>`
    pub fn score_set(score: &Score, value: i32) -> Self {
        Self::new(Body::ScoreSet {
            holder: score.holder.clone(),
            objective: score.objective.clone(),
            value,
        })
    }

    pub fn with(mut self, modifier: Modifier) -> Self {
        self.modifiers.push(modifier);
        self
    }
}

/// One `execute` subcommand. Selectors, positions and relations are kept as
/// text until the checker produces them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Modifier {
    As(String),
    At(String),
    On(String),
    Positioned(String),
    In(String),
    Anchored(String),
    /// `execute summon <type>`: the new entity is the executor of the rest.
    Summon(String),
    If(Cond),
    Unless(Cond),
    StoreResultScore {
        holder: String,
        objective: String,
    },
    StoreSuccessScore {
        holder: String,
        objective: String,
    },
    /// A subcommand of a vanilla `execute` line with no variant of its
    /// own, kept as written, keyword included: `align xyz`,
    /// `facing entity @p eyes`, `rotated as @a`, `positioned as @e`,
    /// `positioned over world_surface`, `store result bossbar b value`.
    /// `fork` is the selector it runs the rest once per match of
    /// (`positioned as`, `rotated as`, `facing entity`), when it forks.
    Vanilla {
        text: String,
        fork: Option<String>,
    },
}

impl Modifier {
    /// The selector this modifier runs the rest of the line once per
    /// match of, when it forks: `as`, `at`, the vanilla forks, and
    /// `on passengers`, whose key is the text `on passengers`. The cost
    /// model multiplies the rest by its cardinality (design 3.9).
    pub fn fork(&self) -> Option<&str> {
        match self {
            Modifier::As(selector) | Modifier::At(selector) => Some(selector),
            Modifier::On(relation) if relation == "passengers" => Some("on passengers"),
            Modifier::Vanilla { fork, .. } => fork.as_deref(),
            _ => None,
        }
    }

    /// `store result score <score>`
    pub fn store_result(score: &Score) -> Self {
        Modifier::StoreResultScore {
            holder: score.holder.clone(),
            objective: score.objective.clone(),
        }
    }

    /// `store success score <score>`
    pub fn store_success(score: &Score) -> Self {
        Modifier::StoreSuccessScore {
            holder: score.holder.clone(),
            objective: score.objective.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cond {
    ScoreMatches {
        holder: String,
        objective: String,
        range: String,
    },
    ScoreCmp {
        holder: String,
        objective: String,
        op: CmpOp,
        other_holder: String,
        other_objective: String,
    },
    Entity(String),
    Predicate(String),
    /// `function <id>` of another pack, or a tag.
    Function(String),
    /// `function <id>` naming a function of this program; the cost model
    /// follows it, once per context the modifiers before it produce.
    Call(FnId),
    Raw(String),
}

impl Cond {
    /// `score <score> matches <range>`
    pub fn score_matches(score: &Score, range: impl Into<String>) -> Self {
        Cond::ScoreMatches {
            holder: score.holder.clone(),
            objective: score.objective.clone(),
            range: range.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CmpOp {
    Lt,
    Le,
    Eq,
    Ge,
    Gt,
}

impl CmpOp {
    pub fn as_str(self) -> &'static str {
        match self {
            CmpOp::Lt => "<",
            CmpOp::Le => "<=",
            CmpOp::Eq => "=",
            CmpOp::Ge => ">=",
            CmpOp::Gt => ">",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Body {
    /// A complete command as text.
    Raw(String),
    /// No `run` part: the command's modifiers alone are the command, as in
    /// `execute store success score T if entity @s`, where the last
    /// condition or store is what the line does. Costs its modifiers only.
    None,
    /// `scoreboard players set <holder> <objective> <value>`: a register
    /// written with a constant, which the lowering inspects when it hoists
    /// a fork's argument sets (design 3.5).
    ScoreSet {
        holder: String,
        objective: String,
        value: i32,
    },
    /// `function <id>`; the cost model follows it.
    Call(FnId),
    /// `function <id> with storage <id> <path>`: a macro call with its
    /// arguments from that compound.
    CallWith(FnId, String),
    /// `function <id> <arguments>` as a vanilla line writes it: a function
    /// of this program with what follows the id kept as written (`with
    /// entity @s`, a compound). Costs as a call.
    CallArgs(FnId, String),
    /// `function <id>`: a function or `#tag` of another pack, called
    /// through its `extern fn` (spec 3.11, D47). Costs one plus the
    /// declared bound, or one and unknown without one.
    Foreign { id: String, declared: Option<u32> },
    /// A vanilla `execute` chain after `run`, a command of its own with
    /// its modifiers: `execute as @a run execute at @s run say hi` keeps
    /// its inner chain as written. Costs as the inner command, once per
    /// context.
    Execute(Box<Command>),
    /// `return <value>`
    Return(i32),
    /// `return fail`
    ReturnFail,
    /// `return run <command>`
    ReturnRun(Box<Command>),
}
