use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use kelvin_engine::project::pcm::{ContentManager, platform, repository_id};
use kelvin_engine::project::pcm_data::VersionStatus;

const REPOSITORY: &str = "https://repository.kicad.org/repository.json";

fn files_and_bytes(folder: &Path) -> (u64, u64) {
    let Ok(entries) = fs::read_dir(folder) else { return (0, 0) };
    entries.flatten().fold((0, 0), |(files, bytes), entry| {
        let path = entry.path();
        if path.is_dir() {
            let (inner_files, inner_bytes) = files_and_bytes(&path);
            (files + inner_files, bytes + inner_bytes)
        } else {
            (files + 1, bytes + entry.metadata().map_or(0, |data| data.len()))
        }
    })
}

pub fn run(folder: &str) -> ExitCode {
    let root = PathBuf::from(folder);
    let (third_party, settings, cache) = (root.join("3rdparty"), root.join("settings"), root.join("cache"));
    for made in [&third_party, &settings, &cache] {
        fs::create_dir_all(made).expect("the scratch folder is writable");
    }
    let (mut manager, _) = ContentManager::new(third_party.clone(), settings, cache.clone());
    manager.set_repository_list(&[("KiCad official repository".to_string(), REPOSITORY.to_string())]);
    let id = repository_id(REPOSITORY);
    if let Err(error) = manager.cache_repository(&id) {
        eprintln!("pcm-live: the repository list did not load: {error:?}");
        return ExitCode::FAILURE;
    }
    let packages = manager.repository_packages(&id);
    let (cache_files, cache_bytes) = files_and_bytes(&cache);
    println!("pcm-live: {} packages in the list of {REPOSITORY}; cache {cache_files} files, {cache_bytes} bytes", packages.len());
    let smallest = packages
        .iter()
        .flat_map(|package| package.versions.iter().map(move |version| (package, version)))
        .filter(|(_, version)| version.status == VersionStatus::Stable && version.download_url.is_some() && (version.platforms.is_empty() || version.platforms.iter().any(|name| name == platform())))
        .filter_map(|(package, version)| Some((version.download_size?, package.identifier.clone(), version.version.clone())))
        .min();
    let Some((size, package, version)) = smallest else {
        eprintln!("pcm-live: no stable version with a download size in the list");
        return ExitCode::FAILURE;
    };
    if let Err(error) = manager.download_and_install(&id, &package, &version, false) {
        eprintln!("pcm-live: {package} {version} ({size} bytes) did not install: {error:?}");
        return ExitCode::FAILURE;
    }
    let (installed_files, installed_bytes) = files_and_bytes(&third_party);
    let listed = manager.installed_packages().iter().any(|entry| entry.package.identifier == package);
    println!("pcm-live: installed {package} {version}, download {size} bytes; {installed_files} files, {installed_bytes} bytes under {}; in the installed list: {listed}", third_party.display());
    if listed && installed_files > 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
