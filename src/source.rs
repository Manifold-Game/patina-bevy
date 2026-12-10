//! A mod's source: its manifest and its scripts, as a Bevy asset or made in code.
//!
//! A mod is a folder:
//!
//! ```text
//! mods/doors/
//!     mod.toml            the manifest (crate::Manifest)
//!     scripts/*.pta       its scripts, every `.pta` under `scripts/`
//!     interface.pta       a mod with no scripts: the interface it offers
//!     interfaces/<dep>.pta   an optional dependency's interface, for when it isn't loaded
//! ```
//!
//! [`ModLoader`] reads one from its `mod.toml` (`asset_server.load("mods/doors/mod.toml")`).
//! Each file it reads is a dependency of the asset, so with Bevy's file watching on
//! (this crate's `watch` feature) an edited script reloads the mod, and the plugin
//! swaps its code while the game runs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use bevy::asset::io::Reader;
use bevy::asset::{Asset, AssetLoader, AssetPath, AssetServer, LoadContext};
use bevy::reflect::TypePath;
use bevy::tasks::futures_lite::StreamExt;

use crate::manifest::{Manifest, ManifestError};

/// A mod's source: its manifest, its scripts, and the interfaces it carries. Build a
/// set of them with [`crate::build`], or load them as assets ([`ModLoader`],
/// [`crate::PatinaPlugin::load`]).
///
/// ```ignore
/// let doors = PatinaMod::new("doors", "0.1.0")?
///     .uses("belts", "0.1")?
///     .script("door.pta", include_str!("door.pta"));
/// ```
#[derive(Asset, TypePath, Clone, Debug, PartialEq, Eq)]
pub struct PatinaMod {
    manifest: Manifest,
    /// Each script by its path under `scripts/` (`door.pta`), and its text, in the
    /// order of their paths.
    scripts: Vec<(String, String)>,
    /// The interface a mod with no scripts offers (`interface.pta`): a contract mod of
    /// shared types and traits, or one another toolchain wrote.
    interface: Option<String>,
    /// Optional dependencies' interfaces, by id (`interfaces/<dep>.pta`): what the mod
    /// builds against when that dependency isn't loaded.
    dep_interfaces: BTreeMap<String, String>,
}

impl PatinaMod {
    /// Mod `name` at `version`, with no dependencies and no scripts yet.
    pub fn new(name: &str, version: &str) -> Result<PatinaMod, ManifestError> {
        Ok(PatinaMod::of(Manifest::new(name, version)?))
    }

    /// The mod `manifest` describes, with no scripts yet.
    pub fn of(manifest: Manifest) -> PatinaMod {
        PatinaMod {
            manifest,
            scripts: Vec::new(),
            interface: None,
            dep_interfaces: BTreeMap::new(),
        }
    }

    /// The mod, depending on `name` at the versions `requirement` names (`"0.1"`).
    pub fn uses(mut self, name: &str, requirement: &str) -> Result<PatinaMod, ManifestError> {
        self.manifest.depend(name, requirement, false)?;
        Ok(self)
    }

    /// The mod, depending on `name` if it is loaded: its names exist only inside
    /// `if mod <name>`.
    pub fn uses_optional(
        mut self,
        name: &str,
        requirement: &str,
    ) -> Result<PatinaMod, ManifestError> {
        self.manifest.depend(name, requirement, true)?;
        Ok(self)
    }

    /// The mod with the script `path` (`door.pta`, under `scripts/`) of text `text`,
    /// replacing one of that path.
    pub fn script(mut self, path: &str, text: impl Into<String>) -> PatinaMod {
        self.set_script(path, text);
        self
    }

    /// Set the script `path`'s text, as an edit while the game runs would.
    pub fn set_script(&mut self, path: &str, text: impl Into<String>) {
        let text = text.into();
        match self.scripts.iter_mut().find(|(p, _)| p == path) {
            Some((_, t)) => *t = text,
            None => {
                self.scripts.push((path.to_string(), text));
                self.scripts.sort_by(|a, b| a.0.cmp(&b.0));
            }
        }
    }

    /// The mod as one with no scripts, offering the interface `text` (an
    /// `interface.pta`): its types and traits for other mods to build on.
    pub fn interface(mut self, text: impl Into<String>) -> PatinaMod {
        self.interface = Some(text.into());
        self
    }

    /// The mod, carrying the interface `text` of its dependency `dep`: built against
    /// when `dep` isn't loaded (an optional dependency the game leaves out).
    pub fn dep_interface(mut self, dep: &str, text: impl Into<String>) -> PatinaMod {
        self.dep_interfaces.insert(dep.to_string(), text.into());
        self
    }

    /// Its manifest.
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Its id.
    pub fn name(&self) -> &str {
        &self.manifest.name
    }

    /// Its scripts, each by its path under `scripts/`, in the order of their paths.
    pub fn scripts(&self) -> &[(String, String)] {
        &self.scripts
    }

