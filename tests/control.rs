//! What a game asks of its scripts through `PatinaControl`, headless: Bevy's
//! `signal` fired at an entity's scripts, heard by a handler and waking a paused
//! call; and the scripts' code swapped while the game runs, each entity's vars and
//! paused calls carried into the new code.

mod support;

use std::time::Duration;

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use patina_bevy::{Carried, PatinaControl, PatinaPlugin, Payload, Scripts};
use support::compile;

/// Each frame is this long.
const STEP: Duration = Duration::from_millis(100);

fn app(scripts: &[(&str, &str)]) -> App {
    let compiled = compile(scripts).unwrap_or_else(|e| panic!("{e}"));
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, PatinaPlugin::new(compiled)))
        .insert_resource(TimeUpdateStrategy::ManualDuration(STEP));
    app
}

fn at(app: &App, e: Entity) -> Vec3 {
    app.world()
        .get::<Transform>(e)
        .expect("still there")
        .translation
}

const GUARD: &str = r#"
script Guard {
    var hits = 0

    on signal(name: string, value: float) {
        hits += 1
        entity.translate(by: .east * 1m)
    }

    fn watch() {
        let s = wait signal
        entity.translate(by: .up * (s.value * 1m))
    }

    on spawn {
        start watch()
    }
}
"#;

#[test]
fn a_signal_fired_at_an_entity_runs_its_handler_and_wakes_its_wait() {
    let mut app = app(&[("guard.pta", GUARD)]);
    let spawn = |app: &mut App| {
        app.world_mut()
            .spawn((Transform::default(), Scripts::new(["Guard"])))
            .id()
    };
    let (a, b) = (spawn(&mut app), spawn(&mut app));
    app.update();
    app.update();
    assert_eq!(at(&app, a), Vec3::ZERO, "nothing fired yet");

    let hit = || Payload::new().string("hit").float(2.5);
    app.world_mut()
        .resource_mut::<PatinaControl>()
        .fire(a, "signal", hit());
    app.update();
    assert_eq!(
        at(&app, a),
        Vec3::new(1.0, 2.5, 0.0),
        "heard, and the wait woke"
    );
    assert_eq!(at(&app, b), Vec3::ZERO, "fired at `a` alone");

    app.world_mut()
        .resource_mut::<PatinaControl>()
        .fire(a, "signal", hit());
    app.update();
    assert_eq!(at(&app, a), Vec3::new(2.0, 2.5, 0.0), "the wait woke once");
}

const COUNTER: &str = r#"
script Counter {
    var count = 0

    fn tick() {
        while true {
            wait 0.2s
            count += 1
            entity.translate(by: .east * 1m)
        }
    }

    on spawn {
        start tick()
    }
}
"#;

/// [`COUNTER`] edited while the game runs: the var renamed and made a `float`, and
/// the paused call's code after its wait moving the entity up instead.
const COUNTER_EDITED: &str = r#"
script Counter {
    var total = 0.0 was count

    fn tick() {
        while true {
            wait 0.2s
            total += 1.0
            entity.translate(by: .up * 1m)
        }
    }

    on spawn {
        start tick()
    }

    on update {
        entity.scale = .south * (total * 1m)
    }
}
"#;

#[test]
fn swapped_code_keeps_each_entitys_vars_and_paused_calls() {
    let mut app = app(&[("counter.pta", COUNTER)]);
    let e = app
        .world_mut()
        .spawn((Transform::default(), Scripts::new(["Counter"])))
        .id();
    for _ in 0..7 {
        app.update();
    }
    let before = at(&app, e);
    assert!(before.x >= 2.0 && before.y == 0.0, "counted east: {before}");

    let edited = support::one_mod("game", &[("counter.pta", COUNTER_EDITED)]);
    app.world_mut().resource_mut::<PatinaControl>().swap(edited);
    for _ in 0..5 {
        app.update();
    }
    let after = at(&app, e);
    assert_eq!(after.x, before.x, "the old code no longer runs");
    assert!(
        after.y >= 2.0,
        "the paused call went on in the new code: {after}"
    );
    let total = app.world().get::<Transform>(e).expect("there").scale.z;
    assert_eq!(
        total,
        before.x + after.y,
        "`total` kept `count`'s value and counted on"
    );
    let notes = app.world_mut().resource_mut::<PatinaControl>().take_notes();
    assert!(notes.iter().all(|n| n.module == "game"));
    let carried: Vec<Carried> = notes.into_iter().map(|n| n.carried).collect();
    assert_eq!(
        carried,
        [Carried::Widened {
            unit: "Counter".into(),
            var: "total".into(),
            from: "int".into(),
            to: "float".into(),
        }]
    );
}
