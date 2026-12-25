// Port of KiCad 10.0.8 kicad/pcm/pcm.cpp and kicad/pcm/pcm_task_manager.cpp.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use regex::Regex;
use serde_json::Value;

use super::archiver::Report;
use super::backup::sha256_hex;
use super::env_vars::{Environment, stock_data_dir, versioned_env_var_name};
use super::pcm_data::{Contact, InstallationEntry, Package, PackageRuntime, PackageVersion, Repository, VersionStatus, dump};
use super::platform::user_document_path;
use super::zip;
use crate::json_schema::JsonSchemaValidator;

pub const PACKAGE_DIRECTORIES: [&str; 8] = ["plugins", "footprints", "3dmodels", "symbols", "resources", "colors", "templates", "scripts"];

pub const KICAD_VERSION: (i32, i32, i32) = (10, 0, 8);

const DEFAULT_DOWNLOAD_MEM_LIMIT: u64 = 10 * 1024 * 1024;
const RESOURCES_LIMIT: u64 = 100 * 1024 * 1024;
const UNSIZED_ARCHIVE_LIMIT: u64 = 1 << 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PackageState {
    Available,
    Unavailable,
    Installed,
    PendingInstall,
    PendingUninstall,
    PendingUpdate,
    UpdateAvailable,
}

#[derive(Debug)]
pub enum PcmError {
    Cancelled,
    Download(String),
    TooLarge(String),
    Parse(String),
    HashMismatch(String),
    UnknownRepository(String),
    Metadata(String),
    Escapes(String),
    Extract,
}

impl fmt::Display for PcmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PcmError::Cancelled => write!(f, "Download cancelled."),
            PcmError::Download(url) => write!(f, "Unable to download '{url}'."),
            PcmError::TooLarge(url) => write!(f, "Download of '{url}' is larger than the limit."),
            PcmError::Parse(message) => write!(f, "Unable to parse repository: {message}"),
            PcmError::HashMismatch(what) => write!(f, "{what}"),
            PcmError::UnknownRepository(id) => write!(f, "Repository '{id}' is not in the repository list."),
            PcmError::Metadata(message) => write!(f, "{message}"),
            PcmError::Escapes(name) => write!(f, "Package archive entry '{name}' would be extracted outside of the package directory."),
            PcmError::Extract => write!(f, "Error extracting file!"),
        }
    }
}

impl std::error::Error for PcmError {}

fn atoi(text: &str) -> i32 {
    let text = text.trim_start();
    let (sign, digits) = match text.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, text.strip_prefix('+').unwrap_or(text)),
    };
    let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
    digits[..end].parse::<i32>().map_or(0, |n| sign * n)
}

fn parse_version_tuple(version: &str, default: i32) -> (i32, i32, i32) {
    let mut tokens = version.split('.');
    let major = atoi(tokens.next().unwrap_or(""));
    let minor = tokens.next().map_or(default, atoi);
    let patch = tokens.next().map_or(default, atoi);
    (major, minor, patch)
}

pub fn platform() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    }
}

pub fn prepare_package(package: &mut Package) {
    for version in &mut package.versions {
        let (major, minor, patch) = parse_version_tuple(&version.version, 0);
        version.parsed_version = (version.version_epoch.unwrap_or(0), major, minor, patch);
        version.compatible = true;
        if parse_version_tuple(&version.kicad_version, 0) > KICAD_VERSION {
            version.compatible = false;
        }
        if version.kicad_version_max.as_deref().is_some_and(|max| parse_version_tuple(max, 999) < KICAD_VERSION) {
            version.compatible = false;
        }
        if !version.platforms.is_empty() && !version.platforms.iter().any(|p| p == platform()) {
            version.compatible = false;
        }
    }
    package.versions.sort_by(|a, b| b.parsed_version.cmp(&a.parsed_version));
}

