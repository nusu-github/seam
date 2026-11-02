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
use seam_mir::mir::{Body, Command, Cond, FnId, Modifier};
use std::collections::BTreeMap;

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
            .filter(|(_, meta)| meta.scanned())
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
