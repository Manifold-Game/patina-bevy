//! Mods to components: the Patina compiler over the Bevy host's bundle, one mod at a
//! time in the order their dependencies give, each built against its dependencies'
//! interfaces.
//!
//! The plugin builds a game's mods when the app starts (or when their assets load):
//! the compiler is a library, a whole game's scripts take milliseconds, and a script
//! edited is run by running the game again, or by swapping it in while it runs, with
//! no build step.
//!
//! **The order.** Each mod comes after the mods it depends on; mods that don't
//! depend on each other keep the order they were given in. A cycle, a required
//! dependency that isn't in the set, and a dependency whose version the dependent's
//! manifest doesn't accept are refused before anything builds.
//!
//! **Interfaces.** A mod is checked against each dependency's interface, its `pub`
//! surface, and nothing else of it. A loaded dependency's comes from its build (or
//! its `interface.pta`, for a mod with no scripts). An optional dependency that isn't
//! loaded gives the interface the dependent carries of it (`interfaces/<dep>.pta`);
//! with none, using its names is refused where they are used (P0233).
//!
//! **Calls.** When every mod built, the set is checked as the plugin will route it
//! ([`patina_link::generic::calls::Router::register`]): a call into a mod the
//! manifest doesn't declare, or of a function its dependency doesn't serve with the
//! signature it was built against, is refused.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use patina_backend::{HostBackend, PreludeSource, ShapeLedger};
use patina_db::Db;
use patina_host::{HostBundle, WitSources};
use patina_link::carry::Carried;
use patina_link::generic::calls::{CallTable, Router};
use patina_link::generic::{GenericBackend, GenericLinked};
use patina_sema::interface::Interface;
use patina_sema::{Diagnostic, UnitSig};

use crate::manifest::Manifest;
use crate::source::PatinaMod;

/// The Bevy host's `host.json`: the WIT function behind each script member, the
/// words scripts write (`script`, `on update`, `entity`) and how the plugin runs a
/// script.
pub const HOST_JSON: &str = include_str!("../host.json");
/// The Bevy host's WIT package, `patina:bevy@0.1.0`.
pub const WIT: &str = include_str!("../wit/bevy.wit");
/// The prelude: the signatures of what a script calls.
pub const PRELUDE: &str = include_str!("../bevy.pta");

/// The host's id, as the compiler names it.
pub const HOST_ID: &str = "bevy";

/// The Bevy host's backend: the core's generic one, over the bundle. Fails only if
/// the bundle itself is wrong, which the crate's tests rule out.
pub fn backend() -> GenericBackend {
    let wit = WitSources {
        packages: vec![("bevy".into(), vec![("bevy/bevy.wit".into(), WIT.into())])],
    };
    let bundle =
        HostBundle::from_texts(HOST_JSON, None, None, wit).expect("the Bevy host's bundle");
    let prelude = PreludeSource {
        name: "bevy.pta".into(),
        text: PRELUDE.into(),
    };
    GenericBackend::new(HOST_ID, bundle, prelude).expect("the Bevy host loads")
}

/// One script component, as the plugin runs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptInfo {
    /// Its name (`Spinner`), in its mod: what [`crate::Scripts`] names, as `Spinner`
    /// or `game::Spinner`.
    pub name: String,
    /// The entry that runs its `on spawn` (`Mover.spawn`), when it has one.
    pub on_spawn: Option<String>,
    /// The entry that runs its `on update`, when it has one.
    pub on_update: Option<String>,
    /// It is a `pub script`: the mods that use its mod name it as their own, to find
    /// it on entities (`world.all(Door)`), check for it (`with Door`) and call it.
    pub public: bool,
}

/// One mod, built: its source, its component, its scripts, and what it offers
/// other mods.
#[derive(Clone, Debug)]
pub struct BuiltMod {
    source: PatinaMod,
    /// The component, none for a mod that only offers an interface.
    component: Option<Vec<u8>>,
    scripts: Vec<ScriptInfo>,
    /// What the link said of the scripts' vars and waits, which another build's
    /// state is carried by; none for a component built earlier.
    linked: Option<GenericLinked>,
    interface: Interface,
    calls: CallTable,
}

