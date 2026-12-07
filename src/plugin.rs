//! The plugin: a game's compiled scripts loaded through wasmtime, and run on the
//! entities that carry them each frame. After the frame's handlers, each entity's
//! paused calls (`wait`, `start`) that are due by Bevy's `Time` are resumed.
//!
//! The order within a frame: entities in the order they were first seen carrying
//! [`Scripts`] (those first seen in one frame in `Entity` order); on each, first the
//! `on spawn` of every script attached since the last frame, then every script's
//! `on update`, each in the order the scripts were attached; then, entity by entity
//! again, the paused calls due.

use bevy::app::{App, Plugin, Update};
use bevy::ecs::schedule::{IntoScheduleConfigs, SystemSet};
use bevy::log::warn;
use bevy::prelude::{Entity, Mut, Resource, World};
use bevy::time::Time;
use wasmtime::component::{Component as WasmComponent, InstancePre, Linker, TypedFunc};
use wasmtime::{Config, Engine, Store};

use crate::host::{self, Before, HostState};
use crate::{Compiled, Scripts};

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
            .add_systems(Update, run_scripts.in_set(PatinaSet));
    }
}

/// The component's exports: `run(entry: string, handle: u64) -> s64`, the handle
/// an entity's bits, and `resume(handle: u64, now: s64)`, `now` in milliseconds.
#[derive(Clone, Copy)]
struct Exports {
    run: TypedFunc<(String, u64), (i64,)>,
    resume: TypedFunc<(u64, i64), ()>,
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

    /// Run each script's handlers once, for this frame, then the paused calls due
    /// by now.
    fn frame(&mut self, world: &mut World) {
        for entity in carriers(world, |s| s.seen == 0) {
            if let Some(mut s) = world.get_mut::<Scripts>(entity) {
                s.seen = self.next_seen;
                self.next_seen += 1;
            }
        }
        for entity in carriers(world, |_| true) {
            self.handlers(world, entity);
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
    };
    Ok((store, exports))
}

/// The system: every script, once.
fn run_scripts(world: &mut World) {
    world.resource_scope(|world, mut runtime: Mut<Runtime>| runtime.frame(world));
}
