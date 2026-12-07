//! Scripts to a component: the Patina compiler over the Bevy host's bundle.
//!
//! The plugin compiles a game's scripts when the app starts ([`compile`]): the
//! compiler is a library, a whole game's scripts take milliseconds, and a script
//! edited is run by running the game again, with no build step. A game that ships
//! its scripts built calls [`compile`] in a build script and hands the plugin the
//! result's bytes instead ([`Compiled::from_parts`]).

use std::fmt;
use std::sync::Arc;

use patina_backend::{HostBackend, PreludeSource, ShapeLedger};
use patina_db::Db;
use patina_host::{HostBundle, WitSources};
use patina_link::carry::Carried;
use patina_link::generic::{GenericBackend, GenericLinked};
use patina_sema::{Diagnostic, UnitSig};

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

/// A game's scripts, compiled: the component the plugin loads, and what each
/// script component is.
#[derive(Clone, Debug)]
pub struct Compiled {
    component: Vec<u8>,
    scripts: Vec<ScriptInfo>,
    /// What the link said of the scripts' vars and waits, which another build's
    /// state is carried by ([`Compiled::carried_from`]); none for a component built
    /// earlier ([`Compiled::from_parts`]).
    linked: Option<GenericLinked>,
}

/// One script component, as the plugin runs it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScriptInfo {
    /// Its name (`Spinner`): what [`crate::Scripts`] names.
    pub name: String,
    /// The entry that runs its `on spawn` (`Mover.spawn`), when it has one.
    pub on_spawn: Option<String>,
    /// The entry that runs its `on update`, when it has one.
    pub on_update: Option<String>,
}

impl Compiled {
    /// A component built earlier (by [`compile`], in a build script) and its
    /// scripts.
    pub fn from_parts(component: Vec<u8>, scripts: Vec<ScriptInfo>) -> Compiled {
        Compiled {
            component,
            scripts,
            linked: None,
        }
    }

    /// What these scripts make of the state `old`'s saved, as their code carries it
    /// when it is swapped in ([`crate::PatinaControl::swap`]): a note for each var
    /// widened, renamed, started again, added or dropped, and for each function
    /// whose paused calls are dropped. Nothing when either was built earlier
    /// ([`Compiled::from_parts`]).
    pub fn carried_from(&self, old: &Compiled) -> Vec<Carried> {
        match (&self.linked, &old.linked) {
            (Some(new), Some(old)) => new.carried_from(old),
            _ => Vec::new(),
        }
    }

    /// The component's bytes.
    pub fn component(&self) -> &[u8] {
        &self.component
    }

    /// Each script component, in the order the scripts declare them.
    pub fn scripts(&self) -> &[ScriptInfo] {
        &self.scripts
    }

    /// The script component named `name`.
    pub fn script(&self, name: &str) -> Option<&ScriptInfo> {
        self.scripts.iter().find(|s| s.name == name)
    }
}

/// Why scripts didn't compile: every error, each as `file:line:col CODE message`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompileError {
    /// Each error, in the order the compiler found them.
    pub errors: Vec<String>,
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the scripts don't compile:")?;
        for e in &self.errors {
            write!(f, "\n  {e}")?;
        }
        Ok(())
    }
}

impl std::error::Error for CompileError {}

/// Compile `scripts`, each a file name (`spinner.pta`) and its text, as one mod.
pub fn compile<N: AsRef<str>, T: AsRef<str>>(scripts: &[(N, T)]) -> Result<Compiled, CompileError> {
    let mut db = Db::new(Arc::new(backend()) as Arc<dyn HostBackend>);
    let mut texts = Vec::new();
    for (name, text) in scripts {
        let path = format!("scripts/{}", name.as_ref());
        db.set_file(&path, text.as_ref().to_string());
        texts.push((path, text.as_ref().to_string()));
    }
    let build = db.build("scripts", &ShapeLedger::default());
    let errors: Vec<String> = build
        .diagnostics
        .iter()
        .filter(|d| d.is_error())
        .map(|d| render(d, &texts))
        .collect();
    let linked = match build.linked {
        Some(linked) if errors.is_empty() => linked,
        _ => return Err(CompileError { errors }),
    };
    let generic = GenericLinked::of(&linked).cloned();
    let units = generic
        .as_ref()
        .map(|g| g.units.clone())
        .unwrap_or_default();
    Ok(Compiled {
        component: linked.component,
        scripts: units.iter().filter(|u| u.is_attached()).map(info).collect(),
        linked: generic,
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