pub fn search_rank(package: &Package, search: &str) -> i32 {
    let lower = search.to_lowercase();
    let terms: Vec<&str> = lower.split(' ').filter(|t| !t.is_empty()).collect();
    let matches = |text: &str| {
        let text = text.to_lowercase();
        terms.iter().filter(|term| text.contains(**term)).count() as i32
    };
    let mut rank = 0;
    if terms.len() == 1 && terms[0] == package.identifier {
        rank += 10000;
    }
    if terms.len() == 1 && matches(&package.identifier) > 0 {
        rank += 1000;
    }
    rank += 500 * matches(&package.name);
    rank += package.tags.iter().map(|tag| 100 * matches(tag)).sum::<i32>();
    rank += 10 * matches(&package.description);
    rank += 10 * matches(&package.description_full);
    rank += matches(&package.author.name);
    if let Some(maintainer) = &package.maintainer {
        rank += 3 * matches(&maintainer.name);
    }
    for (key, value) in &package.resources {
        rank += matches(key);
        rank += matches(value);
    }
    if terms.len() == 1 && terms[0] == package.license {
        rank += 1;
    }
    rank
}

pub fn repository_id(url: &str) -> String {
    sha256_hex(url.as_bytes())[..16].to_string()
}

pub fn download(url: &str, limit: u64) -> Result<Vec<u8>, PcmError> {
    download_with_progress(url, limit, &mut |_, _| {})
}

pub fn download_with_progress(url: &str, limit: u64, progress: crate::http_lib::transport::Progress) -> Result<Vec<u8>, PcmError> {
    download_archive(url, limit, None, progress)
}

fn download_archive(url: &str, limit: u64, stop: Option<&AtomicBool>, progress: crate::http_lib::transport::Progress) -> Result<Vec<u8>, PcmError> {
    let path = match url.strip_prefix("file://") {
        Some(rest) => PathBuf::from(rest.strip_prefix('/').filter(|r| cfg!(windows) && r.as_bytes().get(1) == Some(&b':')).unwrap_or(rest)),
        None if url.starts_with("http://") || url.starts_with("https://") => {
            let (status, body) = crate::http_lib::transport::get_bytes_with_progress(url, &[], limit, stop, progress).map_err(|error| {
                if stop.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                    return PcmError::Cancelled;
                }
                let failed = if error.message().starts_with(crate::http_lib::transport::TOO_LARGE) { PcmError::TooLarge } else { PcmError::Download };
                failed(url.to_string())
            })?;
            if status != 200 {
                return Err(PcmError::Download(url.to_string()));
            }
            return Ok(body);
        }
        None => PathBuf::from(url),
    };
    let size = std::fs::metadata(&path).map_err(|_| PcmError::Download(url.to_string()))?.len();
    if size > limit {
        return Err(PcmError::TooLarge(url.to_string()));
    }
    let bytes = std::fs::read(&path).map_err(|_| PcmError::Download(url.to_string()))?;
    progress(size, Some(size));
    Ok(bytes)
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub fn user_cache_base() -> Option<PathBuf> {
    Some(match std::env::var_os("KICAD_CACHE_HOME").filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None if cfg!(windows) => PathBuf::from(std::env::var_os("LOCALAPPDATA")?),
        None if cfg!(target_os = "macos") => PathBuf::from(std::env::var_os("HOME")?).join("Library/Caches"),
        None => std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".cache")))?,
    })
}

pub fn user_cache_path() -> Option<PathBuf> {
    Some(user_cache_base()?.join("kicad").join("10.0"))
}

pub fn validate_json(json: &Value, schema_version: i32, uri: &str) -> Result<(), String> {
    let name = if schema_version >= 2 { "pcm.v2.schema.json" } else { "pcm.v1.schema.json" };
    let path = stock_data_dir().map(|dir| dir.join("schemas").join(name)).ok_or_else(|| format!("schema file '{name}' not found"))?;
    let validator = JsonSchemaValidator::from_file(&path).map_err(|error| error.to_string())?;
    let errors = validator.validate(json, uri).map_err(|error| error.to_string())?;
    match errors.first() {
        Some(first) => Err(format!("At {}, value:\n{}\n{}\n", first.pointer, first.instance, first.message)),
        None => Ok(()),
    }
}

pub fn third_party_path(environment: &Environment) -> Option<PathBuf> {
    match environment.get(&versioned_env_var_name("3RD_PARTY")) {
        Some(dir) => Some(PathBuf::from(dir)),
        None => Some(user_document_path()?.join("3rdparty")),
    }
}

pub struct ContentManager {
    pub third_party: PathBuf,
    pub settings_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub installed: BTreeMap<String, InstallationEntry>,
    pub repositories: Vec<(String, String, String)>,
    cache: HashMap<String, Repository>,
}

