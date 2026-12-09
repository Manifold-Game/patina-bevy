//! What the store's host calls read and write while a run is in progress: the world
//! the run holds, the router of calls between mods, each mod's instances, the
//! journal of what open transactions changed, and what the runs sent past their
//! mod or entity.

use std::collections::VecDeque;
use std::ptr::NonNull;
use std::sync::Arc;

use bevy::prelude::{Entity, World};
use patina_link::generic::calls::Router;
use patina_link::generic::sites::SiteTable;
use wasmtime::AsContextMut;
use wasmtime::component::{Instance, InstancePre, TypedFunc};

use crate::Scripts;
use crate::runtime::dice::Dice;

/// How many calls may be in progress one inside another: a chain of calls between
/// mods and onto other entities' scripts. Each depth runs on an instance of its own,
/// since a component instance is never entered again while it runs.
pub(crate) const MAX_DEPTH: usize = 16;

/// A call's answer: its result's patina-wire bytes, or what it failed with.
pub(crate) type Answer = Result<Vec<u8>, Vec<u8>>;

/// One instance's exports (`wit/bevy.wit`'s world `script`).
#[derive(Clone, Copy)]
pub(crate) struct Exports {
    /// `run(entry, handle) -> s64`: a handler or a function, by its qualified name.
    pub(crate) run: TypedFunc<(String, u64), (i64,)>,
    /// `resume(handle, now)`: the mod's paused calls on the entity due at `now`.
    pub(crate) resume: TypedFunc<(u64, i64), ()>,
    /// `fire(event, handle, payload)`: one of Bevy's events.
    pub(crate) fire: TypedFunc<(String, u64, Vec<u8>), ()>,
    /// `serve(unit, function, handle, args)`: a call routed to the mod.
    pub(crate) serve: TypedFunc<(u64, u64, u64, Vec<u8>), (Answer,)>,
    /// `hear(event, handle, payload)`: another mod's event.
    pub(crate) hear: TypedFunc<(u64, u64, Vec<u8>), ()>,
    /// `deliver(handle, key, payload)`: an answer a paused call listens for.
    pub(crate) deliver: TypedFunc<(u64, u64, Vec<u8>), ()>,
}

impl Exports {
    fn of(store: impl AsContextMut, instance: &Instance) -> wasmtime::Result<Exports> {
        let mut store = store;
        let mut st = store.as_context_mut();
        Ok(Exports {
            run: instance.get_typed_func(&mut st, "run")?,
            resume: instance.get_typed_func(&mut st, "resume")?,
            fire: instance.get_typed_func(&mut st, "fire")?,
            serve: instance.get_typed_func(&mut st, "serve")?,
            hear: instance.get_typed_func(&mut st, "hear")?,
            deliver: instance.get_typed_func(&mut st, "deliver")?,
        })
    }
}

/// What the plugin knows of a loaded mod while its code runs.
#[derive(Clone, Debug)]
pub(crate) struct ModInfo {
    /// Its id.
    pub(crate) name: String,
    /// Each script it has.
    pub(crate) scripts: Vec<ModScript>,
    /// The loaded mods it uses, by index, in the order they load: whose `pub`
    /// scripts its code names as its own.
    pub(crate) uses: Vec<usize>,
    /// Its component's site table: where in its scripts a fault it says is.
    pub(crate) sites: SiteTable,
}

/// One script of a loaded mod, as the host calls find it.
#[derive(Clone, Debug)]
pub(crate) struct ModScript {
    /// Its name in its mod (`Door`).
    pub(crate) name: String,
    /// The value a thing of it carries when it offers a trait
    /// (`patina_link::generic::calls::offer_id`): what `things` finds it by.
    pub(crate) offer: u64,
    /// It is a `pub script`, which the mods that use its mod may name.
    pub(crate) public: bool,
}

impl ModInfo {
    /// Whether the mod has a script named `name`.
    pub(crate) fn has(&self, name: &str) -> bool {
        self.scripts.iter().any(|s| s.name == name)
    }

    /// Whether the mod has a `pub script` named `name`.
    fn offers(&self, name: &str) -> bool {
        self.scripts.iter().any(|s| s.public && s.name == name)
    }
}

/// One thing a run sent past its own mod or entity, handed on once the outermost
/// run ended, each a run of its own.
#[derive(Clone, Debug)]
pub(crate) enum Sent {
    /// An event other mods may hear (`mods.raise`): the raising mod, the event's id,
    /// the entity it is about, its values.
    Raised {
        from: usize,
        event: u64,
        handle: u64,
        payload: Vec<u8>,
    },
    /// An answer a paused call listens for (`tasks.send`), or an entity's gone
    /// notice.
    Answer { key: u64, payload: Vec<u8> },
}

