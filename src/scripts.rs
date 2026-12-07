//! The [`Scripts`] component: the script components an entity runs, in the order
//! they were attached, each with its own vars and paused calls.

use bevy::prelude::Component;

/// The script components an entity runs (`script Spinner { … }`), while it carries
/// this.
///
/// Each script on each entity has its own copy of its vars and paused calls, kept
/// here between frames. Insert it to start the scripts (each one's `on spawn` runs,
/// then its `on update` each frame); add or remove a script to start or stop that
/// one; remove the component, or despawn the entity, to stop them all.
///
/// An entity runs a script once: attaching a name it already runs does nothing. The
/// scripts run in the order they were attached (the README's "Ordering").
///
/// ```ignore
/// commands.spawn((Transform::default(), Scripts::new(["Spinner", "Mover"])));
/// ```
#[derive(Component, Clone, Debug)]
pub struct Scripts {
    attached: Vec<Attached>,
    /// When the entity's paused calls are next due, in milliseconds of `Time`'s
    /// elapsed time, as the module last said (`tasks.wake`): -1 when none waits, 0
    /// at the next frame. One for the entity: the module resumes every script's.
    pub(crate) wake: i64,
    /// When the plugin first saw the entity carry this, as a count of entities seen
    /// before it (from 1): the entities' order in a frame. 0 until then.
    pub(crate) seen: u64,
}

/// One script on the entity: its name and what the module keeps of it.
#[derive(Clone, Debug)]
pub(crate) struct Attached {
    pub(crate) name: String,
    /// The script's vars and paused calls between runs, as the module wrote them;
    /// empty until its first run.
    pub(crate) state: Vec<u8>,
    /// Its `on spawn` has run (or was due and the script has none).
    pub(crate) spawned: bool,
}

impl Default for Scripts {
    /// No scripts: add them with [`Scripts::add`].
    fn default() -> Scripts {
        Scripts::new(std::iter::empty::<String>())
    }
}

impl Scripts {
    /// The scripts named `names`, in that order, their vars at their starting
    /// values. A name given twice is attached once.
    pub fn new<N: Into<String>>(names: impl IntoIterator<Item = N>) -> Scripts {
        let mut scripts = Scripts {
            attached: Vec::new(),
            wake: -1,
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

    /// Attach the script `name` after the others, its vars at their starting values:
    /// its `on spawn` runs in the next frame. False when the entity runs it already.
    pub fn add(&mut self, name: impl Into<String>) -> bool {
        let name = name.into();
        if self.contains(&name) {
            return false;
        }
        self.attached.push(Attached {
            name,
            state: Vec::new(),
            spawned: false,
        });
        true
    }

    /// Stop the script `name`: its vars and paused calls go. False when the entity
    /// doesn't run it.
    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.attached.len();
        self.attached.retain(|a| a.name != name);
        self.attached.len() != before
    }

    /// Whether the entity runs the script `name`.
    pub fn contains(&self, name: &str) -> bool {
        self.attached.iter().any(|a| a.name == name)
    }

    /// The scripts' names, in the order they run.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.attached.iter().map(|a| a.name.as_str())
    }

    /// The script `name`, attached.
    pub(crate) fn get(&self, name: &str) -> Option<&Attached> {
        self.attached.iter().find(|a| a.name == name)
    }

    /// The script `name`, attached, to change.
    pub(crate) fn get_mut(&mut self, name: &str) -> Option<&mut Attached> {
        self.attached.iter_mut().find(|a| a.name == name)
    }
}