impl BuiltMod {
    /// A mod built earlier (by [`build`], in a build script): its source (whose
    /// scripts are not built again), its component's bytes and its scripts. What it
    /// serves and offers is read from the component.
    pub fn from_parts(
        source: PatinaMod,
        component: Vec<u8>,
        scripts: Vec<ScriptInfo>,
    ) -> Result<BuiltMod, BuildError> {
        let name = source.name().to_string();
        let refused = |why: String| BuildError::one(format!("{name}: {why}"));
        let calls = CallTable::from_component(&component)
            .map_err(refused)?
            .unwrap_or_default();
        let section = patina_wasm_section(&component, &name).map_err(refused)?;
        Ok(BuiltMod {
            source,
            component: Some(component),
            scripts,
            linked: None,
            interface: section,
            calls,
        })
    }

    /// The mod's id.
    pub fn name(&self) -> &str {
        self.source.name()
    }

    /// Its manifest.
    pub fn manifest(&self) -> &Manifest {
        self.source.manifest()
    }

    /// Its source.
    pub fn source(&self) -> &PatinaMod {
        &self.source
    }

    /// The component's bytes; none for a mod that only offers an interface.
    pub fn component(&self) -> Option<&[u8]> {
        self.component.as_deref()
    }

    /// Each script component, in the order the scripts declare them.
    pub fn scripts(&self) -> &[ScriptInfo] {
        &self.scripts
    }

    /// The script component named `name`.
    pub fn script(&self, name: &str) -> Option<&ScriptInfo> {
        self.scripts.iter().find(|s| s.name == name)
    }

    /// The interface it offers its dependents: its `pub` declarations, as Patina
    /// text after the format's header line.
    pub fn interface_text(&self) -> String {
        String::from_utf8_lossy(&self.interface.to_section()).into_owned()
    }

    /// What it serves, calls and offers other mods, and the events it tells and
    /// hears: what the plugin routes calls and events by.
    pub fn calls(&self) -> &CallTable {
        &self.calls
    }

    /// What these scripts make of the state `old`'s saved, as their code carries it
    /// when it is swapped in: a note for each var widened, renamed, started again,
    /// added or dropped, and for each function whose paused calls are dropped.
    /// Nothing when either was built earlier ([`BuiltMod::from_parts`]).
    pub fn carried_from(&self, old: &BuiltMod) -> Vec<Carried> {
        match (&self.linked, &old.linked) {
            (Some(new), Some(old)) => new.carried_from(old),
            _ => Vec::new(),
        }
    }
}

/// The interface a component carries in its custom section.
fn patina_wasm_section(component: &[u8], name: &str) -> Result<Interface, String> {
    let section = patina_wasm::sections::custom_section(component, patina_sema::interface::SECTION)
        .ok_or("the component carries no interface")?;
    Interface::read_section(name, &section)
}

/// A game's mods, built, in the order they load: each after the mods it depends
/// on. What the plugin runs ([`crate::PatinaPlugin::new`]).
#[derive(Clone, Debug)]
pub struct ModSet {
    mods: Vec<BuiltMod>,
    router: Router,
}

/// Why mods didn't build or load together: every error, each naming its mod, as
/// `doors: scripts/door.pta:3:5 P0402 message` or `doors: why`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildError {
    /// Each error, in the order they were found.
    pub errors: Vec<String>,
}

impl BuildError {
    fn one(error: String) -> BuildError {
        BuildError {
            errors: vec![error],
        }
    }
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the mods don't build:")?;
        for e in &self.errors {
            write!(f, "\n  {e}")?;
        }
        Ok(())
    }
}

impl std::error::Error for BuildError {}

/// A swap's note, for the game to show: what became of a var or a paused call of a
/// mod whose code was swapped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// The mod whose code was swapped.
    pub module: String,
    /// What became of the var or the call ([`Carried::message`]).
    pub carried: Carried,
}

impl Note {
    /// The note as text: `doors: …`.
    pub fn message(&self) -> String {
        format!("{}: {}", self.module, self.carried.message())
    }
}

/// Build `mods` together: each after the mods it depends on, against their
/// interfaces. The set, or every reason it can't load.
pub fn build(mods: &[PatinaMod]) -> Result<ModSet, BuildError> {
    ModSet::build(mods.to_vec(), None, None).map(|(set, _)| set)
}

impl ModSet {
    /// Mods built earlier ([`BuiltMod::from_parts`]), checked and ordered as
    /// [`build`] does.
    pub fn from_built(mods: Vec<BuiltMod>) -> Result<ModSet, BuildError> {
        let sources: Vec<PatinaMod> = mods.iter().map(|m| m.source.clone()).collect();
        let order = load_order(&sources)?;
        let mut built: Vec<Option<BuiltMod>> = mods.into_iter().map(Some).collect();
        let mods: Vec<BuiltMod> = order.iter().filter_map(|&i| built[i].take()).collect();
        let router = router(&mods)?;
        Ok(ModSet { mods, router })
    }

