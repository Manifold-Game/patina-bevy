//! The plugin: a game's mods built, loaded through wasmtime, and run on the entities
//! that carry their scripts each frame. After the frame's handlers, each entity's
//! paused calls (`wait`, `start`) that are due by Bevy's `Time` are resumed.
//!
//! The mods come built ([`PatinaPlugin::new`]) or as assets, each a folder with its
//! `mod.toml` ([`PatinaPlugin::load`]): built once every one has loaded, and a mod
//! whose asset changes (an edited script, with Bevy's file watching on) swapped in
//! while the game runs.

use bevy::app::{App, Plugin, Update};
use bevy::asset::{AssetApp, AssetEvent, AssetId, AssetServer, Assets, Handle};
use bevy::ecs::message::MessageReader;
use bevy::ecs::schedule::{IntoScheduleConfigs, SystemSet};
use bevy::log::warn;
use bevy::prelude::{Entity, Mut, Res, Resource, World};

use crate::Payload;
use crate::build::{BuildError, ModSet, Note, build};
use crate::log::ScriptLog;
use crate::runtime::Runtime;
use crate::scripts::Gone;
use crate::source::{ModLoader, PatinaMod};

/// The system set the scripts run in, on `Update`: order your own systems
/// `.before(PatinaSet)` or `.after(PatinaSet)`.
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub struct PatinaSet;

/// Runs Patina mods' scripts as components.
///
/// ```ignore
/// let game = PatinaMod::new("game", "0.1.0")?.script("spinner.pta", include_str!("spinner.pta"));
/// let mods = patina_bevy::build(&[game])?;
/// App::new()
///     .add_plugins((DefaultPlugins, PatinaPlugin::new(mods)))
///     .run();
/// ```
pub struct PatinaPlugin {
    mods: Mods,
    settings: Settings,
}

/// How the plugin runs the scripts: each handler's work, and the seed of their
/// draws.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Settings {
    pub(crate) fuel: u64,
    pub(crate) seed: u64,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            fuel: PatinaPlugin::DEFAULT_FUEL,
            seed: PatinaPlugin::DEFAULT_SEED,
        }
    }
}

/// Where the plugin's mods come from.
enum Mods {
    /// Built already.
    Built(ModSet),
    /// Assets, by each mod's `mod.toml` path.
    Assets(Vec<String>),
}

impl PatinaPlugin {
    /// The work one handler may do before it is stopped, in wasmtime fuel (about
    /// one unit per instruction): enough for any script that ends, small enough
    /// that one that never does stops within a frame.
    pub const DEFAULT_FUEL: u64 = 10_000_000;

    /// The seed the scripts' draws (`random(in: 1..6)`) start from: the same each
    /// time the game runs, so a run can be played again. Seed it from the clock
    /// ([`Self::with_seed`]) for different numbers each time.
    pub const DEFAULT_SEED: u64 = 0;

    /// The plugin, running `mods`.
    pub fn new(mods: ModSet) -> PatinaPlugin {
        PatinaPlugin {
            mods: Mods::Built(mods),
            settings: Settings::default(),
        }
    }

    /// The plugin, running the mods whose folders' `mod.toml` files are at `paths`
    /// (`"mods/doors/mod.toml"`), loaded through the app's `AssetServer` (add Bevy's
    /// `AssetPlugin` first). The scripts start once every mod has loaded and the set
    /// builds; a mod whose asset changes is swapped in. A set that doesn't build is
    /// warned of ([`PatinaControl::take_refusals`]) and built again when an asset
    /// changes.
    pub fn load<P: Into<String>>(paths: impl IntoIterator<Item = P>) -> PatinaPlugin {
        PatinaPlugin {
            mods: Mods::Assets(paths.into_iter().map(Into::into).collect()),
            settings: Settings::default(),
        }
    }

    /// The work one handler may do before it is stopped ([`Self::DEFAULT_FUEL`]).
    pub fn with_fuel(mut self, fuel: u64) -> PatinaPlugin {
        self.settings.fuel = fuel;
        self
    }

    /// The seed the scripts' draws start from ([`Self::DEFAULT_SEED`]). The same
    /// seed, and the same runs in the same order, draw the same numbers.
    pub fn with_seed(mut self, seed: u64) -> PatinaPlugin {
        self.settings.seed = seed;
        self
    }
}

