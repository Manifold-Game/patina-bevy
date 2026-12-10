//! The [`Scripts`] component: the script components an entity runs, in the order
//! they were attached, each with its own vars and paused calls.

use bevy::ecs::lifecycle::HookContext;
use bevy::ecs::world::DeferredWorld;
use bevy::prelude::{Component, Entity, Resource};

/// The script components an entity runs (`script Spinner { … }`), while it carries
/// this.
///
/// A script is named by its mod and its name (`doors::Door`), or by its name alone
/// (`Door`) when one loaded mod has a script of that name. Each script on each
/// entity has its own copy of its vars and paused calls, kept here between frames.
/// Insert it to start the scripts (each one's `on spawn` runs, then its `on update`
/// each frame); add or remove a script to start or stop that one; remove the
/// component, or despawn the entity, to stop them all.
///
/// An entity runs a script once: attaching a name it already runs does nothing. The
/// scripts run in the order they were attached (the README's "Ordering").
///
/// ```ignore
/// commands.spawn((Transform::default(), Scripts::new(["Spinner", "doors::Door"])));
/// ```
#[derive(Component, Clone, Debug)]
#[component(on_remove = gone)]
pub struct Scripts {
    attached: Vec<Attached>,
    /// Each mod's paused calls on the entity: when they are next due and what they
    /// listen for.
    tasks: Vec<ModTasks>,
    /// When the plugin first saw the entity carry this, as a count of entities seen
    /// before it (from 1): the entities' order in a frame. 0 until then.
    pub(crate) seen: u64,
}

/// One script on the entity: its name and what the module keeps of it.
#[derive(Clone, Debug)]
pub(crate) struct Attached {
    /// Its mod, as attached (`doors::Door`) or once the plugin found the one mod
    /// with a script of its name.
    pub(crate) module: Option<String>,
    /// Its name in its mod (`Door`).
    pub(crate) name: String,
    /// The script's vars and paused calls between runs, as the module wrote them;
    /// empty until its first run.
    pub(crate) state: Vec<u8>,
    /// Its `on spawn` has run (or was due and the script has none).
    pub(crate) spawned: bool,
    /// No loaded mod has a script of its name, or several do and the name doesn't
    /// say which: the plugin warned once, and it doesn't run.
    pub(crate) unknown: bool,
}

/// What a mod keeps of its paused calls on the entity, as its module last said.
#[derive(Clone, Debug)]
struct ModTasks {
    module: String,
    /// When they are next due, in milliseconds of `Time`'s elapsed time
    /// (`tasks.wake`): -1 when none waits, 0 at the next frame.
    wake: i64,
    /// The keys they wait for an answer on (`tasks.listen`).
    listening: Vec<u64>,
}

impl Default for Scripts {
    /// No scripts: add them with [`Scripts::add`].
    fn default() -> Scripts {
        Scripts::new(std::iter::empty::<String>())
    }
}

/// A script's name as written: its mod, when it names one, and its name.
fn split(name: &str) -> (Option<&str>, &str) {
    match name.split_once("::") {
        Some((m, unit)) => (Some(m), unit),
        None => (None, name),
    }
}

impl Attached {
    /// Whether this is the script `name` names: by its name, and by its mod when
    /// both say one.
    fn is(&self, name: &str) -> bool {
        let (m, unit) = split(name);
        self.name == unit && (m.is_none() || self.module.is_none() || self.module.as_deref() == m)
    }

    /// Its name as the plugin knows it: `doors::Door` once its mod is known.
    pub(crate) fn full_name(&self) -> String {
        match &self.module {
            Some(m) => format!("{m}::{}", self.name),
            None => self.name.clone(),
        }
    }
}

impl Scripts {
    /// The scripts named `names`, in that order, their vars at their starting
    /// values. A name given twice is attached once.
    pub fn new<N: Into<String>>(names: impl IntoIterator<Item = N>) -> Scripts {
        let mut scripts = Scripts {
            attached: Vec::new(),
            tasks: Vec::new(),
            seen: 0,
        };
        for name in names {
            scripts.add(name);
        }
        scripts
    }

    /// These scripts and `name` after them ([`Self::add`]).
    pub fn with(mut self, name: impl Into<String>) -> Scripts {
        self.add(name);
        self
    }

    /// Attach the script `name` (`Door`, or `doors::Door`) after the others, its vars
    /// at their starting values: its `on spawn` runs in the next frame. False when
    /// the entity runs it already.
    pub fn add(&mut self, name: impl Into<String>) -> bool {
        let name = name.into();
        if self.contains(&name) {
            return false;
        }
        let (module, unit) = split(&name);
        self.attached.push(Attached {
            module: module.map(str::to_string),
            name: unit.to_string(),
            state: Vec::new(),
            spawned: false,
            unknown: false,
        });
        true
    }

