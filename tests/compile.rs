//! The Bevy host's bundle loads, and scripts written in its words compile.

mod support;

use support::compile;

const SPINNER: &str = include_str!("../examples/scripts/spinner.pta");
const MOVER: &str = include_str!("../examples/scripts/mover.pta");

#[test]
fn the_examples_compile() {
    let compiled = compile(&[("spinner.pta", SPINNER), ("mover.pta", MOVER)])
        .unwrap_or_else(|e| panic!("{e}"));
    let game = compiled.get("game").expect("the mod");
    let names: Vec<&str> = game.scripts().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        ["Mover", "Spinner"],
        "in the order of the files' paths"
    );
    let (_, spinner) = compiled.script("Spinner").expect("Spinner");
    assert_eq!(spinner.on_update.as_deref(), Some("Spinner.update"));
    assert_eq!(spinner.on_spawn, None);
    let (_, mover) = compiled.script("game::Mover").expect("Mover");
    assert_eq!(mover.on_spawn.as_deref(), Some("Mover.spawn"));
}

/// The scripts in the README's code blocks that are whole `script` items.
fn readme_scripts() -> Vec<String> {
    let readme = include_str!("../README.md");
    readme
        .split("```")
        .skip(1)
        .step_by(2)
        .filter(|block| block.trim_start().starts_with("script "))
        .map(str::to_string)
        .collect()
}

#[test]
fn the_readmes_waiting_script_compiles() {
    let scripts = readme_scripts();
    let fuse = scripts
        .iter()
        .find(|s| s.contains("script Fuse"))
        .expect("the README's waiting example");
    let compiled = compile(&[("fuse.pta", fuse.as_str())]).unwrap_or_else(|e| panic!("{e}"));
    assert!(compiled.script("Fuse").is_some());
}

#[test]
fn the_readmes_other_entity_example_compiles() {
    let scripts = readme_scripts();
    let example = scripts
        .iter()
        .find(|s| s.contains("script Turret"))
        .expect("the README's example of another entity's scripts");
    let compiled = compile(&[("turret.pta", example.as_str())]).unwrap_or_else(|e| panic!("{e}"));
    assert!(compiled.script("Turret").is_some() && compiled.script("Health").is_some());
}

/// Finds every `Health` within 5 m: a generic host knows no entity's place (P0989).
const NEAR: &str = r#"
script Health {
    pub var hp = 10

    pub fn heal() {
        hp += 1
    }
}

script Healer {
    on update {
        for e in world.all(Health, within: 5m, of: entity.translation) {
            if let h = e.Health? {
                h.heal()
            }
        }
    }
}
"#;

#[test]
fn a_query_by_distance_is_refused_with_its_reason() {
    let e = compile(&[("near.pta", NEAR)]).expect_err("refused");
    // The checker refuses it where it is written, before the link would.
    assert_eq!(e.errors.len(), 1, "{e}");
    assert!(
        e.errors[0].starts_with("game: scripts/near.pta:12:18 P0989 ")
            && e.errors[0].contains("by distance"),
        "{e}"
    );
}