fn fallback_entry(dir_name: &str, identifier: String, modified: u64) -> InstallationEntry {
    let version = PackageVersion {
        version: "0.0".into(),
        status: VersionStatus::Stable,
        kicad_version: "10.0".into(),
        version_epoch: None,
        download_url: None,
        download_sha256: None,
        download_size: None,
        install_size: None,
        runtime: None,
        platforms: Vec::new(),
        kicad_version_max: None,
        keep_on_update: Vec::new(),
        parsed_version: (0, 0, 0, 0),
        compatible: true,
    };
    let package = Package {
        name: dir_name.to_string(),
        description: String::new(),
        description_full: String::new(),
        identifier,
        kind: super::pcm_data::PackageType::Invalid,
        category: None,
        author: Contact::default(),
        maintainer: None,
        license: String::new(),
        resources: BTreeMap::new(),
        tags: Vec::new(),
        keep_on_update: Vec::new(),
        versions: vec![version],
    };
    InstallationEntry {
        package,
        current_version: "0.0".into(),
        repository_id: String::new(),
        repository_name: "<unknown>".into(),
        install_timestamp: modified,
        pinned: false,
        update_available: false,
    }
}

impl ContentManager {
    pub fn new(third_party: PathBuf, settings_dir: PathBuf, cache_dir: PathBuf) -> (ContentManager, Vec<Report>) {
        let mut reports = Vec::new();
        let mut installed = BTreeMap::new();
        if let Ok(text) = std::fs::read_to_string(settings_dir.join("installed_packages.json")) {
            let parsed = serde_json::from_str::<Value>(&text).map_err(|e| e.to_string()).and_then(|js| match js.get("packages") {
                Some(Value::Array(list)) => list.iter().map(|entry| serde_json::from_value::<InstallationEntry>(entry.clone()).map_err(|e| e.to_string())).collect(),
                _ => Ok(Vec::new()),
            });
            match parsed {
                Ok(entries) => installed.extend(entries.into_iter().map(|e: InstallationEntry| (e.package.identifier.clone(), e))),
                Err(error) => reports.push(Report::Error(format!("Error loading installed packages list: {error}"))),
            }
        }
        for dir in PACKAGE_DIRECTORIES {
            let Ok(entries) = std::fs::read_dir(third_party.join(dir)) else { continue };
            for entry in entries.flatten().filter(|e| e.path().is_dir()) {
                let name = entry.file_name().to_string_lossy().into_owned();
                let identifier = name.replace('_', ".");
                if installed.contains_key(&identifier) {
                    continue;
                }
                let modified = entry.metadata().ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
                installed.insert(identifier.clone(), fallback_entry(&name, identifier, modified));
            }
        }
        for entry in installed.values_mut() {
            prepare_package(&mut entry.package);
        }
        (ContentManager { third_party, settings_dir, cache_dir, installed, repositories: Vec::new(), cache: HashMap::new() }, reports)
    }

    fn repository_cache_dir(&self, id: &str) -> PathBuf {
        self.cache_dir.join("pcm").join(id)
    }

    pub fn set_repository_list(&mut self, repositories: &[(String, String)]) {
        let dropped: Vec<String> = self.repositories.iter().filter(|(_, name, _)| !repositories.iter().any(|(n, _)| n == name)).map(|(id, ..)| id.clone()).collect();
        for id in dropped {
            self.discard_repository_cache(&id);
        }
        self.cache.clear();
        self.repositories = repositories.iter().map(|(name, url)| (repository_id(url), name.clone(), url.clone())).collect();
    }

    pub fn discard_repository_cache(&mut self, id: &str) {
        self.cache.remove(id);
        let _ = std::fs::remove_dir_all(self.repository_cache_dir(id));
    }

    pub fn fetch_repository(url: &str) -> Result<Repository, PcmError> {
        let bytes = download(url, 20480)?;
        let js: Value = serde_json::from_slice(&bytes).map_err(|e| PcmError::Parse(e.to_string()))?;
        let schema_version = js.get("schema_version").and_then(Value::as_i64).unwrap_or(1) as i32;
        validate_json(&js, schema_version, "#/definitions/Repository").map_err(PcmError::Parse)?;
        let mut repository: Repository = serde_json::from_value(js).map_err(|e| PcmError::Parse(e.to_string()))?;
        repository.schema_version = schema_version;
        Ok(repository)
    }

