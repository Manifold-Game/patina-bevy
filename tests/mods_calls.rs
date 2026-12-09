//! Mods calling each other on one entity: a dependency's `pub fn`s and `pub var`s,
//! failures undone in every mod a call reached, traits offered across mods, `if mod`
//! of an optional dependency, and a call back into a running mod refused. Each
//! program is one of the core's (`conformance/mods/`), its scripts on one entity.

mod support;

use bevy::prelude::*;
use patina_bevy::{PatinaMod, PatinaPlugin, PatinaWorld, build};
use support::{app_of, lines, mods, one_mod, spawn};

/// `mods` run on one entity carrying `scripts`, for `frames` frames: the lines
/// logged, then what `report` (a function of one script) gives.
fn transcript(mods: &[PatinaMod], scripts: &[&str], frames: usize, report: &str) -> Vec<String> {
    let mut app = app_of(mods, PatinaPlugin::DEFAULT_FUEL);
    let e = spawn(&mut app, scripts);
    for _ in 0..frames {
        app.update();
    }
    let answer = app.world_mut().run_script(e, report);
    let mut out = lines(&mut app);
    out.push(match answer {
        Ok(v) => format!("= {v}"),
        Err(why) => format!("! {why}"),
    });
    out
}

const BELT: &str = r#"
pub script Belt {
    pub var moved = 0

    pub fn carry(load: int) -> int {
        moved += load
        print("belt carries {load}")
        return moved
    }

    pub fn label(of: string) -> string => "belt of {of}"
}
"#;

const DOOR: &str = r#"
script Door {
    needs belt: Belt
    var total = 0

    on spawn {
        total = belt.carry(3)
        total = belt.carry(4)
        print(belt.label("seven"))
    }

    fn report() -> int {
        return total + belt.moved
    }
}
"#;

#[test]
fn a_call_into_another_mod_runs_on_its_state_and_keeps_it() {
    let m = mods(&[("belts", &[], BELT), ("door", &["belts"], DOOR)]);
    let t = transcript(&m, &["belts::Belt", "door::Door"], 1, "door::Door.report");
    assert_eq!(
        t,
        ["belt carries 3", "belt carries 4", "belt of seven", "= 14"]
    );
}

#[test]
fn mods_load_after_their_dependencies_whatever_order_they_are_given_in() {
    let m = mods(&[("door", &["belts"], DOOR), ("belts", &[], BELT)]);
    let set = build(&m).unwrap_or_else(|e| panic!("{e}"));
    let order: Vec<&str> = set.mods().iter().map(|m| m.name()).collect();
    assert_eq!(order, ["belts", "door"]);
    // A script is named bare when one mod has it.
    let t = transcript(&m, &["Belt", "Door"], 1, "Door.report");
    assert_eq!(t.last().map(String::as_str), Some("= 14"));
}

const BANK: &str = r#"
pub enum Short { broke }

pub script Bank {
    pub var cash = 5

    pub fn take(n: int) -> int fails Short {
        cash -= n
        print("bank takes {n}")
        if cash < 0 {
            fail .broke
        }
        return cash
    }
}
"#;

const SHOP: &str = r#"
script Shop {
    needs vault: Bank
    var bought = 0

    on spawn {
        let a = vault.take(3) ?? -1
        bought += 1
        let b = vault.take(4) ?? -1
        print("{a} {b}")
    }

    fn report() -> int {
        return vault.cash * 10 + bought
    }
}
"#;

#[test]
fn a_failed_call_into_another_mod_is_undone_alone() {
    let m = mods(&[("bank", &[], BANK), ("shop", &["bank"], SHOP)]);
    let t = transcript(&m, &["bank::Bank", "shop::Shop"], 1, "shop::Shop.report");
    assert_eq!(t, ["bank takes 3", "bank takes 4", "2 -1", "= 21"]);
}

const BUMPS: &str = r#"
pub script Bank {
    pub var n = 0
    pub event bumped(to: int)

    pub fn bump() {
        n += 1
        print("bank bumps to {n}")
        emit bumped(to: n)
    }
}
"#;

