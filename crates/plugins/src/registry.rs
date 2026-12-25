use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use kelvin_engine::settings::settings_manager::{Platform, calculate_user_settings_path};

use crate::builtin;
use crate::error::Failure;
use crate::manifest::{FILE_NAME, Manifest};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    BuiltIn,
    User,
    Project,
}

impl Scope {
    pub fn name(self) -> &'static str {
        match self {
            Scope::BuiltIn => "built-in",
            Scope::User => "user",
            Scope::Project => "project",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plugin {
    pub manifest: Manifest,
    pub dir: PathBuf,
    pub scope: Scope,
    pub source: String,
    pub preview: Option<String>,
    pub stamp: Stamp,
}

const STAMPED_FILES: usize = 4_096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Stamp {
    files: u64,
    truncated: bool,
}

impl Stamp {
    pub fn of(dir: &Path) -> Stamp {
        let mut found = Vec::new();
        let truncated = !list(dir, "", &mut found);
        let mut hasher = DefaultHasher::new();
        found.hash(&mut hasher);
        Stamp { files: hasher.finish(), truncated }
    }
}

fn list(dir: &Path, prefix: &str, found: &mut Vec<(String, Option<std::time::SystemTime>, u64)>) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else { return true };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if matches!(name.as_str(), ".git" | "__pycache__" | ".DS_Store") {
            continue;
        }
        let Ok(data) = entry.metadata() else { continue };
        let relative = format!("{prefix}{name}");
        if data.is_dir() {
            if !list(&entry.path(), &format!("{relative}/"), found) {
                return false;
            }
        } else if found.len() == STAMPED_FILES {
            return false;
        } else {
            found.push((relative, data.modified().ok(), data.len()));
        }
    }
    true
}

impl Plugin {
    pub fn load(dir: &Path, scope: Scope) -> Result<Plugin, Failure> {
        let stamp = Stamp::of(dir);
        let read = |name: &str| {
            std::fs::read_to_string(dir.join(name)).map_err(|error| Failure::new("cannot read the plugin", dir.join(name).display().to_string(), error.to_string(), "the plugin folder holds kelvin-plugin.toml beside its script; check the folder"))
        };
        let manifest = Manifest::parse(&read(FILE_NAME)?)?;
        let resolved = |path: &Path| std::fs::canonicalize(path).ok();
        for script in std::iter::once(&manifest.entry).chain(&manifest.preview) {
            if let (Some(file), Some(folder)) = (resolved(&dir.join(script)), resolved(dir))
                && !file.starts_with(&folder)
            {
                return Err(Failure::new("bad manifest", format!("{FILE_NAME} entry"), format!("{script} is a link out of the plugin folder"), "keep the script inside the plugin folder"));
            }
        }
        let source = read(&manifest.entry)?;
        let preview = manifest.preview.as_deref().map(read).transpose()?;
        Ok(Plugin { manifest, dir: dir.to_path_buf(), scope, source, preview, stamp })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Broken {
    pub id: String,
    pub dir: PathBuf,
    pub failure: Failure,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    pub loaded: Vec<String>,
    pub removed: Vec<String>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.loaded.is_empty() && self.removed.is_empty()
    }
}

pub fn config_dir() -> PathBuf {
    calculate_user_settings_path(Platform::current(), &|name| std::env::var(name).ok(), true, true)
}

pub fn user_plugins() -> PathBuf {
    config_dir().join("plugins")
}

pub fn scope_of(dir: &Path) -> Scope {
    let user = std::fs::canonicalize(user_plugins()).ok();
    let parent = std::fs::canonicalize(dir).ok().and_then(|dir| dir.parent().map(Path::to_path_buf));
    if user.is_some() && parent == user { Scope::User } else { Scope::Project }
}

pub fn project_plugins(project: &Path) -> PathBuf {
    project.join(".kelvin").join("plugins")
}

#[derive(Debug)]
struct Found {
    scope: Scope,
    stamp: Stamp,
    plugin: Result<Plugin, Failure>,
}

#[derive(Debug)]
pub struct Registry {
    roots: Vec<(PathBuf, Scope)>,
    found: BTreeMap<PathBuf, Found>,
    builtin: Vec<Plugin>,
}

impl Registry {
    pub fn new(project: Option<&Path>) -> Registry {
        Registry::at(project.map(project_plugins), user_plugins()).with_builtins()
    }

