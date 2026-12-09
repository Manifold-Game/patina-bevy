//! Several scripts on one entity, and a `Transform`'s fields set as properties, in an
//! app with no window: each script keeps its own vars, they run in the order they
//! were attached (every new script's `on spawn`, then every `on update`), and a
//! handler that fails puts back every script state it saved.

mod support;

use std::time::Duration;

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use patina_bevy::{PatinaPlugin, Scripts};
use support::compile;

/// Doubles its entity's translation each frame.
const DOUBLER: &str = r#"
script Doubler {
    on update {
        entity.translation *= 2.0
    }
}
"#;

/// Starts its entity 5 m east, then moves it a metre east each frame.
const STEPPER: &str = r#"
script Stepper {
    on spawn {
        entity.translation = .east * 5m
    }

    on update {
        entity.translation += .east * 1m
    }
}
"#;

/// Two scripts with a var of the same name, each changing it its own way.
const TICKER: &str = r#"
script Ticker {
    var x = 0m

    on update {
        x += 1m
        entity.translation = .east * x
    }
}

script Climber {
    var x = 0m

    on update {
        x += 2m
        entity.scale = .up * x
    }
}
"#;

/// The `Transform`'s fields, each set and changed in place.
const POSER: &str = r#"
script Poser {
    on spawn {
        entity.translation = .east * 2m
        entity.scale *= 3.0
        entity.rotation = Quat(x: 0.0, y: 1.0, z: 0.0, w: 0.0)
    }

    on update {
        entity.translation += .up * 1m
        entity.translation -= .east * 1m
        entity.scale /= 2.0
    }
}
"#;

/// A bank others pay into, which moves as far east as it holds; a payer who pays
/// every bank a metre each frame; and a thief who does too, then never ends, so its
/// handler is stopped.
const BANK: &str = r#"
script Bank {
    pub var held = 0m

    pub fn pay(amount: distance) {
        held += amount
        entity.translation = .east * held
    }
}

script Payer {
    on update {
        for e in world.all(Bank) {
            if let b = e.Bank? {
                b.pay(amount: 1m)
            }
        }
    }
}

script Thief {
    var n = 0

    on update {
        for e in world.all(Bank) {
            if let b = e.Bank? {
                b.pay(amount: 1m)
            }
        }
        while n >= 0 {
            n = (n + 1) % 7
        }
    }
}
"#;

const STEP: Duration = Duration::from_millis(100);

fn app(scripts: &[(&str, &str)], fuel: u64) -> App {
    let compiled = compile(scripts).unwrap_or_else(|e| panic!("{e}"));
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, PatinaPlugin::new(compiled).with_fuel(fuel)))
        .insert_resource(TimeUpdateStrategy::ManualDuration(STEP));
    app
}

fn spawn(app: &mut App, scripts: Scripts) -> Entity {
    app.world_mut().spawn((Transform::default(), scripts)).id()
}

fn transform(app: &App, e: Entity) -> Transform {
    *app.world().get::<Transform>(e).expect("there")
}

fn x_after(order: [&str; 2], frames: usize) -> f32 {
    let mut app = app(
        &[("doubler.pta", DOUBLER), ("stepper.pta", STEPPER)],
        PatinaPlugin::DEFAULT_FUEL,
    );
    let e = spawn(&mut app, Scripts::new(order));
    for _ in 0..frames {
        app.update();
    }
    transform(&app, e).translation.x
}

#[test]
fn scripts_run_in_the_order_they_were_attached_every_on_spawn_first() {
    assert_eq!(x_after(["Doubler", "Stepper"], 1), 11.0, "5, doubled, + 1");
    assert_eq!(x_after(["Doubler", "Stepper"], 2), 23.0);
    assert_eq!(x_after(["Stepper", "Doubler"], 1), 12.0, "5, + 1, doubled");
    assert_eq!(x_after(["Stepper", "Doubler"], 2), 26.0);
}

#[test]
fn each_script_on_an_entity_keeps_its_own_vars() {
    let mut app = app(&[("ticker.pta", TICKER)], PatinaPlugin::DEFAULT_FUEL);
    let e = spawn(&mut app, Scripts::new(["Ticker", "Climber"]));
    for _ in 0..3 {
        app.update();
    }
    let t = transform(&app, e);
    assert_eq!(t.translation.x, 3.0, "Ticker's x");
    assert_eq!(t.scale.y, 6.0, "Climber's x");
}

#[test]
fn a_script_added_later_starts_afresh_and_a_removed_one_stops() {
    let mut app = app(&[("ticker.pta", TICKER)], PatinaPlugin::DEFAULT_FUEL);
    let e = spawn(&mut app, Scripts::new(["Ticker"]));
    app.update();
    let mut scripts = app.world_mut().get_mut::<Scripts>(e).expect("there");
    assert!(scripts.add("Climber"));
    assert!(!scripts.add("Ticker"), "an entity runs a script once");
    app.update();
    app.update();
    assert_eq!(transform(&app, e).scale.y, 4.0, "two frames of Climber");
    let mut scripts = app.world_mut().get_mut::<Scripts>(e).expect("there");
    assert!(scripts.remove("Climber"));
    // Named by its mod once the plugin has found it.
    assert_eq!(scripts.names().collect::<Vec<_>>(), ["game::Ticker"]);
    assert!(scripts.contains("Ticker") && scripts.contains("game::Ticker"));
    app.update();
    assert_eq!(transform(&app, e).scale.y, 4.0, "stopped");
    assert_eq!(transform(&app, e).translation.x, 4.0, "Ticker went on");
    app.world_mut()
        .get_mut::<Scripts>(e)
        .expect("there")
        .add("Climber");
    app.update();
    assert_eq!(transform(&app, e).scale.y, 2.0, "its vars started again");
}

#[test]
fn a_transforms_fields_are_set_and_changed_in_place() {
    let mut app = app(&[("poser.pta", POSER)], PatinaPlugin::DEFAULT_FUEL);
    let e = spawn(&mut app, Scripts::new(["Poser"]));
    app.update();
    let t = transform(&app, e);
    assert_eq!(
        t.translation,
        Vec3::new(1.0, 1.0, 0.0),
        "set at 2 m, then moved"
    );
    assert_eq!(t.scale, Vec3::splat(1.5), "tripled, then halved");
    assert_eq!(
        t.rotation,
        Quat::from_xyzw(0.0, 1.0, 0.0, 0.0),
        "half a turn"
    );
    app.update();
    assert_eq!(transform(&app, e).translation, Vec3::new(0.0, 2.0, 0.0));
}

/// How far east a bank stands after four frames beside one entity running `other`.
fn bank_after(other: &str) -> f32 {
    let mut app = app(&[("bank.pta", BANK)], 1_000_000);
    let bank = spawn(&mut app, Scripts::new(["Bank"]));
    spawn(&mut app, Scripts::new([other]));
    for _ in 0..4 {
        app.update();
    }
    transform(&app, bank).translation.x
}

#[test]
fn a_failed_handler_puts_back_every_script_state_it_saved() {
    assert_eq!(bank_after("Payer"), 4.0, "paid a metre each frame");
    assert_eq!(
        bank_after("Thief"),
        1.0,
        "each payment was put back when the thief's handler was stopped, so the \
         bank never got past its first metre (the move itself stays made)"
    );
}
