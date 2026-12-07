# patina-bevy: Patina scripts as Bevy components

Write a component's behaviour in Patina, attach it to an entity, and the plugin runs
it every frame. The scripts compile to one WebAssembly component that runs in
wasmtime. A script can't crash your game: a script that faults or never ends is
stopped, and its entity keeps the vars it had. Use it to let players mod your game,
or to write the game's own behaviour in a language that reloads without a Rust
rebuild.

```
script Spinner {
    let speed = 90deg/s

    on update {
        entity.rotate_y(by: speed * time.delta)
    }
}
```

Bevy 0.20.1, on Rust 1.97 (`hosts/bevy/rust-toolchain.toml`). The crate is in the
Patina repository, in `hosts/bevy`. It is its own Cargo workspace, and depends on
Patina's compiler crates by path.

## Quick start

```rust
use bevy::prelude::*;
use patina_bevy::{PatinaPlugin, Script, compile};

fn main() {
    let scripts = compile(&[("spinner.pta", include_str!("spinner.pta"))])
        .unwrap_or_else(|e| panic!("{e}"));
    App::new()
        .add_plugins((DefaultPlugins, PatinaPlugin::new(scripts)))
        .add_systems(Startup, |mut commands: Commands| {
            commands.spawn((Transform::default(), Script::new("Spinner")));
        })
        .run();
}
```

- `compile` takes every script file of your game, each as a name and its text. It
  returns the compiled component, or every error with its file, line and column.
- `PatinaPlugin::new` loads that component. Each `Update`, it runs the scripts of
  every entity that carries a `Script`.
- `Script::new("Spinner")` attaches the script `Spinner` to an entity. Remove the
  component, or despawn the entity, to stop the script.

`examples/spinning.rs` is a windowed scene with three scripted cubes. Run it with
`cargo run --example spinning --features window`. The `window` feature turns on
Bevy's default plugins, so the crate itself never needs a renderer.
`tests/headless.rs` runs the same scripts in a `MinimalPlugins` app with no window.

### Compiled when the app starts

The plugin compiles scripts at startup, not in a build script, for three reasons:

- The compiler is a library.
- A whole game's scripts compile in milliseconds.
- When you change a script, you run the game again. Nothing needs rebuilding.

A game that ships its scripts already built can call `compile` from a build script
and pass the bytes in with `Compiled::from_parts`.

## Writing a script component

A script is a `script` item. It can hold these members:

- **`let`**: a setting, such as `let speed = 2m/s`. It can't change at run time.
- **`var`**: state. Each entity has its own copy, which the plugin keeps on the
  entity's `Script` between frames.
- **`fn`**: a function.
- **`on spawn`**: runs once, the first frame the entity carries the script.
- **`on update`**: runs every frame.

Inside a script:

| Write | Means |
|---|---|
| `entity` | the entity the script is on |
| `entity.translation`, `.rotation`, `.scale` | its `Transform` |
| `entity.set_translation(to: v)`, `.translate(by: v)` | move it |
| `entity.rotate_x/y/z(by: a)`, `.set_rotation(to: q)`, `.set_scale(to: v)` | turn and size it |
| `entity.despawn()` | remove it |
| `world.spawn(script: "Mover", at: v)` | a new entity at `v` running `Mover` (`""` for none) |
| `time.delta`, `time.elapsed` | the last frame's length, and time since start |
| `keys.pressed(key: .space)`, `keys.just_pressed(key: .key_w)` | the keyboard |
| `print("…")`, `log.info("…")`, `log.warn("…")` | Bevy's log, under the target `patina` |

Distances, angles and times are typed quantities, so their units are checked:

- `2m/s * time.delta` is a distance.
- `90deg/s * time.delta` is an angle.
- `speed + time.delta` is an error, because you can't add a speed and a time.

Bevy's numbers are SI: one unit is one metre, and angles are radians.

A `Vec3` is a vector of distances. You can write `v.x`, `v.length` and `v.normal`,
and add, subtract and scale vectors. The unit directions are `.east` (+X), `.west`,
`.up` (+Y), `.down`, `.south` (+Z) and `.north`. For example,
`entity.translate(by: .up * 2m)`.

Text can't show a distance directly. Show it as a number of metres instead:
`"{round(entity.translation.x / 1m)}"`.

The rest of the language works too: structs, enums, lists, maps, optionals,
functions, `fails`, events, `for` and `while`. The grammar is in
`docs/grammar.md`, and `conformance/core/` has a short example of each rule.