    fn fetch_packages(url: &str, hash: Option<&str>, schema_version: i32) -> Result<Vec<Package>, PcmError> {
        let bytes = download(url, DEFAULT_DOWNLOAD_MEM_LIMIT)?;
        if hash.is_some_and(|h| h != sha256_hex(&bytes)) {
            return Err(PcmError::HashMismatch("Packages hash doesn't match. Repository may be corrupted.".into()));
        }
        let js: Value = serde_json::from_slice(&bytes).map_err(|e| PcmError::Parse(e.to_string()))?;
        validate_json(&js, schema_version, "#/definitions/PackageArray").map_err(|e| PcmError::Parse(format!("Unable to parse packages metadata:\n\n{e}")))?;
        serde_json::from_value(js.get("packages").cloned().unwrap_or(Value::Null)).map_err(|e| PcmError::Parse(format!("Unable to parse packages metadata:\n\n{e}")))
    }

    pub fn cache_repository(&mut self, id: &str) -> Result<Vec<Report>, PcmError> {
        if self.cache.contains_key(id) {
            return Ok(Vec::new());
        }
        let url = self.repositories.iter().find(|(rid, ..)| rid == id).map(|(.., url)| url.clone()).ok_or_else(|| PcmError::UnknownRepository(id.to_string()))?;
        let mut reports = Vec::new();
        let mut current = Self::fetch_repository(&url)?;
        let dir = self.repository_cache_dir(id);
        let repo_cache = dir.join("repository.json");
        let packages_cache = dir.join("packages.json");
        let saved = std::fs::read_to_string(&repo_cache).ok().and_then(|text| serde_json::from_str::<Repository>(&text).ok());
        let cached_packages = match saved {
            Some(saved) if saved.packages.update_timestamp == current.packages.update_timestamp => std::fs::read_to_string(&packages_cache)
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
                .and_then(|js| serde_json::from_value::<Vec<Package>>(js.get("packages")?.clone()).ok())
                .map(|list| (saved, list)),
            _ => None,
        };
        let mut repository = match cached_packages {
            Some((mut saved, list)) => {
                saved.package_list = list;
                saved
            }
            None => {
                current.package_list = Self::fetch_packages(&current.packages.url, current.packages.sha256.as_deref(), current.schema_version)?;
                let _ = std::fs::create_dir_all(&dir);
                let _ = std::fs::write(&repo_cache, format!("{}\n", dump(&current)));
                let _ = std::fs::write(&packages_cache, format!("{}\n", dump(&serde_json::json!({ "packages": current.package_list }))));
                current
            }
        };
        for package in &mut repository.package_list {
            prepare_package(package);
        }
        if let Some(resources) = &repository.resources {
            let file = dir.join("resources.zip");
            let mtime = std::fs::metadata(&file).ok().and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
            if mtime + 600 < now() && mtime < resources.update_timestamp {
                match download(&resources.url, RESOURCES_LIMIT) {
                    Ok(bytes) if resources.sha256.as_deref().is_none_or(|h| h == sha256_hex(&bytes)) => {
                        let _ = std::fs::create_dir_all(&dir);
                        let _ = std::fs::write(&file, bytes);
                    }
                    Ok(_) => {
                        reports.push(Report::Error("Resources file hash doesn't match and will not be used. Repository may be corrupted.".into()));
                        let _ = std::fs::remove_file(&file);
                    }
                    Err(_) => {
                        let _ = std::fs::remove_file(&file);
                    }
                }
            }
        }
        self.cache.insert(id.to_string(), repository);
        self.update_installed_packages_metadata(id);
        Ok(reports)
    }

    pub fn repository_package_icons(&self, id: &str) -> BTreeMap<String, Vec<u8>> {
        let mut icons = BTreeMap::new();
        let Ok(archive) = std::fs::read(self.repository_cache_dir(id).join("resources.zip")) else { return icons };
        let Ok(entries) = zip::entries(&archive) else { return icons };
        for entry in &entries {
            let Some(parts) = split_archive_entry_name(&entry.name) else { continue };
            if let [package, file] = parts.as_slice() && file == "icon.png" && let Ok(data) = zip::read(&archive, entry) {
                icons.insert(package.clone(), data);
            }
        }
        icons
    }

