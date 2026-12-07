//! A script reaching another entity's scripts, in an app with no window: through a
//! handle a query, a spawn or a var gives it; what it calls runs on that entity;
//! and an entity that has gone, or doesn't run the script, is `none`, never a trap.

use std::time::Duration;

use bevy::prelude::*;
use bevy::time::TimeUpdateStrategy;
use patina_bevy::{PatinaPlugin, Scripts, compile};

/// A target: `hit` lowers its `hp` and lifts its entity a metre; at no `hp` left it
/// despawns its entity. `height` is a `pub var` others set, which it stands at.
const HEALTH: &str = r#"
script Health {
    pub var hp = 10
    pub var height = 0m

    pub fn hit(by: int) -> int {
        hp -= by
        entity.translate(by: .east * 1m)
        if hp <= 0 {
            entity.despawn()
        }
        return hp
    }

    on update {
        entity.translation = .up * height + .east * entity.translation.x
    }
}
"#;

/// Each frame, hits every entity that runs `Health`.
const TURRET: &str = r#"
script Turret {
    on update {
        for e in world.all(Health) {
            if let h = e.Health? {
                h.hit(by: 3)
            }
        }
    }
}
"#;

/// Spawns a target, then each frame lifts it a metre through its `pub var`, and
/// reads the var back: its own entity goes up as far. With no target (gone, or
/// not running `Health`), it slides west instead.
const KEEPER: &str = r#"
script Keeper {
    var target: Entity? = none

    on spawn {
        target = world.spawn(script: "Health", at: .east * 0m)
    }

    on update {
        if let t = target {
            if let p: Entity with Health = t {
                p.Health.height += 1m
                entity.translation = .up * p.Health.height
                return
            }
        }
        entity.translate(by: .west * 1m)
    }
}
"#;

/// Hits its target twice in one run: the first hit despawns it, and the second
/// runs on a fresh copy of the script that is never kept.
const FINISHER: &str = r#"
script Finisher {
    var climbed = 0m

    on update {
        climbed += 1m
        entity.translation = .up * climbed
        for e in world.all(Health) {
            if let h = e.Health? {
                h.hit(by: 10)
                h.hit(by: 10)
            }
        }
    }
}
"#;

const STEP: Duration = Duration::from_millis(100);

fn app(scripts: &[(&str, &str)]) -> App {
    let compiled = compile(scripts).unwrap_or_else(|e| panic!("{e}"));
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, PatinaPlugin::new(compiled)))
        .insert_resource(TimeUpdateStrategy::ManualDuration(STEP));
    app
}

fn spawn(app: &mut App, scripts: &[&str]) -> Entity {
    app.world_mut()
        .spawn((Transform::default(), Scripts::new(scripts.iter().copied())))
        .id()
}

fn at(app: &App, e: Entity) -> Option<Vec3> {
    app.world().get::<Transform>(e).map(|t| t.translation)
}

#[test]
fn a_script_calls_every_entity_a_query_finds_and_the_call_runs_on_that_entity() {
    let mut app = app(&[("health.pta", HEALTH), ("turret.pta", TURRET)]);
    let a = spawn(&mut app, &["Health"]);
    let b = spawn(&mut app, &["Health"]);
    let turret = spawn(&mut app, &["Turret"]);
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(at(&app, a).map(|v| v.x), Some(3.0), "hit three times");
    assert_eq!(at(&app, b).map(|v| v.x), Some(3.0), "and b, on its own hp");
    assert_eq!(at(&app, turret), Some(Vec3::ZERO), "the turret never moved");
    app.update();
    assert!(app.world().get_entity(a).is_err(), "10 - 4 * 3 is below 0");
    assert!(app.world().get_entity(b).is_err());
    app.update();
    assert!(
        app.world().get_entity(turret).is_ok(),
        "nothing left to hit"
    );
}

#[test]
fn a_script_sets_and_reads_another_entitys_pub_var_through_a_spawned_handle() {
    let mut app = app(&[("health.pta", HEALTH), ("keeper.pta", KEEPER)]);
    let keeper = spawn(&mut app, &["Keeper"]);
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(at(&app, keeper).map(|v| v.y), Some(3.0), "read back 3 m");
    let world = app.world_mut();
    let targets: Vec<Vec3> = world
        .query::<(&Transform, &Scripts)>()
        .iter(world)
        .filter(|(_, s)| s.contains("Health"))
        .map(|(t, _)| t.translation)
        .collect();
    assert_eq!(targets.len(), 1, "spawned once");
    assert_eq!(targets[0].y, 3.0, "it stands at the height the keeper set");
}

#[test]
fn a_despawned_target_is_none() {
    let mut app = app(&[("health.pta", HEALTH), ("keeper.pta", KEEPER)]);
    let keeper = spawn(&mut app, &["Keeper"]);
    app.update();
    let target = {
        let world = app.world_mut();
        let mut q = world.query::<(Entity, &Scripts)>();
        let found: Vec<Entity> = q
            .iter(world)
            .filter(|(_, s)| s.contains("Health"))
            .map(|(e, _)| e)
            .collect();
        found[0]
    };
    app.world_mut().despawn(target);
    app.update();
    app.update();
    assert_eq!(
        at(&app, keeper),
        Some(Vec3::new(-2.0, 1.0, 0.0)),
        "lifted once, then slid west twice: the handle it kept is none"
    );
}

#[test]
fn a_target_without_the_script_is_none() {
    let mut app = app(&[("health.pta", HEALTH), ("keeper.pta", KEEPER)]);
    let keeper = spawn(&mut app, &["Keeper"]);
    app.update();
    let world = app.world_mut();
    let mut q = world.query::<&mut Scripts>();
    for mut scripts in q.iter_mut(world) {
        scripts.remove("Health");
    }
    app.update();
    assert_eq!(
        at(&app, keeper),
        Some(Vec3::new(-1.0, 1.0, 0.0)),
        "the entity is there, running no `Health`"
    );
}

#[test]
fn a_call_on_a_target_gone_since_it_was_checked_runs_and_keeps_nothing() {
    let mut app = app(&[("health.pta", HEALTH), ("finisher.pta", FINISHER)]);
    let target = spawn(&mut app, &["Health"]);
    let finisher = spawn(&mut app, &["Finisher"]);
    app.update();
    assert!(app.world().get_entity(target).is_err(), "the first hit");
    app.update();
    assert_eq!(
        at(&app, finisher).map(|v| v.y),
        Some(2.0),
        "the second hit didn't stop the run, and the finisher kept its vars"
    );
}
