//! With the `watch` feature, Bevy's file watching: a script of a mod loaded as an
//! asset, saved on disk while the game runs, is swapped in. The mod's folder is
//! copied to a folder of the test's own, so the edit touches nothing checked in.
//!
//! `cargo test --features watch --test watch`

#![cfg(feature = "watch")]

mod support;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bevy::asset::AssetPlugin;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use patina_bevy::{PatinaPlugin, PatinaWorld};
use support::{STEP, lines, spawn};

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("a folder");
    for entry in std::fs::read_dir(from).expect("a folder") {
        let entry = entry.expect("an entry");
        let to = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy(&entry.path(), &to);
        } else {
            std::fs::copy(entry.path(), to).expect("copied");
        }
    }
}

/// Update `app` until `done` holds of what the scripts logged, for at most ten
/// seconds of wall-clock time: file events arrive on their own thread.
fn until(app: &mut App, done: impl Fn(&str) -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(10) {
        app.update();
        if lines(app).iter().any(|l| done(l)) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

#[test]
fn a_script_saved_on_disk_is_swapped_in_while_the_game_runs() {
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("watched-mods");
    let _ = std::fs::remove_dir_all(&root);
    let here = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/assets/mods");
    copy(&here.join("belts"), &root.join("belts"));
    copy(&here.join("door"), &root.join("door"));

    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin {
            file_path: root.to_string_lossy().into_owned(),
            watch_for_changes_override: Some(true),
            ..default()
        },
    ))
    .add_plugins(PatinaPlugin::load(["belts/mod.toml", "door/mod.toml"]))
    .insert_resource(TimeUpdateStrategy::ManualDuration(STEP));
    let start = Instant::now();
    while app.world().running_mods().is_none() {
        assert!(start.elapsed() < Duration::from_secs(10), "the mods load");
        app.update();
        std::thread::sleep(Duration::from_millis(5));
    }
    let e = spawn(&mut app, &["Belt", "Door"]);
    assert!(
        until(&mut app, |l| l.starts_with("moved ")),
        "the old code runs"
    );

    let door = root.join("door/scripts/door.pta");
    let text = std::fs::read_to_string(&door).expect("the script");
    let edited = text.replace("print(\"moved {moved}\")", "print(\"now {moved}\")");
    assert_ne!(text, edited);
    std::fs::write(&door, edited).expect("saved");
    assert!(
        until(&mut app, |l| l.starts_with("now ")),
        "the new code runs"
    );
    let moved = app.world_mut().run_script(e, "Belt.total").expect("runs");
    assert!(moved > 0, "the belt kept what it moved: {moved}");
    let _ = std::fs::remove_dir_all(&root);
}
