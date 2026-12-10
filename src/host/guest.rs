//! The host's side of the module's own imports (`guest` in host.json): each mod's
//! script states on the entities' [`Scripts`], when its paused calls are due and
//! what they listen for, calls and events between mods, transactions, the seeded
//! draws, and what a run that faults says. Scripts never call these; the modules
//! do.

use bevy::prelude::{Entity, Transform, World};
use wasmtime::component::{Linker, LinkerInstance};
use wasmtime::{Error, Result, StoreContextMut};

use crate::Scripts;
use crate::runtime::state::{Answer, HostState, Sent, instance};

type Cx<'a> = StoreContextMut<'a, HostState>;

/// The entity a module names by its bits, when it is one.
pub(crate) fn entity(bits: u64) -> Option<Entity> {
    Entity::try_from_bits(bits)
}

/// The mod whose run is innermost, by name: a host call outside a run is a bug.
fn calling(s: &Cx<'_>) -> Result<String> {
    (s.data().calling_mod())
        .map(|m| m.name.clone())
        .ok_or_else(|| Error::msg("a host call outside a run"))
}

/// Answer the module's own imports in `linker`.
pub(crate) fn add_to_linker(linker: &mut Linker<HostState>) -> Result<()> {
    instance_fns(&mut linker.instance("patina:bevy/instances@0.1.0")?)?;
    task_fns(&mut linker.instance("patina:bevy/tasks@0.1.0")?)?;
    mod_fns(&mut linker.instance("patina:bevy/mods@0.1.0")?)?;
    transaction_fns(&mut linker.instance("patina:bevy/transactions@0.1.0")?)?;
    linker.instance("patina:bevy/faults@0.1.0")?.func_wrap(
        "fault",
        |mut s: Cx<'_>, (site, why): (Option<u32>, String)| {
            let h = s.data_mut();
            let said = match h.calling_mod() {
                Some(m) => m.sites.say(site, &why),
                None => why,
            };
            h.fault = Some(said);
            Ok(())
        },
    )?;
    linker.instance("patina:bevy/random@0.1.0")?.func_wrap(
        "draw",
        |mut s: Cx<'_>, (site, subject, low, high): (u64, u64, i64, i64)| {
            Ok((s.data_mut().dice.draw(site, subject, low, high),))
        },
    )?;
    Ok(())
}

/// The script `unit` the calling mod's module names ([`HostState::owner_of`]): its
/// mod's name, its own name, and whether it is the calling mod's. None when neither
/// that mod nor a mod it uses has it.
fn owner(s: &Cx<'_>, unit: &str) -> Result<Option<(String, String, bool)>> {
    let h = s.data();
    let (m, _) = h
        .calling()
        .ok_or_else(|| Error::msg("a host call outside a run"))?;
    Ok(h.owner_of(m, unit)
        .map(|(o, name)| (h.mods[o].name.clone(), name.to_string(), o == m)))
}

/// Each script's state, kept on its entity's [`Scripts`] under its mod and name:
/// the module asks for it when a run reaches the entity and hands it back when the
/// run changed it; `all` lists the entities that run a script, for
/// `world.all(Health)`.
///
/// A module names its own mod's scripts and, to find and check them
/// (`world.all(Door)`, `if let d: Entity with Door = e`), the `pub` scripts of the
/// mods it uses, each by its identity, `<mod>::<Script>` ([`HostState::owner_of`]).
/// It saves only its own. Another mod's script is
/// told only as there or not: its state is its own mod's, which the module reaches
/// through `mods.call`, never by its bytes.
fn instance_fns(i: &mut LinkerInstance<'_, HostState>) -> Result<()> {
    i.func_wrap("load", |mut s: Cx<'_>, (unit, e): (String, u64)| {
        let Some((owner, unit, own)) = owner(&s, &unit)? else {
            return Ok((None,));
        };
        let world = s.data_mut().world();
        let state = entity(e)
            .and_then(|e| world.get::<Scripts>(e))
            .and_then(|scripts| scripts.get(&owner, &unit))
            .map(|script| match own {
                true => script.state.clone(),
                false => Vec::new(),
            });
        Ok((state,))
    })?;
    i.func_wrap(
        "save",
        |mut s: Cx<'_>, (unit, e, state): (String, u64, Vec<u8>)| {
            let Some((module, unit, true)) = owner(&s, &unit)? else {
                return Ok(());
            };
            let Some(e) = entity(e) else {
                return Ok(());
            };
            // A script removed, or its entity despawned, keeps nothing.
            let world = s.data_mut().world();
            let Some(was) = world.get_mut::<Scripts>(e).and_then(|mut scripts| {
                Some(std::mem::replace(
                    &mut scripts.get_mut(&module, &unit)?.state,
                    state,
                ))
            }) else {
                return Ok(());
            };
            s.data_mut().journal.saved(e, &module, &unit, was);
            Ok(())
        },
    )?;
    i.func_wrap("all", |mut s: Cx<'_>, (unit,): (String,)| {
        let Some((owner, unit, _)) = owner(&s, &unit)? else {
            return Ok((Vec::new(),));
        };
        let world = s.data_mut().world();
        let handles = carriers(world, |scripts| scripts.get(&owner, &unit).is_some());
        Ok((handles
            .into_iter()
            .map(Entity::to_bits)
            .collect::<Vec<u64>>(),))
    })?;
    i.func_wrap(
        "near",
        |mut s: Cx<'_>, (unit, x, y, z, within): (String, f64, f64, f64, f64)| {
            let Some((owner, unit, _)) = owner(&s, &unit)? else {
                return Ok((Vec::new(),));
            };
            let world = s.data_mut().world();
            let all = carriers(world, |scripts| scripts.get(&owner, &unit).is_some());
            let near = nearest(world, all, [x, y, z], within);
            Ok((near.into_iter().map(Entity::to_bits).collect::<Vec<u64>>(),))
        },
    )?;
    Ok(())
}

