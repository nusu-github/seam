//! Periodic entries (spec 3.12, D42, D49): the functions that reschedule
//! themselves every period, started from `load`. Three constructs lower to
//! one: `every <time> { }`, the record sweep `sweep every <time>` and the
//! `.every` function of a `poll every` coroutine. Each reschedules itself
//! first, so that the period survives a body cut short by the chain limit.
//! `load` starts each at its own phase among the entries of its period, so
//! that they do not all fire on one tick; `replace` keeps a `/reload` from
//! doubling them and restarts the period. An entry removed from the program
//! needs nothing: its pending `schedule` finds no function, does nothing and
//! does not come back.
//!
//! The entries are numbered `every` blocks first, then the sweep, then the
//! `poll every` coroutines in source order, so that adding a sweep or a poll
//! moves no `every` block's phase.

use super::expr::add;
use super::*;
use seam_mir::mir::Cond;
use seam_mir::tick::SWEEP_BATCH;

/// The starts `load` gets, and how many entries each period has so far.
#[derive(Default)]
pub(super) struct Phases {
    of_period: HashMap<u64, u64>,
    starts: Vec<Command>,
}

/// A `poll every` coroutine, recorded when it is lowered.
pub(super) struct Poll {
    /// The start function's path, `<class>/<fn>`.
    pub base: String,
    pub period: u64,
    /// `#<prefix>.$active`: how many instances run.
    pub active: Score,
    pub wake: FnId,
}

