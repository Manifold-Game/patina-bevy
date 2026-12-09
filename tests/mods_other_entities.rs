//! A script reaching another mod's script on another entity: found with
//! `world.all`, checked with `?` and `with`, called and written through, kept in a
//! var, and waited on, in the order the net host and the toy runs them (the core's
//! `conformance/net/mods_wait_event`). An entity that has gone, or doesn't run the
//! script, is `none`, never a trap.

mod support;

use bevy::prelude::*;
use patina_bevy::{PatinaPlugin, PatinaWorld};
use support::{app_of, frames, mods, spawn};

/// Rings on its own: at its fourth and sixth frame after the frames it is
/// delayed by. A ring raises `rang`, which another mod may hear or wait for.
const BELLS: &str = r#"
pub script Bell {
    pub var rung = 0
    var shift = 0
    var frame = 0
    pub event rang(times: int)

    pub fn delay(by: int) {
        shift = by
    }

    pub fn ring(times: int) -> int {
        rung += times
        emit rang(times: times)
        return rung
    }

    pub fn toll(times: int) -> int {
        wait 0.2s
        rung += times
        return rung
    }

    fn report() -> int => rung

    on update {
        frame += 1
        if frame == 4 + shift {
            emit rang(times: 40 + frame)
        }
        if frame == 6 + shift {
            emit rang(times: 60 + frame)
        }
    }
}
"#;

/// Of a mod that uses `bells`: finds every `Bell`, of whatever entity, rings each
/// through a handle, and rings one through a checked entity it kept, reading its
/// `pub var` back (only `bells` writes it).
const RINGERS: &str = r#"
script Ringer {
    var kept: Entity? = none

    on spawn {
        var n = 0
        for e in world.all(Bell) {
            n += 1
        }
        print("ringer finds {n} bells")
        kept = world.all(Bell)[1]
    }

    fn sweep() -> int {
        var total = 0
        for e in world.all(Bell) {
            if let b = e.Bell? {
                total += b.ring(2)
            }
        }
        return total
    }

    fn bump() -> int {
        if let k = kept {
            if let p: Entity with Bell = k {
                p.Bell.ring(10)
                return p.Bell.rung
            }
            return -1
        }
        return -2
    }
}
"#;

#[test]
fn another_mods_script_on_another_entity_is_found_called_and_written_through() {
    let m = mods(&[("bells", &[], BELLS), ("ringers", &["bells"], RINGERS)]);
    let mut app = app_of(&m, PatinaPlugin::DEFAULT_FUEL);
    let ringer = spawn(&mut app, &["Ringer"]);
    let _first = spawn(&mut app, &["Bell"]);
    let second = spawn(&mut app, &["Bell"]);
    assert_eq!(frames(&mut app, 1), ["1: ringer finds 2 bells"]);
    let world = app.world_mut();
    assert_eq!(world.run_script(ringer, "Ringer.sweep"), Ok(4));
    assert_eq!(world.run_script(ringer, "Ringer.bump"), Ok(12));
    assert_eq!(world.run_script(ringer, "Ringer.sweep"), Ok(4 + 14));
    world.despawn(second);
    // The kept entity has gone: `with Bell` is false, never a trap.
    assert_eq!(world.run_script(ringer, "Ringer.bump"), Ok(-1));
    assert_eq!(world.run_script(ringer, "Ringer.sweep"), Ok(6));
}

/// Of a mod that uses `bells`: waits for a ring of the bell on its own entity (a
/// need), and of the bells on two other entities (an entity value), the second
/// time as an arm of `wait first`.
const LAMPS: &str = r#"
script Lamp {
    needs bell: Bell
    var heard = 0

    fn here() {
        print("lamp waits on its own entity")
        let t = wait bell.rang
        heard += t
        print("lamp heard {t} on its own entity")
    }

    fn far(at: int) {
        let all = world.all(Bell)
        if let b: Entity with Bell = all[at] {
            b.Bell.delay(at)
            print("lamp waits on bell {at + 1}")
            let t = wait b.Bell.rang ?? -1
            print("lamp heard {t} on bell {at + 1}")
            if t < 0 {
                return
            }
            let how = wait first {
                b.Bell.rang => 1
                0.5s => 2
            }
            print("lamp: bell {at + 1}'s race won by {how}")
        }
    }

    on spawn {
        start here()
        start far(1)
        start far(2)
    }

    fn report() -> int => heard
}
"#;

