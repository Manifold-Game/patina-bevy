//! The host's side of `wit/bevy.wit`: each function a script's component imports,
//! answered from the Bevy world the running system holds.
//!
//! To give scripts a new member, add its function to the WIT, name it in
//! `host.json`'s `types`, declare it in `bevy.pta`, and answer it here with one
//! `func_wrap` (the README walks through one). The module's own imports (script
//! states, paused calls, calls between mods, transactions) are [`guest`]'s.

pub(crate) mod guest;

use bevy::input::ButtonInput;
use bevy::input::keyboard::KeyCode;
use bevy::math::{Quat, Vec3};
use bevy::prelude::Transform;
use bevy::time::Time;
use wasmtime::Result;
use wasmtime::StoreContextMut;
use wasmtime::component::{ComponentType, Lift, Linker, LinkerInstance, Lower};

use crate::Scripts;
use crate::log::{LogLevel, ScriptLog};
use crate::runtime::state::HostState;
use guest::entity;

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
    guest::add_to_linker(linker)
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
        // A script names its own mod's scripts bare: `"Health"` is the spawning
        // mod's `Health` when it has one.
        let named = match s.data().calling_mod() {
            Some(m) if !script.contains("::") && m.has(&script) => {
                format!("{}::{script}", m.name)
            }
            _ => script,
        };
        let world = s.data_mut().world();
        let mut e = world.spawn(Transform::from_translation(at.into()));
        if !named.is_empty() {
            e.insert(Scripts::new([named]));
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
    log.func_wrap("info", |mut s, (msg,): (String,)| {
        bevy::log::info!(target: "patina", "{msg}");
        said(&mut s, LogLevel::Info, msg);
        Ok(())
    })?;
    log.func_wrap("warn", |mut s, (msg,): (String,)| {
        bevy::log::warn!(target: "patina", "{msg}");
        said(&mut s, LogLevel::Warn, msg);
        Ok(())
    })?;
    Ok(())
}

/// A line a script logged, for the game's systems ([`ScriptLog`]): from the mod and
/// entity whose run is innermost.
fn said(s: &mut Store<'_>, level: LogLevel, text: String) {
    let h = s.data_mut();
    let module = h.calling_mod().map(|m| m.name.clone()).unwrap_or_default();
    let entity = h.calling().and_then(|(_, e)| entity(e));
    h.world().write_message(ScriptLog {
        level,
        module,
        entity,
        text,
    });
}
