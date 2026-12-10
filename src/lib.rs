//! Patina scripts as Bevy components, in mods that work together.
//!
//! A script is a component written in Patina:
//!
//! ```text
//! script Spinner {
//!     let speed = 90deg/s
//!
//!     on update {
//!         entity.rotate_y(by: speed * time.delta)
//!     }
//! }
//! ```
//!
//! Scripts come in mods ([`PatinaMod`]): a folder with a manifest (`mod.toml`, a
//! [`Manifest`]) and its scripts, loaded as a Bevy asset or made in code. [`build`]
//! turns a game's mods into one WebAssembly component each, each built against the
//! interfaces of the mods it depends on; [`PatinaPlugin`] loads them and, each
//! `Update`, runs the handlers of every entity carrying [`Scripts`], then resumes
//! the paused calls (`wait`, `start`) that Bevy's `Time` has made due.
//!
//! Mods call each other's functions, find what offers a trait across them, ask
//! whether an optional dependency is loaded (`if mod`) and hear each other's events,
//! the plugin routing each call (`patina_link::generic::calls::Router`); a run is a
//! transaction, so a failure undoes what it did in every mod it reached. An entity
//! may run several scripts, of any mods, each with its own vars and paused calls. A
//! script reaches another entity's scripts through its handle (`if let h = e.Health?
//! { … }`). Bevy fires its `signal` event at an entity's scripts, and swaps a
//! running mod's code for a new build of it, through [`PatinaControl`]. The README
//! covers writing scripts and mods and giving them new host members.

pub mod build;
mod host;
mod log;
pub mod manifest;
mod plugin;
mod runtime;
mod scripts;
mod source;

pub use build::{BuildError, BuiltMod, ModSet, Note, ScriptInfo, build};
pub use log::{LogLevel, ScriptLog};
pub use manifest::{Dependency, Manifest, ManifestError};
pub use patina_link::carry::Carried;
pub use patina_link::generic::Payload;
pub use plugin::{PatinaControl, PatinaPlugin, PatinaSet, PatinaWorld};
pub use scripts::Scripts;
pub use source::{LoadError, ModLoader, PatinaMod};