const CLERK: &str = r#"
script Clerk {
    needs vault: Bank

    on vault.bumped(to: int) {
        print("the clerk hears the bank at {to}")
    }
}
"#;

const GREEDY: &str = r#"
pub enum Bad { no }

script Shop {
    needs vault: Bank
    var mine = 0

    fn go() -> int fails Bad {
        mine += 1
        vault.bump()
        print("the bank is at {vault.n} inside")
        fail .no
    }

    on spawn {
        let x = go() ?? 0
        print("the bank is at {vault.n} after the failed call")
        vault.bump()
    }

    fn report() -> int => vault.n * 10 + mine
}
"#;

#[test]
fn a_caller_that_fails_after_a_call_undoes_the_callees_work_and_its_events() {
    let m = mods(&[
        ("bank", &[], BUMPS),
        ("clerk", &["bank"], CLERK),
        ("shop", &["bank"], GREEDY),
    ]);
    let t = transcript(
        &m,
        &["bank::Bank", "clerk::Clerk", "shop::Shop"],
        1,
        "shop::Shop.report",
    );
    assert_eq!(
        t,
        [
            "bank bumps to 1",
            "the bank is at 1 inside",
            "the bank is at 0 after the failed call",
            "bank bumps to 1",
            "the clerk hears the bank at 1",
            "= 10",
        ]
    );
}

const TALLY: &str = r#"
pub script Tally {
    pub var total = 0

    pub fn add(n: int) -> int {
        total += n
        print("tally adds {n}: {total}")
        return total
    }
}
"#;

const OVERFLOW: &str = r#"
script Shop {
    needs counter: Tally
    var big = 9223372036854775806

    on update {
        counter.add(5)
        big += 1
    }

    fn report() -> int => counter.add(0)
}
"#;

#[test]
fn a_run_that_faults_puts_back_what_the_mods_it_called_changed() {
    let m = mods(&[("tally", &[], TALLY), ("shop", &["tally"], OVERFLOW)]);
    let t = transcript(&m, &["tally::Tally", "shop::Shop"], 2, "shop::Shop.report");
    assert_eq!(
        t,
        [
            "tally adds 5: 5",
            "tally adds 5: 10",
            "tally adds 0: 5",
            "= 5"
        ]
    );
}

const PANEL: &str = r#"
pub trait Named {
    fn name() -> string
}

pub script Panel: Named {
    fn name() -> string => "panel"

    fn names() -> int {
        let all = world.all(Named)
        for n in all {
            print(n.name())
        }
        return all.count
    }
}
"#;

const BULBS: &str = r#"
pub script Bulb: Named {
    fn name() -> string => "bulb"
}

pub script Fuse: Named {
    fn name() -> string => "fuse"
}
"#;

#[test]
fn a_trait_finds_every_script_offering_it_across_mods_and_entities() {
    let m = mods(&[("lamps", &[], PANEL), ("bulbs", &["lamps"], BULBS)]);
    let mut app = app_of(&m, PatinaPlugin::DEFAULT_FUEL);
    let first = spawn(&mut app, &["Panel", "Bulb", "Fuse"]);
    let _second = spawn(&mut app, &["Fuse"]);
    app.update();
    let found = app.world_mut().run_script(first, "lamps::Panel.names");
    assert_eq!(found, Ok(4));
    // Entities in the order they run; on each, its scripts in their mods' order.
    assert_eq!(lines(&mut app), ["panel", "bulb", "fuse", "fuse"]);
}

const GLOWS: &str = r#"
pub trait Glows {
    fn glow(power: int) -> int acts
}

pub script Lamp: Glows {
    var lit = 0

    fn glow(power: int) -> int acts {
        lit += power
        return lit
    }
}

script Counter {
    fn count() -> int {
        var sum = 0
        for g in world.all(Glows) {
            sum += g.glow(2)
        }
        for g in world.all(Glows) {
            sum += g.glow(1)
        }
        return sum
    }
}
"#;

const GLOWING_BULB: &str = r#"
pub script Bulb: Glows {
    var lit = 10

    fn glow(power: int) -> int acts {
        lit += power * 3
        print("bulb glows {lit}")
        return lit
    }
}
"#;

