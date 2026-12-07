//! The host's side of `wit/bevy.wit`: each function a script's component imports,
//! answered from the Bevy world the running system holds.
//!
//! To give scripts a new member, add its function to the WIT, name it in
//! `host.json`'s `types`, declare it in `bevy.pta`, and answer it here with one
//! `func_wrap` (the README walks through one).

use std::ptr::NonNull;

use bevy::input::ButtonInput;
use bevy::input::keyboard::KeyCode;
use bevy::math::{Quat, Vec3};
use bevy::prelude::{Entity, Transform, World};
use bevy::time::Time;
use wasmtime::Result;
use wasmtime::StoreContextMut;
use wasmtime::component::{ComponentType, Lift, Linker, LinkerInstance, Lower};

use crate::Scripts;

/// What a script's host calls reach: the world, while a run holds it, and each
/// script state the run saved over, as it was.
#[derive(Default)]
pub(crate) struct HostState {
    world: WorldAccess,
    saved_over: Vec<Before>,
}

/// A script's state as it was before a run first saved over it: put back if the
/// run fails, so a failed run leaves no script's vars changed, the running entity's
/// or another's it called.
pub(crate) struct Before {
    entity: Entity,
    unit: String,
    state: Vec<u8>,
}

impl Before {
    /// Put the state back, when the entity still runs the script.
    pub(crate) fn restore(self, world: &mut World) {
        if let Some(mut scripts) = world.get_mut::<Scripts>(self.entity)
            && let Some(script) = scripts.get_mut(&self.unit)
        {
            script.state = self.state;
        }
    }
}

/// The world, for the length of one run: set by [`HostState::lend`] from the
/// `&mut World` of the exclusive system that runs scripts, and cleared before that
/// system goes on.
#[derive(Default)]
struct WorldAccess(Option<NonNull<World>>);

// SAFETY: the pointer is set only while one call into the component runs, on the
// thread of the system that holds the world exclusively, and is cleared before the
// system touches the world again; no other thread ever reads it.
unsafe impl Send for WorldAccess {}
// SAFETY: as for `Send`: it is never read from two threads.
unsafe impl Sync for WorldAccess {}

impl HostState {
    /// Run `f` with the world lent to the host calls it makes: its answer, and the
    /// script states it saved over, as they were, newest last.
    pub(crate) fn lend<R>(
        store: &mut wasmtime::Store<HostState>,
        world: &mut World,
        f: impl FnOnce(&mut wasmtime::Store<HostState>) -> R,
    ) -> (R, Vec<Before>) {
        store.data_mut().world.0 = Some(NonNull::from(world));
        let r = f(store);
        let data = store.data_mut();
        data.world.0 = None;
        (r, std::mem::take(&mut data.saved_over))
    }

    /// The world a host call reads and writes.
    fn world(&mut self) -> &mut World {
        let mut world = self.world.0.expect("a host call outside a run");
        // SAFETY: set by `lend` from a `&mut World` that nothing else uses until
        // the call into the component returns, and this borrow ends with the host
        // call that made it.
        unsafe { world.as_mut() }
    }
}

/// `patina:bevy/types.vec3`.
#[derive(ComponentType, Lift, Lower, Clone, Copy, Debug, Default)]
#[component(record)]
struct WitVec3 {
    x: f32,
    y: f32,
    z: f32,
}

impl From<Vec3> for WitVec3 {
    fn from(v: Vec3) -> Self {
        WitVec3 {
            x: v.x,
            y: v.y,
            z: v.z,
        }
    }
}

impl From<WitVec3> for Vec3 {
    fn from(v: WitVec3) -> Self {
        Vec3::new(v.x, v.y, v.z)
    }
}

/// `patina:bevy/types.quat`.
#[derive(ComponentType, Lift, Lower, Clone, Copy, Debug)]
#[component(record)]
struct WitQuat {
    x: f32,
    y: f32,
    z: f32,
    w: f32,
}

/// `patina:bevy/types.key`, each a `KeyCode` of the same name.
#[derive(ComponentType, Lift, Lower, Clone, Copy, Debug)]
#[component(enum)]
#[repr(u8)]
#[expect(dead_code, reason = "made only by lifting what a script passes")]
enum WitKey {
    #[component(name = "arrow-left")]
    ArrowLeft,
    #[component(name = "arrow-right")]
    ArrowRight,
    #[component(name = "arrow-up")]
    ArrowUp,
    #[component(name = "arrow-down")]
    ArrowDown,
    #[component(name = "space")]
    Space,
    #[component(name = "enter")]
    Enter,
    #[component(name = "escape")]
    Escape,
    #[component(name = "key-a")]
    KeyA,
    #[component(name = "key-d")]
    KeyD,
    #[component(name = "key-s")]
    KeyS,
    #[component(name = "key-w")]
    KeyW,
}

