//! The plugin in an app with no window: `MinimalPlugins`, a fixed step of time, and
//! scripts on entities, checked frame by frame.

mod support;

use std::f32::consts::FRAC_PI_2;
use std::time::Duration;

use bevy::input::ButtonInput;
use bevy::input::keyboard::KeyCode;
use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use patina_bevy::{PatinaPlugin, Scripts};
use support::compile;

const SPINNER: &str = include_str!("../examples/scripts/spinner.pta");
const MOVER: &str = include_str!("../examples/scripts/mover.pta");

/// Each frame is this long.
const STEP: Duration = Duration::from_millis(100);

fn app(scripts: &[(&str, &str)], fuel: u64) -> App {
    let compiled = compile(scripts).unwrap_or_else(|e| panic!("{e}"));
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, PatinaPlugin::new(compiled).with_fuel(fuel)))
        .insert_resource(TimeUpdateStrategy::ManualDuration(STEP));
    app
}

fn examples() -> App {
    app(
        &[("spinner.pta", SPINNER), ("mover.pta", MOVER)],
        PatinaPlugin::DEFAULT_FUEL,
    )
}

fn elapsed(app: &App) -> f32 {
    app.world().resource::<Time>().elapsed_secs()
}

fn transform(app: &App, e: Entity) -> Option<Transform> {
    app.world().get::<Transform>(e).copied()
}

#[test]
fn a_spinner_turns_by_the_time_each_frame_took() {
    let mut app = examples();
    let e = app
        .world_mut()
        .spawn((Transform::default(), Scripts::new(["Spinner"])))
        .id();
    for _ in 0..10 {
        app.update();
    }
    let turned = elapsed(&app) * FRAC_PI_2;
    assert!(turned > 1.0, "time went on: {turned}");
    let (axis, angle) = transform(&app, e)
        .expect("still there")
        .rotation
        .to_axis_angle();
    assert!(axis.abs_diff_eq(Vec3::Y, 1e-4), "about +Y: {axis}");
    assert!((angle - turned).abs() < 1e-3, "{angle} vs {turned}");
}

#[test]
fn a_mover_slides_east_and_leaves_past_its_limit() {
    let mut app = examples();
    let e = app
        .world_mut()
        .spawn((Transform::default(), Scripts::new(["Mover"])))
        .id();
    let mut last = 0.0;
    for frame in 0..100 {
        app.update();
        let Some(t) = transform(&app, e) else {
            assert!(last <= 5.0 && 2.0 * elapsed(&app) > 5.0, "left at {last}");
            assert!(frame > 20, "after sliding 5 m at 2 m/s: frame {frame}");
            return;
        };
        last = t.translation.x;
        assert!(
            (last - 2.0 * elapsed(&app)).abs() < 1e-3,
            "{last} at frame {frame}"
        );
        assert_eq!((t.translation.y, t.translation.z), (0.0, 0.0));
    }
    panic!("the mover never left");
}

const COUNTDOWN: &str = r#"
script Countdown {
    var left = 3

    on update {
        left -= 1
        if left == 0 {
            entity.despawn()
        }
    }
}
"#;

#[test]
fn each_entity_keeps_its_own_vars() {
    let mut app = app(&[("countdown.pta", COUNTDOWN)], PatinaPlugin::DEFAULT_FUEL);
    let a = app
        .world_mut()
        .spawn((Transform::default(), Scripts::new(["Countdown"])))
        .id();
    app.update();
    let b = app
        .world_mut()
        .spawn((Transform::default(), Scripts::new(["Countdown"])))
        .id();
    app.update();
    app.update();
    assert!(app.world().get_entity(a).is_err(), "a counted down from 3");
    assert!(app.world().get_entity(b).is_ok(), "b has 1 left");
    app.update();
    assert!(app.world().get_entity(b).is_err(), "and now b");
}

const SPAWNER: &str = r#"
script Spawner {
    on spawn {
        world.spawn(script: "Spinner", at: .up * 2m)
    }
}
"#;

#[test]
fn a_script_spawns_an_entity_running_another() {
    let mut app = app(
        &[("spawner.pta", SPAWNER), ("spinner.pta", SPINNER)],
        PatinaPlugin::DEFAULT_FUEL,
    );
    app.world_mut()
        .spawn((Transform::default(), Scripts::new(["Spawner"])));
    for _ in 0..3 {
        app.update();
    }
    let world = app.world_mut();
    let spun: Vec<Transform> = world
        .query::<(&Transform, &Scripts)>()
        .iter(world)
        .filter(|(_, s)| s.contains("Spinner"))
        .map(|(t, _)| *t)
        .collect();
    assert_eq!(spun.len(), 1, "spawned once");
    assert_eq!(spun[0].translation, Vec3::new(0.0, 2.0, 0.0));
    assert!(spun[0].rotation.to_axis_angle().1 > 0.0, "and spinning");
}

