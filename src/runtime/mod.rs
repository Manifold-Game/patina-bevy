//! The mods' components, instantiated in one wasmtime store, and the frame that
//! runs them on the entities that carry their scripts.
//!
//! **One store, many instances.** Every mod's instances live in one store, so a
//! run's fuel is shared by every call it makes, whichever mod serves it. A run the
//! plugin starts (a handler, a resume, an event) runs on its mod's first instance; a
//! call into another mod, or onto another entity's script, runs in the target mod's
//! instance for the call's depth, made when first needed, since a component instance
//! is never entered again while it runs.
//!
//! **Runs as transactions.** The modules begin and end a transaction around each
//! run and each call that can fail. The store's journal keeps what each changed of
//! the scripts' state (on the entities' [`Scripts`]), and puts it back when one is
//! undone; a run that traps is undone whole, and the next run starts in a fresh
//! store, since a trap leaves its instances unusable. Changes a run made to the
//! world itself (a translate, a spawn) stay made.
//!
//! **What runs send.** An event a run raised, its own mod's or one the plugin fired,
//! and an answer a paused call listens for, wait in the outbox until the outermost
//! run ends; then each is handed on in the order sent, an event to each handler that
//! hears it, each delivery a run of its own.

pub(crate) mod dice;
pub(crate) mod state;

use std::sync::Arc;

use bevy::log::warn;
use bevy::prelude::{Entity, World};
use bevy::time::Time;
use patina_link::generic::sites::SiteTable;
use wasmtime::component::{Component as WasmComponent, InstancePre, Linker};
use wasmtime::{Config, Engine, Store};

use crate::build::{BuildError, BuiltMod, ModSet, Note};
use crate::host::guest::{carriers, entity};
use crate::plugin::Settings;
use crate::scripts::Gone;
use crate::{PatinaMod, Scripts};
use dice::Dice;
use state::{Exports, HostState, ModInfo, ModScript, Sent, instance};

/// The mods' components, instantiated, and what a frame needs.
#[derive(bevy::prelude::Resource)]
pub(crate) struct Runtime {
    set: ModSet,
    fuel: u64,
    linker: Linker<HostState>,
    store: Store<HostState>,
    /// The number the next entity first seen carrying [`Scripts`] is given: the
    /// order entities run in.
    next_seen: u64,
}

/// How many things one run's events may lead to before the plugin stops handing them
/// on: two handlers that raise each other's events never end, and each is a run of its
/// own with its own fuel, so nothing else stops them.
const MOST_HANDED: usize = 100_000;

/// A run's outcome: what it gave, or the trap that ended it.
type Ran<R> = wasmtime::Result<R>;

impl Runtime {
    /// The runtime of `set`, each handler given `settings.fuel`, its draws seeded
    /// with `settings.seed`.
    pub(crate) fn new(set: ModSet, settings: Settings) -> wasmtime::Result<Runtime> {
        let mut config = Config::new();
        config.consume_fuel(true);
        let engine = Engine::new(&config)?;
        let mut linker = Linker::new(&engine);
        crate::host::add_to_linker(&mut linker)?;
        let pres = (set.mods().iter())
            .map(|m| pre(&linker, m))
            .collect::<wasmtime::Result<Vec<_>>>()?;
        let mut state = HostState::new(infos(&set), set.router().clone(), pres);
        state.dice = Dice::new(settings.seed);
        Ok(Runtime {
            store: Store::new(&engine, state),
            set,
            fuel: settings.fuel,
            linker,
            next_seen: 1,
        })
    }

    /// The mods running now.
    pub(crate) fn set(&self) -> &ModSet {
        &self.set
    }

    /// Mod `changed`'s new code swapped in, and that of each mod built again with
    /// it ([`ModSet::with`]): a fresh store over the new components, which read
    /// every entity's script states as they are kept. What each swapped mod's code
    /// makes of them; or why the swap is refused, and the old code runs on.
    pub(crate) fn swap(&mut self, changed: PatinaMod) -> Result<Vec<Note>, BuildError> {
        let (set, notes) = self.set.with(changed)?;
        self.adopt(set)?;
        Ok(notes)
    }