impl From<WitKey> for KeyCode {
    fn from(k: WitKey) -> Self {
        match k {
            WitKey::ArrowLeft => KeyCode::ArrowLeft,
            WitKey::ArrowRight => KeyCode::ArrowRight,
            WitKey::ArrowUp => KeyCode::ArrowUp,
            WitKey::ArrowDown => KeyCode::ArrowDown,
            WitKey::Space => KeyCode::Space,
            WitKey::Enter => KeyCode::Enter,
            WitKey::Escape => KeyCode::Escape,
            WitKey::KeyA => KeyCode::KeyA,
            WitKey::KeyD => KeyCode::KeyD,
            WitKey::KeyS => KeyCode::KeyS,
            WitKey::KeyW => KeyCode::KeyW,
        }
    }
}

type Store<'a> = StoreContextMut<'a, HostState>;

/// The entity a script names by its bits, when it is one.
fn entity(bits: u64) -> Option<Entity> {
    Entity::try_from_bits(bits)
}

/// The entity's `Transform`; the identity when it has none.
fn transform(s: &mut Store<'_>, bits: u64) -> Transform {
    let world = s.data_mut().world();
    entity(bits)
        .and_then(|e| world.get::<Transform>(e))
        .copied()
        .unwrap_or_default()
}

/// Change the entity's `Transform`, when it has one.
fn change(s: &mut Store<'_>, bits: u64, f: impl FnOnce(&mut Transform)) {
    let world = s.data_mut().world();
    if let Some(e) = entity(bits)
        && let Some(mut t) = world.get_mut::<Transform>(e)
    {
        f(&mut t);
    }
}

/// Answer every import of the `script` world in `linker`.
pub(crate) fn add_to_linker(linker: &mut Linker<HostState>) -> Result<()> {
    transform_fns(&mut linker.instance("patina:bevy/transform@0.1.0")?)?;
    entity_fns(&mut linker.instance("patina:bevy/entities@0.1.0")?)?;
    resource_fns(linker)?;
    instance_fns(&mut linker.instance("patina:bevy/instances@0.1.0")?)?;
    task_fns(&mut linker.instance("patina:bevy/tasks@0.1.0")?)?;
    Ok(())
}

fn transform_fns(i: &mut LinkerInstance<'_, HostState>) -> Result<()> {
    i.func_wrap("translation", |mut s, (e,): (u64,)| {
        Ok((WitVec3::from(transform(&mut s, e).translation),))
    })?;
    i.func_wrap("set-translation", |mut s, (e, to): (u64, WitVec3)| {
        change(&mut s, e, |t| t.translation = to.into());
        Ok(())
    })?;
    i.func_wrap("translate", |mut s, (e, by): (u64, WitVec3)| {
        change(&mut s, e, |t| t.translation += Vec3::from(by));
        Ok(())
    })?;
    i.func_wrap("rotation", |mut s, (e,): (u64,)| {
        let q = transform(&mut s, e).rotation;
        Ok((WitQuat {
            x: q.x,
            y: q.y,
            z: q.z,
            w: q.w,
        },))
    })?;
    i.func_wrap("set-rotation", |mut s, (e, to): (u64, WitQuat)| {
        change(&mut s, e, |t| {
            t.rotation = Quat::from_xyzw(to.x, to.y, to.z, to.w)
        });
        Ok(())
    })?;
    i.func_wrap("rotate-x", |mut s, (e, a): (u64, f32)| {
        change(&mut s, e, |t| t.rotate_local_x(a));
        Ok(())
    })?;
    i.func_wrap("rotate-y", |mut s, (e, a): (u64, f32)| {
        change(&mut s, e, |t| t.rotate_local_y(a));
        Ok(())
    })?;
    i.func_wrap("rotate-z", |mut s, (e, a): (u64, f32)| {
        change(&mut s, e, |t| t.rotate_local_z(a));
        Ok(())
    })?;
    i.func_wrap("scale", |mut s, (e,): (u64,)| {
        Ok((WitVec3::from(transform(&mut s, e).scale),))
    })?;
    i.func_wrap("set-scale", |mut s, (e, to): (u64, WitVec3)| {
        change(&mut s, e, |t| t.scale = to.into());
        Ok(())
    })?;
    Ok(())
}

fn entity_fns(i: &mut LinkerInstance<'_, HostState>) -> Result<()> {
    i.func_wrap("spawn", |mut s, (script, at): (String, WitVec3)| {
        let world = s.data_mut().world();
        let mut e = world.spawn(Transform::from_translation(at.into()));
        if !script.is_empty() {
            e.insert(Scripts::new([script]));
        }
        Ok((e.id().to_bits(),))
    })?;
    i.func_wrap("despawn", |mut s, (e,): (u64,)| {
        if let Some(e) = entity(e) {
            // Gone already is fine: a script may remove what another removed.
            let _ = s.data_mut().world().try_despawn(e);
        }
        Ok(())
    })?;
    Ok(())
}

