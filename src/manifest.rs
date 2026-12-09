//! A mod's manifest, `mod.toml`: its name, its version and the mods it depends on.
//!
//! ```toml
//! [package]
//! name = "doors"
//! version = "0.2.0"
//!
//! [deps]
//! belts = "0.1"                                  # required, any 0.1.x
//! lamps = { version = "1", optional = true }     # used inside `if mod lamps`
//! ```
//!
//! A dependency's version is a requirement in Cargo's syntax (`"0.1"` is `^0.1`, `"*"`
//! any): the plugin refuses a set of mods where a loaded dependency doesn't meet it.

use std::collections::BTreeMap;
use std::fmt;

use serde::Deserialize;

/// A mod's manifest: what the plugin reads to build and load it with the others.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    /// The mod's id (`doors`): how other mods and the game name it. Lowercase ASCII
    /// letters, digits, `-` and `_`, starting with a letter; code writes each `-` as
    /// `_` (`base-logic` is `base_logic`).
    pub name: String,
    /// Its version, in semantic versioning (`0.2.0`): what dependents' requirements
    /// are checked against.
    pub version: semver::Version,
    /// The mods it builds against, in the order the manifest names them.
    pub deps: Vec<Dependency>,
}

/// A mod a manifest depends on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dependency {
    /// The dependency's id.
    pub name: String,
    /// The versions of it the mod was written for (`^0.1` for `"0.1"`).
    pub version: semver::VersionReq,
    /// Whether the mod runs without it: its names exist only inside `if mod <name>`.
    pub optional: bool,
}

/// Why a manifest can't be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestError(pub String);

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ManifestError {}

/// `mod.toml` as written.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    package: Package,
    #[serde(default)]
    deps: BTreeMap<String, DepEntry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    name: String,
    version: String,
}

/// A `[deps]` entry: a version requirement, or a table that can mark it optional.
#[derive(Deserialize)]
#[serde(untagged)]
enum DepEntry {
    Version(String),
    Table {
        #[serde(default = "any_version")]
        version: String,
        #[serde(default)]
        optional: bool,
    },
}

fn any_version() -> String {
    "*".into()
}

impl Manifest {
    /// A manifest of mod `name` at `version`, with no dependencies: for a mod made in
    /// code ([`crate::PatinaMod::new`]).
    pub fn new(name: &str, version: &str) -> Result<Manifest, ManifestError> {
        Ok(Manifest {
            name: mod_name(name)?,
            version: version_of(name, version)?,
            deps: Vec::new(),
        })
    }

    /// The manifest `text` (a `mod.toml`) says.
    pub fn read(text: &str) -> Result<Manifest, ManifestError> {
        let file: File =
            toml::from_str(text).map_err(|e| ManifestError(format!("mod.toml: {e}")))?;
        let mut manifest = Manifest::new(&file.package.name, &file.package.version)?;
        for (name, entry) in file.deps {
            let (version, optional) = match entry {
                DepEntry::Version(v) => (v, false),
                DepEntry::Table { version, optional } => (version, optional),
            };
            manifest.depend(&name, &version, optional)?;
        }
        Ok(manifest)
    }

    /// Add a dependency on mod `name`, of the versions `requirement` names (`"0.1"`,
    /// `"*"`); refused when the mod depends on it already, or on itself.
    pub fn depend(
        &mut self,
        name: &str,
        requirement: &str,
        optional: bool,
    ) -> Result<(), ManifestError> {
        let name = mod_name(name)?;
        if name == self.name {
            return Err(ManifestError(format!("`{name}` depends on itself")));
        }
        if self.dep(&name).is_some() {
            return Err(ManifestError(format!(
                "`{}` names the dependency `{name}` twice",
                self.name
            )));
        }
        let version = semver::VersionReq::parse(requirement).map_err(|e| {
            ManifestError(format!(
                "`{}`'s dependency `{name}`: `{requirement}` isn't a version requirement: {e}",
                self.name
            ))
        })?;
        self.deps.push(Dependency {
            name,
            version,
            optional,
        });
        Ok(())
    }

    /// The dependency on mod `name`, when the manifest declares one.
    pub fn dep(&self, name: &str) -> Option<&Dependency> {
        self.deps.iter().find(|d| d.name == name)
    }

    /// Each dependency with whether it is optional: what the router checks a mod's
    /// calls against (`patina_link::generic::calls::Router::register`).
    pub fn deps_by_name(&self) -> BTreeMap<String, bool> {
        (self.deps.iter())
            .map(|d| (d.name.clone(), d.optional))
            .collect()
    }
}

/// `name`, when it is a mod's id.
fn mod_name(name: &str) -> Result<String, ManifestError> {
    let mut chars = name.chars();
    let first = chars.next().is_some_and(|c| c.is_ascii_lowercase());
    let rest = chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_');
    match first && rest {
        true => Ok(name.to_string()),
        false => Err(ManifestError(format!(
            "`{name}` isn't a mod's name: lowercase letters, digits, `-` and `_`, starting with a letter"
        ))),
    }
}

/// `version`, when it is one.
fn version_of(name: &str, version: &str) -> Result<semver::Version, ManifestError> {
    semver::Version::parse(version).map_err(|e| {
        ManifestError(format!(
            "`{name}`'s version `{version}` isn't a semantic version: {e}"
        ))
    })
}
