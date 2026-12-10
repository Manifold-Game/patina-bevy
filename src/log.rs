//! What scripts log, for the game: each line goes to Bevy's log under the target
//! `patina`, and to the game's systems as a [`ScriptLog`] message (an in-game
//! console, a test's transcript).

use bevy::prelude::{Entity, Message};

/// One line a script logged: `print(…)` and `log.info(…)` at [`LogLevel::Info`],
/// `log.warn(…)` at [`LogLevel::Warn`]. Read it with a `MessageReader<ScriptLog>`.
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ScriptLog {
    /// How loud it is.
    pub level: LogLevel,
    /// The mod whose code logged it.
    pub module: String,
    /// The entity its run was about; none outside an entity's run.
    pub entity: Option<Entity>,
    /// The line, as the script wrote it.
    pub text: String,
}

/// How loud a [`ScriptLog`] line is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogLevel {
    /// `print(…)` and `log.info(…)`.
    Info,
    /// `log.warn(…)`.
    Warn,
}