    /// The interface a mod with no scripts offers.
    pub fn offered_interface(&self) -> Option<&str> {
        self.interface.as_deref()
    }

    /// The interface it carries of its dependency `dep`.
    pub fn carried_interface(&self, dep: &str) -> Option<&str> {
        self.dep_interfaces.get(dep).map(String::as_str)
    }
}

/// Loads a [`PatinaMod`] from its folder's `mod.toml`, with the scripts under
/// `scripts/`, an `interface.pta`, and the interfaces under `interfaces/`. The plugin
/// registers it ([`crate::PatinaPlugin::load`]).
#[derive(TypePath)]
pub struct ModLoader {
    /// The server whose sources the loader lists a mod's folders through: a loader
    /// reads one file at a time, and a mod's scripts are every `.pta` in a folder.
    pub(crate) server: AssetServer,
}

/// Why a mod's folder doesn't load.
#[derive(Debug)]
pub struct LoadError(pub String);

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LoadError {}

impl AssetLoader for ModLoader {
    type Asset = PatinaMod;
    type Settings = ();
    type Error = LoadError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        load_context: &mut LoadContext<'_>,
    ) -> Result<PatinaMod, LoadError> {
        let at = load_context.path().clone_owned();
        let fail = |what: String| LoadError(format!("{at}: {what}"));
        let mut bytes = Vec::new();
        reader
            .read_to_end(&mut bytes)
            .await
            .map_err(|e| fail(e.to_string()))?;
        let text = String::from_utf8(bytes).map_err(|_| fail("isn't UTF-8 text".into()))?;
        let mut m = PatinaMod::of(Manifest::read(&text).map_err(|e| fail(e.0))?);
        let folder = at.path().parent().unwrap_or(Path::new("")).to_path_buf();
        for (path, text) in self
            .texts(load_context, &at, &folder.join("scripts"))
            .await?
        {
            let rel = path.strip_prefix(folder.join("scripts")).unwrap_or(&path);
            m.set_script(&slashed(rel), text);
        }
        let interface = folder.join("interface.pta");
        if self.exists(&at, &interface).await {
            m.interface = Some(read_text(load_context, &at, &interface).await?);
        }
        for (path, text) in self
            .texts(load_context, &at, &folder.join("interfaces"))
            .await?
        {
            if let Some(dep) = path.file_stem().and_then(|s| s.to_str()) {
                m.dep_interfaces.insert(dep.to_string(), text);
            }
        }
        Ok(m)
    }

    fn extensions(&self) -> &[&str] {
        &["mod.toml"]
    }
}

impl ModLoader {
    /// Every `.pta` file under `dir` (none when there is no such folder), each read
    /// through the load context so the mod reloads when it changes, in the order of
    /// their paths.
    async fn texts(
        &self,
        cx: &mut LoadContext<'_>,
        at: &AssetPath<'static>,
        dir: &Path,
    ) -> Result<Vec<(PathBuf, String)>, LoadError> {
        let mut found = Vec::new();
        let mut folders = vec![dir.to_path_buf()];
        let source = (self.server.get_source(at.source()))
            .map_err(|e| LoadError(format!("{at}: {e}")))?
            .reader();
        while let Some(folder) = folders.pop() {
            if !source.is_directory(&folder).await.unwrap_or(false) {
                continue;
            }
            let mut entries = (source.read_directory(&folder).await)
                .map_err(|e| LoadError(format!("{at}: {}: {e}", folder.display())))?;
            while let Some(path) = entries.next().await {
                if source.is_directory(&path).await.unwrap_or(false) {
                    folders.push(path);
                } else if path.extension().is_some_and(|x| x == "pta") {
                    found.push(path);
                }
            }
        }
        found.sort();
        let mut out = Vec::new();
        for path in found {
            let text = read_text(cx, at, &path).await?;
            out.push((path, text));
        }
        Ok(out)
    }

    /// Whether the file `path` exists in the mod's source.
    async fn exists(&self, at: &AssetPath<'static>, path: &Path) -> bool {
        match self.server.get_source(at.source()) {
            Ok(source) => source.reader().read(path).await.is_ok(),
            Err(_) => false,
        }
    }
}

/// The text of the file `path`, read as a dependency of the mod's asset.
async fn read_text(
    cx: &mut LoadContext<'_>,
    at: &AssetPath<'static>,
    path: &Path,
) -> Result<String, LoadError> {
    let file = AssetPath::from_path(path).with_source(at.source().clone_owned());
    let bytes = cx
        .read_asset_bytes(file)
        .await
        .map_err(|e| LoadError(format!("{at}: {e}")))?;
    String::from_utf8(bytes)
        .map_err(|_| LoadError(format!("{at}: {} isn't UTF-8 text", path.display())))
}

/// `path` with `/` between its parts, whatever the platform writes.
fn slashed(path: &Path) -> String {
    let parts: Vec<String> = path
        .iter()
        .map(|c| c.to_string_lossy().into_owned())
        .collect();
    parts.join("/")
}
