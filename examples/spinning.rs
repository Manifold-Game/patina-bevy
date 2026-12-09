//! A window with three cubes: one turned by the `Spinner` script, one slid away and
//! removed by `Mover`, both of the mod `game`, and one the arrow keys steer, by the
//! script of a second mod, `controls`, written here as a string.
//!
//! ```text
//! cargo run --example spinning --features window
//! ```

use bevy::prelude::*;
use patina_bevy::{PatinaMod, PatinaPlugin, Scripts, build};

const STEER: &str = r#"
script Steer {
    let speed = 3m/s

    on update {
        if keys.pressed(key: .arrow_left) {
            entity.translation += .west * (speed * time.delta)
        }
        if keys.pressed(key: .arrow_right) {
            entity.translation += .east * (speed * time.delta)
        }
    }
}
"#;

fn main() {
    let game = PatinaMod::new("game", "0.1.0")
        .expect("a mod's name")
        .script("spinner.pta", include_str!("scripts/spinner.pta"))
        .script("mover.pta", include_str!("scripts/mover.pta"));
    let controls = PatinaMod::new("controls", "0.1.0")
        .expect("a mod's name")
        .script("steer.pta", STEER);
    let mods = build(&[game, controls]).unwrap_or_else(|e| panic!("{e}"));
    App::new()
        .add_plugins((DefaultPlugins, PatinaPlugin::new(mods)))
        .add_systems(Startup, scene)
        .run();
}

fn scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let cube = meshes.add(Cuboid::new(1.0, 1.0, 1.0));
    let cubes = [
        (
            "Spinner",
            Color::srgb(0.8, 0.6, 0.2),
            Vec3::new(-2.0, 0.0, 0.0),
        ),
        ("Mover", Color::srgb(0.3, 0.6, 0.4), Vec3::ZERO),
        (
            "Steer",
            Color::srgb(0.4, 0.4, 0.8),
            Vec3::new(0.0, -2.0, 0.0),
        ),
    ];
    for (script, color, at) in cubes {
        commands.spawn((
            Mesh3d(cube.clone()),
            MeshMaterial3d(materials.add(StandardMaterial::from(color))),
            Transform::from_translation(at),
            Scripts::new([script]),
        ));
    }
    commands.spawn((
        PointLight {
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(4.0, 8.0, 4.0),
    ));
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(0.0, 3.0, 10.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));
}