    /// Mod `name` taken out of the running set ([`ModSet::without`]): its scripts
    /// gone from every entity, with their vars and paused calls, and each mod that
    /// uses it optionally built again without it. What each rebuilt mod's code makes
    /// of its running state; or why it can't go, and nothing changes.
    pub(crate) fn unload(
        &mut self,
        world: &mut World,
        name: &str,
    ) -> Result<Vec<Note>, BuildError> {
        let (set, notes) = self.set.without(name)?;
        self.adopt(set)?;
        let mut query = world.query::<&mut Scripts>();
        for mut scripts in query.iter_mut(world) {
            if scripts.has_mod(name) {
                scripts.drop_mod(name);
            }
        }
        Ok(notes)
    }

    /// Run `set` from now on: a fresh store over its components (each one the
    /// running set has already, reused), which reads every entity's script states
    /// as they are kept. The draws go on from where they were.
    fn adopt(&mut self, set: ModSet) -> Result<(), BuildError> {
        let mut pres = Vec::new();
        for m in set.mods() {
            let old = (self.set.mods().iter().zip(self.store.data().pres()))
                .find(|(o, _)| o.name() == m.name() && o.component() == m.component());
            pres.push(match old {
                Some((_, p)) => p.clone(),
                None => pre(&self.linker, m).map_err(|e| BuildError {
                    errors: vec![format!("{}: the component doesn't load: {e:#}", m.name())],
                })?,
            });
        }
        let mut state = HostState::new(infos(&set), set.router().clone(), pres);
        state.dice = self.store.data().dice.clone();
        self.store = Store::new(self.store.engine(), state);
        self.set = set;
        Ok(())
    }

    /// One frame: each script's handlers, then the events `fired`, then the paused
    /// calls due by now (the README's "Ordering").
    pub(crate) fn frame(&mut self, world: &mut World, fired: Vec<(Entity, String, Vec<u8>)>) {
        self.notice(world);
        self.hand_on(world);
        for e in carriers(world, |_| true) {
            self.handlers(world, e);
        }
        for (e, event, payload) in fired {
            self.fire(world, e, &event, payload);
        }
        let now = world
            .get_resource::<Time>()
            .map_or(0, |t| t.elapsed().as_millis() as i64);
        for e in carriers(world, |_| true) {
            for m in 0..self.set.mods().len() {
                let name = self.set.mods()[m].name();
                let due =
                    (world.get::<Scripts>(e)).is_some_and(|s| (0..=now).contains(&s.wake(name)));
                if due {
                    self.resume(world, (m, e), now);
                }
            }
        }
    }

    /// Each entity carrying [`Scripts`] the plugin hasn't seen gets its place in the
    /// order, and each script attached by its name alone gets its mod: the one
    /// loaded mod that has a script of that name. A name no mod has, or several do,
    /// is warned of once and doesn't run.
    fn notice(&mut self, world: &mut World) {
        let mut query = world.query::<(Entity, &mut Scripts)>();
        let mut new: Vec<(Entity, u64)> = Vec::new();
        for (e, mut scripts) in query.iter_mut(world) {
            if scripts.seen == 0 {
                new.push((e, 0));
            }
            let open = (scripts.attached().iter()).any(|a| !a.unknown && !self.known(a));
            if !open {
                continue;
            }
            for a in scripts.attached_mut() {
                if a.unknown || self.known(a) {
                    continue;
                }
                match self.owner(a.module.as_deref(), &a.name) {
                    Ok(m) => a.module = Some(m),
                    Err(why) => {
                        warn!("{why} (on {e})");
                        a.unknown = true;
                    }
                }
            }
        }
        // Seen in the same frame: in the order they were spawned, as their indices
        // give it while none is reused (`Entity`'s own order is not that).
        new.sort_by_key(|(e, _)| e.index_u32());
        for (e, _) in new {
            if let Some(mut s) = world.get_mut::<Scripts>(e) {
                s.seen = self.next_seen;
                self.next_seen += 1;
            }
        }
    }

    /// Whether the plugin knows the attached script's mod, and that mod has it.
    fn known(&self, a: &crate::scripts::Attached) -> bool {
        (a.module.as_deref())
            .and_then(|m| self.set.get(m))
            .is_some_and(|m| m.script(&a.name).is_some())
    }