    /// The mods, in the order they load.
    pub fn mods(&self) -> &[BuiltMod] {
        &self.mods
    }

    /// The mod `name`.
    pub fn get(&self, name: &str) -> Option<&BuiltMod> {
        self.mods.iter().find(|m| m.name() == name)
    }

    /// The script `name` names, with its mod: `doors::Door` in mod `doors`, or
    /// `Door` in the one mod that has a script of that name.
    pub fn script(&self, name: &str) -> Option<(&BuiltMod, &ScriptInfo)> {
        match name.split_once("::") {
            Some((m, unit)) => {
                let m = self.get(m)?;
                Some((m, m.script(unit)?))
            }
            None => {
                let mut found = (self.mods.iter()).filter_map(|m| Some((m, m.script(name)?)));
                let one = found.next()?;
                found.next().is_none().then_some(one)
            }
        }
    }

    /// The set with `changed` swapped in for the mod of its name, or added: that mod
    /// built again, and each mod that depends on one whose interface changed, so
    /// that what they call is checked again. The new set, and what each rebuilt
    /// mod's code makes of its running state; or why the swap is refused.
    pub fn with(&self, changed: PatinaMod) -> Result<(ModSet, Vec<Note>), BuildError> {
        let mut sources: Vec<PatinaMod> = self.mods.iter().map(|m| m.source.clone()).collect();
        let name = changed.name().to_string();
        match sources.iter_mut().find(|s| s.name() == name) {
            Some(s) => *s = changed,
            None => sources.push(changed),
        }
        ModSet::build(sources, Some(self), Some(&name))
    }

    /// The set without the mod `name`: each mod that uses it optionally built again
    /// without it, so that `if mod` sees it gone. The new set, and what each rebuilt
    /// mod's code makes of its running state; or why it can't go: no mod of that
    /// name is loaded, or a loaded mod needs it.
    pub fn without(&self, name: &str) -> Result<(ModSet, Vec<Note>), BuildError> {
        if self.get(name).is_none() {
            return Err(BuildError::one(format!(
                "{name}: no mod of that name is loaded"
            )));
        }
        let sources = (self.mods.iter())
            .filter(|m| m.name() != name)
            .map(|m| m.source.clone())
            .collect();
        ModSet::build(sources, Some(self), None)
    }

    /// The router the plugin routes calls between the set's mods with.
    pub(crate) fn router(&self) -> &Router {
        &self.router
    }

    /// `sources` built in the order their dependencies give. With `old` and
    /// `changed`, a mod is built again only when it is `changed` or depends on a mod
    /// whose interface changed (one of `old`'s that `sources` leaves out among
    /// them); the others keep `old`'s builds.
    fn build(
        sources: Vec<PatinaMod>,
        old: Option<&ModSet>,
        changed: Option<&str>,
    ) -> Result<(ModSet, Vec<Note>), BuildError> {
        let order = load_order(&sources)?;
        let backend = Arc::new(backend()) as Arc<dyn HostBackend>;
        let mut built: Vec<BuiltMod> = Vec::new();
        // A mod that left the set: its optional dependents were built with it.
        let mut moved: BTreeSet<String> = (old.iter().flat_map(|o| o.mods.iter()))
            .map(BuiltMod::name)
            .filter(|n| !sources.iter().any(|s| s.name() == *n))
            .map(str::to_string)
            .collect();
        let mut notes = Vec::new();
        let mut errors = Vec::new();
        for i in order {
            let source = &sources[i];
            let before = old.and_then(|o| o.get(source.name()));
            let deps_moved = (source.manifest().deps.iter()).any(|d| moved.contains(&d.name));
            let again = before.is_none() || changed == Some(source.name()) || deps_moved;
            let m = match (again, before) {
                (false, Some(b)) => b.clone(),
                _ => match build_one(&backend, source, &built) {
                    Ok(m) => m,
                    Err(mut e) => {
                        errors.append(&mut e.errors);
                        continue;
                    }
                },
            };
            match before {
                Some(b) if again => {
                    if b.interface.text != m.interface.text {
                        moved.insert(m.name().to_string());
                    }
                    notes.extend(m.carried_from(b).into_iter().map(|carried| Note {
                        module: m.name().to_string(),
                        carried,
                    }));
                }
                // A mod added to a running set: its optional dependents were built
                // without it.
                None if old.is_some() => {
                    moved.insert(m.name().to_string());
                }
                _ => {}
            }
            built.push(m);
        }
        if !errors.is_empty() {
            return Err(BuildError { errors });
        }
        let router = router(&built)?;
        Ok((
            ModSet {
                mods: built,
                router,
            },
            notes,
        ))
    }
}

