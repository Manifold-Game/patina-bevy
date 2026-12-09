//! `random(…)`: the plugin's seeded draws, the same for the same seed.

mod support;

use bevy::prelude::*;
use patina_bevy::PatinaPlugin;
use support::{app_of, frames, one_mod, spawn};

/// Draws a die, a quantity and an item each frame.
const ROLLER: &str = r#"
script Roller {
    on update {
        let die = random(in: 1..6)
        let far = random(in: 0m..2m)
        let letters = ["a", "b", "c"]
        let pick = random(from: letters)
        if die < 1 || die > 6 || far < 0m || far > 2m {
            print("out of range")
        }
        print("{die} {round(far / 1cm)} {pick}")
    }
}
"#;

/// What `frames` frames of a roller on each of two entities draw, seeded `seed`.
fn rolls(seed: u64, frames_: usize) -> Vec<String> {
    let game = one_mod("game", &[("roller.pta", ROLLER)]);
    let mut app = App::new();
    let set = patina_bevy::build(&[game]).unwrap_or_else(|e| panic!("{e}"));
    app.add_plugins((MinimalPlugins, PatinaPlugin::new(set).with_seed(seed)));
    spawn(&mut app, &["Roller"]);
    spawn(&mut app, &["Roller"]);
    frames(&mut app, frames_)
}

#[test]
fn the_same_seed_draws_the_same_numbers_and_another_seed_others() {
    let first = rolls(7, 20);
    assert_eq!(first.len(), 40);
    assert!(
        !first.iter().any(|l| l.contains("out of range")),
        "{first:?}"
    );
    assert_eq!(rolls(7, 20), first);
    assert_ne!(rolls(8, 20), first);
    // Every face comes up, and nothing else.
    let faces: std::collections::BTreeSet<&str> =
        first.iter().filter_map(|l| l.split(' ').nth(1)).collect();
    assert_eq!(
        faces.into_iter().collect::<Vec<_>>(),
        ["1", "2", "3", "4", "5", "6"]
    );
}

#[test]
fn the_default_seed_draws_the_same_each_run() {
    let game = || one_mod("game", &[("roller.pta", ROLLER)]);
    let run = || {
        let mut app = app_of(&[game()], PatinaPlugin::DEFAULT_FUEL);
        spawn(&mut app, &["Roller"]);
        frames(&mut app, 5)
    };
    assert_eq!(run(), run());
    assert_eq!(rolls(PatinaPlugin::DEFAULT_SEED, 5).len(), 10);
}