    /// The mod of the script `name`, attached as of mod `module` or by its name
    /// alone; or why there is none.
    fn owner(&self, module: Option<&str>, name: &str) -> Result<String, String> {
        if let Some(m) = module {
            return match self.set.get(m) {
                Some(b) if b.script(name).is_some() => Ok(m.to_string()),
                Some(_) => Err(format!("the mod `{m}` has no script `{name}`")),
                None => Err(format!("no mod `{m}` is loaded, for its script `{name}`")),
            };
        }
        let owners: Vec<&str> = (self.set.mods().iter())
            .filter(|b| b.script(name).is_some())
            .map(BuiltMod::name)
            .collect();
        match owners.as_slice() {
            [one] => Ok(one.to_string()),
            [] => Err(format!("no script component is named `{name}`")),
            many => Err(format!(
                "the mods {} each have a script `{name}`: name it by its mod (`{}::{name}`)",
                many.join(", "),
                many[0]
            )),
        }
    }

    /// Mod `name`'s index in the set: the router's, and the store's.
    fn index(&self, name: &str) -> Option<usize> {
        self.set.mods().iter().position(|m| m.name() == name)
    }

    /// Run `entity`'s handlers once: the `on spawn` of each script attached since
    /// the last frame, then each script's `on update`, in the order they were
    /// attached. A script removed, or the entity despawned, by a handler that ran
    /// before is skipped.
    fn handlers(&mut self, world: &mut World, entity: Entity) {
        let Some(scripts) = world.get::<Scripts>(entity) else {
            return;
        };
        let attached: Vec<(String, String, bool)> = (scripts.attached().iter())
            .filter(|a| !a.unknown)
            .filter_map(|a| Some((a.module.clone()?, a.name.clone(), a.spawned)))
            .collect();
        for (module, name, _) in attached.iter().filter(|(_, _, spawned)| !spawned) {
            let Some(mut scripts) = world.get_mut::<Scripts>(entity) else {
                return;
            };
            match scripts.get_mut(module, name) {
                Some(s) => s.spawned = true,
                None => continue,
            }
            let entry = (self.set.get(module).and_then(|m| m.script(name)))
                .and_then(|s| s.on_spawn.clone());
            if let Some(entry) = entry {
                self.handler(world, module, entity, entry);
            }
        }
        for (module, name, _) in &attached {
            let entry = (self.set.get(module).and_then(|m| m.script(name)))
                .and_then(|s| s.on_update.clone());
            let still =
                (world.get::<Scripts>(entity)).is_some_and(|s| s.get(module, name).is_some());
            if let (Some(entry), true) = (entry, still) {
                self.handler(world, module, entity, entry);
            }
        }
    }

    /// Run the handler `entry` of mod `module` for `entity`. One that fails (a trap,
    /// or its fuel spent) leaves no trace in any script's state.
    fn handler(&mut self, world: &mut World, module: &str, entity: Entity, entry: String) {
        let Some(m) = self.index(module) else {
            return;
        };
        let bits = entity.to_bits();
        let what = entry.clone();
        let ran = self.in_run(world, (m, entity), |st, e| e.run.call(st, (entry, bits)));
        if let Err(e) = ran {
            warn!("the script `{module}::{what}` on {entity} failed: {e:#}");
        }
    }

    /// Fire Bevy's `event` at `entity`'s scripts: each mod's that runs one there, in
    /// the order the mods load. The mod tells the event back (`mods.raise`), and each of
    /// its handlers hears it in a run of its own, as it hears a raise.
    fn fire(&mut self, world: &mut World, entity: Entity, event: &str, payload: Vec<u8>) {
        for m in 0..self.set.mods().len() {
            let name = self.set.mods()[m].name().to_string();
            if !(world.get::<Scripts>(entity)).is_some_and(|s| s.runs_mod(&name)) {
                continue;
            }
            let (named, payload, bits) = (event.to_string(), payload.clone(), entity.to_bits());
            let ran = self.in_run(world, (m, entity), |st, e| {
                e.fire.call(st, (named, bits, payload))
            });
            if let Err(e) = ran {
                warn!("the event `{event}` on {entity}, in `{name}`, failed: {e:#}");
            }
        }
    }

    /// Resume mod `m`'s paused calls on `entity` due at `now`. One that fails leaves
    /// every script's state as it was, and the mod's paused calls on the entity are
    /// not resumed again: they wait until it is woken afresh.
    fn resume(&mut self, world: &mut World, (m, entity): (usize, Entity), now: i64) {
        let bits = entity.to_bits();
        let ran = self.in_run(world, (m, entity), |st, e| e.resume.call(st, (bits, now)));
        if let Err(e) = ran {
            let name = self.set.mods()[m].name().to_string();
            warn!("a paused call of `{name}` on {entity} failed: {e:#}");
            if let Some(mut s) = world.get_mut::<Scripts>(entity) {
                s.set_wake(&name, -1);
            }
        }
    }