impl Plugin for PatinaPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PatinaControl>()
            .init_resource::<Gone>()
            .add_message::<ScriptLog>()
            .add_systems(Update, run_scripts.in_set(PatinaSet));
        match &self.mods {
            Mods::Built(set) => {
                let runtime = Runtime::new(set.clone(), self.settings)
                    .unwrap_or_else(|e| panic!("the Patina mods don't load: {e:#}"));
                app.insert_resource(runtime);
            }
            Mods::Assets(paths) => {
                let server = (app.world().get_resource::<AssetServer>().cloned())
                    .expect("PatinaPlugin::load needs Bevy's AssetPlugin, added before it");
                app.init_asset::<PatinaMod>()
                    .register_asset_loader(ModLoader {
                        server: server.clone(),
                    });
                let handles = (paths.iter()).map(|p| server.load(p.clone())).collect();
                app.insert_resource(ModAssets {
                    handles,
                    settings: self.settings,
                })
                .add_systems(Update, follow_assets.in_set(PatinaSet).before(run_scripts));
            }
        }
    }
}

/// What a game asks of its scripts between frames: Bevy's events fired at an
/// entity's scripts, and new code swapped in for a running mod. The plugin inserts
/// it; each `Update` takes what it holds.
///
/// ```ignore
/// fn hit(mut control: ResMut<PatinaControl>, target: Single<Entity, With<Scripts>>) {
///     control.fire(*target, "signal", Payload::new().string("hit").float(2.5));
/// }
/// ```
#[derive(Resource, Default)]
pub struct PatinaControl {
    fired: Vec<(Entity, String, Vec<u8>)>,
    changes: Vec<Change>,
    notes: Vec<Note>,
    refusals: Vec<BuildError>,
}

/// A change to the running mods a game asked for, made at the start of the next
/// `Update`, in the order asked.
enum Change {
    /// A mod's new code, or a mod added ([`PatinaControl::swap`]).
    Swap(PatinaMod),
    /// A mod taken away, by its name ([`PatinaControl::unload`]).
    Unload(String),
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

    /// Swap the running mod of `changed`'s name for `changed` at the start of the
    /// next `Update` (or add it, when none of its name runs), as when a script is
    /// saved while the game runs. The other mods keep running; those that depend on
    /// it are built again when its interface changed. Each script on each entity
    /// keeps its vars by name, and its paused calls go on in the new code where it
    /// has their waits (the README's "Swapping a running mod's code"); a script
    /// whose `on spawn` ran doesn't run it again. Code that doesn't build or load
    /// is refused ([`Self::take_refusals`]), and the old code runs on.
    pub fn swap(&mut self, changed: PatinaMod) {
        self.changes.push(Change::Swap(changed));
    }

    /// Take the running mod `name` away at the start of the next `Update`: its
    /// scripts stop on every entity and leave its `Scripts`, their vars and paused
    /// calls with them, and each mod that uses it optionally is built again without
    /// it, so that `if mod` sees it gone. Refused ([`Self::take_refusals`]) when no
    /// mod of that name runs, or a running mod needs it; then nothing changes.
    pub fn unload(&mut self, name: impl Into<String>) {
        self.changes.push(Change::Unload(name.into()));
    }

    /// What the swaps and unloads since the last call did, for the game to show
    /// ([`Note::message`]): each var widened, renamed, started again, added or
    /// dropped, and each function whose paused calls were dropped, of each mod whose
    /// code changed.
    pub fn take_notes(&mut self) -> Vec<Note> {
        std::mem::take(&mut self.notes)
    }

    /// The swaps and unloads refused since the last call, and sets of mods loaded
    /// as assets that didn't build together, each with every reason.
    pub fn take_refusals(&mut self) -> Vec<BuildError> {
        std::mem::take(&mut self.refusals)
    }
}

/// The mods loaded as assets, until they build, and then while they run.
#[derive(Resource)]
struct ModAssets {
    handles: Vec<Handle<PatinaMod>>,
    settings: Settings,
}

