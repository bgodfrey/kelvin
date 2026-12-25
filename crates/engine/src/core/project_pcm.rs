use std::path::PathBuf;

use serde_json::{Value, json};

use crate::project::env_vars::Environment;
use crate::project::history::ManagerSettings;
use crate::project::pcm::{ContentManager, repository_id, search_rank, third_party_path, user_cache_path};
use crate::project::pcm_data::Package;
use crate::project::user_settings_dir;

use super::{CommandError, refused};
use super::args::Args;

fn repository_list() -> Vec<(String, String)> {
    let settings = ManagerSettings::load();
    settings.settings.values.pcm_repositories.as_array().into_iter().flatten().filter_map(|r| Some((r["name"].as_str()?.to_string(), r["url"].as_str()?.to_string()))).collect()
}

fn manager() -> Result<ContentManager, CommandError> {
    let third_party = third_party_path(&Environment::from_process()).ok_or_else(|| CommandError::Refused("KiCad's documents folder is unknown".into()))?;
    let settings = user_settings_dir().ok_or_else(|| CommandError::Refused("KiCad's settings folder is unknown".into()))?;
    let cache = user_cache_path().ok_or_else(|| CommandError::Refused("KiCad's cache folder is unknown".into()))?;
    let (mut pcm, _) = ContentManager::new(third_party, settings, cache);
    pcm.set_repository_list(&repository_list());
    Ok(pcm)
}

fn package_json(package: &Package) -> Value {
    json!({
        "identifier": package.identifier,
        "name": package.name,
        "description": package.description,
        "type": package.kind,
        "author": package.author.name,
        "license": package.license,
        "tags": package.tags,
        "versions": package.versions.iter().map(|v| json!({ "version": v.version, "status": v.status, "kicad_version": v.kicad_version, "compatible": v.compatible })).collect::<Vec<_>>(),
    })
}

fn repository_arg(pcm: &ContentManager, arg: &str) -> Result<String, CommandError> {
    pcm.repositories
        .iter()
        .find(|(id, name, url)| id == arg || name == arg || url == arg)
        .map(|(id, ..)| id.clone())
        .ok_or_else(|| CommandError::argument("repository", format!("'{arg}' is not in pcm.repositories")))
}

pub fn repositories(_: &Args) -> Result<Value, CommandError> {
    Ok(Value::Array(repository_list().into_iter().map(|(name, url)| json!({ "id": repository_id(&url), "name": name, "url": url })).collect()))
}

pub fn packages(args: &Args) -> Result<Value, CommandError> {
    let mut pcm = manager()?;
    let id = repository_arg(&pcm, args.text("repository"))?;
    let warnings = pcm.cache_repository(&id).map_err(refused)?;
    let search = args.opt_text("search").unwrap_or("").trim().to_string();
    let mut list: Vec<(i32, Package)> = pcm.repository_packages(&id).iter().map(|p| (if search.is_empty() { 1 } else { search_rank(p, &search) }, p.clone())).filter(|(rank, _)| *rank > 0).collect();
    if !search.is_empty() {
        list.sort_by(|a, b| b.0.cmp(&a.0));
    }
    let out: Vec<Value> = list
        .iter()
        .map(|(_, p)| {
            let mut js = package_json(p);
            js["state"] = serde_json::to_value(pcm.package_state(&id, &p.identifier)).expect("states serialize");
            js
        })
        .collect();
    Ok(json!({ "repository": id, "packages": out, "report": crate::core::project::reports(warnings) }))
}

pub fn installed(_: &Args) -> Result<Value, CommandError> {
    let pcm = manager()?;
    let list: Vec<Value> = pcm
        .installed_packages()
        .iter()
        .map(|e| json!({ "package": package_json(&e.package), "version": e.current_version, "repository": e.repository_name, "pinned": e.pinned, "installed_at": e.install_timestamp }))
        .collect();
    Ok(Value::Array(list))
}

pub fn install(args: &Args) -> Result<Value, CommandError> {
    let mut pcm = manager()?;
    let id = repository_arg(&pcm, args.text("repository"))?;
    pcm.cache_repository(&id).map_err(refused)?;
    let package_id = args.text("package");
    let package = pcm.repository_packages(&id).iter().find(|p| p.identifier == package_id).cloned().ok_or_else(|| CommandError::argument("package", format!("'{package_id}' is not in the repository")))?;
    let version = match args.opt_text("version") {
        Some(v) => v.to_string(),
        None => package.versions.iter().find(|v| v.compatible).map(|v| v.version.clone()).ok_or_else(|| CommandError::Refused(format!("{package_id} has no version for this KiCad")))?,
    };
    let update = pcm.installed.contains_key(package_id);
    let list = pcm.download_and_install(&id, package_id, &version, update).map_err(refused)?;
    pcm.save_installed_packages().map_err(refused)?;
    Ok(json!({ "package": package_id, "version": version, "update": update, "report": crate::core::project::reports(list) }))
}

pub fn install_file(args: &Args) -> Result<Value, CommandError> {
    let mut pcm = manager()?;
    let path = PathBuf::from(args.text("archive"));
    let bytes = std::fs::read(&path).map_err(|_| CommandError::Refused("Could not open archive file.".into()))?;
    let (package, update, list) = pcm.install_from_file(&bytes).map_err(refused)?;
    pcm.save_installed_packages().map_err(refused)?;
    Ok(json!({ "package": package.identifier, "version": package.versions[0].version, "update": update, "report": crate::core::project::reports(list) }))
}

pub fn uninstall(args: &Args) -> Result<Value, CommandError> {
    let mut pcm = manager()?;
    let package_id = args.text("package");
    require_installed(&pcm, package_id)?;
    let list = pcm.uninstall(package_id);
    pcm.save_installed_packages().map_err(refused)?;
    Ok(json!({ "report": crate::core::project::reports(list) }))
}

pub fn pin(args: &Args) -> Result<Value, CommandError> {
    let mut pcm = manager()?;
    let package_id = args.text("package");
    let pinned = args.json("pinned").as_bool().ok_or_else(|| CommandError::argument("pinned", "expected true or false".into()))?;
    set_installed_pin(&mut pcm, package_id, pinned)?;
    Ok(json!({ "package": package_id, "pinned": pinned }))
}

fn require_installed(pcm: &ContentManager, package_id: &str) -> Result<(), CommandError> {
    match pcm.installed.contains_key(package_id) {
        true => Ok(()),
        false => Err(CommandError::argument("package", format!("'{package_id}' is not installed"))),
    }
}

fn set_installed_pin(pcm: &mut ContentManager, package_id: &str, pinned: bool) -> Result<(), CommandError> {
    require_installed(pcm, package_id)?;
    pcm.set_pinned(package_id, pinned);
    pcm.save_installed_packages().map_err(refused)
}
