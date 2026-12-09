//! Mods loaded as Bevy assets, each a folder with its `mod.toml`: read with every
//! script under `scripts/`, an interface-only mod offering its traits, a vendored
//! interface for an optional dependency left out, the set built once every mod has
//! loaded, and a mod whose asset changes swapped in.

mod support;

use std::time::Duration;

use bevy::asset::{AssetPlugin, Assets};
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use patina_bevy::{PatinaControl, PatinaMod, PatinaPlugin, PatinaWorld};
use support::{STEP, frames, lines, spawn};

/// An app with no window loading the mods at `paths` (under `tests/assets`), run
/// until they are built; or why they were refused instead.
fn loaded(paths: &[&str]) -> (App, Result<(), String>) {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: "tests/assets".into(),
            ..default()
        },
    ))
    .add_plugins(PatinaPlugin::load(paths.iter().copied()))
    .insert_resource(TimeUpdateStrategy::ManualDuration(STEP));
    for _ in 0..2000 {
        app.update();
        if app.world().running_mods().is_some() {
            return (app, Ok(()));
        }
        let refused = (app.world_mut().resource_mut::<PatinaControl>()).take_refusals();
        if !refused.is_empty() {
            let why = refused.iter().map(ToString::to_string).collect();
            return (app, Err(why));
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    panic!("the mods neither loaded nor were refused");
}

#[test]
fn mods_load_as_assets_with_their_manifests_scripts_and_interfaces() {
    let (mut app, built) = loaded(&[
        "mods/door/mod.toml",
        "mods/belts/mod.toml",
        "mods/bulbs/mod.toml",
        "mods/named/mod.toml",
    ]);
    built.unwrap_or_else(|e| panic!("{e}"));
    let set = app.world().running_mods().expect("running");
    let names: Vec<(&str, String)> = (set.mods().iter())
        .map(|m| (m.name(), m.manifest().version.to_string()))
        .collect();
    assert_eq!(
        names,
        [
            ("belts", "0.2.1".to_string()),
            ("door", "1.0.0".to_string()),
            ("named", "0.1.0".to_string()),
            ("bulbs", "0.1.0".to_string())
        ],
        "each after its dependencies"
    );
    let bulbs = set.get("bulbs").expect("bulbs");
    let scripts: Vec<&str> = bulbs.scripts().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(scripts, ["Bulb", "Panel"], "every script under scripts/");
    assert!(set.get("named").expect("named").component().is_none());

    let e = spawn(&mut app, &["Belt", "Door"]);
    spawn(&mut app, &["Bulb", "Panel"]);
    assert_eq!(
        frames(&mut app, 2),
        ["1: moved 2", "1: bulb", "2: moved 4"],
        "lamps isn't loaded; a contract mod's trait is offered and found"
    );
    assert_eq!(app.world_mut().run_script(e, "belts::Belt.total"), Ok(4));
}

#[test]
fn an_edited_mod_asset_is_swapped_in_while_the_others_run_on() {
    let (mut app, built) = loaded(&["mods/belts/mod.toml", "mods/door/mod.toml"]);
    built.unwrap_or_else(|e| panic!("{e}"));
    let e = spawn(&mut app, &["Belt", "Door"]);
    frames(&mut app, 2);

    // An edit as Bevy's file watching makes one: the asset changes in place.
    let handle = app
        .world()
        .resource::<AssetServer>()
        .get_handle::<PatinaMod>("mods/door/mod.toml")
        .expect("loaded");
    {
        let mut assets = app.world_mut().resource_mut::<Assets<PatinaMod>>();
        let mut door = assets.get_mut(&handle).expect("there");
        door.set_script(
            "door.pta",
            "script Door {
    needs belt: Belt

    on update {
        print(\"now {belt.carry(0)}\")
    }
}
",
        );
    }
    // The change is told at the end of the frame, and swapped in at the next.
    assert_eq!(frames(&mut app, 2), ["1: moved 6", "2: now 6"]);
    assert_eq!(app.world_mut().run_script(e, "Belt.total"), Ok(6));
    assert!(lines(&mut app).is_empty());
}

#[test]
fn mods_that_do_not_build_together_are_refused_with_every_reason() {
    // door needs belts 0.2, which isn't among them.
    let (mut app, built) = loaded(&["mods/door/mod.toml"]);
    let why = built.expect_err("refused");
    assert!(why.contains("door: it needs `belts`"), "{why}");
    assert!(app.world().running_mods().is_none());
    let mut control = app.world_mut().resource_mut::<PatinaControl>();
    assert!(control.take_refusals().is_empty(), "each refusal told once");
}