/// What a transaction undone puts back, newest last.
enum Undo {
    /// A script's state, as it was before a save.
    State {
        entity: Entity,
        module: String,
        unit: String,
        was: Vec<u8>,
    },
    /// When a mod's paused calls on an entity were due.
    Wake {
        entity: Entity,
        module: String,
        was: i64,
    },
    /// What a mod's paused calls on an entity listened for.
    Listen {
        entity: Entity,
        module: String,
        was: Vec<u64>,
    },
}

/// What the open transactions changed, so one undone puts it back (`guest.
/// transactions`): every run begins one, and so does each call within it that can
/// fail, and a call into another mod is one inside its caller's.
#[derive(Default)]
pub(crate) struct Journal {
    undo: Vec<Undo>,
    /// Each open transaction: how long the journal and the outbox were at its begin.
    marks: Vec<(usize, usize)>,
}

impl Journal {
    /// A transaction begins, the outbox `sent` long.
    pub(crate) fn begin(&mut self, sent: usize) {
        self.marks.push((self.undo.len(), sent));
    }

    /// The transaction begun last ends: when undone, what it changed is put back in
    /// `world` and what it sent dropped from `outbox`.
    pub(crate) fn end(&mut self, keep: bool, world: &mut World, outbox: &mut VecDeque<Sent>) {
        let Some((at, sent)) = self.marks.pop() else {
            return;
        };
        if !keep {
            self.put_back(at, world);
            outbox.truncate(sent);
        }
    }

    /// Everything since the run began put back: the run faulted.
    pub(crate) fn undo_all(&mut self, world: &mut World) {
        self.put_back(0, world);
        self.marks.clear();
    }

    /// The run ended: nothing of it can be undone now.
    pub(crate) fn clear(&mut self) {
        self.undo.clear();
        self.marks.clear();
    }

    fn put_back(&mut self, at: usize, world: &mut World) {
        for undo in self.undo.drain(at..).rev() {
            let entity = match &undo {
                Undo::State { entity, .. }
                | Undo::Wake { entity, .. }
                | Undo::Listen { entity, .. } => *entity,
            };
            let Some(mut scripts) = world.get_mut::<Scripts>(entity) else {
                continue;
            };
            match undo {
                Undo::State {
                    module, unit, was, ..
                } => {
                    if let Some(s) = scripts.get_mut(&module, &unit) {
                        s.state = was;
                    }
                }
                Undo::Wake { module, was, .. } => {
                    scripts.set_wake(&module, was);
                }
                Undo::Listen { module, was, .. } => {
                    scripts.set_listening(&module, was);
                }
            }
        }
    }

    /// A save over a script's state, which was `was`.
    pub(crate) fn saved(&mut self, entity: Entity, module: &str, unit: &str, was: Vec<u8>) {
        self.undo.push(Undo::State {
            entity,
            module: module.to_string(),
            unit: unit.to_string(),
            was,
        });
    }

    /// A change of when a mod's paused calls are due, which was `was`.
    pub(crate) fn woke(&mut self, entity: Entity, module: &str, was: i64) {
        self.undo.push(Undo::Wake {
            entity,
            module: module.to_string(),
            was,
        });
    }

    /// A change of what a mod's paused calls listen for, which was `was`.
    pub(crate) fn listened(&mut self, entity: Entity, module: &str, was: Vec<u64>) {
        self.undo.push(Undo::Listen {
            entity,
            module: module.to_string(),
            was,
        });
    }
}

/// The world, for the length of one run: set by the runtime from the `&mut World`
/// of the exclusive system that runs scripts, and cleared before that system goes
/// on.
#[derive(Default)]
struct WorldAccess(Option<NonNull<World>>);

// SAFETY: the pointer is set only while one call into a component runs, on the
// thread of the system that holds the world exclusively, and is cleared before the
// system touches the world again; no other thread ever reads it.
unsafe impl Send for WorldAccess {}
// SAFETY: as for `Send`: it is never read from two threads.
unsafe impl Sync for WorldAccess {}

/// What the store's host calls reach.
#[derive(Default)]
pub(crate) struct HostState {
    world: WorldAccess,
    /// Each loaded mod, in the order they load (the router's indices).
    pub(crate) mods: Arc<Vec<ModInfo>>,
    pub(crate) router: Router,
    pub(crate) journal: Journal,
    /// What the runs sent past their mod or entity, until the outermost run ends.
    pub(crate) outbox: VecDeque<Sent>,
    /// Each mod's instances, one for each depth of calls in progress, made when
    /// first needed.
    pools: Vec<Vec<Exports>>,
    /// Each mod's component, ready to instantiate; none for a mod that only offers
    /// an interface.
    pres: Vec<Option<InstancePre<HostState>>>,
    /// The seeded draws `random(…)` takes its numbers from.
    pub(crate) dice: Dice,
    /// What the innermost run that faulted said, placed in its scripts
    /// (`scripts/bank.pta:9: why`): taken when its trap ends the outermost run.
    pub(crate) fault: Option<String>,
}