/// Each of `found` whose translation is within `within` metres of `at`, nearest
/// first; those as near keep their order in `found`. An entity with no `Transform`
/// has no place, and is never near.
///
/// The place is the entity's `Transform`, as a script reads it
/// (`entity.translation`): a child's is its offset from its parent.
fn nearest(world: &World, found: Vec<Entity>, at: [f64; 3], within: f64) -> Vec<Entity> {
    let mut near: Vec<(f64, usize, Entity)> = (found.into_iter().enumerate())
        .filter_map(|(i, e)| {
            let t = world.get::<Transform>(e)?.translation;
            let d = [t.x as f64 - at[0], t.y as f64 - at[1], t.z as f64 - at[2]];
            let squared = d[0] * d[0] + d[1] * d[1] + d[2] * d[2];
            (squared <= within * within).then_some((squared, i, e))
        })
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    near.into_iter().map(|(_, _, e)| e).collect()
}

/// The entities that carry [`Scripts`] for which `keep` holds, in the order the
/// scripts run in: the order they were first seen carrying them, then their
/// indices'.
pub(crate) fn carriers(world: &mut World, keep: impl Fn(&Scripts) -> bool) -> Vec<Entity> {
    let mut query = world.query::<(Entity, &Scripts)>();
    let mut found: Vec<(u64, u32, Entity)> = query
        .iter(world)
        .filter(|(_, s)| keep(s))
        .map(|(e, s)| (s.seen, e.index_u32(), e))
        .collect();
    found.sort_by_key(|(seen, index, _)| (*seen, *index));
    found.into_iter().map(|(_, _, e)| e).collect()
}

/// When each mod's paused calls on an entity are next due, and the answers between
/// runs: kept on the entity's [`Scripts`], changed as part of the run's
/// transaction.
fn task_fns(i: &mut LinkerInstance<'_, HostState>) -> Result<()> {
    i.func_wrap("wake", |mut s: Cx<'_>, (e, at): (u64, i64)| {
        let module = calling(&s)?;
        let Some(e) = entity(e) else {
            return Ok(());
        };
        let world = s.data_mut().world();
        if let Some(mut scripts) = world.get_mut::<Scripts>(e) {
            let was = scripts.set_wake(&module, at);
            s.data_mut().journal.woke(e, &module, was);
        }
        Ok(())
    })?;
    i.func_wrap("send", |mut s: Cx<'_>, (key, payload): (u64, Vec<u8>)| {
        s.data_mut().outbox.push_back(Sent::Answer { key, payload });
        Ok(())
    })?;
    i.func_wrap("listen", |mut s: Cx<'_>, (e, keys): (u64, Vec<u64>)| {
        let module = calling(&s)?;
        let Some(e) = entity(e) else {
            return Ok(());
        };
        let world = s.data_mut().world();
        if let Some(mut scripts) = world.get_mut::<Scripts>(e) {
            let was = scripts.set_listening(&module, keys);
            s.data_mut().journal.listened(e, &module, was);
        }
        Ok(())
    })?;
    Ok(())
}