#[test]
fn a_call_through_a_trait_reaches_a_mod_that_does_not_depend_on_the_caller() {
    let m = mods(&[("lamps", &[], GLOWS), ("bulbs", &["lamps"], GLOWING_BULB)]);
    let t = transcript(
        &m,
        &["lamps::Lamp", "bulbs::Bulb", "lamps::Counter"],
        1,
        "lamps::Counter.count",
    );
    assert_eq!(t, ["bulb glows 16", "bulb glows 19", "= 40"]);
}

const LAMP: &str = r#"
pub script Lamp {
    pub fn lit() -> int => 1
}
"#;

const SPEED: &str = r#"
pub script Belt {
    pub fn speed() -> int => 2
}
"#;

const WHICH: &str = r#"
script App {
    fn which() -> int {
        var n = 0
        if mod lamps {
            print("lamps are here")
            n += 10
        }
        if mod belts {
            print("belts are here")
            n += 1
        }
        return n
    }
}
"#;

#[test]
fn if_mod_asks_whether_an_optional_dependency_is_loaded() {
    let lamps = one_mod("lamps", &[("lamp.pta", LAMP)]);
    let lamp_face = build(std::slice::from_ref(&lamps))
        .unwrap_or_else(|e| panic!("{e}"))
        .mods()[0]
        .interface_text();
    let app_mod = mods(&[("app", &["lamps?", "belts?"], WHICH)])
        .remove(0)
        .dep_interface("lamps", lamp_face);
    let belts = one_mod("belts", &[("belt.pta", SPEED)]);
    let t = transcript(&[app_mod, belts], &["app::App"], 1, "app::App.which");
    assert_eq!(t, ["belts are here", "= 1"]);
}

#[test]
fn an_optional_dependency_left_out_without_its_interface_refuses_only_its_names() {
    let uses_lamp = r#"
script App {
    fn speed(lamp: lamps.Lamp) -> int {
        return 1
    }
}
"#;
    let asks = r#"
script App {
    fn which() -> int {
        if mod lamps {
            return 1
        }
        return 0
    }
}
"#;
    let bare = mods(&[("app", &["lamps?"], asks)]);
    if let Err(e) = build(&bare) {
        panic!("`if mod` alone needs no interface: {e}");
    }
    let naming = mods(&[("app", &["lamps?"], uses_lamp)]);
    let e = build(&naming).expect_err("its names are unknown");
    assert_eq!(e.errors.len(), 1, "{e}");
    assert!(e.errors[0].contains("P0233"), "{e}");
}

const PINGS: &str = r#"
pub trait Pings {
    fn ping() -> int
}

pub script Belt {
    pub var carried = 0

    pub fn carry() -> int {
        carried += 1
        var n = 0
        for p in world.all(Pings) {
            n += p.ping()
        }
        return n
    }
}
"#;

const PINGED: &str = r#"
pub script Door: Pings {
    needs belt: Belt
    var started = 0

    fn ping() -> int => 1

    on spawn {
        started += 1
        print("door starts")
        print("{belt.carry()}")
    }

    fn total() -> int => started * 10 + belt.carried
}
"#;

#[test]
fn a_call_back_into_a_running_mod_traps_and_the_run_keeps_nothing() {
    let m = mods(&[("belts", &[], PINGS), ("door", &["belts"], PINGED)]);
    let t = transcript(&m, &["belts::Belt", "door::Door"], 1, "door::Door.total");
    assert_eq!(t, ["door starts", "= 0"]);
}

#[test]
fn a_call_into_a_mod_the_manifest_does_not_declare_is_refused_before_anything_runs() {
    let undeclared = one_mod("door", &[("door.pta", DOOR)]);
    let m = vec![one_mod("belts", &[("belt.pta", BELT)]), undeclared];
    let e = build(&m).expect_err("door doesn't declare belts");
    assert!(
        e.errors.iter().any(|e| e.starts_with("door: ")),
        "the refusal names the mod: {e}"
    );
}
