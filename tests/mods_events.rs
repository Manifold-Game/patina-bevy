//! Mods' events and paused calls across mods: a `pub` event heard by the other mods'
//! scripts on its entity, a private one only by its own mod's; a function of
//! another mod that waits, its caller's paused call resumed with its answer; a wait
//! for an event of another entity's script, ended by the event or by the entity
//! going; and a wait for an event of another mod's script on its own entity. Each
//! program is one of the core's (`conformance/mods/`, `conformance/net/`), its
//! scripts on entities.

mod support;

use bevy::prelude::*;
use patina_bevy::{PatinaPlugin, PatinaWorld, build};
use support::{app_of, frames, lines, mods, spawn};

const BELT: &str = r#"
pub script Belt {
    pub var moved = 0
    pub event carried(load: int, by: string)

    pub fn carry(load: int) -> int {
        moved += load
        emit carried(load: load, by: "a call")
        print("belt carries {load}")
        return moved
    }

    on carried(load: int, by: string) {
        print("belt heard itself carry {load}")
    }

    on spawn {
        emit carried(load: 1, by: "the start")
    }
}
"#;

const LAMP: &str = r#"
pub script Lamp {
    needs belt: Belt
    pub event lit(times: int)

    on belt.carried(load: int, by: string) {
        print("lamp lights for {load}")
        emit lit(times: load)
    }
}
"#;

const DOOR: &str = r#"
script Door {
    needs belt: Belt
    needs lamp: Lamp
    var heard = 0

    on spawn {
        print("door starts")
        belt.carry(3)
        print("door started")
    }

    on belt.carried(load: int, by: string) {
        heard += load
        print("door heard {by} carry {load}; the belt has moved {belt.moved}")
    }

    on lamp.lit(times: int) {
        print("door saw the lamp light {times}")
    }

    fn report() -> int => heard
}
"#;

#[test]
fn another_mods_event_is_heard_after_the_run_that_raised_it_in_load_order() {
    let m = mods(&[
        ("belts", &[], BELT),
        ("lamps", &["belts"], LAMP),
        ("door", &["belts", "lamps"], DOOR),
    ]);
    let mut app = app_of(&m, PatinaPlugin::DEFAULT_FUEL);
    let e = spawn(&mut app, &["Belt", "Lamp", "Door"]);
    app.update();
    let heard = app.world_mut().run_script(e, "Door.report");
    assert_eq!(
        lines(&mut app),
        [
            "belt heard itself carry 1",
            "lamp lights for 1",
            "door heard the start carry 1; the belt has moved 0",
            "door saw the lamp light 1",
            "door starts",
            "belt carries 3",
            "door started",
            "belt heard itself carry 3",
            "lamp lights for 3",
            "door heard a call carry 3; the belt has moved 3",
            "door saw the lamp light 3",
        ]
    );
    assert_eq!(heard, Ok(4));
}

#[test]
fn an_event_is_heard_only_on_its_entity_by_mods_with_a_script_there() {
    let m = mods(&[("belts", &[], BELT), ("lamps", &["belts"], LAMP)]);
    let mut app = app_of(&m, PatinaPlugin::DEFAULT_FUEL);
    spawn(&mut app, &["Belt"]);
    spawn(&mut app, &["Belt", "Lamp"]);
    app.update();
    assert_eq!(
        lines(&mut app),
        [
            "belt heard itself carry 1",
            "belt heard itself carry 1",
            "lamp lights for 1"
        ]
    );
}

const WEIGHED: &str = r#"
pub script Belt {
    var moved = 0
    var checks = 0
    pub event carried(load: int)

    pub fn check() -> int {
        checks += 1
        return checks
    }

    on spawn {
        moved += 3
        emit carried(load: 3)
        emit carried(load: 4)
    }

    on carried(load: int) {
        checks += 10
        print("belt weighs {load}: {12 div (load - 4)}")
    }

    fn report() -> int => moved * 100 + checks
}
"#;

const GAUGE: &str = r#"
script Gauge {
    needs belt: Belt
    var read = 0

    on belt.carried(load: int) {
        read += load
        print("gauge check {belt.check()}")
        print("gauge reads {12 div (load - 3)}")
    }

    fn report() -> int => read
}
"#;

const COUNTER: &str = r#"
script Counter {
    needs belt: Belt
    var heard = 0

    on belt.carried(load: int) {
        heard += load
        print("counter hears {load}")
    }

    fn report() -> int => heard
}
"#;