### Waiting and tasks

A script can wait for a time, and run a call alongside the frame:

```
script Fuse {
    var running: Task? = none

    on spawn {
        running = start burn()
    }

    fn burn() {
        wait 1s
        entity.despawn()
    }

    on update {
        if keys.just_pressed(key: .space) {
            running?.cancel()
        }
    }
}
```

- `wait 1s` pauses the call. Times are Bevy's `Time`: the call goes on in the first
  frame whose elapsed time has reached it, after that frame's handlers.
- `wait until c` checks `c` each frame, and `wait first { … }` takes the arm that
  ends first and cancels the others.
- `start f()` runs `f` alongside its caller and gives its `Task`. A started call's
  first stretch runs at the end of the frame that started it. `task.cancel()` stops
  it at the end of the frame.
- An `on spawn` or `on update` whose code waits starts that code as a call of its
  own, so the handler itself never pauses.

Paused calls are the entity's: they are kept on its `Script` with its vars, and go
when the script is removed or the entity is despawned. The module tells the plugin
when an entity's calls are next due (`tasks.wake` in `wit/bevy.wit`, in milliseconds),
and the plugin calls the component's `resume` export for that entity once `Time`
reaches it. A resumed call that fails is stopped as a handler is: the entity's
state stays as it was, and its paused calls aren't resumed again.

### When a script fails

A handler can fault: an overflow, a failed call nobody handled, or its work budget
spent. When that happens, the plugin logs a warning and stops the handler. The
entity's vars stay as they were before the run. The other scripts carry on.

Changes the handler already made to the world stay made: a translate before the
fault has happened. The budget is `PatinaPlugin::DEFAULT_FUEL`, about ten million
instructions per handler. Change it with `PatinaPlugin::with_fuel`.

### Ordering

The scripts run in the `PatinaSet` system set on `Update`. To order your own
systems around them, use `.before(PatinaSet)` or `.after(PatinaSet)`. Within a
frame, each entity runs its `on spawn` (the first time), then its `on update`.
Then each entity's paused calls that are due run. An entity a script spawns
starts on the next frame.

## Giving scripts a new host member

A member is in four places. This example adds `entity.look_at(target: v)`.

**1. The WIT** (`wit/bevy.wit`). Declare the function the component imports:

```wit
interface transform {
    look-at: func(entity: u64, target: vec3);
}
```

An entity is a `u64` (its `Entity::to_bits`). A vector is the `vec3` record. A
quantity is an `f32` in its SI unit.

**2. `host.json`**. Add the function to the member's host type, by the name the
prelude uses:

```json
"look_at": { "function": "patina:bevy/transform#look-at", "sides": "app", "call_modes": ["write"] }
```

A getter that only reads also lists `"read"` in its `call_modes`.

**3. The prelude** (`bevy.pta`). Give the member its signature in Patina:

```
host fn Entity.look_at(target: Vec3) = "Transform.look_at"
```

**4. The answer** (`src/host.rs`). Add one `func_wrap` to the interface's linker
instance:

```rust
i.func_wrap("look-at", |mut s, (e, target): (u64, WitVec3)| {
    change(&mut s, e, |t| t.look_at(target.into(), Vec3::Y));
    Ok(())
})?;
```

The crate's tests check that the bundle loads. If a WIT type and a prelude type
don't match, the host is refused when it loads, and the error gives the reason.

The core carries these WIT types:

- integers;
- `f32` and `f64`;
- `bool` and `string`;
- enums and records, matched by name;
- `option`, `list`, and `result` with an enum error.

## What isn't supported yet

- **Waiting for an event or a change.** A script can wait for a time or a
  condition, but not `wait` on an event or a var's change: the build refuses it.
- **Another entity's script.** A script can move and despawn any entity it holds,
  but it can't read or call the vars and functions of another entity's script.
- **One script per entity.** An entity carries one `Script`. To give an entity two
  behaviours, write them as one script or use child entities.
- **Setting a property directly.** You can't write `entity.translation = v`. Use the
  setter: `entity.set_translation(to: v)`.
- **Components and resources beyond those above.** Each one is a host member to
  add (see the previous section).
- **Hot reload.** You can compile new scripts while the game runs, but the plugin
  doesn't swap them in yet. When it does, a script whose vars changed (one added,
  removed or retyped) will start each entity's copy at its starting values: the
  state's format is checked, but not migrated.