/// The mods' assets followed: once every one has loaded, the set built and run;
/// afterwards, a mod whose asset changed swapped in.
fn follow_assets(world: &mut World) {
    let changed = (world.run_system_cached(changed_mods)).unwrap_or_default();
    if changed.is_empty() {
        return;
    }
    world.resource_scope(|world, assets: Mut<ModAssets>| {
        let loaded: Option<Vec<PatinaMod>> = {
            let store = world.resource::<Assets<PatinaMod>>();
            (assets.handles.iter())
                .map(|h| store.get(h).cloned())
                .collect()
        };
        let Some(loaded) = loaded else {
            return;
        };
        if world.contains_resource::<Runtime>() {
            let mut control = world.resource_mut::<PatinaControl>();
            for (m, h) in loaded.into_iter().zip(&assets.handles) {
                if changed.contains(&h.id()) {
                    control.swap(m);
                }
            }
            return;
        }
        let started = build(&loaded).and_then(|set| {
            Runtime::new(set, assets.settings).map_err(|e| BuildError {
                errors: vec![format!("the mods don't load: {e:#}")],
            })
        });
        match started {
            Ok(runtime) => world.insert_resource(runtime),
            Err(e) => {
                warn!("{e}");
                world.resource_mut::<PatinaControl>().refusals.push(e);
            }
        }
    });
}

/// The mods' assets that loaded or changed since the last frame.
fn changed_mods(
    mut events: MessageReader<AssetEvent<PatinaMod>>,
    assets: Res<ModAssets>,
) -> Vec<AssetId<PatinaMod>> {
    let mut out = Vec::new();
    for e in events.read() {
        let id = match e {
            AssetEvent::LoadedWithDependencies { id } | AssetEvent::Modified { id } => *id,
            _ => continue,
        };
        if assets.handles.iter().any(|h| h.id() == id) && !out.contains(&id) {
            out.push(id);
        }
    }
    out
}

/// The system: what [`PatinaControl`] holds taken, then every script, once.
fn run_scripts(world: &mut World) {
    if !world.contains_resource::<Runtime>() {
        return;
    }
    let (changes, fired) = match world.get_resource_mut::<PatinaControl>() {
        Some(mut c) => (std::mem::take(&mut c.changes), std::mem::take(&mut c.fired)),
        None => (Vec::new(), Vec::new()),
    };
    world.resource_scope(|world, mut runtime: Mut<Runtime>| {
        for change in changes {
            let (done, refused) = match change {
                Change::Swap(changed) => {
                    let name = changed.name().to_string();
                    let why = format!("the new code of `{name}` is refused, the old runs on");
                    (runtime.swap(changed), why)
                }
                Change::Unload(name) => {
                    let why = format!("unloading `{name}` is refused, it runs on");
                    (runtime.unload(world, &name), why)
                }
            };
            let Some(mut c) = world.get_resource_mut::<PatinaControl>() else {
                continue;
            };
            match done {
                Ok(notes) => c.notes.extend(notes),
                Err(e) => {
                    warn!("{refused}: {e}");
                    c.refusals.push(e);
                }
            }
        }
        runtime.frame(world, fired);
    });
}

/// Running a script's function from Rust, between frames: a game's console, or a
/// test reading what a script holds.
pub trait PatinaWorld {
    /// Run the function `entry` (`doors::Door.report`, or `Door.report` when one
    /// loaded mod has a script `Door`) of the script on `entity`, now, as a run of
    /// its own: the whole number it gives (0 for one that gives nothing), or why it
    /// didn't run. The function takes nothing. What it raises and sends is handed on
    /// before this returns.
    fn run_script(&mut self, entity: Entity, entry: &str) -> Result<i64, String>;

    /// The mods running now: none until mods loaded as assets have built.
    fn running_mods(&self) -> Option<&ModSet>;
}

impl PatinaWorld for World {
    fn run_script(&mut self, entity: Entity, entry: &str) -> Result<i64, String> {
        if !self.contains_resource::<Runtime>() {
            return Err("the Patina mods aren't running".into());
        }
        self.resource_scope(|world, mut runtime: Mut<Runtime>| {
            runtime.run_entry(world, entity, entry)
        })
    }

    fn running_mods(&self) -> Option<&ModSet> {
        self.get_resource::<Runtime>().map(Runtime::set)
    }
}
