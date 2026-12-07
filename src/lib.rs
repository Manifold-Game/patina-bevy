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
//! carrying a [`Script`]. Each entity keeps its own copy of its script's vars.
//! The README covers writing scripts and giving them new host members.

pub mod compile;
mod host;
mod plugin;

pub use compile::{CompileError, Compiled, ScriptInfo, compile};
pub use plugin::{PatinaPlugin, PatinaSet, Script};