impl Lowerer<'_> {
    /// A function at `path` that reschedules itself every `period` ticks,
    /// then runs what `body` emits; its start goes to `phases`.
    fn periodic(
        &mut self,
        path: String,
        period: u64,
        phases: &mut Phases,
        body: impl FnOnce(&mut Self, &mut FnLower),
    ) -> FnId {
        let resource = format!("{}:{path}", self.program.namespace);
        let mut fx = FnLower::new(&path, None, &self.objective, &self.storage);
        fx.emit(Command::raw(format!(
            "schedule function {resource} {period}t replace"
        )));
        body(self, &mut fx);
        let commands = fx.finish();
        let id = self.add_function(path, Row::EMPTY);
        self.set_commands(id, commands);
        self.program.periodic.push((id, period));
        let nth = phases.of_period.entry(period).or_insert(0);
        let phase = 1 + *nth % period;
        *nth += 1;
        phases.starts.push(Command::raw(format!(
            "schedule function {resource} {phase}t replace"
        )));
        id
    }

    /// Every periodic entry of the program, and the lines of `load` that
    /// start them: `<ns>:every/<k>` for each `every` block, `_rt/sweep`,
    /// and `<fn>.every` for each `poll every` coroutine.
    pub(super) fn periodic_entries(&mut self) -> Vec<Command> {
        let module = self.module;
        let mut phases = Phases::default();
        let mut k = 0;
        for item in &module.items {
            let Item::Every(period, _, block) = item else {
                continue;
            };
            self.periodic(format!("every/{k}"), *period, &mut phases, |this, fx| {
                let _ = this.block(fx, block);
            });
            k += 1;
        }
        if let Some((period, grace)) = self.sweep {
            self.sweep_function(period, grace, &mut phases);
        }
        for poll in std::mem::take(&mut self.polls) {
            // The wake is idempotent: it resumes only the instances whose
            // wake has passed, and a resumed one sets a later wake or ends.
            let wake = Command::new(Body::Call(poll.wake))
                .with(Modifier::If(Cond::score_matches(&poll.active, "1..")));
            self.periodic(
                format!("{}.every", poll.base),
                poll.period,
                &mut phases,
                |_, fx| fx.emit(wake),
            );
        }
        phases.starts
    }

    /// `_rt/sweep` (spec 3.3, D49): up to `SWEEP_BATCH` ids from the front
    /// of `<ns>:seam ids`, each looked up by its `<ns>.id` score. A found
    /// entity clears the id's stamp; a missing one gets the game time as
    /// its stamp `miss`, or, when the stamp is `grace` ticks old, its record
    /// is deleted with its entry. A visited entry that stays moves to the
    /// back, so that each run takes the next batch. A lookup that finds
    /// nothing walks every loaded entity: `limit=1` stops at the first
    /// match only.
    fn sweep_function(&mut self, period: u64, grace: u64, phases: &mut Phases) {
        let namespace = self.program.namespace.clone();
        let storage = self.storage.clone();
        let now = self.register("#$now");
        let left = self.register("#$sweep.n");
        let here = self.register("#$sweep.here");
        let age = self.register("#$sweep.age");
        let id_objective = self.scoped("id");
        self.objectives.insert(id_objective.clone());
        let head = format!("{storage} ids[0]");

        let mut test = Command::raw(format!(
            "execute store success score {} if entity @e[scores={{{id_objective}=$(id)}},limit=1]",
            here.render()
        ));
        test.macro_line = true;
        let test_id = self.add_function("_rt/sweep.test", Row::EMPTY);
        self.set_commands(test_id, vec![test]);

        let fields = self.swept_fields();
        let mut drop_lines: Vec<Command> = fields
            .iter()
            .map(|name| {
                let mut line = Command::raw(format!(
                    "data remove storage {namespace}:seam/e/$(id) {name}"
                ));
                line.macro_line = true;
                line
            })
            .collect();
        drop_lines.push(Command::raw(format!("data remove storage {head}")));
        let drop_id = self.add_function("_rt/sweep.drop", Row::EMPTY);
        self.set_commands(drop_id, drop_lines);

        let rotate = [
            Command::raw(format!(
                "data modify storage {storage} ids append from storage {head}"
            )),
            Command::raw(format!("data remove storage {head}")),
        ];
        let mut miss = vec![
            Command::raw(format!(
                "execute unless data storage {head}.miss store result storage {head}.miss int 1 run scoreboard players get {}",
                now.render()
            )),
            Command::raw(format!(
                "execute store result score {} run data get storage {head}.miss",
                age.render()
            )),
            super::expr::operation(&age, "-=", &now),
            Command::new(Body::ReturnRun(Box::new(Command::new(Body::CallWith(
                drop_id,
                head.clone(),
            )))))
            .with(Modifier::If(Cond::score_matches(
                &age,
                format!("..-{grace}"),
            ))),
        ];
        miss.extend(rotate.iter().cloned());
        let miss_id = self.add_function("_rt/sweep.miss", Row::EMPTY);
        self.set_commands(miss_id, miss);

        let mut one = vec![
            add(&left, -1),
            Command::new(Body::CallWith(test_id, head.clone())),
            Command::new(Body::ReturnRun(Box::new(Command::new(Body::Call(miss_id)))))
                .with(Modifier::If(Cond::score_matches(&here, "0"))),
            Command::raw(format!("data remove storage {head}.miss")),
        ];
        one.extend(rotate);
        let one_id = self.add_function("_rt/sweep.one", Row::EMPTY);
        self.set_commands(one_id, one);

        self.periodic("_rt/sweep".to_owned(), period, phases, |_, fx| {
            fx.emit(Command::raw(game_time_into(&now)));
            fx.emit(Command::raw(format!(
                "execute store result score {} run data get storage {storage} ids",
                left.render()
            )));
            // Unrolled, so that a run has a constant cost.
            for _ in 0..SWEEP_BATCH {
                fx.emit(
                    Command::new(Body::Call(one_id))
                        .with(Modifier::If(Cond::score_matches(&left, "1.."))),
                );
            }
        });
    }

    /// Every `nbt` field of a class whose records are indexed, the
    /// non-player classes, once each: what `_rt/sweep.drop` deletes, and,
    /// with a sweep, what `<class>/drop` deletes, since an entity attached
    /// to another class keeps that class's fields in the same record and
    /// leaves the index with the first drop.
    pub(super) fn swept_fields(&self) -> Vec<String> {
        let symbols = &self.checked.symbols;
        let mut fields: Vec<String> = Vec::new();
        for (index, info) in symbols.info.iter().enumerate() {
            if info.builtin
                || symbols
                    .classes
                    .is_subclass(ClassId(index), symbols.player())
            {
                continue;
            }
            for field in &info.fields {
                if field.kind == FieldKind::Nbt && !fields.contains(&field.name) {
                    fields.push(field.name.clone());
                }
            }
        }
        fields
    }

    /// The lines of `<class>/new.m0` (`attach` false) or `attach.m0` that
    /// index the executor's record for the sweep: none without `sweep
    /// every` or for a player's class, whose record outlives a logout (D30).
    /// An attached entity may already be indexed, by its constructor or
    /// another class's attach; the tag `<ns>.sweep.in` says so.
    pub(super) fn sweep_index(&self, class: ClassId, attach: bool) -> Vec<Command> {
        let symbols = &self.checked.symbols;
        if self.sweep.is_none() || symbols.classes.is_subclass(class, symbols.player()) {
            return Vec::new();
        }
        let tag = self.scoped("sweep.in");
        let append = format!(
            "data modify storage {} ids append value {{id:$(id0)}}",
            self.storage
        );
        let mut line = if attach {
            Command::raw(format!("execute unless entity @s[tag={tag}] run {append}"))
        } else {
            Command::raw(append)
        };
        line.macro_line = true;
        vec![line, Command::raw(format!("tag @s add {tag}"))]
    }

    /// `<base>.end` of a `poll every` coroutine: the end of an instance,
    /// which counts it out of `#<prefix>.$active` once, whatever ends it
    /// (completion, `return`, `cancel`, a `kill` of its owner), since only
    /// a tagged instance counts and the tag goes with it. The count stays
    /// at 0 or above: after a rebuild reset it, an unloaded instance of the
    /// old program may still end. `None` for any other coroutine.
    pub(super) fn coroutine_end(&mut self, reference: FnRef) -> Option<FnId> {
        let info = self.checked.symbols.function(reference);
        let (Some(_), This::Entity(owner)) = (info.poll, info.row.this) else {
            return None;
        };
        if let Some(id) = self.coroutine_ends.get(&reference) {
            return Some(*id);
        }
        let base = self.program.function(self.fn_ids[&reference]).path.clone();
        let prefix = base.replace('/', ".");
        let tag = self.scoped(&format!("co.{prefix}"));
        let active = self.register(format!("#{prefix}.$active"));
        let row = Row {
            this: This::Entity(owner),
            at: At::None,
            dim: In::Any,
        };
        let id = self.add_function(format!("{base}.end"), row);
        self.set_commands(
            id,
            vec![
                add(&active, -1)
                    .with(Modifier::If(Cond::score_matches(&active, "1..")))
                    .with(Modifier::If(Cond::Entity(format!("@s[tag={tag}]")))),
                Command::raw(format!("tag @s remove {tag}")),
            ],
        );
        self.coroutine_ends.insert(reference, id);
        Some(id)
    }

    /// The `<base>.end` calls a `kill` of the executor makes: one per
    /// `poll every` coroutine of a class related to the executor's, whose
    /// instance may be the one killed. A player's instance survives its
    /// death with its tag, so it is not counted out.
    pub(super) fn kill_ends(&mut self, class: ClassId) -> Vec<FnId> {
        let symbols = self.checked.symbols.clone();
        if symbols.classes.is_subclass(class, symbols.player()) {
            return Vec::new();
        }
        let mut ends = Vec::new();
        for (index, info) in symbols.info.iter().enumerate() {
            for method in 0..info.methods.len() {
                ends.push(FnRef::Method(ClassId(index), method));
            }
        }
        ends.extend((0..symbols.functions.len()).map(FnRef::Free));
        ends.into_iter()
            .filter(|reference| {
                let info = symbols.function(*reference);
                info.poll.is_some()
                    && matches!(info.row.this, This::Entity(owner)
                        if symbols.classes.is_subclass(owner, class)
                            || symbols.classes.is_subclass(class, owner))
            })
            .filter_map(|reference| self.coroutine_end(reference))
            .collect()
    }

    /// The names of the classes whose records nothing deletes after a
    /// death the program does not see: without `sweep every`, every
    /// non-player class with `nbt` fields of its own or inherited.
    pub(super) fn unswept(&self) -> Vec<String> {
        if self.sweep.is_some() {
            return Vec::new();
        }
        let symbols = &self.checked.symbols;
        symbols
            .info
            .iter()
            .enumerate()
            .filter(|(index, info)| {
                let class = ClassId(*index);
                !info.builtin
                    && !symbols.classes.is_subclass(class, symbols.player())
                    && symbols.classes.ancestors(class).iter().any(|c| {
                        symbols
                            .class(*c)
                            .fields
                            .iter()
                            .any(|field| field.kind == FieldKind::Nbt)
                    })
            })
            .map(|(_, info)| info.name.clone())
            .collect()
    }
}
