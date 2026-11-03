//! The events the tick scans (spec 3.12, D40): `death`, `join`, `leave`,
//! `stat` and `on trigger`. The game keeps a score up to date; `_ev/scan`,
//! called first in `<ns>:tick`, runs the handlers of the players whose score
//! says the event happened. Nothing here reads a player's NBT.
//!
//! The scan selects `@e[type=player,...]`. Selecting players, the game walks
//! its player list, as for `@a`, not the entities of the world; and unlike
//! `@a`, `@e` does not select a player on the death screen, where a `tp` or an
//! `effect` would be lost with the body (`tools/scenarios/facts-events-11.txt`).
//! So every scanned handler runs for a live player: what happened while dead
//! waits in its score for the respawn.
//!
//! A score has one reader per event, however many handlers listen: a single
//! `Player` handler resets the score itself and the scan calls it directly;
//! any other shape goes through `_ev/<event>`, which resets the score first
//! and calls the handlers in declaration order, each behind its class tag.
//! The reset is for every player, whatever the class: a player's old death
//! must not fire `on Hero.death` the tick they become a `Hero`.

use super::{FnLower, Lowerer};
use seam_base::ctx::{At, ClassId, In, Row, This};
use seam_check::{FnRef, HandlerMeta, HandlerTarget};
use seam_mc::Score;
use seam_mir::mir::{Body, Command, Cond, FnId, Modifier};
use seam_syntax::ast::Item;
use std::collections::{BTreeMap, HashMap};

const DEATH: &str = "deathCount";
const LEAVE_GAME: &str = "minecraft.custom:minecraft.leave_game";

