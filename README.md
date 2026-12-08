# patina-bevy: Patina scripts as Bevy components

Write a component's behaviour in [Patina](https://github.com/Manifold-Game/patina-lang),
attach it to an entity, and the plugin runs it every frame. The scripts compile to one
WebAssembly component that runs in wasmtime. A script can't crash your game: a script
that faults or never ends is stopped, and its entity keeps the vars it had. Use it to
let players mod your game, or to write the game's own behaviour in a language that
reloads without a Rust rebuild.

**A starting point.** This host is a starter: about a thousand lines that show hosting
Patina in an engine is easy. It covers `Transform`, time, the keyboard, spawning,
waits, signals from the game and swapping a running game's scripts. Full Bevy support
(more components and resources, physics hits, assets, file watching) is for the
community to grow from here. Each new member is four small edits
([below](#giving-scripts-a-new-host-member)), and
[writing a host](https://github.com/Manifold-Game/patina-lang/blob/8657d60b49b328b82de09bab9da2b574098693d2/docs/hosts.md) explains the model underneath.

```
script Spinner {
    let speed = 90deg/s

    on update {
        entity.rotate_y(by: speed * time.delta)
    }
}
```

Bevy 0.20.1, on Rust 1.97 (`rust-toolchain.toml`). The crate depends on Patina's
compiler crates by git, pinned to one commit of
[patina-lang](https://github.com/Manifold-Game/patina-lang/tree/8657d60b49b328b82de09bab9da2b574098693d2).

## Adding it to a Bevy game

```toml
[dependencies]
bevy = "0.20.1"
patina-bevy = { git = "https://github.com/Manifold-Game/patina-bevy" }
```

Your game needs Rust 1.97 or later, as Bevy 0.20 does. Then add the plugin and attach
scripts to entities:

```rust
use bevy::prelude::*;
use patina_bevy::{PatinaPlugin, Scripts, compile};

fn main() {
    let scripts = compile(&[("spinner.pta", include_str!("spinner.pta"))])
        .unwrap_or_else(|e| panic!("{e}"));
    App::new()
        .add_plugins((DefaultPlugins, PatinaPlugin::new(scripts)))
        .add_systems(Startup, |mut commands: Commands| {
            commands.spawn((Transform::default(), Scripts::new(["Spinner"])));
        })
        .run();
}
```

- `compile` takes every script file of your game, each as a name and its text. It
  returns the compiled component, or every error with its file, line and column.
- `PatinaPlugin::new` loads that component. Each `Update`, it runs the scripts of
  every entity that carries `Scripts`.
- `Scripts::new(["Spinner"])` attaches the script `Spinner` to an entity. An entity
  can run several: `Scripts::new(["Spinner", "Mover"])`. Remove the component, or
  despawn the entity, to stop them.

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
  entity's `Scripts` between frames.
- **`fn`**: a function.
- **`on spawn`**: runs once, the first frame the entity carries the script.
- **`on update`**: runs every frame.

Inside a script:

| Write | Means |
|---|---|
| `entity` | the entity the script is on |
| `entity.translation`, `.rotation`, `.scale` | its `Transform`, read |
| `entity.translation = v`, `entity.scale *= 2.0`, `entity.rotation = q` | its `Transform`, set |
| `entity.translate(by: v)`, `entity.translation += v` | move it |
| `entity.rotate_x/y/z(by: a)` | turn it about its own axis |
| `entity.despawn()` | remove it |
| `world.spawn(script: "Mover", at: v)` | a new entity at `v` running `Mover` (`""` for none) |
| `e.Health?`, `world.all(Health)` | another entity's script, and every entity running one (below) |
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
functions, `fails`, events, `for` and `while`. The
[language reference](https://github.com/Manifold-Game/patina-lang/blob/8657d60b49b328b82de09bab9da2b574098693d2/docs/reference/README.md) covers every construct, the
[grammar](https://github.com/Manifold-Game/patina-lang/blob/8657d60b49b328b82de09bab9da2b574098693d2/docs/grammar.md) is its formal form, and
[`conformance/core/`](https://github.com/Manifold-Game/patina-lang/tree/8657d60b49b328b82de09bab9da2b574098693d2/conformance/core) has a short example of each rule.

`+=`, `-=`, `*=` and `/=` on a `Transform` field read it, apply the operator and
set it. The entity they change is worked out once, so write `entity.translation +=
v` or `e.translation += v` for a handle `e` you hold; `world.spawn(…).translation +=
v` is refused, since it would spawn twice.

### Several scripts on one entity

An entity runs every script its `Scripts` names, each with its own vars and paused
calls, even when two scripts have a var of the same name.

```rust
commands.spawn((Transform::default(), Scripts::new(["Spinner", "Mover"])));

// In a system of yours: start one more script on each entity, and stop one.
fn swap(mut all: Query<&mut Scripts>) {
    for mut scripts in &mut all {
        scripts.add("Steer"); // false if it runs `Steer` already
        scripts.remove("Mover"); // its vars and paused calls go
    }
}
```

An entity runs a script once: adding a name it already runs does nothing. A script
added later runs its `on spawn` in the next frame, its vars at their starting values.

### Another entity's scripts

A script reaches another entity's scripts through a handle: one `world.spawn` gave,
one `world.all` found, or one a var kept.

```
script Health {
    pub var hp = 10

    pub fn hit(by: int) -> int {
        hp -= by
        if hp <= 0 {
            entity.despawn()
        }
        return hp
    }
}

script Turret {
    var target: Entity? = none

    on update {
        for e in world.all(Health) {
            if let h = e.Health? {
                let left = h.hit(by: 3)
                log.info("left: {left}")
            }
        }
        if let t = target {
            if let p: Entity with Health = t {
                p.Health.hp += 1
            }
        }
    }
}
```

- `e.Health?` is the script `Health` on `e`, or `none` when `e` doesn't run it or
  has been despawned. The build refuses a call until the code has checked, with
  `if let` or `with`.
- Through `h`, code calls `Health`'s `pub fn`s and reads its `pub var`s. Through a
  checked entity (`if let p: Entity with Health = e`), `p.Health.hp = 3` and `+=`
  set them. Other vars and functions are the script's own.
- The function runs on that entity: `entity` inside it is the entity it is called
  on, and what it changes is kept on that entity's `Scripts`.
- `world.all(Health)` is every entity running `Health`, in the order entities run
  in. A search by distance (`within:`) is refused: the plugin keeps no place index.
- A var can keep a handle (`var target: Entity? = none`). Once its entity is
  despawned, `target.Health?` is `none`.
- If the entity goes after the check, in the same run (the function despawned it),
  a later call runs on a fresh copy of the script at its starting values, which is
  never kept. Nothing traps.
- A function called on another entity can't `wait`, `start` a call or `emit` an
  event: the build refuses one that does, naming it. Call it from a handler of its
  own entity instead.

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

Paused calls are the script's: they are kept on the entity's `Scripts` with its
vars, and go when the script is removed or the entity is despawned. The module tells the plugin
when an entity's calls are next due (`tasks.wake` in `wit/bevy.wit`, in milliseconds),
and the plugin calls the component's `resume` export for that entity once `Time`
reaches it. A resumed call that fails is stopped as a handler is: the entity's
state stays as it was, and its paused calls aren't resumed again.

### Signals from the game

Bevy fires one event of its own at an entity's scripts, `signal`, with a name and a
number (`surface.events` in `host.json`). A system fires it through the
`PatinaControl` resource:

```rust
fn hit(mut control: ResMut<PatinaControl>, target: Single<Entity, With<Scripts>>) {
    control.fire(*target, "signal", Payload::new().string("hit").float(2.5));
}
```

```
script Guard {
    on signal(name: string, value: float) {
        entity.translate(by: .east * 1m)
    }

    fn watch() {
        let s = wait signal
        entity.translate(by: .up * (s.value * 1m))
    }

    on spawn {
        start watch()
    }
}
```

Each script on the entity hears it with `on signal`, and each of their paused calls
that waits for it (`wait signal`, or an arm of `wait first`) wakes with its values,
after the frame's handlers. A script's own events (`emit`) wake its entity's waits
too. `Payload` writes the values in the order the event declares them.

### Swapping a running game's scripts

Compile the scripts again while the game runs, and hand the result to
`PatinaControl::swap`: the next frame runs the new code.

```rust
let edited = patina_bevy::compile(&[("counter.pta", text)])?;
control.swap(edited);
// later: what the swap did, for the game to show
for note in control.take_notes() {
    info!("{}", note.message());
}
```

Each script on each entity keeps its state. Its vars go across by name: a var of the
same type keeps its value, an `int` made a `float` and a `T` made a `T?` keep theirs
widened, a var renamed with `was` (`var total = 0.0 was count`) keeps the old name's,
and any other change of type starts the var again. Its paused calls go on in the new
code from the wait they are at, when the new code has that wait (the same function,
the same place in it, the same locals); else they are dropped. A script whose
`on spawn` ran doesn't run it again. `take_notes` says what changed: each var
widened, renamed, started again, added or dropped, and each function whose paused
calls were dropped. Code that doesn't load is warned of, and the old code runs on.

### When a script fails

A handler can fault: an overflow, a failed call nobody handled, or its work budget
spent. When that happens, the plugin logs a warning and stops the handler. Every
script's vars stay as they were before the run: the entity's own, and those of
other entities' scripts it called. The other scripts carry on.

Changes the handler already made to the world stay made: a translate before the
fault has happened. The budget is `PatinaPlugin::DEFAULT_FUEL`, about ten million
instructions per handler. Change it with `PatinaPlugin::with_fuel`.

### Ordering

The scripts run in the `PatinaSet` system set on `Update`. To order your own
systems around them, use `.before(PatinaSet)` or `.after(PatinaSet)`. Within a
frame:

1. Entities run in the order the plugin first saw them carry `Scripts`; entities
   first seen in the same frame run in `Entity` order.
2. On each entity, first every newly added script's `on spawn`, then every script's
   `on update`, each in the order the scripts were added.
3. Then each `signal` fired through `PatinaControl`, in the order it was fired.
4. Then each entity's paused calls that are due run, entity by entity in the same
   order.

A swap of the scripts' code comes before all of it.

An entity a script spawns starts on the next frame.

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

- **Waiting for a change, or for another entity's event.** A script can wait for a
  time, a condition, its entity's own events and `signal`, but not for a var's change
  or an event of another entity's script: the build refuses it.
- **Hits.** There is no physics in the plugin, so no handle comes from a hit or a
  ray: add one as a host member returning an `Entity`, and the rest works.
- **Searching by distance.** `world.all(Health, within: 5m, of: v)` is refused. Find
  them all and measure each.
- **Waiting in a call on another entity.** A function called on another entity runs
  inside the caller's handler, so it can't wait, start a call or emit an event.
- **Components and resources beyond those above.** Each one is a host member to
  add (see the previous section).
- **Watching the script files.** `PatinaControl::swap` takes new code, but the plugin
  doesn't watch `scripts/` for saves: a game compiles and swaps when it chooses.
- **Carrying a struct field by field.** A var whose struct changed, or whose enum
  gained a case, starts again rather than keeping the fields that stayed.

## Working on the core alongside

`Cargo.toml` pins the core (patina-lang) at one commit. To change the core and this
host together, build against a local checkout of the core:

```sh
tools/link-core.sh ../patina-lang   # writes .cargo/config.toml (ignored)
cargo test
tools/link-core.sh --off            # back to the pinned commit
```

Restore `Cargo.lock` (`git checkout Cargo.lock`) before committing while linked. To
move the pin, push the core's commit first, then run `tools/pin-core.sh <full sha>`: it
updates `Cargo.toml`, `Cargo.lock` and the links above into the core's docs, so the
docs match the code the host builds against.

## Licence

Not chosen yet.