const STEER: &str = r#"
script Steer {
    on update {
        if keys.pressed(key: .arrow_right) {
            entity.translate(by: .east * 1m)
        }
    }
}
"#;

#[test]
fn a_script_reads_the_keyboard() {
    let mut app = app(&[("steer.pta", STEER)], PatinaPlugin::DEFAULT_FUEL);
    app.init_resource::<ButtonInput<KeyCode>>();
    let e = app
        .world_mut()
        .spawn((Transform::default(), Scripts::new(["Steer"])))
        .id();
    app.update();
    assert_eq!(transform(&app, e).map(|t| t.translation.x), Some(0.0));
    app.world_mut()
        .resource_mut::<ButtonInput<KeyCode>>()
        .press(KeyCode::ArrowRight);
    app.update();
    app.update();
    assert_eq!(transform(&app, e).map(|t| t.translation.x), Some(2.0));
}

const RUNAWAY: &str = r#"
script Runaway {
    var left = 3

    on update {
        left -= 1
        if left == 0 {
            entity.despawn()
        }
        if left == 1 {
            var n = 0
            while n >= 0 {
                n = (n + 1) % 7
            }
        }
    }
}
"#;

#[test]
fn a_script_that_never_ends_is_stopped_and_the_rest_go_on() {
    let mut app = app(
        &[("runaway.pta", RUNAWAY), ("spinner.pta", SPINNER)],
        1_000_000,
    );
    let runaway = app
        .world_mut()
        .spawn((Transform::default(), Scripts::new(["Runaway"])))
        .id();
    let e = app
        .world_mut()
        .spawn((Transform::default(), Scripts::new(["Spinner"])))
        .id();
    for _ in 0..5 {
        app.update();
    }
    // Stopped in its second frame, and every frame after: each stop undoes its
    // `left -= 1`, so `left` never reaches 0.
    assert!(
        app.world().get_entity(runaway).is_ok(),
        "its vars were kept as they were"
    );
    let turned = elapsed(&app) * FRAC_PI_2;
    let angle = transform(&app, e)
        .expect("there")
        .rotation
        .to_axis_angle()
        .1;
    assert!(
        (angle - turned).abs() < 1e-3,
        "the spinner never missed a frame"
    );
}

const FUSE: &str = r#"
script Fuse {
    on spawn {
        wait 1s
        entity.despawn()
    }
}
"#;

#[test]
fn a_script_waits_a_second_by_bevys_time_then_despawns() {
    let mut app = app(&[("fuse.pta", FUSE)], PatinaPlugin::DEFAULT_FUEL);
    let e = app
        .world_mut()
        .spawn((Transform::default(), Scripts::new(["Fuse"])))
        .id();
    app.update();
    let lit = elapsed(&app);
    for _ in 0..30 {
        app.update();
        if app.world().get_entity(e).is_err() {
            let waited = elapsed(&app) - lit;
            assert!(
                (1.0..1.0 + STEP.as_secs_f32() + 1e-3).contains(&waited),
                "gone {waited}s after it was lit"
            );
            return;
        }
        assert!(elapsed(&app) - lit < 1.0, "still there after a second");
    }
    panic!("the fuse never went off");
}

const PULSE: &str = r#"
script Pulse {
    var beats = 0
    var running: Task? = none

    fn beat() {
        while true {
            wait 0.25s
            beats += 1
            entity.translate(by: .east * 1m)
        }
    }

    on spawn {
        running = start beat()
    }

    on update {
        if beats >= 3 {
            running?.cancel()
            running = none
        }
    }
}
"#;

#[test]
fn each_entity_keeps_its_own_paused_calls_until_cancelled() {
    let mut app = app(&[("pulse.pta", PULSE)], PatinaPlugin::DEFAULT_FUEL);
    let a = app
        .world_mut()
        .spawn((Transform::default(), Scripts::new(["Pulse"])))
        .id();
    for _ in 0..4 {
        app.update();
    }
    let b = app
        .world_mut()
        .spawn((Transform::default(), Scripts::new(["Pulse"])))
        .id();
    let x = |app: &App, e: Entity| transform(app, e).map(|t| t.translation.x);
    assert_eq!(x(&app, a), Some(1.0), "a beat after a quarter second");
    assert_eq!(x(&app, b), Some(0.0), "b hasn't started");
    for _ in 0..30 {
        app.update();
    }
    assert_eq!(x(&app, a), Some(3.0), "three beats, then cancelled");
    assert_eq!(x(&app, b), Some(3.0), "and b on its own clock");
}