    /// Run the function `entry` (`doors::Door.report`, or `Door.report` when one
    /// mod has a script `Door`) of the script on `entity`, now, as a run of its own:
    /// the whole number it gives (0 for one that gives nothing), or why it didn't
    /// run.
    pub(crate) fn run_entry(
        &mut self,
        world: &mut World,
        entity: Entity,
        entry: &str,
    ) -> Result<i64, String> {
        let (module, body) = match entry.split_once("::") {
            Some((m, body)) => (Some(m), body),
            None => (None, entry),
        };
        let unit = body.split('.').next().unwrap_or(body);
        let module = self.owner(module, unit)?;
        let m = self.index(&module).ok_or("no such mod")?;
        let (body, bits) = (body.to_string(), entity.to_bits());
        self.in_run(world, (m, entity), |st, e| e.run.call(st, (body, bits)))
            .map(|(v,)| v)
            .map_err(|e| format!("`{entry}` on {entity} failed: {e:#}"))
    }

    /// A run of mod `m` about `entity` on the mod's first instance, then what it sent
    /// handed on, each delivery a run of its own.
    fn in_run<R>(
        &mut self,
        world: &mut World,
        at: (usize, Entity),
        f: impl FnOnce(&mut Store<HostState>, Exports) -> Ran<R>,
    ) -> Ran<R> {
        let r = self.one_run(world, at, f);
        self.hand_on(world);
        r
    }

    /// `f`, as a run of mod `m` about `entity`, its fuel the handler's share. A run
    /// that traps keeps nothing: its transactions undone, what it sent dropped, and
    /// the store made afresh; its error says where and why it faulted, when the
    /// module said so.
    fn one_run<R>(
        &mut self,
        world: &mut World,
        (m, entity): (usize, Entity),
        f: impl FnOnce(&mut Store<HostState>, Exports) -> Ran<R>,
    ) -> Ran<R> {
        let sent = self.store.data().outbox.len();
        let data = self.store.data_mut();
        data.lend(world);
        data.router.clear();
        data.fault = None;
        let r = self.start(m, entity).and_then(|e| f(&mut self.store, e));
        let data = self.store.data_mut();
        data.unlend();
        data.router.clear();
        let fault = data.fault.take();
        if r.is_err() {
            data.journal.undo_all(world);
            data.outbox.truncate(sent);
            self.restart();
        }
        self.store.data_mut().journal.clear();
        // What the module said is the fault, placed in its scripts; the trap under
        // it (`unreachable`, and the wasm frames) is how the module stopped.
        r.map_err(|e| fault.map_or(e, wasmtime::Error::msg))
    }

    /// The run of mod `m` about `entity` entered, with its fuel: the mod's first
    /// instance.
    fn start(&mut self, m: usize, entity: Entity) -> Ran<Exports> {
        let data = self.store.data_mut();
        (data.router.enter(m, entity.to_bits())).map_err(wasmtime::Error::msg)?;
        self.store.set_fuel(self.fuel)?;
        instance(&mut self.store, m, 0)
    }

    /// A fresh store after a trap, which leaves the old one's instances unusable:
    /// the same mods, router and outbox, no instance made yet.
    fn restart(&mut self) {
        let engine = self.store.engine().clone();
        let old = std::mem::replace(&mut self.store, Store::new(&engine, HostState::default()));
        self.store = Store::new(&engine, old.into_data().fresh());
    }

    /// What the runs sent handed on, in the order sent, each delivery a run of its
    /// own whose sends join the queue: an event to each handler of it whose mod has
    /// a script on the entity it is about ([`Runtime::hear`]); an answer to
    /// each mod's paused calls on each entity that listen for its key. Each entity
    /// whose scripts went is announced first (its gone notice). After [`MOST_HANDED`],
    /// the rest is dropped.
    fn hand_on(&mut self, world: &mut World) {
        let mut handed = 0;
        loop {
            let gone = world
                .get_resource_mut::<Gone>()
                .map(|mut g| std::mem::take(&mut g.0))
                .unwrap_or_default();
            for e in gone {
                let key = patina_ir::carrier_gone_key(e.to_bits() as i64) as u64;
                (self.store.data_mut().outbox).push_back(Sent::Answer {
                    key,
                    payload: Vec::new(),
                });
            }
            let Some(sent) = self.store.data_mut().outbox.pop_front() else {
                return;
            };
            if handed == MOST_HANDED {
                self.store.data_mut().outbox.clear();
                warn!(
                    "the events a run raised led to {MOST_HANDED} more, and the rest are dropped: \
                     do two handlers raise each other's events without end?"
                );
                return;
            }
            handed += 1;
            match sent {
                Sent::Raised {
                    from,
                    event,
                    handle,
                    payload,
                } => self.hear(world, from, event, handle, payload),
                Sent::Answer { key, payload } => self.deliver(world, key, payload),
            }
        }
    }

