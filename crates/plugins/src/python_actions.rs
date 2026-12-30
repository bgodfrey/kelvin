use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use kelvin_engine::project::env_vars::Environment;
use kelvin_engine::project::pcm::{held_packages, package_plugin_folder, registered_packages, third_party_path, user_cache_path};
use kelvin_engine::project::user_settings_dir;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Entry {
    pub index: usize,
    pub name: String,
    pub category: String,
    pub class_name: String,
    pub description: String,
    pub path: String,
    pub show_toolbar_button: bool,
}

#[derive(Deserialize, Serialize)]
struct Package {
    version: String,
    installed: u64,
    folder: PathBuf,
    entries: Vec<Entry>,
    api: bool,
}

fn current() -> io::Result<BTreeMap<String, Package>> {
    let dir = user_settings_dir().ok_or_else(|| io::Error::other("The settings folder is unavailable."))?;
    let root = third_party_path(&Environment::from_process()).ok_or_else(|| io::Error::other("The plugin folder is unavailable."))?;
    let held = held_packages(&dir)?;
    let mut packages = BTreeMap::new();
    for entry in registered_packages(&dir)? {
        let id = entry.package.identifier;
        let folder = package_plugin_folder(&root, &id);
        if held.contains(&id) || !folder.is_dir() || folder.parent().is_none_or(|p| p != root.join("plugins")) { continue; }
        packages.insert(id, Package {
            version: entry.current_version,
            installed: entry.install_timestamp,
            folder,
            entries: Vec::new(),
            api: false,
        });
    }
    Ok(packages)
}

fn file() -> io::Result<PathBuf> {
    let root = user_cache_path().ok_or_else(|| io::Error::other("The cache folder is unavailable."))?;
    Ok(root.join("kelvin-plugin-actions.json"))
}

pub fn remember(entries: &[Entry], api: &[&Path]) -> io::Result<()> {
    let path = file()?;
    if entries.is_empty() && api.is_empty() && !path.exists() { return Ok(()); }
    let mut packages = current()?;
    packages.retain(|_, package| {
        package.entries = entries.iter().filter(|e| Path::new(&e.path).starts_with(&package.folder)).cloned().collect();
        package.api = api.iter().any(|path| path.starts_with(&package.folder));
        package.api || !package.entries.is_empty()
    });
    if packages.is_empty() && !path.exists() { return Ok(()); }
    if let Some(folder) = path.parent() { std::fs::create_dir_all(folder)?; }
    kelvin_engine::atomic_file::write(&path, &serde_json::to_vec(&packages)?)
}

pub fn restore() -> io::Result<(Vec<Entry>, Vec<PathBuf>)> {
    let bytes = match std::fs::read(file()?) {
        Ok(bytes) => bytes,
        Err(why) if why.kind() == io::ErrorKind::NotFound => return Ok(Default::default()),
        Err(why) => return Err(why),
    };
    let known: BTreeMap<String, Package> = serde_json::from_slice(&bytes)?;
    let installed = current()?;
    let mut entries = Vec::new();
    let mut api = Vec::new();
    for (id, package) in known {
        let Some(live) = installed.get(&id) else { continue };
        if live.version != package.version || live.installed != package.installed || live.folder != package.folder { continue; }
        entries.extend(package.entries.into_iter().filter(|entry| Path::new(&entry.path).starts_with(&live.folder)));
        if package.api { api.push(package.folder); }
    }
    entries.sort_by_key(|entry| entry.index);
    for (index, entry) in entries.iter_mut().enumerate() { entry.index = index; }
    Ok((entries, api))
}
