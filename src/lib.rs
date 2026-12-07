//! Patina scripts as Bevy components.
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
//! [`compile`] turns a game's scripts into one WebAssembly component;
//! [`PatinaPlugin`] loads it and, each `Update`, runs the handlers of every entity
//! carrying [`Scripts`], then resumes the paused calls (`wait`, `start`) that
//! Bevy's `Time` has made due. An entity may run several scripts, and each script
//! on each entity keeps its own copy of its vars and paused calls. A script reaches
//! another entity's scripts through its handle (`if let h = e.Health? { … }`).
//! Bevy fires its `signal` event at an entity's scripts, and swaps a running
//! game's scripts for a new build of them, through [`PatinaControl`].
//! The README covers writing scripts and giving them new host members.

pub mod compile;
mod host;
mod plugin;
mod scripts;

pub use compile::{CompileError, Compiled, ScriptInfo, compile};
pub use patina_link::carry::Carried;
pub use patina_link::generic::Payload;
pub use plugin::{PatinaControl, PatinaPlugin, PatinaSet};
pub use scripts::Scripts;
