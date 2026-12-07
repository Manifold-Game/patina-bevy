//! The Bevy host's bundle loads, and scripts written in its words compile.

const SPINNER: &str = include_str!("../examples/scripts/spinner.pta");
const MOVER: &str = include_str!("../examples/scripts/mover.pta");

#[test]
fn the_examples_compile() {
    let compiled = patina_bevy::compile(&[("spinner.pta", SPINNER), ("mover.pta", MOVER)])
        .unwrap_or_else(|e| panic!("{e}"));
    let names: Vec<&str> = compiled.scripts().iter().map(|s| s.name.as_str()).collect();
    assert_eq!(
        names,
        ["Mover", "Spinner"],
        "in the order of the files' paths"
    );
    let spinner = compiled.script("Spinner").expect("Spinner");
    assert_eq!(spinner.on_update.as_deref(), Some("Spinner.update"));
    assert_eq!(spinner.on_spawn, None);
    let mover = compiled.script("Mover").expect("Mover");
    assert_eq!(mover.on_spawn.as_deref(), Some("Mover.spawn"));
}