impl HostState {
    /// The state of a fresh store over `mods`, routed by `router`, each mod's
    /// component in `pres`.
    pub(crate) fn new(
        mods: Arc<Vec<ModInfo>>,
        router: Router,
        pres: Vec<Option<InstancePre<HostState>>>,
    ) -> HostState {
        HostState {
            pools: vec![Vec::new(); pres.len()],
            mods,
            router,
            pres,
            ..HostState::default()
        }
    }

    /// This state for a fresh store: no instance made yet (a trap leaves a store's
    /// instances unenterable), the rest kept.
    pub(crate) fn fresh(self) -> HostState {
        HostState {
            pools: vec![Vec::new(); self.pres.len()],
            world: WorldAccess::default(),
            journal: Journal::default(),
            ..self
        }
    }

    /// Each mod's component, ready to instantiate.
    pub(crate) fn pres(&self) -> &[Option<InstancePre<HostState>>] {
        &self.pres
    }

    /// Lend the world to the host calls of a run, until [`HostState::unlend`].
    pub(crate) fn lend(&mut self, world: &mut World) {
        self.world.0 = Some(NonNull::from(world));
    }

    /// The run is over: the world is the system's again.
    pub(crate) fn unlend(&mut self) {
        self.world.0 = None;
    }

    /// The world a host call reads and writes.
    pub(crate) fn world(&mut self) -> &mut World {
        let mut world = self.world.0.expect("a host call outside a run");
        // SAFETY: set by `lend` from a `&mut World` that nothing else uses until
        // the run returns, and this borrow ends with the host call that made it.
        unsafe { world.as_mut() }
    }

    /// The mod whose run is innermost, by index, and the entity it is about: whose
    /// scripts' states, wakes and keys a module's host call means.
    pub(crate) fn calling(&self) -> Option<(usize, u64)> {
        self.router.innermost()
    }

    /// The mod whose run is innermost.
    pub(crate) fn calling_mod(&self) -> Option<&ModInfo> {
        self.calling().and_then(|(m, _)| self.mods.get(m))
    }

    /// The script `unit` names in the code of mod `m`, as its mod's index and its
    /// name there; none when no mod `m` reaches has it. The module names a script as
    /// the code does:
    ///
    /// - by its name alone (`Belt`): `m`'s own script of that name, else the `pub
    ///   script` of the mod `m` uses that has one (the checker refuses a name two of
    ///   them have; the first in load order answers);
    /// - by a mod `m` uses and its name (`belts.Belt`): that mod's `pub script`.
    pub(crate) fn owner_of<'u>(&self, m: usize, unit: &'u str) -> Option<(usize, &'u str)> {
        let own = self.mods.get(m)?;
        let offered = |d: usize, name: &str| self.mods.get(d).is_some_and(|d| d.offers(name));
        match unit.split_once('.') {
            Some((module, name)) if module == own.name => own.has(name).then_some((m, name)),
            Some((module, name)) => (own.uses.iter().copied())
                .find(|&d| self.mods[d].name == module && offered(d, name))
                .map(|d| (d, name)),
            None if own.has(unit) => Some((m, unit)),
            None => (own.uses.iter().copied())
                .find(|&d| offered(d, unit))
                .map(|d| (d, unit)),
        }
    }
}

/// Mod `m`'s instance for calls `depth` deep (0 for a run the plugin starts), made
/// in `store` when it is the first call that deep.
pub(crate) fn instance(
    mut store: impl AsContextMut<Data = HostState>,
    m: usize,
    depth: usize,
) -> wasmtime::Result<Exports> {
    if depth >= MAX_DEPTH {
        return Err(wasmtime::Error::msg(format!(
            "calls between scripts nest deeper than {MAX_DEPTH}"
        )));
    }
    loop {
        let data = store.as_context_mut();
        let data = data.data();
        if let Some(e) = data.pools.get(m).and_then(|p| p.get(depth)) {
            return Ok(*e);
        }
        let pre = (data.pres.get(m).cloned().flatten())
            .ok_or_else(|| wasmtime::Error::msg("the mod has no code to run"))?;
        let instance = pre.instantiate(&mut store)?;
        let exports = Exports::of(&mut store, &instance)?;
        store.as_context_mut().data_mut().pools[m].push(exports);
    }
}
