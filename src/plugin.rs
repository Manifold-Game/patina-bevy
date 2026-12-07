//! The plugin: a game's compiled scripts loaded through wasmtime, and run on the
//! entities that carry them each frame. After the frame's handlers, each entity's
//! paused calls (`wait`, `start`) that are due by Bevy's `Time` are resumed.

use bevy::app::{App, Plugin, Update};
use bevy::ecs::schedule::{IntoScheduleConfigs, SystemSet};
use bevy::log::warn;
use bevy::prelude::{Component, Entity, Mut, Resource, World};
use bevy::time::Time;
use wasmtime::component::{Component as WasmComponent, InstancePre, Linker, TypedFunc};
use wasmtime::{Config, Engine, Store};

use crate::Compiled;
use crate::host::{self, HostState};

/// A script component on an entity: the entity runs the script `name` declares
/// (`script Spinner { … }`) while it carries this.
///
/// Each entity has its own copy of the script's vars and paused calls, kept here
/// between frames. Insert it to start the script (its `on spawn` runs, then `on
/// update` each frame), and remove it, or despawn the entity, to stop it and its
/// paused calls. An entity carries one script.
#[derive(Component, Clone, Debug)]
pub struct Script {
    name: String,
    /// The script's vars and paused calls between runs, as the module wrote them;
    /// empty until its first run.
    pub(crate) state: Vec<u8>,
    /// When the script's paused calls are next due, in milliseconds of `Time`'s
    /// elapsed time, as the module last said (`tasks.wake`): -1 when none waits, 0
    /// at the next frame.
    pub(crate) wake: i64,
    spawned: bool,
}

impl Script {
    /// The script component named `name`, its vars at their starting values.
    pub fn new(name: impl Into<String>) -> Script {
        Script {
            name: name.into(),
            state: Vec::new(),
            wake: -1,
            spawned: false,
        }
    }

    /// The script's name.
    pub fn name(&self) -> &str {
        &self.name
    }
}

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
        })
    }

    /// Run each script's handlers once, for this frame, then the paused calls due
    /// by now.
    fn frame(&mut self, world: &mut World) {
        self.handlers(world);
        let now = world
            .get_resource::<Time>()
            .map_or(0, |t| t.elapsed().as_millis() as i64);
        let mut query = world.query::<(Entity, &Script)>();
        let due: Vec<Entity> = query
            .iter(world)
            .filter(|(_, s)| (0..=now).contains(&s.wake))
            .map(|(e, _)| e)
            .collect();
        for entity in due {
            // Despawned by a call resumed before it.
            if world.get::<Script>(entity).is_some() {
                self.resume(world, entity, now);
            }
        }
    }

    /// Run each script's handlers once.
    fn handlers(&mut self, world: &mut World) {
        let mut query = world.query::<(Entity, &Script)>();
        let carried: Vec<(Entity, String, bool)> = query
            .iter(world)
            .map(|(e, s)| (e, s.name.clone(), s.spawned))
            .collect();
        for (entity, name, spawned) in carried {
            let info = self.compiled.script(&name).cloned();
            if !spawned {
                match world.get_mut::<Script>(entity) {
                    Some(mut s) => s.spawned = true,
                    None => continue,
                }
                match &info {
                    None => warn!("no script component is named `{name}` (on {entity})"),
                    Some(i) => {
                        if let Some(entry) = i.on_spawn.clone() {
                            self.call(world, &entry, entity);
                        }
                    }
                }
            }
            let Some(entry) = info.and_then(|i| i.on_update) else {
                continue;
            };
            // Despawned, or its script removed, by a script that ran before it.
            if world.get::<Script>(entity).is_some_and(|s| s.name == name) {
                self.call(world, &entry, entity);
            }
        }
    }

    /// Run `entry` for `entity`. A handler that fails (a trap, or its fuel spent)
    /// leaves no trace: its vars stay as they were, and the next run starts on a
    /// fresh instance, since a trap leaves the old one unusable.
    fn call(&mut self, world: &mut World, entry: &str, entity: Entity) {
        let fuel = self.fuel;
        let run = self.exports.run;
        let done = HostState::lend(&mut self.store, world, |store| {
            store.set_fuel(fuel)?;
            run.call(store, (entry.to_string(), entity.to_bits()))
        });
        if let Err(e) = done {
            warn!("the script `{entry}` on {entity} failed: {e:#}");
            self.restart();
        }
    }

    /// Resume `entity`'s paused calls due at `now`. One that fails leaves the
    /// entity's state as it was, as a failed handler does, and its paused calls
    /// are not resumed again: they wait until the script is inserted afresh.
    fn resume(&mut self, world: &mut World, entity: Entity, now: i64) {
        let fuel = self.fuel;
        let resume = self.exports.resume;
        let done = HostState::lend(&mut self.store, world, |store| {
            store.set_fuel(fuel)?;
            resume.call(store, (entity.to_bits(), now))
        });
        if let Err(e) = done {
            warn!("a paused call on {entity} failed: {e:#}");
            if let Some(mut s) = world.get_mut::<Script>(entity) {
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
