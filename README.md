# patina-bevy: Patina scripts as Bevy components

Write a component's behaviour in [Patina](https://github.com/Manifold-Game/patina-lang),
attach it to an entity, and the plugin runs it every frame. Scripts come in mods: each
mod compiles to one WebAssembly component that runs in wasmtime, and several mods run
together, calling each other and hearing each other's events. A script can't crash
your game: a script that faults or never ends is stopped, and every script it reached
keeps the vars it had. Use it to let players mod your game, or to write the game's own
behaviour in a language that reloads without a Rust rebuild.

**A starting point.** This host is a starter: about three thousand lines that show
hosting Patina in an engine is easy. It covers `Transform`, time, the keyboard,
spawning, finding scripts (near a place too), waits, seeded random numbers, signals
from the game, several mods loaded as assets, swapping a running mod's code when its
files are saved, and unloading one. Full Bevy support (more components and
resources, physics hits) is for the community to grow from here. Each new member is four small edits
([below](#giving-scripts-a-new-host-member)), and
[writing a host](https://github.com/Manifold-Game/patina-lang/blob/92d8705948525808cfa0ee4ca4a449c30b50a3ae/docs/hosts.md) explains the model underneath.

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
[patina-lang](https://github.com/Manifold-Game/patina-lang/tree/92d8705948525808cfa0ee4ca4a449c30b50a3ae).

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
use patina_bevy::{PatinaMod, PatinaPlugin, Scripts, build};

fn main() {
    let game = PatinaMod::new("game", "0.1.0")
        .expect("a mod's name")
        .script("spinner.pta", include_str!("spinner.pta"));
    let mods = build(&[game]).unwrap_or_else(|e| panic!("{e}"));
    App::new()
        .add_plugins((DefaultPlugins, PatinaPlugin::new(mods)))
        .add_systems(Startup, |mut commands: Commands| {
            commands.spawn((Transform::default(), Scripts::new(["Spinner"])));
        })
        .run();
}
```

- `PatinaMod` is a mod: its name, its version, the mods it uses, and its script
  files, each as a path and its text. A game's own scripts are one mod.
- `build` takes every mod of your game. It returns them built, or every error with
  its mod, file, line and column.
- `PatinaPlugin::new` loads them. Each `Update`, it runs the scripts of every entity
  that carries `Scripts`.
- `Scripts::new(["Spinner"])` attaches the script `Spinner` to an entity: by its name
  when one mod has a script of that name, else by its mod's (`game::Spinner`). An
  entity can run several, of any mods: `Scripts::new(["Spinner", "doors::Door"])`.
  Remove the component, or despawn the entity, to stop them.

To load mods from folders instead, see [Mods](#mods).

`examples/spinning.rs` is a windowed scene with three scripted cubes. Run it with
`cargo run --example spinning --features window`. The `window` feature turns on
Bevy's default plugins, so the crate itself never needs a renderer.
`tests/headless.rs` runs the same scripts in a `MinimalPlugins` app with no window.

### Built when the app starts

The plugin builds mods at startup, not in a build script, for three reasons:

- The compiler is a library.
- A whole game's mods build in milliseconds.
- When you change a script, the running game swaps it in. Nothing needs rebuilding.

A game that ships its mods already built can build them ahead of time and pass each
one's bytes in with `BuiltMod::from_parts`, then `ModSet::from_built`.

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
| `print("…")`, `log.info("…")`, `log.warn("…")` | Bevy's log, under the target `patina`, and a `ScriptLog` message |
| `random(in: 1..6)`, `random(in: 0m..2m)`, `random(from: list)` | a seeded draw: a whole number (both ends in), a quantity, or an item |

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
[language reference](https://github.com/Manifold-Game/patina-lang/blob/92d8705948525808cfa0ee4ca4a449c30b50a3ae/docs/reference/README.md) covers every construct, the
[grammar](https://github.com/Manifold-Game/patina-lang/blob/92d8705948525808cfa0ee4ca4a449c30b50a3ae/docs/grammar.md) is its formal form, and
[`conformance/core/`](https://github.com/Manifold-Game/patina-lang/tree/92d8705948525808cfa0ee4ca4a449c30b50a3ae/conformance/core) has a short example of each rule.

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
  in. `world.all(Health, within: 5m, of: v)` is those whose translation is within
  5 m of `v`, nearest first (as near: in that order). The translation is the
  entity's `Transform`, as `entity.translation` reads it; an entity without one is
  never near.
- A var can keep a handle (`var target: Entity? = none`). Once its entity is
  despawned, `target.Health?` is `none`.
- If the entity goes after the check, in the same run (the function despawned it),
  a later call runs on a fresh copy of the script at its starting values, which is
  never kept. Nothing traps.
- A function called on another entity runs as a run of its own on that entity: an
  event it emits is heard there, a call it starts is that entity's, and one that
  waits pauses its caller until it returns, through a checked entity (`let total =
  bell.Bell.toll(3)`) or a handle (`if let b = e.Bell? { b.toll(3) }`, or one a var
  kept): the caller waits with it, so `start` takes a function whose one call that
  waits goes through a handle.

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

### Swapping a running mod's code

Hand a mod's new source to `PatinaControl::swap` while the game runs: the next frame
runs its new code, and the other mods keep running. A mod loaded as an asset is
swapped in when its asset changes, and with the `watch` feature that is when one of
its files is saved ([Mods](#mods)).

```rust
let edited = PatinaMod::new("game", "0.1.0")?.script("counter.pta", text);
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
calls were dropped. A mod swapped in under a new name is added to the running mods.

When the swapped mod's interface changed (a `pub fn` added, a `pub var` renamed), each
mod that depends on it is built again against the new one. If any of them no longer
builds, the whole swap is refused: `take_refusals` says why, and the old code of every
mod runs on.

### When a script fails

A handler can fault: an overflow, a failed call nobody handled, or its work budget
spent. When that happens, the plugin logs a warning and stops the handler. The
warning says where and why, in the script that faulted, even one another script
called (`scripts/health.pta:7: `-` overflowed: the result doesn't fit in an int`); a
handler that spent its budget says only that. Every
script's vars stay as they were before the run: the entity's own, those of other
entities' scripts it called, and those of the other mods' scripts it called. What it
raised is never heard. The other scripts carry on.

A handler of an event is a run of its own, so when it faults only its work is undone.
The run that raised the event stands, and the event's other handlers still hear it.

Changes the handler already made to the world stay made: a translate before the
fault has happened. The budget is `PatinaPlugin::DEFAULT_FUEL`, about ten million
instructions per handler. Change it with `PatinaPlugin::with_fuel`.

### Ordering

The scripts run in the `PatinaSet` system set on `Update`. To order your own
systems around them, use `.before(PatinaSet)` or `.after(PatinaSet)`. Within a
frame:

1. Entities run in the order the plugin first saw them carry `Scripts`; entities
   first seen in the same frame run in the order they were spawned (their indices').
2. On each entity, first every newly added script's `on spawn`, then every script's
   `on update`, each in the order the scripts were added.
3. Then each `signal` fired through `PatinaControl`, in the order it was fired, to
   each mod with a script on the entity, in the order the mods load.
4. Then each entity's paused calls that are due run, entity by entity in the same
   order, and on each entity mod by mod.

After each run, what it sent is handed on before the next run starts: each event
another mod hears, then each answer a paused call waits for, in the order sent, each a
run of its own. A swap of a mod's code comes before all of it.

An entity a script spawns starts on the next frame.

## Mods

A mod is a folder of scripts with a manifest. Several mods run together: a mod calls
the `pub fn`s of the mods it depends on, finds what offers their traits, and hears
their events.

```text
assets/mods/doors/
    mod.toml              the manifest
    scripts/*.pta         its scripts: every `.pta` under scripts/, in folders too
    interface.pta         for a mod with no scripts: the interface it offers
    interfaces/lamps.pta  an optional dependency's interface, for when it isn't loaded
```

```toml
[package]
name = "doors"
version = "1.0.0"

[deps]
belts = "0.2"                                   # needs belts 0.2.x
lamps = { version = "1", optional = true }      # uses lamps 1.x when it is loaded
```

A mod's name is lowercase letters, digits, `-` and `_`, starting with a letter. Its
version is semver, and each dependency names the versions it accepts.

Load mods as Bevy assets, with Bevy's `AssetPlugin` added first:

```rust
App::new()
    .add_plugins(DefaultPlugins)
    .add_plugins(PatinaPlugin::load(["mods/belts/mod.toml", "mods/doors/mod.toml"]))
    .run();
```

The scripts start once every mod has loaded and the set builds. Mods that don't build
together are warned of, and `PatinaControl::take_refusals` gives every reason. A game
can also make mods in code (`PatinaMod::new(…)?.uses("belts", "0.2")?.script(…)`) and
`build` them, as in [Adding it to a Bevy game](#adding-it-to-a-bevy-game).

**Loading order.** Each mod loads after the mods it depends on; the others keep the
order they were given in. The set is refused when two mods share a name, a required
dependency is missing, a loaded dependency's version isn't one its dependent accepts,
or the dependencies form a cycle (the refusal names it: `a -> b -> a`). An optional
dependency that isn't loaded is no reason to refuse.

**Calls between mods.** A mod names a dependency's `pub` scripts, traits and types as
its own (`needs belt: Belt`), or by the dependency's name (`belts.Belt`). Its code
calls their `pub fn`s and reads their `pub var`s; each call runs in the dependency's
component, on that script's state on the entity, and comes back with its result. A
call into a mod that is already running in the same chain of calls is refused: it
traps the caller.

A dependency's `pub` script on another entity is reached as one of the mod's own
([Another entity's scripts](#another-entitys-scripts)): `world.all(Belt)` finds every
entity running it, `e.Belt?` and `if let b: Entity with Belt = e` check one, and a
call or a wait through either (`b.Belt.carry(2)`, `wait b.Belt.carried`) runs in the
dependency's component on that entity. Only the dependency writes its `pub var`s:
through a checked entity, another mod reads them.

```
pub script Belt {
    pub var moved = 0

    pub fn carry(load: int) -> int {
        moved += load
        return moved
    }
}
```

```
pub script Door {
    needs belt: Belt

    on update {
        let moved = belt.carry(2)
        print("moved {moved}")
    }
}
```

**Failures.** A run is a transaction, and so is each call within it that can fail. A
call into another mod that fails (`fail .broke`, handled with `??`) undoes what it
did, in every mod it reached, and drops the events it raised; the caller's own work
stays. A run that faults undoes all of its work, in every mod.

**Traits.** `world.all(Glows)` finds every script that offers the trait `Glows`, of
every loaded mod: entity by entity in the order entities run in, and on each entity
in the order the mods load. A call through a trait reaches the mod that offers it,
even one that doesn't depend on the caller's mod. `world.all(Glows, within: 5m, of: v)`
finds those on the entities within 5 m of `v`, the nearest entity's first. A mod of
only an `interface.pta` (a
contract of shared traits and types) offers its traits for other mods to implement
and find.

**`if mod`.** `if mod lamps { … }` asks whether the optional dependency `lamps` is
loaded. Its names are usable only inside `if mod lamps`. When it isn't loaded, the mod
builds against `interfaces/lamps.pta` if it carries one; without it, `if mod` still
works, and each use of the dependency's names is refused (P0233).

**Events.** A `pub` event of a `pub` script is heard by the other mods' scripts on the
same entity that handle it (`on belt.carried(load: int)`), after the run that raised
it, each handler in a run of its own, in the order the mods load. The raising mod's own
handlers hear it first, after that run too. An event that isn't `pub` is its own mod's:
another mod can't name it. A paused call may wait for one (`let load = wait
belt.carried`, alone or as an arm of `wait first`): the raising mod's run sends it on
after it ends, and the waiting call takes it at its next resume.

**Paused calls across mods.** A `pub fn` that waits, called from another mod, runs in
a task of its own mod, and its caller's paused call goes on when it returns. Each
mod's paused calls on an entity are its own, resumed in a run of that mod.

**Swapping one mod.** See [Swapping a running mod's code](#swapping-a-running-mods-code):
the other mods keep their code and their state.

**Unloading a mod.** `PatinaControl::unload("lamps")` takes a running mod away at the
next frame. Its scripts stop on every entity and leave its `Scripts`, with their vars
and paused calls; each mod that uses it optionally is built again without it, so `if
mod lamps` is false from then on. It is refused when a running mod needs it, or none
of its name runs (`take_refusals` says which), and then nothing changes. Swap it in
again to load it back: its scripts start afresh where the game attaches them.

**Watching files.** With the crate's `watch` feature (Bevy's `file_watcher`), a mod
loaded as an asset is swapped in when its `mod.toml`, a script it has, or an interface
it carries is saved. A script file added to `scripts/` joins at the mod's next change.

```toml
patina-bevy = { git = "https://github.com/Manifold-Game/patina-bevy", features = ["watch"] }
```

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

**4. The answer** (`src/host/mod.rs`). Add one `func_wrap` to the interface's linker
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

Each of these is left out on purpose, for the reason given; the checker refuses
what a script writes of the first two where it writes it.

- **Conserved amounts.** A `stock` is refused (P0983): the plugin names no
  `guest.ledger`. A ledger keeps amounts outside any run, undoes them with a failed
  run and moves them when a swap renames their var. On Bevy it needs a home that
  outlives entities and a rule for a despawned entity's amounts, which is a game's
  economy to decide, not this starter's. The core's hosts show the mechanism
  ([the ledger](https://github.com/Manifold-Game/patina-lang/blob/92d8705948525808cfa0ee4ca4a449c30b50a3ae/docs/hosts.md#conserved-amounts-the-ledger)).
- **Saved games, and upgrades.** The scripts' state lives on `Scripts` while the
  game runs, and a swap carries it into new code; a game can't save it yet. A
  script's state keeps the entities its vars hold as their `Entity` bits, and a
  loaded scene gives every entity new ones, so loading needs the handles inside a
  state remapped, which the core gives a host no way to do. So `upgrade(old)`, which
  runs when a saved game meets a newer release, is refused too (P0986).
- **Hits.** There is no physics in the plugin, so no handle comes from a hit or a
  ray: add one as a host member returning an `Entity`, and the rest works.
- **Components and resources beyond those above.** Each one is a host member to
  add (see the previous section).

## Calls made

Design decisions in this host, with their reasons.

- **A mod is a folder with `mod.toml`.** TOML with `[package]` and `[deps]`, as a
  Cargo manifest reads: the format Rust and Bevy developers know, and the shape
  Manifold's mods use. A dependency's version is a semver requirement, checked when
  the set loads, so a mod that needs a newer dependency says so instead of failing at
  a call.
- **A mod offers the interface its code gives.** The interface is built from the
  mod's scripts; `interface.pta` is only for a mod with no code (a contract of shared
  traits and types, or one another toolchain wrote). A mod with both is refused: one
  source of truth.
- **An optional dependency left out builds against its vendored interface.** A mod
  carries `interfaces/<dep>.pta` for each optional dependency it names; without one,
  only uses of that dependency's names are refused (P0233), as the core says.
- **Load order is depth-first, stable in the order given.** The same mods always load
  in the same order, which fixes the order of traits found, events heard and resumes.
  Cycles are refused, naming the cycle.
- **Scripts are named `mod::Unit`, or `Unit` when one mod has it.** A game's own
  scripts stay short, and two mods with a `Door` must be told apart. A name that is
  ambiguous or unknown is warned of once and doesn't run, rather than guessed.
- **State is per (mod, script) on the entity's `Scripts`.** Two mods may each have a
  `Door`. Paused calls are kept per mod on each entity, since each mod's module
  resumes its own.
- **Every call between mods and onto another entity goes through the host.** One
  wasmtime store holds every mod's instances, one per depth of calls in progress,
  made when first needed (a component instance can't be entered while it runs). The
  router (`patina_link::generic::calls::Router`) says which mod serves a call, and
  refuses one into a mod already running on that entity. Fuel is shared by the whole
  run, whichever mod spends it.
- **Rollback is a journal on the host.** The module begins and ends a transaction
  around each run and each call that can fail; the host journals each state saved,
  each wake and each listen, puts them back, newest first, when one is undone, and
  drops what it sent. A trap undoes the whole run and restarts the store, since a
  trapped instance can't be entered again. The world's own changes (a translate, a
  spawn) are not journaled: they stay made, as before.
- **What a run sends is handed on after the outermost run.** An event another mod
  hears, an answer a paused call waits for, and an entity's gone notice each run as a
  run of their own, in the order sent: the toy and net hosts' order, so the core's
  model of several mods holds here (`tests/model.rs` compares them).
- **A script is named by its identity.** The module names a script to `all`, `near`,
  `load` and `save` as `<mod>::<Script>` (`belts::Belt`), however the code wrote it
  (`Belt`, or `belts.Belt` where another script shares the name). The host answers
  with the calling mod's own script when the mod is the caller, else the `pub
  script` of the dependency of that name; a mod the caller doesn't use, or a script
  it doesn't offer, is none. The dependencies alone, not every loaded mod, since only
  they are what the code was built against: an unrelated mod's `Belt` is never
  mistaken for the dependency's. A module saves only its own mod's scripts.
  Another mod's script is told as there or not, never by its state's bytes, which
  only its own mod's module reads (through `mods.call`).
- **An event is heard on its entity, by mods with a script there.** A `hear` runs one
  handler of a script on that entity; a mod with none there has nothing to
  run, so it isn't entered.
- **Events that raise each other without end are stopped.** Each handler is a run with
  its own fuel, so fuel can't stop them. After 100,000 deliveries from one run the
  plugin drops the rest and logs a warning.
- **Entities seen in the same frame run in spawn order.** Bevy's `Entity` order is
  not the spawn order (its bits count down), so the plugin orders by index, which is
  the spawn order while no index is reused.
- **A swap rebuilds the changed mod and the dependents of any mod whose interface
  changed, or nothing.** Dependents are checked again against what they call; a swap
  any of them fails is refused whole, so the running set is always one that builds. A
  swap of a mod not running adds it, and its optional dependents are built again so
  that `if mod` sees it.
- **An unloaded mod's scripts leave the entities.** Its scripts' state is its own
  code's to read, so with the code gone they would be bytes nothing runs; dropping
  them keeps `Scripts` saying what runs. A game that loads the mod back attaches
  them again, as it did the first time. A paused call of another mod waiting on one
  of its answers (through an optional dependency) waits on; give it a `wait first`
  with a time.
- **File watching is Bevy's.** A mod's loader reads every file through Bevy's asset
  reader, so each is a dependency of the mod's asset; with `file_watcher` on, Bevy
  reloads the asset when one changes and the plugin swaps it in. It is a feature
  (`watch`), since it turns on Bevy's multi-threaded task pools and `notify`.
- **A search by distance measures every carrier.** `near` walks the entities that
  run the script (or every carrier, for a trait) and measures each translation: no
  spatial index, which a game of a few thousand scripted entities doesn't need, and
  which would be a second copy of the world's places to keep in step. A game that
  needs one answers `near` from its own.
- **Draws are seeded, the same seed by default.** `random(…)` draws from the seed
  `PatinaPlugin::with_seed` gives (0 unless set), mixed with how many draws came
  before, the call's place in the code and its entity. A game runs the same each
  time until it seeds from the clock, which keeps a playtest repeatable. A failed run
  keeps its draws drawn: undoing it doesn't rewind the numbers, which would make the
  run after it see the same ones.
- **A fault is told by what the module said.** The module names the fault's site
  and reason (`guest.fault`) just before it traps; the plugin places the site in the
  faulting mod's scripts (its component's site table) and reports that alone, not
  the trap under it, whose wasm frames say how the module stopped rather than what
  the script did. A shipped build without its debug section says the reason alone.
- **Script logs are also messages.** `ScriptLog` carries each line with its mod and
  entity, so a game can show a console and a test can read a transcript.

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