/// Each mod registered with the router, in order: refused when a mod calls one its
/// manifest doesn't declare, or a function its dependency doesn't serve as it was
/// built against.
fn router(mods: &[BuiltMod]) -> Result<Router, BuildError> {
    let mut r = Router::by_handle();
    for m in mods {
        r.register(m.name(), &m.manifest().deps_by_name(), m.calls.clone())
            .map_err(BuildError::one)?;
    }
    Ok(r)
}

/// The order `sources` load in, by index: each after the mods it depends on, the
/// rest in the order given. Refused: two mods of one name, a cycle, a required
/// dependency missing, a dependency at a version its dependent doesn't accept.
fn load_order(sources: &[PatinaMod]) -> Result<Vec<usize>, BuildError> {
    let mut errors = Vec::new();
    let by_name: BTreeMap<&str, usize> = (sources.iter().enumerate())
        .map(|(i, s)| (s.name(), i))
        .collect();
    if by_name.len() != sources.len() {
        let mut seen = BTreeSet::new();
        for s in sources {
            if !seen.insert(s.name()) {
                errors.push(format!("{}: two mods are named `{}`", s.name(), s.name()));
            }
        }
    }
    for s in sources {
        for d in &s.manifest().deps {
            match by_name.get(d.name.as_str()) {
                None if !d.optional => errors.push(format!(
                    "{}: it needs `{}`, which isn't loaded",
                    s.name(),
                    d.name
                )),
                Some(&j) if !d.version.matches(&sources[j].manifest().version) => {
                    errors.push(format!(
                        "{}: it needs `{}` {}, and `{}` {} is loaded",
                        s.name(),
                        d.name,
                        d.version,
                        d.name,
                        sources[j].manifest().version
                    ))
                }
                _ => {}
            }
        }
    }
    if !errors.is_empty() {
        return Err(BuildError { errors });
    }
    // Depth first, in the order given: a mod is placed once its dependencies are.
    let mut order = Vec::new();
    let mut state = vec![0u8; sources.len()]; // 0 new, 1 placing, 2 placed
    fn place(
        i: usize,
        sources: &[PatinaMod],
        by_name: &BTreeMap<&str, usize>,
        state: &mut [u8],
        order: &mut Vec<usize>,
        path: &mut Vec<usize>,
    ) -> Result<(), String> {
        match state[i] {
            2 => return Ok(()),
            1 => {
                let at = path.iter().position(|&p| p == i).unwrap_or(0);
                let names: Vec<&str> = (path[at..].iter().chain([&i]))
                    .map(|&p| sources[p].name())
                    .collect();
                return Err(format!(
                    "the mods depend on each other: {}",
                    names.join(" -> ")
                ));
            }
            _ => {}
        }
        state[i] = 1;
        path.push(i);
        for d in &sources[i].manifest().deps {
            if let Some(&j) = by_name.get(d.name.as_str()) {
                place(j, sources, by_name, state, order, path)?;
            }
        }
        path.pop();
        state[i] = 2;
        order.push(i);
        Ok(())
    }
    for i in 0..sources.len() {
        place(
            i,
            sources,
            &by_name,
            &mut state,
            &mut order,
            &mut Vec::new(),
        )
        .map_err(BuildError::one)?;
    }
    Ok(order)
}

/// Mod `source` built against the mods built before it (`built`).
fn build_one(
    backend: &Arc<dyn HostBackend>,
    source: &PatinaMod,
    built: &[BuiltMod],
) -> Result<BuiltMod, BuildError> {
    let name = source.name();
    let mut deps = Vec::new();
    for d in &source.manifest().deps {
        deps.push(match built.iter().find(|b| b.name() == d.name) {
            Some(b) => b.interface.clone(),
            None => carried(backend, source, &d.name)?,
        });
    }
    match (source.offered_interface(), source.scripts().is_empty()) {
        (Some(text), true) => offered(backend, source, text),
        (Some(_), false) => Err(BuildError::one(format!(
            "{name}: a mod has scripts or an `interface.pta`, not both"
        ))),
        (None, true) => Err(BuildError::one(format!(
            "{name}: it has no scripts (`scripts/*.pta`) and no `interface.pta`"
        ))),
        (None, false) => compile(backend, source, deps),
    }
}