    /// Stop the script `name`: its vars and paused calls go. False when the entity
    /// doesn't run it.
    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.attached.len();
        self.attached.retain(|a| !a.is(name));
        self.attached.len() != before
    }

    /// Whether the entity runs the script `name` (`Door`, or `doors::Door`).
    pub fn contains(&self, name: &str) -> bool {
        self.attached.iter().any(|a| a.is(name))
    }

    /// The scripts' names, in the order they run: `doors::Door` once the plugin
    /// knows its mod, else as attached.
    pub fn names(&self) -> impl Iterator<Item = String> + '_ {
        self.attached.iter().map(Attached::full_name)
    }

    /// The scripts, attached.
    pub(crate) fn attached(&self) -> &[Attached] {
        &self.attached
    }

    /// The scripts, attached, to change.
    pub(crate) fn attached_mut(&mut self) -> &mut [Attached] {
        &mut self.attached
    }

    /// Mod `module`'s script `unit`, attached.
    pub(crate) fn get(&self, module: &str, unit: &str) -> Option<&Attached> {
        (self.attached.iter()).find(|a| a.name == unit && a.module.as_deref() == Some(module))
    }

    /// Mod `module`'s script `unit`, attached, to change.
    pub(crate) fn get_mut(&mut self, module: &str, unit: &str) -> Option<&mut Attached> {
        (self.attached.iter_mut()).find(|a| a.name == unit && a.module.as_deref() == Some(module))
    }

    /// Whether a script of mod `module` is attached.
    pub(crate) fn runs_mod(&self, module: &str) -> bool {
        (self.attached.iter()).any(|a| a.module.as_deref() == Some(module))
    }

    /// Whether mod `module` keeps anything here: a script, or its paused calls.
    pub(crate) fn has_mod(&self, module: &str) -> bool {
        self.runs_mod(module) || self.tasks(module).is_some()
    }

    /// Mod `module`'s scripts and paused calls taken away: the mod was unloaded.
    pub(crate) fn drop_mod(&mut self, module: &str) {
        (self.attached).retain(|a| a.module.as_deref() != Some(module));
        self.tasks.retain(|t| t.module != module);
    }

    fn tasks(&self, module: &str) -> Option<&ModTasks> {
        self.tasks.iter().find(|t| t.module == module)
    }

    fn tasks_mut(&mut self, module: &str) -> &mut ModTasks {
        match self.tasks.iter().position(|t| t.module == module) {
            Some(i) => &mut self.tasks[i],
            None => {
                self.tasks.push(ModTasks {
                    module: module.to_string(),
                    wake: -1,
                    listening: Vec::new(),
                });
                self.tasks.last_mut().expect("just pushed")
            }
        }
    }

    /// When mod `module`'s paused calls on the entity are next due: -1 when none
    /// waits.
    pub(crate) fn wake(&self, module: &str) -> i64 {
        self.tasks(module).map_or(-1, |t| t.wake)
    }

    /// Set when mod `module`'s paused calls are next due; what it was.
    pub(crate) fn set_wake(&mut self, module: &str, at: i64) -> i64 {
        std::mem::replace(&mut self.tasks_mut(module).wake, at)
    }

    /// Set the keys mod `module`'s paused calls listen for; what they were.
    pub(crate) fn set_listening(&mut self, module: &str, keys: Vec<u64>) -> Vec<u64> {
        std::mem::replace(&mut self.tasks_mut(module).listening, keys)
    }

    /// Each mod whose paused calls on the entity listen for `key`.
    pub(crate) fn listeners(&self, key: u64) -> impl Iterator<Item = &str> {
        (self.tasks.iter())
            .filter(move |t| t.listening.contains(&key))
            .map(|t| t.module.as_str())
    }
}

/// The entities whose [`Scripts`] went since the plugin last looked: each one's
/// gone notice wakes the paused calls that wait on its scripts' events.
#[derive(Resource, Default)]
pub(crate) struct Gone(pub(crate) Vec<Entity>);

/// [`Scripts`]' remove hook: the entity is gone as a carrier of scripts.
fn gone(mut world: DeferredWorld<'_>, cx: HookContext) {
    if let Some(mut gone) = world.get_resource_mut::<Gone>() {
        gone.0.push(cx.entity);
    }
}