    pub fn installed_package_icons(&self) -> BTreeMap<String, Vec<u8>> {
        let mut icons = BTreeMap::new();
        let Ok(folders) = std::fs::read_dir(self.third_party.join("resources")) else { return icons };
        for folder in folders.flatten().filter(|folder| folder.path().is_dir()) {
            if let Ok(data) = std::fs::read(folder.path().join("icon.png")) {
                icons.insert(folder.file_name().to_string_lossy().replace('_', "."), data);
            }
        }
        icons
    }

    pub fn repository_packages(&self, id: &str) -> &[Package] {
        self.cache.get(id).map_or(&[], |r| r.package_list.as_slice())
    }

    fn update_installed_packages_metadata(&mut self, id: &str) {
        let Some(repository) = self.cache.get(id) else { return };
        for entry in self.installed.values_mut().filter(|e| e.repository_id == id) {
            let Some(fresh) = repository.package_list.iter().find(|p| p.identifier == entry.package.identifier) else { continue };
            let current = entry.package.versions.iter().find(|v| v.version == entry.current_version).cloned();
            entry.package = fresh.clone();
            if !entry.package.versions.iter().any(|v| v.version == entry.current_version)
                && let Some(current) = current
            {
                entry.package.versions.push(current);
                entry.package.versions.sort_by(|a, b| b.parsed_version.cmp(&a.parsed_version));
            }
        }
    }

    pub fn package_update_version(&self, package: &Package) -> Option<String> {
        let entry = self.installed.get(&package.identifier)?;
        let installed = entry.package.versions.iter().find(|v| v.version == entry.current_version)?;
        package.versions.iter().find(|v| v.compatible && installed.status as u8 >= v.status as u8 && installed.parsed_version < v.parsed_version).map(|v| v.version.clone())
    }

    pub fn package_state(&mut self, repository_id: &str, package_id: &str) -> PackageState {
        let installed = self.installed.contains_key(package_id);
        let fallback = if installed { PackageState::Installed } else { PackageState::Unavailable };
        if repository_id.is_empty() || self.cache_repository(repository_id).is_err() {
            return fallback;
        }
        let Some(package) = self.cache.get(repository_id).and_then(|r| r.package_list.iter().find(|p| p.identifier == package_id)).cloned() else { return fallback };
        if installed {
            return if self.package_update_version(&package).is_some() { PackageState::UpdateAvailable } else { PackageState::Installed };
        }
        if package.versions.iter().any(|v| v.compatible) { PackageState::Available } else { PackageState::Unavailable }
    }

    pub fn mark_installed(&mut self, package: &Package, version: &str, repository_id: &str) -> bool {
        let pinned = self.installed.remove(&package.identifier).is_some_and(|e| e.pinned);
        let repository_name = if repository_id.is_empty() {
            "Local file".to_string()
        } else {
            self.cache.get(repository_id).map_or_else(|| "Unknown".to_string(), |r| r.name.clone())
        };
        let entry = InstallationEntry {
            package: package.clone(),
            current_version: version.to_string(),
            repository_id: repository_id.to_string(),
            repository_name,
            install_timestamp: now(),
            pinned,
            update_available: false,
        };
        self.installed.insert(package.identifier.clone(), entry);
        package.versions.first().and_then(|v| v.runtime) == Some(PackageRuntime::Ipc)
    }

    pub fn mark_uninstalled(&mut self, package_id: &str) {
        self.installed.remove(package_id);
    }

    pub fn set_pinned(&mut self, package_id: &str, pinned: bool) {
        if let Some(entry) = self.installed.get_mut(package_id) {
            entry.pinned = pinned;
        }
    }

    pub fn installed_packages(&self) -> Vec<&InstallationEntry> {
        let mut list: Vec<&InstallationEntry> = self.installed.values().collect();
        list.sort_by(|a, b| a.install_timestamp.cmp(&b.install_timestamp).then_with(|| a.package.identifier.cmp(&b.package.identifier)));
        list
    }

    pub fn save_installed_packages(&self) -> std::io::Result<()> {
        let packages: Vec<&InstallationEntry> = self.installed.values().collect();
        std::fs::create_dir_all(&self.settings_dir)?;
        std::fs::write(self.settings_dir.join("installed_packages.json"), format!("{}\n", dump(&serde_json::json!({ "packages": packages }))))
    }

