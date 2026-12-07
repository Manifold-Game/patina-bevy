//! The plugin: a game's compiled scripts loaded through wasmtime, and run on the
//! entities that carry them each frame. After the frame's handlers, each entity's
//! paused calls (`wait`, `start`) that are due by Bevy's `Time` are resumed.
//!
//! The order within a frame: entities in the order they were first seen carrying
//! [`Scripts`] (those first seen in one frame in `Entity` order); on each, first the
//! `on spawn` of every script attached since the last frame, then every script's
//! `on update`, each in the order the scripts were attached; then the events fired
//! through [`PatinaControl`], in the order they were fired; then, entity by entity
//! again, the paused calls due. A swap of the scripts' code asked for comes before
//! all of it.

use bevy::app::{App, Plugin, Update};
use bevy::ecs::schedule::{IntoScheduleConfigs, SystemSet};
use bevy::log::warn;
use bevy::prelude::{Entity, Mut, Resource, World};
use bevy::time::Time;
use wasmtime::component::{Component as WasmComponent, InstancePre, Linker, TypedFunc};
use wasmtime::{Config, Engine, Store};

use crate::host::{self, Before, HostState};
use crate::{Carried, Compiled, Payload, Scripts};

/// The system set the scripts run in, on `Update`: order your own systems
/// `.before(PatinaSet)` or `.after(PatinaSet)`.
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct PatinaSet;

/// Runs Patina scripts as components.
///
/// ```ignore
/// let scripts = patina_bevy::compile(&[("spinner.pta", include_str!("spinner.pta"))])?;
/// App::new()
///     .add_plugins((DefaultPlugins, PatinaPlugin::new(scripts)))
///     .run();
/// ```
pub struct PatinaPlugin {
    compiled: Compiled,
    fuel: u64,
}

impl PatinaPlugin {
    /// The work one handler may do before it is stopped, in wasmtime fuel (about
    /// one unit per instruction): enough for any script that ends, small enough
    /// that one that never does stops within a frame.
    pub const DEFAULT_FUEL: u64 = 10_000_000;

    /// The plugin, running `compiled`.
    pub fn new(compiled: Compiled) -> PatinaPlugin {
        PatinaPlugin {
            compiled,
            fuel: Self::DEFAULT_FUEL,
        }
    }

    /// The work one handler may do before it is stopped ([`Self::DEFAULT_FUEL`]).
    pub fn with_fuel(mut self, fuel: u64) -> PatinaPlugin {
        self.fuel = fuel;
        self
    }
}

impl Plugin for PatinaPlugin {
    fn build(&self, app: &mut App) {
        let runtime = Runtime::new(self.compiled.clone(), self.fuel)
            .unwrap_or_else(|e| panic!("the Patina scripts don't load: {e:#}"));
        app.insert_resource(runtime)
            .init_resource::<PatinaControl>()
            .add_systems(Update, run_scripts.in_set(PatinaSet));
    }
}

/// What a game asks of its scripts between frames: Bevy's events fired at an
/// entity's scripts, and new code swapped in for the running scripts. The plugin
/// inserts it; each `Update` takes what it holds.
///
/// ```ignore
/// fn hit(mut control: ResMut<PatinaControl>, target: Single<Entity, With<Scripts>>) {
///     control.fire(*target, "signal", Payload::new().string("hit").float(2.5));
/// }
/// ```
#[derive(Resource, Default)]
pub struct PatinaControl {
    fired: Vec<(Entity, String, Vec<u8>)>,
    swap: Option<Compiled>,
    notes: Vec<Carried>,
}

impl PatinaControl {
    /// Fire Bevy's event `event` (`signal`, as host.json's `surface.events` declares
    /// it) at `entity`'s scripts, with its values in order: at the next `Update`,
    /// after the frame's handlers, their handlers of it run (`on signal(name, value)`)
    /// and their paused calls that wait for it (`wait signal`) wake, to go on with
    /// the frame's paused calls.
    pub fn fire(&mut self, entity: Entity, event: impl Into<String>, values: Payload) {
        self.fired.push((entity, event.into(), values.into_bytes()));
    }

    /// Swap the running scripts' code for `compiled`'s at the start of the next
    /// `Update`, as when a script is saved while the game runs. Each script on each
    /// entity keeps its vars by name, and its paused calls go on in the new code
    /// where it has their waits (the README's "Swapping a running game's scripts");
    /// a script whose `on spawn` ran doesn't run it again. Code that doesn't load
    /// is warned of, and the old code runs on.
    pub fn swap(&mut self, compiled: Compiled) {
        self.swap = Some(compiled);
    }

    /// What the swaps since the last call did, for the game to show
    /// ([`Carried::message`]): each var widened, renamed, started again, added or
    /// dropped, and each function whose paused calls were dropped.
    pub fn take_notes(&mut self) -> Vec<Carried> {
        std::mem::take(&mut self.notes)
    }
}

