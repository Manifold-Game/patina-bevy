//! One mod's code swapped while the others keep running: its scripts' vars and
//! paused calls carried into the new code on every entity, the other mods' state
//! untouched, the mods that depend on it built again when its interface changed,
//! and a swap that would break a dependent refused whole.

mod support;

use bevy::prelude::*;
use patina_bevy::{PatinaControl, PatinaPlugin, PatinaWorld};
use support::{app_of, frames, lines, mods, one_mod, spawn};

const BELT: &str = r#"
pub script Belt {
    pub var moved = 0

    pub fn carry(load: int) -> int {
        moved += load
        return moved
    }
}
"#;

const DOOR: &str = r#"
script Door {
    needs belt: Belt
    var pushes = 0

    on update {
        pushes += 1
        belt.carry(1)
    }

    fn report() -> int => pushes * 100 + belt.moved
}
"#;

const DOOR_EDITED: &str = r#"
script Door {
    needs belt: Belt
    var pushes = 0

    on update {
        pushes += 1
        belt.carry(10)
        print("pushed {pushes}")
    }

    fn report() -> int => pushes * 100 + belt.moved
}
"#;

fn swap(app: &mut App, changed: patina_bevy::PatinaMod) {
    app.world_mut()
        .resource_mut::<PatinaControl>()
        .swap(changed);
}

fn refusals(app: &mut App) -> Vec<String> {
    let mut control = app.world_mut().resource_mut::<PatinaControl>();
    (control.take_refusals().into_iter())
        .flat_map(|e| e.errors)
        .collect()
}

#[test]
fn a_swapped_mod_keeps_its_vars_and_the_other_mods_keep_theirs() {
    let m = mods(&[("belts", &[], BELT), ("door", &["belts"], DOOR)]);
    let mut app = app_of(&m, PatinaPlugin::DEFAULT_FUEL);
    let e = spawn(&mut app, &["Belt", "Door"]);
    frames(&mut app, 3);
    assert_eq!(app.world_mut().run_script(e, "Door.report"), Ok(303));

    let edited = mods(&[("door", &["belts"], DOOR_EDITED)]).remove(0);
    swap(&mut app, edited);
    assert_eq!(frames(&mut app, 2), ["1: pushed 4", "2: pushed 5"]);
    assert_eq!(app.world_mut().run_script(e, "Door.report"), Ok(523));
    let built = app.world().running_mods().expect("running");
    assert_eq!(
        (built.mods().iter()).map(|m| m.name()).collect::<Vec<_>>(),
        ["belts", "door"]
    );
    assert!(refusals(&mut app).is_empty());
}

const BELT_WIDER: &str = r#"
pub script Belt {
    pub var moved = 0

    pub fn carry(load: int) -> int {
        moved += load
        return moved
    }

    pub fn reset() {
        moved = 0
    }
}
"#;

const DOOR_RESETS: &str = r#"
script Door {
    needs belt: Belt
    var pushes = 0

    on update {
        pushes += 1
        belt.reset()
    }

    fn report() -> int => pushes * 100 + belt.moved
}
"#;

#[test]
fn a_dependency_whose_interface_grew_is_swapped_and_its_dependent_uses_what_it_gained() {
    let m = mods(&[("belts", &[], BELT), ("door", &["belts"], DOOR)]);
    let mut app = app_of(&m, PatinaPlugin::DEFAULT_FUEL);
    let e = spawn(&mut app, &["Belt", "Door"]);
    frames(&mut app, 2);

    swap(&mut app, one_mod("belts", &[("main.pta", BELT_WIDER)]));
    frames(&mut app, 1);
    assert_eq!(app.world_mut().run_script(e, "Door.report"), Ok(303));
    let door = mods(&[("door", &["belts"], DOOR_RESETS)]).remove(0);
    swap(&mut app, door);
    frames(&mut app, 1);
    assert_eq!(app.world_mut().run_script(e, "Door.report"), Ok(400));
    assert!(refusals(&mut app).is_empty());
}

#[test]
fn a_swap_that_would_break_a_dependent_is_refused_and_the_old_code_runs_on() {
    let m = mods(&[
        ("belts", &[], BELT_WIDER),
        ("door", &["belts"], DOOR_RESETS),
    ]);
    let mut app = app_of(&m, PatinaPlugin::DEFAULT_FUEL);
    let e = spawn(&mut app, &["Belt", "Door"]);
    frames(&mut app, 1);

    // The new belt drops `reset`, which the door calls.
    swap(&mut app, one_mod("belts", &[("main.pta", BELT)]));
    frames(&mut app, 2);
    let refused = refusals(&mut app);
    assert!(
        !refused.is_empty() && refused.iter().all(|r| r.starts_with("door: ")),
        "{refused:?}"
    );
    assert_eq!(app.world_mut().run_script(e, "Door.report"), Ok(300));

    // Code that doesn't build is refused too.
    swap(
        &mut app,
        one_mod("belts", &[("main.pta", "pub script Belt {")]),
    );
    frames(&mut app, 1);
    assert!(refusals(&mut app).iter().all(|r| r.starts_with("belts: ")));
    assert_eq!(app.world_mut().run_script(e, "Door.report"), Ok(400));
}

const APP: &str = r#"
script App {
    on update {
        if mod lamps {
            print("lamps are here")
        }
    }
}
"#;

const LAMP: &str = r#"
pub script Lamp {
    on spawn {
        print("a lamp")
    }
}
"#;

#[test]
fn a_mod_swapped_in_that_was_not_running_is_added_and_if_mod_sees_it() {
    let m = mods(&[("app", &["lamps?"], APP)]);
    let mut app = app_of(&m, PatinaPlugin::DEFAULT_FUEL);
    spawn(&mut app, &["App"]);
    assert!(frames(&mut app, 2).is_empty());
    swap(&mut app, one_mod("lamps", &[("main.pta", LAMP)]));
    spawn(&mut app, &["Lamp"]);
    assert_eq!(frames(&mut app, 1), ["1: lamps are here", "1: a lamp"]);
    assert!(lines(&mut app).is_empty());
}