/// The interface `source` carries of its optional dependency `dep`, which isn't
/// loaded; with none, an interface that says so, which a use of `dep`'s names is
/// refused by (P0233).
fn carried(
    backend: &Arc<dyn HostBackend>,
    source: &PatinaMod,
    dep: &str,
) -> Result<Interface, BuildError> {
    let Some(text) = source.carried_interface(dep) else {
        return Ok(Interface::missing(
            dep,
            &format!(
                "`{dep}` isn't loaded, and `{}` carries no copy of its interface (`interfaces/{dep}.pta`)",
                source.name()
            ),
        ));
    };
    let path = format!("interfaces/{dep}.pta");
    checked(backend, source.name(), &path, dep, text)
}

/// The interface `text` (the file `path` of mod `owner`), read as mod `module`'s,
/// checked as a dependent's build would check it (`patina interface check`).
fn checked(
    backend: &Arc<dyn HostBackend>,
    owner: &str,
    path: &str,
    module: &str,
    text: &str,
) -> Result<Interface, BuildError> {
    let diagnostics = patina_db::check_interface(backend.clone(), path, module, text.as_bytes());
    let texts = [(path.to_string(), text.to_string())];
    let errors: Vec<String> = (diagnostics.iter())
        .filter(|d| d.is_error())
        .map(|d| format!("{owner}: {}", render(d, &texts)))
        .collect();
    if !errors.is_empty() {
        return Err(BuildError { errors });
    }
    Interface::read_section(module, text.as_bytes())
        .map_err(|why| BuildError::one(format!("{owner}: {path}: {why}")))
}

/// A mod with no scripts, offering the interface `text`.
fn offered(
    backend: &Arc<dyn HostBackend>,
    source: &PatinaMod,
    text: &str,
) -> Result<BuiltMod, BuildError> {
    let interface = checked(backend, source.name(), "interface.pta", source.name(), text)?;
    Ok(BuiltMod {
        source: source.clone(),
        component: None,
        scripts: Vec::new(),
        linked: None,
        interface,
        calls: CallTable::default(),
    })
}

/// `source`'s scripts compiled against `deps`, its dependencies' interfaces.
fn compile(
    backend: &Arc<dyn HostBackend>,
    source: &PatinaMod,
    deps: Vec<Interface>,
) -> Result<BuiltMod, BuildError> {
    let name = source.name();
    let mut db = Db::new(backend.clone());
    db.set_interfaces(deps);
    let optional = (source.manifest().deps.iter())
        .filter(|d| d.optional)
        .map(|d| d.name.clone());
    db.set_optional_deps(optional.collect());
    let mut texts = Vec::new();
    for (path, text) in source.scripts() {
        let path = format!("scripts/{path}");
        db.set_file(&path, text.clone());
        texts.push((path, text.clone()));
    }
    let build = db.build(name, &ShapeLedger::default());
    let errors: Vec<String> = (build.diagnostics.iter())
        .filter(|d| d.is_error())
        .map(|d| format!("{name}: {}", render(d, &texts)))
        .collect();
    let linked = match build.linked {
        Some(linked) if errors.is_empty() => linked,
        _ => return Err(BuildError { errors }),
    };
    let generic = GenericLinked::of(&linked)
        .cloned()
        .ok_or_else(|| BuildError::one(format!("{name}: built by another backend")))?;
    let interface = db.interface(name);
    Ok(BuiltMod {
        source: source.clone(),
        component: Some(linked.component),
        scripts: (generic.units.iter())
            .filter(|u| u.is_attached())
            .map(info)
            .collect(),
        calls: generic.calls.clone(),
        linked: Some(generic),
        interface,
    })
}

/// What the plugin runs of a unit.
fn info(u: &UnitSig) -> ScriptInfo {
    let runs = |event: &str| {
        u.handlers
            .iter()
            .find(|h| h.event == event && h.params.is_empty())
            .map(|h| h.qualified.clone())
    };
    ScriptInfo {
        name: u.name.clone(),
        on_spawn: runs("spawn"),
        on_update: runs("update"),
        public: u.public,
    }
}

/// A diagnostic as `file:line:col CODE message`, its place counted from one.
fn render(d: &Diagnostic, texts: &[(String, String)]) -> String {
    let at = texts.iter().find(|(p, _)| *p == d.file).map(|(_, t)| {
        let at = patina_syntax::LineIndex::new(t).line_col(d.range.start);
        format!(":{}:{}", at.line, at.col)
    });
    format!(
        "{}{} {} {}",
        d.file,
        at.unwrap_or_default(),
        d.code,
        d.message
    )
}