/// The component's exports: `run(entry: string, handle: u64) -> s64`, the handle
/// an entity's bits, `resume(handle: u64, now: s64)`, `now` in milliseconds, and
/// `fire(event: string, handle: u64, payload: list<u8>)`.
#[derive(Clone, Copy)]
struct Exports {
    run: TypedFunc<(String, u64), (i64,)>,
    resume: TypedFunc<(u64, i64), ()>,
    fire: TypedFunc<(String, u64, Vec<u8>), ()>,
}

/// The scripts' component, instantiated, and what a run needs.
#[derive(Resource)]
struct Runtime {
    compiled: Compiled,
    fuel: u64,
    pre: InstancePre<HostState>,
    store: Store<HostState>,
    exports: Exports,
    /// The number the next entity first seen carrying [`Scripts`] is given: the
    /// order entities run in.
    next_seen: u64,
}

impl Runtime {
    fn new(compiled: Compiled, fuel: u64) -> wasmtime::Result<Runtime> {
        let mut config = Config::new();
        config.consume_fuel(true);
        let engine = Engine::new(&config)?;
        let component = WasmComponent::new(&engine, compiled.component())?;
        let mut linker = Linker::new(&engine);
        host::add_to_linker(&mut linker)?;
        let pre = linker.instantiate_pre(&component)?;
        let (store, exports) = instantiate(&pre, fuel)?;
        Ok(Runtime {
            compiled,
            fuel,
            pre,
            store,
            exports,
            next_seen: 1,
        })
    }

    /// The scripts' code swapped for `compiled`'s: a fresh instance of its
    /// component, which reads every entity's script states as they are kept. What
    /// it makes of them, or why it doesn't load (the old code runs on).
    fn swap(&mut self, compiled: Compiled) -> wasmtime::Result<Vec<Carried>> {
        let engine = self.pre.engine().clone();
        let component = WasmComponent::new(&engine, compiled.component())?;
        let mut linker = Linker::new(&engine);
        host::add_to_linker(&mut linker)?;
        let pre = linker.instantiate_pre(&component)?;
        let (store, exports) = instantiate(&pre, self.fuel)?;
        let notes = compiled.carried_from(&self.compiled);
        (self.compiled, self.pre, self.store, self.exports) = (compiled, pre, store, exports);
        Ok(notes)
    }

    /// Run each script's handlers once, for this frame, then the events `fired`,
    /// then the paused calls due by now.
    fn frame(&mut self, world: &mut World, fired: Vec<(Entity, String, Vec<u8>)>) {
        for entity in carriers(world, |s| s.seen == 0) {
            if let Some(mut s) = world.get_mut::<Scripts>(entity) {
                s.seen = self.next_seen;
                self.next_seen += 1;
            }
        }
        for entity in carriers(world, |_| true) {
            self.handlers(world, entity);
        }
        for (entity, event, payload) in fired {
            if world.get::<Scripts>(entity).is_some() {
                self.fire(world, entity, event, payload);
            }
        }
        let now = world
            .get_resource::<Time>()
            .map_or(0, |t| t.elapsed().as_millis() as i64);
        for entity in carriers(world, |s| (0..=now).contains(&s.wake)) {
            // Despawned by a call resumed before it.
            if world.get::<Scripts>(entity).is_some() {
                self.resume(world, entity, now);
            }
        }
    }

    /// Run `entity`'s handlers once: the `on spawn` of each script attached since
    /// the last frame, then each script's `on update`, in the order they were
    /// attached. A script removed, or the entity despawned, by a handler that ran
    /// before is skipped.
    fn handlers(&mut self, world: &mut World, entity: Entity) {
        let Some(scripts) = world.get::<Scripts>(entity) else {
            return;
        };
        let names: Vec<String> = scripts.names().map(str::to_string).collect();
        let new: Vec<String> = names
            .iter()
            .filter(|n| scripts.get(n).is_some_and(|s| !s.spawned))
            .cloned()
            .collect();
        for name in &new {
            let Some(mut scripts) = world.get_mut::<Scripts>(entity) else {
                return;
            };
            match scripts.get_mut(name) {
                Some(s) => s.spawned = true,
                None => continue,
            }
            match self.compiled.script(name).map(|i| i.on_spawn.clone()) {
                None => warn!("no script component is named `{name}` (on {entity})"),
                Some(None) => {}
                Some(Some(entry)) => self.call(world, &entry, entity),
            }
        }
        for name in &names {
            let Some(entry) = self.compiled.script(name).and_then(|i| i.on_update.clone()) else {
                continue;
            };
            let still = world
                .get::<Scripts>(entity)
                .is_some_and(|s| s.contains(name));
            if still {
                self.call(world, &entry, entity);
            }
        }
    }