    pub fn extract(&self, archive: &[u8], package_id: &str) -> Result<(), PcmError> {
        let entries = zip::entries(archive).map_err(|_| PcmError::Extract)?;
        let clean_id = package_id.replace('.', "_");
        for entry in &entries {
            let parts = split_archive_entry_name(&entry.name).ok_or_else(|| PcmError::Escapes(entry.name.clone()))?;
            if entry.is_dir() || parts.len() < 2 || !PACKAGE_DIRECTORIES.contains(&parts[0].as_str()) {
                continue;
            }
            let mut target = self.third_party.join(&parts[0]).join(&clean_id);
            for part in &parts[1..] {
                target.push(part);
            }
            let data = zip::read(archive, entry).map_err(|_| PcmError::Extract)?;
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(|_| PcmError::Extract)?;
            }
            std::fs::write(&target, data).map_err(|_| PcmError::Extract)?;
        }
        Ok(())
    }

    pub fn delete_package_directories(&self, package_id: &str, keep: &[Regex]) -> Vec<Report> {
        let clean_id = package_id.replace('.', "_");
        let mut reports = Vec::new();
        for dir in PACKAGE_DIRECTORIES {
            let d = self.third_party.join(dir).join(&clean_id);
            if !d.is_dir() {
                continue;
            }
            reports.push(Report::Info(format!("Removing directory {}", d.display())));
            if keep.is_empty() {
                if crate::fs_retry::remove_dir_all(&d).is_err() {
                    reports.push(Report::Error(format!("Failed to remove directory {}", d.display())));
                }
                continue;
            }
            let (mut files, mut dirs) = (Vec::new(), Vec::new());
            collect(&d, &mut files, &mut dirs);
            let deepest_first = |a: &String, b: &String| b.len().cmp(&a.len()).then_with(|| a.cmp(b));
            files.sort_by(deepest_first);
            dirs.sort_by(deepest_first);
            let prefix = self.third_party.join("").to_string_lossy().len();
            for file in &files {
                let relative = file.get(prefix..).unwrap_or(file).replace('\\', "/");
                if !keep.iter().any(|re| re.is_match(&relative)) {
                    let _ = crate::fs_retry::remove_file(Path::new(file));
                }
            }
            for empty in &dirs {
                let _ = std::fs::remove_dir(empty);
            }
            let _ = std::fs::remove_dir(&d);
        }
        reports
    }

    pub fn install_archive(&mut self, package: &Package, version: &str, repository_id: &str, archive: &[u8], update: bool) -> Result<Vec<Report>, PcmError> {
        let Some(pkgver) = package.versions.iter().find(|v| v.version == version) else {
            return Err(PcmError::Metadata(format!("Version {version} of package {} not found!", package.identifier)));
        };
        if pkgver.download_sha256.as_deref().is_some_and(|h| h != sha256_hex(archive)) {
            return Err(PcmError::HashMismatch(format!(
                "Downloaded archive hash for package {} does not match repository entry. This may indicate a problem with the package, if the issue persists report this to repository maintainers.",
                package.name
            )));
        }
        let mut reports = Vec::new();
        if update {
            reports.push(Report::Info(format!("Removing previous version of package '{}'.", package.name)));
            reports.extend(self.delete_package_directories(&package.identifier, &keep_on_update(package, pkgver)));
        }
        reports.push(Report::Info(format!("Installing package '{}'.", package.name)));
        match self.extract(archive, &package.identifier) {
            Ok(()) => {
                self.mark_installed(package, &pkgver.version, repository_id);
            }
            Err(error) => {
                self.delete_package_directories(&package.identifier, &[]);
                reports.push(Report::Error(error.to_string()));
            }
        }
        Ok(reports)
    }

    pub fn download_and_install(&mut self, repository_id: &str, package_id: &str, version: &str, update: bool) -> Result<Vec<Report>, PcmError> {
        self.download_and_install_with_progress(repository_id, package_id, version, update, None, &mut |_, _| {})
    }

    pub fn download_and_install_with_progress(&mut self, repository_id: &str, package_id: &str, version: &str, update: bool, stop: Option<&AtomicBool>, progress: crate::http_lib::transport::Progress) -> Result<Vec<Report>, PcmError> {
        self.cache_repository(repository_id)?;
        let package = self
            .repository_packages(repository_id)
            .iter()
            .find(|p| p.identifier == package_id)
            .cloned()
            .ok_or_else(|| PcmError::Metadata(format!("Package {package_id} not found!")))?;
        let url = package.versions.iter().find(|v| v.version == version).and_then(|v| v.download_url.clone()).ok_or_else(|| PcmError::Metadata(format!("Version {version} of package {package_id} not found!")))?;
        let size = package.versions.iter().find(|v| v.version == version).and_then(|v| v.download_size).unwrap_or(UNSIZED_ARCHIVE_LIMIT);
        let archive = download_archive(&url, size.max(DEFAULT_DOWNLOAD_MEM_LIMIT), stop, progress)?;
        if stop.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
            return Err(PcmError::Cancelled);
        }
        self.install_archive(&package, version, repository_id, &archive, update)
    }

    pub fn install_from_file(&mut self, archive: &[u8]) -> Result<(Package, bool, Vec<Report>), PcmError> {
        let entries = zip::entries(archive).map_err(|_| PcmError::Metadata("Invalid archive file format.".into()))?;
        let metadata = entries
            .iter()
            .find(|e| e.name == "metadata.json")
            .and_then(|e| zip::read(archive, e).ok())
            .ok_or_else(|| PcmError::Metadata("Archive does not contain a valid metadata.json file".into()))?;
        let metadata: Value = serde_json::from_slice(&metadata).map_err(|e| PcmError::Metadata(format!("Unable to parse package metadata:\n\n{e}")))?;
        validate_json(&metadata, 2, "#").map_err(|e| PcmError::Metadata(format!("Unable to parse package metadata:\n\n{e}")))?;
        let mut package: Package = serde_json::from_value(metadata).map_err(|e| PcmError::Metadata(format!("Unable to parse package metadata:\n\n{e}")))?;
        prepare_package(&mut package);
        if package.versions.len() != 1 {
            return Err(PcmError::Metadata("Archive metadata must have a single version defined".into()));
        }
        let update = self.installed.contains_key(&package.identifier);
        let mut reports = Vec::new();
        if update {
            reports.push(Report::Info(format!("Removing previous version of package '{}'.", package.name)));
            reports.extend(self.delete_package_directories(&package.identifier, &keep_on_update(&package, &package.versions[0])));
        }
        match self.extract(archive, &package.identifier) {
            Ok(()) => {
                let version = package.versions[0].version.clone();
                self.mark_installed(&package, &version, "");
            }
            Err(error) => {
                self.delete_package_directories(&package.identifier, &[]);
                reports.push(Report::Error(error.to_string()));
            }
        }
        Ok((package, update, reports))
    }

    pub fn uninstall(&mut self, package_id: &str) -> Vec<Report> {
        let name = self.installed.get(package_id).map_or_else(|| package_id.to_string(), |e| e.package.name.clone());
        let mut reports = self.delete_package_directories(package_id, &[]);
        self.mark_uninstalled(package_id);
        reports.push(Report::Info(format!("Package {name} uninstalled")));
        reports
    }
}

fn collect(dir: &Path, files: &mut Vec<String>, dirs: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            dirs.push(path.to_string_lossy().into_owned());
            collect(&path, files, dirs);
        } else {
            files.push(path.to_string_lossy().into_owned());
        }
    }
}

pub fn keep_on_update(package: &Package, version: &PackageVersion) -> Vec<Regex> {
    package.keep_on_update.iter().chain(&version.keep_on_update).filter_map(|re| Regex::new(re).ok()).collect()
}

pub fn split_archive_entry_name(name: &str) -> Option<Vec<String>> {
    if name.is_empty() || name.contains('\0') {
        return None;
    }
    let normalized = name.replace('\\', "/");
    let bytes = normalized.as_bytes();
    if normalized.starts_with('/') || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':') {
        return None;
    }
    let mut parts = Vec::new();
    for part in normalized.split('/') {
        match part {
            "" | "." => {}
            ".." => return None,
            _ if cfg!(windows) && (part.contains(':') || part.ends_with('.') || part.ends_with(' ')) => return None,
            _ => parts.push(part.to_string()),
        }
    }
    (!parts.is_empty()).then_some(parts)
}