impl Lowerer<'_> {
    /// `<ns>.ev.<name>`
    fn event_objective(&self, name: &str) -> String {
        self.scoped(&format!("ev.{name}"))
    }

    /// The objective a `death` or `stat` handler reads. It is named after the
    /// criterion, not numbered: an objective stays in the world with the
    /// criterion it was created with. `:` and a modded stat's `/` cannot be in
    /// an objective's name, `+` and `-` can.
    fn counted_objective(&self, meta: &HandlerMeta) -> Option<String> {
        match (&meta.target, meta.event.as_str()) {
            (HandlerTarget::None, "death") => Some(self.event_objective("death")),
            (HandlerTarget::Criterion(criterion), _) => {
                Some(self.event_objective(&criterion.replace(':', "+").replace('/', "-")))
            }
            _ => None,
        }
    }

    /// `@e[type=player,scores={<scores>}]`
    fn live_players(scores: &str) -> String {
        format!("@e[type=player,scores={{{scores}}}]")
    }

    /// Whether the single handler of `objective` is on `Player`, so that it
    /// resets the score itself and the scan calls it directly.
    fn counted_directly(&self, objective: &str) -> bool {
        let symbols = &self.checked.symbols;
        let mut handlers = symbols
            .handler_meta
            .iter()
            .filter(|meta| self.counted_objective(meta).as_deref() == Some(objective));
        matches!(
            (handlers.next(), handlers.next()),
            (Some(meta), None) if meta.class == symbols.player()
        )
    }

    /// The first lines of a handler's function: an advancement's reward
    /// revokes it, so that the event fires again whatever the body does
    /// (D39); a trigger's handler takes its value and rests the score; a
    /// counted event's direct handler resets its score.
    pub(super) fn handler_prelude(&self, index: usize, path: &str, fx: &FnLower) -> Vec<Command> {
        let meta = &self.checked.symbols.handler_meta[index];
        if !meta.scanned() {
            return vec![Command::raw(format!(
                "advancement revoke @s only {}:{path}",
                self.program.namespace
            ))];
        }
        let mut out = Vec::new();
        if let HandlerTarget::Trigger { name, param } = &meta.target {
            let objective = self.scoped(&format!("t.{name}"));
            if let Some(param) = param {
                out.push(Command::raw(format!(
                    "scoreboard players operation {} = @s {objective}",
                    fx.register(format!("#{}.{param}", fx.prefix)).render()
                )));
            }
            out.push(Command::raw(format!(
                "scoreboard players set @s {objective} 0"
            )));
        } else if let Some(field) = self.watched_objective(meta) {
            // Alone on the field and its class, the handler is what the scan
            // calls; otherwise a function has done this for all of them.
            let symbols = &self.checked.symbols;
            let readers = symbols
                .handler_meta
                .iter()
                .filter(|other| {
                    self.watched_objective(other).as_ref() == Some(&field)
                        && (symbols.classes.is_subclass(other.class, meta.class)
                            || symbols.classes.is_subclass(meta.class, other.class))
                })
                .count();
            if readers == 1 {
                out.extend(self.settle_shadow(&field));
            }
        } else if let Some(objective) = self.counted_objective(meta)
            && self.counted_directly(&objective)
        {
            out.push(Command::raw(format!(
                "scoreboard players set @s {objective} 0"
            )));
        }
        out
    }

    /// `execute as <selector> at @s run function <target>`
    fn scan_line(&self, selector: String, target: FnId) -> Command {
        Command::new(Body::Call(target))
            .with(Modifier::As(selector))
            .with(Modifier::At("@s".to_owned()))
    }

    /// A call of a handler from a generated function, behind its class tag.
    fn handler_call(&self, index: usize, class: ClassId) -> Command {
        let id = self.fn_ids[&FnRef::Handler(index)];
        let call = Command::new(Body::Call(id));
        let symbols = &self.checked.symbols;
        if class == symbols.player() {
            call
        } else {
            call.with(Modifier::If(Cond::Entity(format!(
                "@s[tag={}]",
                self.scoped(symbols.classes.name(class))
            ))))
        }
    }

    /// A function of the compiler that runs as a player, at the player.
    fn player_function(&mut self, path: String, commands: Vec<Command>) -> FnId {
        let row = Row {
            this: This::Entity(self.checked.symbols.player()),
            at: At::This,
            dim: In::Any,
        };
        let id = self.add_function(path, row);
        self.set_commands(id, commands);
        id
    }

    /// `_ev/scan` and what it calls, and the objectives they read; `None`
    /// when no handler is scanned. In the order of spec 3.10: `leave` and
    /// `join`, then `death`, `stat` and the triggers in declaration order.
    pub(super) fn event_scan(&mut self) -> Option<FnId> {
        let symbols = self.checked.symbols.clone();
        let handlers: Vec<(usize, &HandlerMeta)> = symbols
            .handler_meta
            .iter()
            .enumerate()
            .filter(|(_, meta)| {
                meta.scanned() && !matches!(meta.target, HandlerTarget::Change { .. })
            })
            .collect();
        if handlers.is_empty() {
            return None;
        }
        let mut lines = self.return_scan(&handlers);
        // The readers of each counted score: `death`, then the stats in the
        // order of their first handler.
        let mut order: Vec<String> = Vec::new();
        let mut counted: BTreeMap<String, Vec<(usize, ClassId)>> = BTreeMap::new();
        for (index, meta) in &handlers {
            if let Some(objective) = self.counted_objective(meta) {
                if !counted.contains_key(&objective) {
                    if meta.event == "death" {
                        order.insert(0, objective.clone());
                    } else {
                        order.push(objective.clone());
                    }
                }
                counted
                    .entry(objective)
                    .or_default()
                    .push((*index, meta.class));
            }
        }
        let mut stats = 0;
        for objective in order {
            let readers = &counted[&objective];
            let meta = &symbols.handler_meta[readers[0].0];
            let criterion = match &meta.target {
                HandlerTarget::Criterion(criterion) => criterion.clone(),
                _ => DEATH.to_owned(),
            };
            self.criteria.insert(objective.clone(), criterion);
            let selector = Self::live_players(&format!("{objective}=1.."));
            let target = if self.counted_directly(&objective) {
                self.fn_ids[&FnRef::Handler(readers[0].0)]
            } else {
                let mut commands = vec![Command::raw(format!(
                    "scoreboard players set @s {objective} 0"
                ))];
                for (index, class) in readers {
                    commands.push(self.handler_call(*index, *class));
                }
                // A function's path has no capitals, as `deathCount` has.
                let name = if meta.event == "death" {
                    "death".to_owned()
                } else {
                    stats += 1;
                    format!("stat_{}", stats - 1)
                };
                self.player_function(format!("_ev/{name}"), commands)
            };
            lines.push(self.scan_line(selector, target));
        }
        for (index, meta) in &handlers {
            let HandlerTarget::Trigger { name, param } = &meta.target else {
                continue;
            };
            let objective = self.scoped(&format!("t.{name}"));
            self.criteria
                .insert(objective.clone(), "trigger".to_owned());
            let id = self.fn_ids[&FnRef::Handler(*index)];
            lines.push(self.scan_line(Self::live_players(&format!("{objective}=1..")), id));
            if param.is_some() {
                // 0 is the score at rest (`enable` makes an unset score 0), so
                // a parameter takes every other value.
                lines.push(self.scan_line(Self::live_players(&format!("{objective}=..-1")), id));
            }
            // After the scan: a player who just triggered may trigger again.
            lines.push(Command::raw(format!(
                "scoreboard players enable @a {objective}"
            )));
        }
        let scan = self.add_function("_ev/scan", Row::EMPTY);
        self.set_commands(scan, lines);
        Some(scan)
    }

    /// What `seam cost --tick` reads: the handlers as the source writes them,
    /// and the largest bound of each selector an `assume` names, because the
    /// report is a worst case and each clause holds for its own function.
    pub(super) fn report_tables(&mut self) {
        let symbols = self.checked.symbols.clone();
        for (index, meta) in symbols.handler_meta.iter().enumerate() {
            let id = self.fn_ids[&FnRef::Handler(index)];
            let class = symbols.classes.name(meta.class);
            let label = match &meta.target {
                HandlerTarget::None => format!("on {class}.{}", meta.event),
                HandlerTarget::Class(other) => {
                    let word = if meta.event == "kill" { "of" } else { "by" };
                    format!(
                        "on {class}.{} {word} {}",
                        meta.event,
                        symbols.classes.name(*other)
                    )
                }
                HandlerTarget::Resource { id, tag } => {
                    let hash = if *tag { "#" } else { "" };
                    format!("on {class}.{} {hash}{id}", meta.event)
                }
                HandlerTarget::Advancement { trigger, .. } => {
                    format!("on {class}.advancement {trigger}")
                }
                HandlerTarget::Criterion(criterion) => format!("on {class}.stat {criterion}"),
                HandlerTarget::Trigger { name, .. } => format!("on trigger {name}"),
                HandlerTarget::Change { field } => format!("on change {field} ({class})"),
            };
            self.program.events.push((id, label));
        }
        if self.profile != super::Profile::Release {
            return;
        }
        for (reference, decl) in self.declared_functions() {
            let this = match symbols.function(reference).row.this {
                This::Entity(class) => Some(class),
                This::None => None,
            };
            let name = symbols.function(reference).name.clone();
            // A clause the lowering cannot read is an error only under a `cost`
            // clause, which `check_costs` has already reported.
            let reported = self.errors.len();
            for (selector, bound) in self.assumed_bounds(decl, &name, this) {
                self.program
                    .assumes
                    .entry(selector)
                    .and_modify(|known| *known = (*known).max(bound))
                    .or_insert(bound);
            }
            self.errors.truncate(reported);
        }
    }

    /// `<ns>:every/<k>` for each `every` block (spec 3.12, D42), and the lines
    /// of `load` that start them. The function reschedules itself first, so
    /// that the period survives a body cut short by the chain limit. `load`
    /// starts each at its own phase among the blocks of its period, so that
    /// they do not all fire on one tick; `replace` keeps a `/reload` from
    /// doubling them, and restarts the period. A block removed from the
    /// program needs nothing: its pending `schedule` finds no function, does
    /// nothing and does not come back.
    pub(super) fn every_functions(&mut self) -> Vec<Command> {
        let module = self.module;
        let mut starts = Vec::new();
        let mut k = 0;
        let mut of_period: HashMap<u64, u64> = HashMap::new();
        for item in &module.items {
            let Item::Every(period, _, block) = item else {
                continue;
            };
            let path = format!("every/{k}");
            let resource = format!("{}:{path}", self.program.namespace);
            let mut fx = FnLower::new(&path, None, &self.objective, &self.storage);
            fx.emit(Command::raw(format!(
                "schedule function {resource} {period}t replace"
            )));
            let _ = self.block(&mut fx, block);
            let commands = fx.finish();
            let id = self.add_function(path, Row::EMPTY);
            self.set_commands(id, commands);
            self.program.periodic.push((id, *period));
            let nth = of_period.entry(*period).or_insert(0);
            let phase = 1 + *nth % period;
            *nth += 1;
            starts.push(Command::raw(format!(
                "schedule function {resource} {phase}t replace"
            )));
            k += 1;
        }
        starts
    }

    /// `on change` (spec 3.12, D41). One line per field and watched class:
    /// the instances whose field differs from its shadow. Only those run
    /// anything, and each settles its own shadow before its handlers, with the
    /// old value kept in a register for `old(<field>)`. So a handler's write,
    /// to its own instance or another, is a change on the next tick, and a
    /// handler that kills a player or is cut short does not fire again. The
    /// selector leaves out an unset field: the copy would create it as 0.
    /// The scan, the shadow and the old value are the objective's, which is
    /// the field's name unless `in "..."` binds another (D47).
    pub(super) fn change_scan(&mut self) -> Vec<Command> {
        let symbols = self.checked.symbols.clone();
        let mut fields: Vec<String> = Vec::new();
        for meta in &symbols.handler_meta {
            if let Some(objective) = self.watched_objective(meta)
                && !fields.contains(&objective)
            {
                fields.push(objective);
            }
        }
        let mut lines = Vec::new();
        for field in &fields {
            let field = field.as_str();
            let shadow = self.scoped(&format!("prev.{field}"));
            self.objectives.insert(shadow.clone());
            let watchers: Vec<(usize, ClassId)> = symbols
                .handler_meta
                .iter()
                .enumerate()
                .filter(|(_, meta)| self.watched_objective(meta).as_deref() == Some(field))
                .map(|(index, meta)| (index, meta.class))
                .collect();
            // A class with a watched ancestor is scanned with the ancestor.
            let mut roots: Vec<ClassId> = Vec::new();
            for (_, class) in &watchers {
                let covered = watchers.iter().any(|(_, other)| {
                    other != class && symbols.classes.is_subclass(*class, *other)
                });
                if !covered && !roots.contains(class) {
                    roots.push(*class);
                }
            }
            for root in roots {
                let readers: Vec<(usize, ClassId)> = watchers
                    .iter()
                    .filter(|(_, class)| symbols.classes.is_subclass(*class, root))
                    .copied()
                    .collect();
                let target = if let [(index, class)] = readers[..]
                    && class == root
                {
                    self.fn_ids[&FnRef::Handler(index)]
                } else {
                    let mut commands = self.settle_shadow(field);
                    for (index, class) in &readers {
                        commands.push(if *class == root {
                            Command::new(Body::Call(self.fn_ids[&FnRef::Handler(*index)]))
                        } else {
                            self.handler_call(*index, *class)
                        });
                    }
                    let row = Row {
                        this: This::Entity(root),
                        at: At::This,
                        dim: In::Any,
                    };
                    // Named by the root's field, whose name is a resource
                    // path where the objective may not be.
                    let name = readers
                        .iter()
                        .find(|(_, class)| *class == root)
                        .and_then(|(index, _)| match &symbols.handler_meta[*index].target {
                            HandlerTarget::Change { field } => Some(field.as_str()),
                            _ => None,
                        })
                        .unwrap_or(field);
                    let path = format!(
                        "_ev/change_{}_{}",
                        symbols.classes.name(root).to_lowercase(),
                        name.to_lowercase()
                    );
                    let id = self.add_function(path, row);
                    self.set_commands(id, commands);
                    id
                };
                let mut parts = self.class_parts(root, true);
                parts.push(format!("scores={{{field}=-2147483648..}}"));
                lines.push(
                    Command::new(Body::Call(target))
                        .with(Modifier::As(format!("@e[{}]", parts.join(","))))
                        .with(Modifier::Unless(Cond::Raw(format!(
                            "score @s {field} = @s {shadow}"
                        ))))
                        .with(Modifier::At("@s".to_owned())),
                );
            }
        }
        lines
    }

    /// The objective an `on change` handler watches: its field's, the
    /// `in "..."` name when it has one (D47). `None` for another handler.
    fn watched_objective(&self, meta: &HandlerMeta) -> Option<String> {
        let HandlerTarget::Change { field } = &meta.target else {
            return None;
        };
        Some(
            self.checked
                .symbols
                .field(meta.class, field)
                .map_or_else(|| field.clone(), |info| info.physical.clone()),
        )
    }

    /// `old(<field>)`: the register the shadow's value goes into when an
    /// instance fires, by the field's objective.
    fn old_register(&self, field: &str) -> Score {
        self.register(format!("#$old.{field}"))
    }

    /// The first lines of what an instance runs when its field has changed.
    fn settle_shadow(&self, field: &str) -> Vec<Command> {
        let shadow = self.scoped(&format!("prev.{field}"));
        vec![
            Command::raw(format!(
                "scoreboard players operation {} = @s {shadow}",
                self.old_register(field).render()
            )),
            Command::raw(format!(
                "scoreboard players operation @s {shadow} = @s {field}"
            )),
        ]
    }

    /// The register an `on change` handler's `old(<field>)` reads.
    pub(super) fn watched_old(&self, index: usize) -> Option<Score> {
        let objective = self.watched_objective(&self.checked.symbols.handler_meta[index])?;
        Some(self.old_register(&objective))
    }

    /// The lines that bring a new instance's shadows up to date, after
    /// `summon` and its block. An `attach` takes `only_unset`: the entity may
    /// already be watched for the field through another class, and its shadow
    /// then still holds a change to report.
    pub(super) fn shadow_copies(&self, class: ClassId, only_unset: bool) -> Vec<Command> {
        let symbols = &self.checked.symbols;
        let mut fields: Vec<String> = Vec::new();
        for meta in &symbols.handler_meta {
            if symbols.classes.is_subclass(class, meta.class)
                && let Some(objective) = self.watched_objective(meta)
                && !fields.contains(&objective)
            {
                fields.push(objective);
            }
        }
        fields
            .into_iter()
            .map(|field| {
                let shadow = self.scoped(&format!("prev.{field}"));
                let copy = Command::raw(format!(
                    "scoreboard players operation @s {shadow} = @s {field}"
                ));
                if only_unset {
                    copy.with(Modifier::Unless(Cond::Raw(format!(
                        "score @s {shadow} = @s {shadow}"
                    ))))
                } else {
                    copy
                }
            })
            .collect()
    }

    /// The scan lines of `join` and `leave`, and `_ev/back`. A player has
    /// come back when their generation is not the world's (the server
    /// started, or a single-player world was opened, with nobody in it: the
    /// game writes no `leave_game` then) or when `leave_game` counted (they
    /// disconnected while the server ran).
    fn return_scan(&mut self, handlers: &[(usize, &HandlerMeta)]) -> Vec<Command> {
        let returning: Vec<&(usize, &HandlerMeta)> = handlers
            .iter()
            .filter(|(_, meta)| matches!(meta.event.as_str(), "join" | "leave"))
            .collect();
        if returning.is_empty() {
            return Vec::new();
        }
        let epoch = self.event_objective("epoch");
        let leave = self.event_objective("leave");
        self.objectives.insert(epoch.clone());
        self.criteria.insert(leave.clone(), LEAVE_GAME.to_owned());
        let world = self.register("#$epoch").render();
        let symbols_player = self.checked.symbols.player();
        // The generation and `leave` are settled first, as every scanned
        // score is reset before its handlers: a body that kills the player or
        // is cut short by the chain limit must not run again on the next tick.
        // So `leave` reads the old generation from a register. An unset
        // generation is a first join, which left nothing: an unset score's
        // comparison with itself is false.
        let mut back = Vec::new();
        let returned = self.register("#$back");
        if returning.iter().any(|(_, m)| m.event == "leave") {
            back.push(Command::modifiers_only(vec![
                Modifier::store_success(&returned),
                Modifier::If(Cond::Raw(format!("score @s {epoch} = @s {epoch}"))),
            ]));
        }
        back.push(Command::raw(format!(
            "scoreboard players operation @s {epoch} = {world}"
        )));
        back.push(Command::raw(format!("scoreboard players set @s {leave} 0")));
        for (index, meta) in returning.iter().filter(|(_, m)| m.event == "leave") {
            let mut call = Command::new(Body::Call(self.fn_ids[&FnRef::Handler(*index)]))
                .with(Modifier::If(Cond::score_matches(&returned, "1")));
            if meta.class != symbols_player {
                call = call.with(Modifier::If(Cond::Entity(format!(
                    "@s[tag={}]",
                    self.scoped(self.checked.symbols.classes.name(meta.class))
                ))));
            }
            back.push(call);
        }
        for (index, meta) in returning.iter().filter(|(_, m)| m.event == "join") {
            back.push(self.handler_call(*index, meta.class));
        }
        let back = self.player_function("_ev/back".to_owned(), back);
        let changed = Command::new(Body::Call(back))
            .with(Modifier::As("@e[type=player]".to_owned()))
            .with(Modifier::Unless(Cond::Raw(format!(
                "score @s {epoch} = {world}"
            ))))
            .with(Modifier::At("@s".to_owned()));
        vec![
            changed,
            self.scan_line(Self::live_players(&format!("{leave}=1..")), back),
        ]
    }

    /// In `load`: `#$epoch` always has a value, and it advances when nobody
    /// is here, which is what a server start or an opened world looks like
    /// and a `/reload` with players does not (`facts-leave-4..5.txt`).
    pub(super) fn epoch_commands(&self) -> Vec<Command> {
        if !self.objectives.contains(&self.event_objective("epoch")) {
            return Vec::new();
        }
        let world = self.register("#$epoch").render();
        vec![
            Command::raw(format!("scoreboard players add {world} 0")),
            Command::raw(format!(
                "execute unless entity @a run scoreboard players add {world} 1"
            )),
        ]
    }
}
