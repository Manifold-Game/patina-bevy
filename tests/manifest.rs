//! A mod's manifest, `mod.toml`: its name, version and dependencies read and checked,
//! and the order a set of mods loads in, or why it can't.

mod support;

use patina_bevy::{Manifest, build};
use support::{mods, one_mod};

#[test]
fn a_manifest_reads_its_package_and_dependencies() {
    let m = Manifest::read(
        "[package]\nname = \"door\"\nversion = \"1.2.0\"\n\n[deps]\nbelts = \"0.2\"\nlamps = { version = \">=1, <3\", optional = true }\n",
    )
    .expect("reads");
    assert_eq!(m.name, "door");
    assert_eq!(m.version.to_string(), "1.2.0");
    let belts = m.dep("belts").expect("belts");
    assert!(!belts.optional && belts.version.to_string() == "^0.2");
    let lamps = m.dep("lamps").expect("lamps");
    assert!(lamps.optional);
    assert_eq!(
        m.deps_by_name().into_iter().collect::<Vec<_>>(),
        [("belts".to_string(), false), ("lamps".to_string(), true)]
    );
}

#[test]
fn a_manifest_that_is_wrong_says_why() {
    for (text, why) in [
        ("[package]\nname = \"Door\"\nversion = \"1.0.0\"\n", "name"),
        ("[package]\nname = \"door\"\nversion = \"one\"\n", "version"),
        (
            "[package]\nname = \"door\"\nversion = \"1.0.0\"\ncolour = 1\n",
            "colour",
        ),
        (
            "[package]\nname = \"door\"\nversion = \"1.0.0\"\n[deps]\ndoor = \"1\"\n",
            "itself",
        ),
        (
            "[package]\nname = \"door\"\nversion = \"1.0.0\"\n[deps]\nbelts = \"soon\"\n",
            "belts",
        ),
    ] {
        let e = Manifest::read(text).expect_err(text);
        assert!(e.to_string().contains(why), "{text}: {e}");
    }
}

const A: &str = "pub script A {\n    pub fn n() -> int => 1\n}\n";

#[test]
fn a_set_that_cannot_load_is_refused_with_every_reason() {
    let missing = mods(&[("door", &["belts"], A)]);
    let e = build(&missing).expect_err("belts isn't there");
    assert!(e.errors[0].contains("needs `belts`"), "{e}");

    let old = one_mod("belts", &[("a.pta", A)]);
    let door = one_mod("door", &[("b.pta", "script B {\n}\n")])
        .uses("belts", "2")
        .expect("dependency");
    let e = build(&[old, door]).expect_err("belts 0.1.0 isn't 2");
    assert!(e.errors[0].contains("needs `belts` ^2"), "{e}");

    let cycle = mods(&[("a", &["b"], A), ("b", &["c"], A), ("c", &["a"], A)]);
    let e = build(&cycle).expect_err("a cycle");
    assert!(e.to_string().contains("a -> b -> c -> a"), "{e}");

    let twice = vec![one_mod("a", &[("a.pta", A)]), one_mod("a", &[("a.pta", A)])];
    assert!(build(&twice).is_err());

    let empty = one_mod("empty", &[]);
    assert!(
        build(&[empty]).is_err(),
        "a mod with no scripts and no interface"
    );
}

#[test]
fn an_optional_dependency_left_out_is_no_reason_to_refuse() {
    let m = mods(&[("door", &["lamps?"], "script B {\n}\n")]);
    assert!(build(&m).is_ok());
}
