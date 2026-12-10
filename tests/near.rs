//! Finding by distance: `world.all(Unit, within:, of:)` and the same of a trait,
//! measured between translations, nearest first.

mod support;

use bevy::prelude::*;
use patina_bevy::{PatinaPlugin, Scripts};
use support::{app_of, frames, mods, one_mod};

/// Says where each `Mark` within four metres of its own entity stands, nearest
/// first.
const SEEKER: &str = r#"
script Mark {
    var x = 0
}

script Seeker {
    on update {
        for e in world.all(Mark, within: 4m, of: entity.translation) {
            print("a mark at {round(e.translation.x / 1m)}")
        }
    }
}
"#;

/// A new entity at `x` metres along X running `scripts`.
fn at(app: &mut App, x: f32, scripts: &[&str]) -> Entity {
    app.world_mut()
        .spawn((
            Transform::from_xyz(x, 0.0, 0.0),
            Scripts::new(scripts.iter().copied()),
        ))
        .id()
}

#[test]
fn a_search_by_distance_finds_the_scripts_within_it_nearest_first() {
    let mut app = app_of(
        &[one_mod("game", &[("main.pta", SEEKER)])],
        PatinaPlugin::DEFAULT_FUEL,
    );
    at(&mut app, 1.0, &["Seeker"]);
    for x in [7.0, 4.0, -2.0, 1.5, 5.0001, -3.0] {
        at(&mut app, x, &["Mark"]);
    }
    // No `Transform`: no place.
    app.world_mut().spawn(Scripts::new(["Mark"]));
    assert_eq!(
        frames(&mut app, 1),
        [
            "1: a mark at 2",
            "1: a mark at 4",
            "1: a mark at -2",
            "1: a mark at -3"
        ]
    );
}

const GLOWS: &str = r#"
pub trait Glows {
    fn glow() -> int
}

pub script Lamp: Glows {
    fn glow() -> int => 1
}

script Finder {
    on update {
        var lit = 0
        for g in world.all(Glows, within: 2m, of: entity.translation) {
            lit = lit * 10 + g.glow()
        }
        print("lit {lit}")
    }
}
"#;

const BULBS: &str = r#"
pub script Bulb: Glows {
    fn glow() -> int => 2
}
"#;

#[test]
fn a_search_by_distance_finds_another_mods_scripts_that_offer_a_trait() {
    let m = mods(&[("lamps", &[], GLOWS), ("bulbs", &["lamps"], BULBS)]);
    let mut app = app_of(&m, PatinaPlugin::DEFAULT_FUEL);
    at(&mut app, 0.0, &["Finder"]);
    at(&mut app, 1.5, &["Lamp", "Bulb"]);
    at(&mut app, -1.0, &["Bulb"]);
    at(&mut app, 3.0, &["Lamp"]);
    // The nearest entity's first; on each, the offering scripts in their mods' order.
    assert_eq!(frames(&mut app, 1), ["1: lit 212"]);
}