#[test]
fn a_handler_that_faults_undoes_its_own_run_alone() {
    let m = mods(&[
        ("belts", &[], WEIGHED),
        ("gauges", &["belts"], GAUGE),
        ("counters", &["belts"], COUNTER),
    ]);
    let mut app = app_of(&m, PatinaPlugin::DEFAULT_FUEL);
    let e = spawn(&mut app, &["Belt", "Gauge", "Counter"]);
    app.update();
    assert_eq!(
        lines(&mut app),
        [
            // The gauge faults on the first, after its call into the belt.
            "belt weighs 3: -12",
            "gauge check 11",
            "counter hears 3",
            // The belt's own handler faults on the second.
            "gauge check 11",
            "gauge reads 12",
            "counter hears 4",
        ]
    );
    let world = app.world_mut();
    // What raised the events is kept, with the check of the gauge's one good run.
    assert_eq!(world.run_script(e, "Belt.report"), Ok(311));
    assert_eq!(world.run_script(e, "Gauge.report"), Ok(4));
    assert_eq!(world.run_script(e, "Counter.report"), Ok(7));
}

const ECHOES: &str = r#"
script Echo {
    var pings = 0
    event ping
    event pong

    on spawn {
        emit ping
    }

    on ping {
        pings += 1
        emit pong
    }

    on pong {
        emit ping
    }

    fn report() -> int => pings
}
"#;

/// Each handler's run ends, and has its own fuel, so only the plugin can stop them.
#[test]
fn events_that_raise_each_other_without_end_are_stopped() {
    let mut app = app_of(
        &mods(&[("echoes", &[], ECHOES)]),
        PatinaPlugin::DEFAULT_FUEL,
    );
    let e = spawn(&mut app, &["Echo"]);
    app.update();
    assert_eq!(app.world_mut().run_script(e, "Echo.report"), Ok(50_000));
}

const JAMS: &str = r#"
pub script Belt {
    event jammed(at: int)

    pub fn jam() {
        emit jammed(at: 7)
    }
}

script Watch {
    needs belt: Belt

    on belt.jammed(at: int) {
        print("the watch sees a jam at {at}")
    }
}
"#;

const JAM_POKER: &str = r#"
script Poker {
    needs belt: Belt

    on spawn {
        belt.jam()
    }
}
"#;

#[test]
fn a_private_event_is_heard_by_its_own_mod_alone() {
    let m = mods(&[("belts", &[], JAMS), ("poker", &["belts"], JAM_POKER)]);
    let mut app = app_of(&m, PatinaPlugin::DEFAULT_FUEL);
    spawn(&mut app, &["Belt", "Watch", "Poker"]);
    app.update();
    assert_eq!(lines(&mut app), ["the watch sees a jam at 7"]);

    let eavesdrop = r#"
script Ear {
    needs belt: Belt

    on belt.jammed(at: int) {
        print("heard")
    }
}
"#;
    let m = mods(&[("belts", &[], JAMS), ("ear", &["belts"], eavesdrop)]);
    let e = build(&m).expect_err("another mod can't name a private event");
    assert!(e.errors.iter().all(|e| e.starts_with("ear: ")), "{e}");
}

const HAUL: &str = r#"
pub script Belt {
    pub var moved = 0

    pub fn haul(load: int) -> int {
        print("belt hauls {load}")
        wait 0.2s
        moved += load
        print("belt hauled {load}")
        return moved
    }
}
"#;

const FETCH: &str = r#"
script Door {
    needs belt: Belt
    var got = 0

    fn fetch(load: int) {
        print("door asks for {load}")
        let total = belt.haul(load)
        got += total
        print("door got {total}")
    }

    on spawn {
        start fetch(3)
        start fetch(4)
    }

    fn report() -> int => got
}
"#;

#[test]
fn a_function_of_another_mod_that_waits_answers_its_callers_paused_call() {
    let m = mods(&[("belts", &[], HAUL), ("door", &["belts"], FETCH)]);
    let mut app = app_of(&m, PatinaPlugin::DEFAULT_FUEL);
    let e = spawn(&mut app, &["Belt", "Door"]);
    let t = frames(&mut app, 6);
    assert_eq!(
        t,
        [
            "1: door asks for 3",
            "1: door asks for 4",
            // The callee's task starts in its own run, after the caller's.
            "2: belt hauls 3",
            "2: belt hauls 4",
            "4: belt hauled 3",
            "4: belt hauled 4",
            "4: door got 3",
            "4: door got 7",
        ]
    );
    assert_eq!(app.world_mut().run_script(e, "Door.report"), Ok(10));
}

const SLOW_HAUL: &str = r#"
pub script Belt {
    pub var moved = 0

    pub fn haul(load: int) -> int {
        wait 0.3s
        moved += load
        print("belt hauled {load}")
        return moved
    }
}
"#;

const CANCEL: &str = r#"
script Door {
    needs belt: Belt
    var got = 0
    var asking = 0

    fn fetch(load: int) {
        defer {
            print("door stops asking")
        }
        got = belt.haul(load)
        print("door got {got}")
    }

    on spawn {
        let t = start fetch(3)
        asking = 1
        start later(t)
    }

    fn later(t: Task) {
        wait 0.1s
        t.cancel()
        print("door cancels")
    }

    fn report() -> int => got + asking
}
"#;