/// Calls between mods, routed by the router, what offers a trait (on every entity,
/// or near a place), which mods are loaded, and the events other mods hear.
fn mod_fns(i: &mut LinkerInstance<'_, HostState>) -> Result<()> {
    i.func_wrap("call", call)?;
    i.func_wrap("loaded", |s: Cx<'_>, (name,): (String,)| {
        Ok((s.data().router.loaded(&name),))
    })?;
    i.func_wrap("things", things)?;
    i.func_wrap("near", things_near)?;
    i.func_wrap(
        "raise",
        |mut s: Cx<'_>, (event, handle, payload): (u64, u64, Vec<u8>)| {
            let h = s.data_mut();
            let from = h.calling().map_or(0, |(m, _)| m);
            h.outbox.push_back(Sent::Raised {
                from,
                event,
                handle,
                payload,
            });
            Ok(())
        },
    )?;
    Ok(())
}

/// `mods.call`: routed to the mod that serves it, and served about the entity in
/// that mod's instance for the call's depth, a run of its own inside the caller's.
/// A call back into a mod's run on an entity in progress is refused: it traps the
/// caller.
fn call(
    mut s: Cx<'_>,
    (unit, function, handle, args): (u64, u64, u64, Vec<u8>),
) -> Result<(Answer,)> {
    let h = s.data_mut();
    let routed = h.router.route(unit, function, handle).map_err(Error::msg)?;
    // A default of the calling mod's own trait: it runs it itself, so the host
    // answers a failure of no bytes and enters nothing.
    if routed.not_served {
        return Ok((Err(Vec::new()),));
    }
    // A trait's default is served by the trait's mod, with the offering thing as its
    // receiver ahead of the call's arguments.
    let args = routed.args(&args);
    let (unit, function, target) = (routed.unit, routed.function, routed.module);
    h.router.enter(target, handle).map_err(Error::msg)?;
    let depth = h.router.depth();
    let e = instance(&mut s, target, depth - 1)?;
    let (answer,) = e.serve.call(&mut s, (unit, function, handle, args))?;
    s.data_mut().router.leave();
    Ok((answer,))
}

/// `mods.things`: each script that offers the trait `find` names, on the entity
/// `on` or on every entity, as its entity and its offer. Entities in the order
/// they run in; on each, the offering scripts in the order their mods load.
fn things(mut s: Cx<'_>, (find, on): (u64, Option<u64>)) -> Result<(Vec<(u64, u64)>,)> {
    let entities = match on {
        Some(bits) => entity(bits).into_iter().collect(),
        None => carriers(s.data_mut().world(), |_| true),
    };
    Ok((offered(&mut s, find, entities),))
}

/// `mods.near`: [`things`] on every entity within `within` metres of the place
/// `(x, y, z)` ([`nearest`]): the nearest entity's first.
fn things_near(
    mut s: Cx<'_>,
    (find, x, y, z, within): (u64, f64, f64, f64, f64),
) -> Result<(Vec<(u64, u64)>,)> {
    let world = s.data_mut().world();
    let all = carriers(world, |_| true);
    let near = nearest(world, all, [x, y, z], within);
    Ok((offered(&mut s, find, near),))
}

/// Each script on `entities` that offers the trait `find` names, as its entity and
/// its offer: the entities in their order, on each the offering scripts in the
/// order their mods load.
fn offered(s: &mut Cx<'_>, find: u64, entities: Vec<Entity>) -> Vec<(u64, u64)> {
    let h = s.data_mut();
    let mods = h.mods.clone();
    let offers = h.router.offers(find);
    let world = h.world();
    let mut rows = Vec::new();
    for e in entities {
        let Some(scripts) = world.get::<Scripts>(e) else {
            continue;
        };
        for &(m, offer) in &offers {
            let Some(info) = mods.get(m) else {
                continue;
            };
            let carried = (info.scripts.iter())
                .filter(|s| s.offer == offer)
                .any(|s| scripts.get(&info.name, &s.name).is_some());
            if carried {
                rows.push((e.to_bits(), offer));
            }
        }
    }
    rows
}

/// Every run is a transaction, and each call within it that can fail is one
/// inside it: one undone puts back the script states, wakes and keys it changed and
/// drops what it sent.
fn transaction_fns(i: &mut LinkerInstance<'_, HostState>) -> Result<()> {
    i.func_wrap("begin", |mut s: Cx<'_>, (): ()| {
        let h = s.data_mut();
        let sent = h.outbox.len();
        h.journal.begin(sent);
        Ok(())
    })?;
    i.func_wrap("end", |mut s: Cx<'_>, (keep,): (bool,)| {
        let h = s.data_mut();
        let mut journal = std::mem::take(&mut h.journal);
        let mut outbox = std::mem::take(&mut h.outbox);
        journal.end(keep, h.world(), &mut outbox);
        (h.journal, h.outbox) = (journal, outbox);
        Ok((keep,))
    })?;
    Ok(())
}
