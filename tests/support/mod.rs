//! What the tests share: an app with no window over a set of mods, a fixed step of
//! time, and the lines the scripts logged.

#![allow(dead_code, reason = "each test file uses some of these")]

use std::time::Duration;

use bevy::ecs::message::Messages;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use patina_bevy::{BuildError, ModSet, PatinaMod, PatinaPlugin, ScriptLog, build};

/// Each frame is this long.
pub const STEP: Duration = Duration::from_millis(100);

/// The mod `name` (version 0.1.0) of `scripts`, each a file name and its text.
pub fn one_mod(name: &str, scripts: &[(&str, &str)]) -> PatinaMod {
    let mut m = PatinaMod::new(name, "0.1.0").expect("a mod's name");
    for (path, text) in scripts {
        m = m.script(path, *text);
    }
    m
}

/// An app with no window running `mods`, each handler given `fuel`.
pub fn app_of(mods: &[PatinaMod], fuel: u64) -> App {
    let set = build(mods).unwrap_or_else(|e| panic!("{e}"));
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, PatinaPlugin::new(set).with_fuel(fuel)))
        .insert_resource(TimeUpdateStrategy::ManualDuration(STEP));
    app
}

/// An app with no window running the one mod `game` of `scripts`.
pub fn app(scripts: &[(&str, &str)]) -> App {
    app_of(&[one_mod("game", scripts)], PatinaPlugin::DEFAULT_FUEL)
}

/// The lines the scripts logged since the last call, in order.
pub fn lines(app: &mut App) -> Vec<String> {
    let mut messages = app.world_mut().resource_mut::<Messages<ScriptLog>>();
    messages.drain().map(|l| l.text).collect()
}

/// A new entity at the origin, running `scripts`.
pub fn spawn(app: &mut App, scripts: &[&str]) -> Entity {
    app.world_mut()
        .spawn((
            Transform::default(),
            patina_bevy::Scripts::new(scripts.iter().copied()),
        ))
        .id()
}

/// The one mod `game` of `scripts`, built.
pub fn compile(scripts: &[(&str, &str)]) -> Result<ModSet, BuildError> {
    build(&[one_mod("game", scripts)])
}

/// The mods of `mods`, each a name, the mods it uses (`belts`, or `lamps?` for an
/// optional one) and its one script, `main.pta`.
pub fn mods(mods: &[(&str, &[&str], &str)]) -> Vec<PatinaMod> {
    let mut out = Vec::new();
    for (name, uses, text) in mods {
        let mut m = one_mod(name, &[("main.pta", text)]);
        for u in *uses {
            m = match u.strip_suffix('?') {
                Some(u) => m.uses_optional(u, "0.1"),
                None => m.uses(u, "0.1"),
            }
            .expect("a dependency");
        }
        out.push(m);
    }
    out
}

/// `frames` frames of `app`: each line the scripts logged, after the number of the
/// frame that logged it (from 1).
pub fn frames(app: &mut App, frames: usize) -> Vec<String> {
    let mut out = Vec::new();
    for f in 1..=frames {
        app.update();
        out.extend(lines(app).into_iter().map(|l| format!("{f}: {l}")));
    }
    out
}