#[test]
fn a_wait_for_another_mods_event_on_another_entity_ends_with_it_or_its_going() {
    let m = mods(&[("bells", &[], BELLS), ("lamps", &["bells"], LAMPS)]);
    let mut app = app_of(&m, PatinaPlugin::DEFAULT_FUEL);
    let lamp = spawn(&mut app, &["Bell", "Lamp"]);
    spawn(&mut app, &["Bell"]);
    let third = spawn(&mut app, &["Bell"]);
    let mut log = Vec::new();
    for f in 1..=12 {
        if f == 3 {
            app.world_mut().despawn(third);
        }
        log.extend(
            frames(&mut app, 1)
                .into_iter()
                .map(|l| format!("{f}{}", &l[1..])),
        );
    }
    // The core's `conformance/net/mods_wait_event`, a frame for a beat.
    assert_eq!(
        log,
        [
            "1: lamp waits on its own entity",
            "1: lamp waits on bell 2",
            "1: lamp waits on bell 3",
            "3: lamp heard -1 on bell 3",
            "4: lamp heard 44 on its own entity",
            "5: lamp heard 45 on bell 2",
            "7: lamp: bell 2's race won by 1",
        ]
    );
    assert_eq!(app.world_mut().run_script(lamp, "Lamp.report"), Ok(44));
}

/// Of a mod that uses `bells`: tolls the first two `Bell`s through handles, one
/// after the other. `toll` waits, so each call pauses the started `tolls` until it
/// returns.
const TOLLERS: &str = r#"
script Toller {
    on spawn {
        start tolls()
    }

    fn tolls() {
        let all = world.all(Bell)
        if let e = all[0] {
            if let b = e.Bell? {
                let r = b.toll(5)
                print("tolled the first bell to {r}")
            }
        }
        if let e = all[1] {
            if let b = e.Bell? {
                let r = b.toll(7)
                print("tolled the second bell to {r}")
            }
        }
        print("tolls done")
    }
}
"#;

#[test]
fn a_call_that_waits_on_another_mods_script_on_another_entity_pauses_its_caller() {
    let m = mods(&[("bells", &[], BELLS), ("tollers", &["bells"], TOLLERS)]);
    let mut app = app_of(&m, PatinaPlugin::DEFAULT_FUEL);
    spawn(&mut app, &["Toller"]);
    let first = spawn(&mut app, &["Bell"]);
    let second = spawn(&mut app, &["Bell"]);
    // Each toll pauses `tolls` until the bell's wait ends and its answer comes back.
    assert_eq!(
        frames(&mut app, 8),
        [
            "4: tolled the first bell to 5",
            "7: tolled the second bell to 7",
            "7: tolls done",
        ]
    );
    let world = app.world_mut();
    assert_eq!(world.run_script(first, "Bell.report"), Ok(5));
    assert_eq!(world.run_script(second, "Bell.report"), Ok(7));
}

/// Three mods with a `Bell`: the user's own, and a `pub` one in each of two mods
/// it uses. The name alone is its own; another mod's is named by that mod.
const USER: &str = r#"
script Bell {
    var x = 0
}

script User {
    on update {
        var own = 0
        for e in world.all(Bell) {
            own += 1
        }
        var rung = 0
        for e in world.all(bells.Bell) {
            rung += 1
        }
        var chimed = 0
        var both = 0
        for e in world.all(chimes.Bell) {
            if let c: Entity with chimes.Bell = e {
                chimed += 1
            }
            if let b: Entity with bells.Bell = e {
                both += 1
            }
        }
        print("own {own}, bells {rung}, chimes {chimed}, both {both}")
    }
}
"#;

const CHIMES: &str = r#"
pub script Bell {
    pub var rung = 5
}
"#;

#[test]
fn a_script_of_the_callers_own_mod_or_of_a_mod_it_names_answers_a_name() {
    let m = mods(&[
        ("bells", &[], BELLS),
        ("chimes", &[], CHIMES),
        ("user", &["bells", "chimes"], USER),
    ]);
    let mut app = app_of(&m, PatinaPlugin::DEFAULT_FUEL);
    spawn(&mut app, &["User", "user::Bell"]);
    spawn(&mut app, &["bells::Bell", "chimes::Bell"]);
    spawn(&mut app, &["chimes::Bell"]);
    assert_eq!(frames(&mut app, 1), ["1: own 1, bells 1, chimes 2, both 1"]);
}