    pub fn with_builtins(mut self) -> Registry {
        self.builtin = builtin::all();
        self
    }

    pub fn at(project: Option<PathBuf>, user: PathBuf) -> Registry {
        let mut roots = vec![(user, Scope::User)];
        roots.extend(project.map(|dir| (dir, Scope::Project)));
        let mut registry = Registry { roots, found: BTreeMap::new(), builtin: Vec::new() };
        registry.refresh();
        registry
    }

    pub fn roots(&self) -> impl Iterator<Item = &Path> {
        self.roots.iter().map(|(root, _)| root.as_path())
    }

    pub fn refresh(&mut self) -> Changes {
        let mut changes = Changes::default();
        let mut seen = BTreeMap::new();
        for (root, scope) in &self.roots {
            let Ok(entries) = std::fs::read_dir(root) else { continue };
            for entry in entries.flatten() {
                let dir = entry.path();
                if dir.join(FILE_NAME).is_file() {
                    seen.insert(dir, *scope);
                }
            }
        }
        self.found.retain(|dir, found| {
            let kept = seen.contains_key(dir);
            if !kept {
                changes.removed.push(id_of(dir, &found.plugin));
            }
            kept
        });
        for (dir, scope) in seen {
            let stamp = Stamp::of(&dir);
            if self.found.get(&dir).is_some_and(|found| found.stamp == stamp) {
                continue;
            }
            let plugin = Plugin::load(&dir, scope);
            changes.loaded.push(id_of(&dir, &plugin));
            self.found.insert(dir, Found { scope, stamp, plugin });
        }
        changes
    }

    pub fn plugins(&self) -> Vec<&Plugin> {
        let mut chosen: BTreeMap<&str, &Plugin> = self.builtin.iter().map(|plugin| (plugin.manifest.id.as_str(), plugin)).collect();
        for found in self.found.values() {
            let Ok(plugin) = &found.plugin else { continue };
            if self.collides(found.scope, &plugin.manifest.id) {
                continue;
            }
            let slot = chosen.entry(plugin.manifest.id.as_str()).or_insert(plugin);
            if found.scope == Scope::Project || slot.scope == Scope::BuiltIn {
                *slot = plugin;
            }
        }
        chosen.into_values().collect()
    }

    fn collides(&self, scope: Scope, id: &str) -> bool {
        scope == Scope::Project && self.builtin.iter().any(|plugin| plugin.manifest.id == id)
    }

    pub fn broken(&self) -> Vec<Broken> {
        self.found
            .iter()
            .filter_map(|(dir, found)| {
                let (id, failure) = match &found.plugin {
                    Err(failure) => (id_of(dir, &found.plugin), failure.clone()),
                    Ok(plugin) if self.collides(found.scope, &plugin.manifest.id) => (
                        format!("{} (project)", plugin.manifest.id),
                        Failure::new("id collides with a built-in plugin", dir.display().to_string(), format!("Kelvin ships a plugin with the id {}", plugin.manifest.id), "rename id in kelvin-plugin.toml"),
                    ),
                    Ok(_) => return None,
                };
                Some(Broken { id, dir: dir.clone(), failure })
            })
            .collect()
    }

    pub fn get(&self, id: &str) -> Result<&Plugin, Failure> {
        if let Some(plugin) = self.plugins().into_iter().find(|plugin| plugin.manifest.id == id) {
            return Ok(plugin);
        }
        if let Some(broken) = self.broken().into_iter().find(|broken| broken.id == id) {
            return Err(broken.failure);
        }
        let known: Vec<&str> = self.plugins().iter().map(|plugin| plugin.manifest.id.as_str()).collect();
        let places: Vec<String> = self.roots().map(|root| root.display().to_string()).collect();
        let hint = match known.is_empty() {
            true => format!("no plugin is installed; plugins live in {}", places.join(" and ")),
            false => format!("installed: {}", known.join(", ")),
        };
        Err(Failure::new("no plugin has this id", id, format!("looked in {}", places.join(" and ")), hint))
    }
}

fn id_of(dir: &Path, plugin: &Result<Plugin, Failure>) -> String {
    match plugin {
        Ok(plugin) => plugin.manifest.id.clone(),
        Err(_) => dir.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default(),
    }
}