#[test]
fn a_cancelled_caller_stops_waiting_and_the_callee_finishes_alone() {
    let m = mods(&[("belts", &[], SLOW_HAUL), ("door", &["belts"], CANCEL)]);
    let mut app = app_of(&m, PatinaPlugin::DEFAULT_FUEL);
    let e = spawn(&mut app, &["Belt", "Door"]);
    let t = frames(&mut app, 7);
    assert_eq!(
        t,
        [
            "2: door cancels",
            "3: door stops asking",
            "5: belt hauled 3"
        ]
    );
    assert_eq!(app.world_mut().run_script(e, "Door.report"), Ok(1));
}

const NAMED: &str = r#"
pub trait Named {
    fn name() -> string
}

pub script Panel: Named {
    fn name() -> string => "panel"

    fn later() {
        let all = world.all(Named)
        wait 0.5s
        for n in all {
            print("{n.name()}")
        }
    }

    on spawn {
        start later()
    }
}
"#;

const NAMED_BULB: &str = r#"
pub script Bulb: Named {
    fn name() -> string => "bulb"
}
"#;

#[test]
fn things_kept_across_a_wait_are_called_through_after_it() {
    let m = mods(&[("lamps", &[], NAMED), ("bulbs", &["lamps"], NAMED_BULB)]);
    let mut app = app_of(&m, PatinaPlugin::DEFAULT_FUEL);
    spawn(&mut app, &["Panel", "Bulb"]);
    assert_eq!(frames(&mut app, 8), ["6: panel", "6: bulb"]);
}

const DOORS: &str = r#"
pub script Door {
    var frame = 0
    pub event opened(by: int)

    on update {
        frame += 1
        if frame == 5 {
            emit opened(by: frame)
        }
    }
}
"#;

const GUARD: &str = r#"
script Guard {
    var seen = 0

    fn watch(i: int) {
        let found = world.all(Door)
        if let d: Entity with Door = found[i] {
            print("guard {i} waits")
            let by = wait d.Door.opened ?? -1
            seen += by
            print("guard {i} saw {by}")
        }
    }

    on spawn {
        start watch(0)
        start watch(1)
    }

    fn report() -> int => seen
}
"#;

#[test]
fn a_wait_for_another_entitys_event_ends_with_its_event_or_its_going() {
    // The guard is the doors mod's own: another mod's script can't yet find a
    // script of the doors mod on another entity (`world.all(Door)` finds the
    // calling mod's scripts), so it can't name one to wait on.
    let both = format!(
        "{DOORS}
{GUARD}"
    );
    let m = mods(&[("doors", &[], both.as_str())]);
    let mut app = app_of(&m, PatinaPlugin::DEFAULT_FUEL);
    let guard = spawn(&mut app, &["Guard"]);
    spawn(&mut app, &["Door"]);
    let leaving = spawn(&mut app, &["Door"]);
    let mut t = frames(&mut app, 2);
    app.world_mut().despawn(leaving);
    t.extend(frames(&mut app, 5).into_iter().map(|l| format!("+{l}")));
    assert_eq!(
        t,
        [
            "1: guard 0 waits",
            "1: guard 1 waits",
            "+1: guard 1 saw -1",
            "+3: guard 0 saw 5"
        ]
    );
    assert_eq!(app.world_mut().run_script(guard, "Guard.report"), Ok(4));
}

const WATCHER: &str = r#"
script Watcher {
    needs belt: Belt
    var seen = 0

    fn watch() {
        let first = wait belt.carried
        seen += first.load
        print("the watcher sees {first.load} by {first.by}")
        let how = wait first {
            belt.carried => 1
            1s => 2
        }
        print("the race is won by {how}")
        belt.carry(4)
        let after = wait belt.carried
        seen += after.load
        print("after its own carry, {after.load} by {after.by}")
    }

    on spawn {
        start watch()
    }

    fn report() -> int => seen
}
"#;

const POKER: &str = r#"
pub script Poker {
    needs belt: Belt
    var frame = 0

    on update {
        frame += 1
        if frame == 3 {
            belt.carry(2)
        }
    }
}
"#;

#[test]
fn a_wait_for_another_mods_event_on_its_own_entity_takes_its_values() {
    let m = mods(&[
        ("belts", &[], BELT),
        ("pokers", &["belts"], POKER),
        ("watchers", &["belts"], WATCHER),
    ]);
    let mut app = app_of(&m, PatinaPlugin::DEFAULT_FUEL);
    let e = spawn(&mut app, &["Belt", "Poker", "Watcher"]);
    let t = frames(&mut app, 20);
    assert_eq!(
        t,
        [
            "1: belt heard itself carry 1",
            "3: belt carries 2",
            "3: belt heard itself carry 2",
            "3: the watcher sees 2 by a call",
            "13: the race is won by 2",
            "13: belt carries 4",
            "13: belt heard itself carry 4",
            // Sent after the watcher's run, so taken at its next resume.
            "14: after its own carry, 4 by a call",
        ]
    );
    assert_eq!(app.world_mut().run_script(e, "Watcher.report"), Ok(6));
}
