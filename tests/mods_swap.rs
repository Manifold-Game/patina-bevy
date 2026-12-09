//! One mod's code swapped while the others keep running: its scripts' vars and
//! paused calls carried into the new code on every entity (structs and enums by
//! their parts' names, in lists and maps too), the other mods' state untouched, the
//! mods that depend on it built again when its interface changed, and a swap that
//! would break a dependent refused whole.

mod support;

use bevy::prelude::*;
use patina_bevy::{PatinaControl, PatinaPlugin, PatinaWorld, Scripts};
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

/// A script whose vars hold structs and enums, alone and in lists and maps.
const DEN: &str = r#"
enum Mood { calm, busy, tired, sulky }

struct Post {
    x: int
    mood: Mood
}

script Den {
    var best: Post? = none
    var mood: Mood = .calm
    var posts: [Post] = []
    var counts: [Mood: int] = [:]

    on update {
        best = Post(x: 7, mood: .busy)
        mood = .tired
        posts = [Post(x: 1, mood: .calm), Post(x: 2, mood: .busy), Post(x: 3, mood: .sulky)]
        counts = [.calm: 1, .busy: 2, .sulky: 4]
    }
}
"#;

/// `Den` with `Post` given a field with a default and its `x` widened, and `Mood`
/// given a case, its `busy` renamed and its `sulky` gone.
const DEN_EDITED: &str = r#"
enum Mood { calm, keen, rested was busy, tired }

struct Post {
    x: float
    mood: Mood
    seen: int = 9
}

script Den {
    var best: Post? = none
    var mood: Mood = .calm
    var posts: [Post] = []
    var counts: [Mood: int] = [:]

    fn report() -> int {
        if let b = best {
            print("best {b.x} {b.mood} {b.seen}")
        }
        print("mood {mood}")
        for p in posts {
            print("post {p.x} {p.mood} {p.seen}")
        }
        for m, n in counts {
            print("count {m} {n}")
        }
        return posts.count * 10 + counts.count
    }
}
"#;

#[test]
fn a_swap_carries_structs_and_enums_by_their_parts_names_alone_and_in_lists_and_maps() {
    let mut app = app_of(
        &[one_mod("game", &[("den.pta", DEN)])],
        PatinaPlugin::DEFAULT_FUEL,
    );
    let e = spawn(&mut app, &["Den"]);
    frames(&mut app, 1);
    swap(&mut app, one_mod("game", &[("den.pta", DEN_EDITED)]));
    frames(&mut app, 1);
    assert!(refusals(&mut app).is_empty());
    let notes: Vec<String> = (app.world_mut().resource_mut::<PatinaControl>().take_notes())
        .iter()
        .map(|n| n.message())
        .collect();
    assert_eq!(
        notes,
        [
            "game: `Den.best.x` was `int` and is `float`: its value is kept",
            "game: `Den.best.mood` saved as `busy` is `rested` now",
            "game: `Den.best.mood` can't be `sulky` now: a saved `sulky` starts again",
            "game: `Den.best.seen` is new: it starts at its starting value",
            "game: `Den.mood` saved as `busy` is `rested` now",
            "game: `Den.mood` can't be `sulky` now: a saved `sulky` starts again",
            "game: `Den.posts[].x` was `int` and is `float`: its value is kept",
            "game: `Den.posts[].mood` saved as `busy` is `rested` now",
            "game: `Den.posts[].mood` can't be `sulky` now: an item saved as `sulky` drops out",
            "game: `Den.posts[].seen` is new: it starts at its starting value",
            "game: `Den.counts[key]` saved as `busy` is `rested` now",
            "game: `Den.counts[key]` can't be `sulky` now: an entry saved as `sulky` drops out",
        ]
    );
    assert_eq!(app.world_mut().run_script(e, "Den.report"), Ok(22));
    assert_eq!(
        lines(&mut app),
        [
            "best 7.0 Rested 9",
            "mood Tired",
            "post 1.0 Calm 9",
            "post 2.0 Rested 9",
            "count Calm 1",
            "count Rested 2",
        ]
    );
}

/// A lamp that counts its frames and waits on a paused call.
const LAMP_WAITS: &str = r#"
pub script Lamp {
    var lit = 0

    on spawn {
        print("a lamp")
        start flicker()
    }

    fn flicker() {
        wait 10s
        print("flickered")
    }

    on update {
        lit += 1
    }
}
"#;

/// Counts its frames, and says when the lamps are loaded.
const APP_COUNTS: &str = r#"
script App {
    var frames = 0

    on update {
        frames += 1
        if mod lamps {
            print("lamps are here")
        }
    }

    fn report() -> int => frames
}
"#;

fn unload(app: &mut App, name: &str) {
    app.world_mut().resource_mut::<PatinaControl>().unload(name);
}

#[test]
fn an_unloaded_mod_stops_everywhere_and_if_mod_sees_it_gone() {
    let m = mods(&[("lamps", &[], LAMP_WAITS), ("app", &["lamps?"], APP_COUNTS)]);
    let mut app = app_of(&m, PatinaPlugin::DEFAULT_FUEL);
    let e = spawn(&mut app, &["App", "Lamp"]);
    let lamp = spawn(&mut app, &["Lamp"]);
    // On each entity, the new scripts' `on spawn` before the `on update`s.
    assert_eq!(
        frames(&mut app, 1),
        ["1: a lamp", "1: lamps are here", "1: a lamp"]
    );

    unload(&mut app, "lamps");
    assert!(frames(&mut app, 2).is_empty());
    assert!(refusals(&mut app).is_empty());
    let running = app.world().running_mods().expect("running");
    assert_eq!(
        (running.mods().iter())
            .map(|m| m.name())
            .collect::<Vec<_>>(),
        ["app"]
    );
    // The lamps' scripts left every entity; the app's kept its vars.
    let names = |app: &App, e: Entity| -> Vec<String> {
        app.world()
            .get::<Scripts>(e)
            .expect("scripts")
            .names()
            .collect()
    };
    assert_eq!(names(&app, e), ["app::App"]);
    assert!(names(&app, lamp).is_empty());
    assert_eq!(app.world_mut().run_script(e, "App.report"), Ok(3));

    // Loaded again, and attached again: it starts afresh.
    swap(&mut app, one_mod("lamps", &[("main.pta", LAMP_WAITS)]));
    app.world_mut()
        .get_mut::<Scripts>(lamp)
        .expect("scripts")
        .add("Lamp");
    assert_eq!(frames(&mut app, 1), ["1: lamps are here", "1: a lamp"]);
}

#[test]
fn a_mod_another_needs_or_none_runs_is_not_unloaded() {
    let m = mods(&[("belts", &[], BELT), ("door", &["belts"], DOOR)]);
    let mut app = app_of(&m, PatinaPlugin::DEFAULT_FUEL);
    let e = spawn(&mut app, &["Belt", "Door"]);
    frames(&mut app, 1);
    unload(&mut app, "belts");
    unload(&mut app, "bells");
    frames(&mut app, 1);
    let refused = refusals(&mut app);
    assert_eq!(
        refused,
        [
            "door: it needs `belts`, which isn't loaded",
            "bells: no mod of that name is loaded",
        ]
    );
    assert_eq!(app.world_mut().run_script(e, "Door.report"), Ok(202));
}