    /// Run `entry` for `entity`. A handler that fails (a trap, or its fuel spent)
    /// leaves no trace in any script's state: the states it saved, its own entity's
    /// or another's it called, are put back, and the next run starts on a fresh
    /// instance, since a trap leaves the old one unusable.
    fn call(&mut self, world: &mut World, entry: &str, entity: Entity) {
        let fuel = self.fuel;
        let run = self.exports.run;
        let (done, saved_over) = HostState::lend(&mut self.store, world, |store| {
            store.set_fuel(fuel)?;
            run.call(store, (entry.to_string(), entity.to_bits()))
        });
        if let Err(e) = done {
            warn!("the script `{entry}` on {entity} failed: {e:#}");
            put_back(world, saved_over);
            self.restart();
        }
    }

    /// Fire `event` at `entity`'s scripts. One that fails leaves every script's
    /// state as it was, as a failed handler does.
    fn fire(&mut self, world: &mut World, entity: Entity, event: String, payload: Vec<u8>) {
        let fuel = self.fuel;
        let fire = self.exports.fire;
        let what = event.clone();
        let (done, saved_over) = HostState::lend(&mut self.store, world, |store| {
            store.set_fuel(fuel)?;
            fire.call(store, (event, entity.to_bits(), payload))
        });
        if let Err(e) = done {
            warn!("the event `{what}` on {entity} failed: {e:#}");
            put_back(world, saved_over);
            self.restart();
        }
    }

    /// Resume `entity`'s paused calls due at `now`. One that fails leaves every
    /// script's state as it was, as a failed handler does, and the entity's paused
    /// calls are not resumed again: they wait until a script is attached afresh.
    fn resume(&mut self, world: &mut World, entity: Entity, now: i64) {
        let fuel = self.fuel;
        let resume = self.exports.resume;
        let (done, saved_over) = HostState::lend(&mut self.store, world, |store| {
            store.set_fuel(fuel)?;
            resume.call(store, (entity.to_bits(), now))
        });
        if let Err(e) = done {
            warn!("a paused call on {entity} failed: {e:#}");
            put_back(world, saved_over);
            if let Some(mut s) = world.get_mut::<Scripts>(entity) {
                s.wake = -1;
            }
            self.restart();
        }
    }

    /// A fresh instance after a trap, which leaves the old one unusable.
    fn restart(&mut self) {
        match instantiate(&self.pre, self.fuel) {
            Ok((store, exports)) => (self.store, self.exports) = (store, exports),
            Err(e) => warn!("the Patina scripts don't load again: {e:#}"),
        }
    }
}

/// The entities that carry [`Scripts`] for which `keep` holds, in the order they
/// were first seen carrying it, then in `Entity` order.
fn carriers(world: &mut World, keep: impl Fn(&Scripts) -> bool) -> Vec<Entity> {
    let mut query = world.query::<(Entity, &Scripts)>();
    let mut found: Vec<(u64, Entity)> = query
        .iter(world)
        .filter(|(_, s)| keep(s))
        .map(|(e, s)| (s.seen, e))
        .collect();
    found.sort();
    found.into_iter().map(|(_, e)| e).collect()
}

/// The script states a failed run saved over, put back, newest first.
fn put_back(world: &mut World, saved_over: Vec<Before>) {
    for before in saved_over.into_iter().rev() {
        before.restore(world);
    }
}

/// A fresh instance of the scripts' component, and its exports. Starting it spends
/// fuel too, from a handler's share.
fn instantiate(
    pre: &InstancePre<HostState>,
    fuel: u64,
) -> wasmtime::Result<(Store<HostState>, Exports)> {
    let mut store = Store::new(pre.engine(), HostState::default());
    store.set_fuel(fuel)?;
    let instance = pre.instantiate(&mut store)?;
    let exports = Exports {
        run: instance.get_typed_func(&mut store, "run")?,
        resume: instance.get_typed_func(&mut store, "resume")?,
        fire: instance.get_typed_func(&mut store, "fire")?,
    };
    Ok((store, exports))
}

/// The system: what [`PatinaControl`] holds taken, then every script, once.
fn run_scripts(world: &mut World) {
    let (swap, fired) = match world.get_resource_mut::<PatinaControl>() {
        Some(mut c) => (c.swap.take(), std::mem::take(&mut c.fired)),
        None => (None, Vec::new()),
    };
    world.resource_scope(|world, mut runtime: Mut<Runtime>| {
        if let Some(compiled) = swap {
            match runtime.swap(compiled) {
                Ok(notes) => {
                    if let Some(mut c) = world.get_resource_mut::<PatinaControl>() {
                        c.notes.extend(notes);
                    }
                }
                Err(e) => warn!("the new scripts don't load, the old run on: {e:#}"),
            }
        }
        runtime.frame(world, fired);
    });
}