/// Time, the keyboard and the log: resources the world may lack (no input plugin
/// in a headless app), read as nothing then.
fn resource_fns(linker: &mut Linker<HostState>) -> Result<()> {
    let mut time = linker.instance("patina:bevy/time@0.1.0")?;
    time.func_wrap("delta", |mut s, (): ()| {
        let world = s.data_mut().world();
        Ok((world.get_resource::<Time>().map_or(0.0, Time::delta_secs),))
    })?;
    time.func_wrap("elapsed", |mut s, (): ()| {
        let world = s.data_mut().world();
        Ok((world
            .get_resource::<Time>()
            .map_or(0.0, Time::elapsed_secs_f64),))
    })?;
    let mut keys = linker.instance("patina:bevy/keyboard@0.1.0")?;
    keys.func_wrap("pressed", |mut s, (k,): (WitKey,)| {
        let world = s.data_mut().world();
        let input = world.get_resource::<ButtonInput<KeyCode>>();
        Ok((input.is_some_and(|i| i.pressed(k.into())),))
    })?;
    keys.func_wrap("just-pressed", |mut s, (k,): (WitKey,)| {
        let world = s.data_mut().world();
        let input = world.get_resource::<ButtonInput<KeyCode>>();
        Ok((input.is_some_and(|i| i.just_pressed(k.into())),))
    })?;
    let mut log = linker.instance("patina:bevy/log@0.1.0")?;
    log.func_wrap("info", |_, (msg,): (String,)| {
        bevy::log::info!(target: "patina", "{msg}");
        Ok(())
    })?;
    log.func_wrap("warn", |_, (msg,): (String,)| {
        bevy::log::warn!(target: "patina", "{msg}");
        Ok(())
    })?;
    Ok(())
}

/// Each script's state, kept on its entity's [`Scripts`]: the module asks for it
/// when a run reaches the entity (its own, or another it calls) and hands it back
/// when the run changed it; `all` lists the entities that run a script, for
/// `world.all(Health)`.
fn instance_fns(i: &mut LinkerInstance<'_, HostState>) -> Result<()> {
    i.func_wrap("load", |mut s, (unit, e): (String, u64)| {
        let world = s.data_mut().world();
        let state = entity(e)
            .and_then(|e| world.get::<Scripts>(e))
            .and_then(|scripts| scripts.get(&unit))
            .map(|script| script.state.clone());
        Ok((state,))
    })?;
    i.func_wrap("save", |mut s, (unit, e, state): (String, u64, Vec<u8>)| {
        let Some(e) = entity(e) else {
            return Ok(());
        };
        // A script removed, or its entity despawned, keeps nothing.
        let world = s.data_mut().world();
        let Some(was) = world.get_mut::<Scripts>(e).and_then(|mut scripts| {
            Some(std::mem::replace(&mut scripts.get_mut(&unit)?.state, state))
        }) else {
            return Ok(());
        };
        let saved_over = &mut s.data_mut().saved_over;
        if !saved_over.iter().any(|b| b.entity == e && b.unit == unit) {
            saved_over.push(Before {
                entity: e,
                unit,
                state: was,
            });
        }
        Ok(())
    })?;
    i.func_wrap("all", |mut s, (unit,): (String,)| {
        let world = s.data_mut().world();
        // In the order the scripts run in (the plugin's docs).
        let mut found: Vec<(u64, Entity)> = world
            .query::<(Entity, &Scripts)>()
            .iter(world)
            .filter(|(_, scripts)| scripts.contains(&unit))
            .map(|(e, scripts)| (scripts.seen, e))
            .collect();
        found.sort();
        let handles = found.into_iter().map(|(_, e)| e.to_bits());
        Ok((handles.collect::<Vec<u64>>(),))
    })?;
    Ok(())
}

/// When an entity's paused calls are next due, kept on its [`Scripts`]: the module
/// says so at the end of a run or a resume that changed it, and the plugin
/// resumes the entity once `Time` reaches it.
fn task_fns(i: &mut LinkerInstance<'_, HostState>) -> Result<()> {
    i.func_wrap("wake", |mut s, (e, at): (u64, i64)| {
        let world = s.data_mut().world();
        if let Some(e) = entity(e)
            && let Some(mut scripts) = world.get_mut::<Scripts>(e)
        {
            scripts.wake = at;
        }
        Ok(())
    })?;
    Ok(())
}