    /// The `event` mod `from` raised about the entity `handle`, heard by each handler
    /// of it whose mod has a script there, `from`'s own first, each a run of its own.
    /// One that fails undoes its own run alone: what raised the event is kept, and the
    /// other handlers still run.
    fn hear(&mut self, world: &mut World, from: usize, event: u64, handle: u64, payload: Vec<u8>) {
        let Some(e) = entity(handle) else {
            return;
        };
        for h in self.store.data().router.hearers(from, event) {
            let name = self.set.mods()[h.module].name();
            if !(world.get::<Scripts>(e)).is_some_and(|s| s.runs_mod(name)) {
                continue;
            }
            let payload = payload.clone();
            let ran = self.one_run(world, (h.module, e), |st, x| {
                x.hear.call(st, (h.handler, handle, payload))
            });
            if let Err(err) = ran {
                warn!("the handler `{}` on {e} failed: {err:#}", h.by);
            }
        }
    }

    /// An answer on `key`, delivered to each mod's paused calls on each entity that
    /// listen for it.
    fn deliver(&mut self, world: &mut World, key: u64, payload: Vec<u8>) {
        let listening = carriers(world, |s| s.listeners(key).next().is_some());
        for e in listening {
            let mods: Vec<usize> = (world.get::<Scripts>(e))
                .map(|s| s.listeners(key).filter_map(|m| self.index(m)).collect())
                .unwrap_or_default();
            for m in mods {
                let (payload, bits) = (payload.clone(), e.to_bits());
                let ran = self.one_run(world, (m, e), |st, x| {
                    x.deliver.call(st, (bits, key, payload))
                });
                if let Err(err) = ran {
                    let name = self.set.mods()[m].name();
                    warn!("an answer for `{name}`'s paused calls on {e} failed: {err:#}");
                }
            }
        }
    }
}

/// What the store knows of each of `set`'s mods: its name, each script with the
/// value a thing of it carries when it offers a trait and whether it is `pub`, the
/// mods it uses, and its component's site table.
fn infos(set: &ModSet) -> Arc<Vec<ModInfo>> {
    let mods = set.mods();
    let infos = mods.iter().map(|m| ModInfo {
        name: m.name().to_string(),
        scripts: (m.scripts().iter())
            .map(|s| ModScript {
                name: s.name.clone(),
                offer: offer_id(m.name(), &s.name),
                public: s.public,
            })
            .collect(),
        uses: (mods.iter().enumerate())
            .filter(|(_, d)| m.manifest().deps.iter().any(|dep| dep.name == d.name()))
            .map(|(i, _)| i)
            .collect(),
        sites: m.component().map(SiteTable::of).unwrap_or_default(),
    });
    Arc::new(infos.collect())
}

/// The value a thing of script `unit` of mod `module` carries, which the router
/// lists its offers by: the FNV-1a hash of its key, `<mod>:<unit in snake case>`
/// (`patina_link::generic::calls::offer_id`).
fn offer_id(module: &str, unit: &str) -> u64 {
    let key = format!("{module}:{}", patina_sema::items::snake(unit));
    patina_host::fnv1a(key.as_bytes(), patina_host::FNV_OFFSET)
}

/// Mod `m`'s component, compiled and linked, ready to instantiate; none for a mod
/// that only offers an interface.
fn pre(
    linker: &Linker<HostState>,
    m: &BuiltMod,
) -> wasmtime::Result<Option<InstancePre<HostState>>> {
    let Some(bytes) = m.component() else {
        return Ok(None);
    };
    let component = WasmComponent::new(linker.engine(), bytes)?;
    linker.instantiate_pre(&component).map(Some)
}
