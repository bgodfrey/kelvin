use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use crate::atomic_file::write as atomic_write;
use crate::http_lib::transport::get_from_one_host;
use crate::pcb::board::Board;
use crate::project::backup::sha256_hex;
use crate::project::env_vars::stock_data_dir;
use crate::project::pcm::user_cache_base;

use super::cache::ModelCache;
use super::discovery::{library_relative, locate};
use super::PluginManager;

pub const REPOSITORY: &str = "https://gitlab.com/api/v4/projects/kicad%2Flibraries%2Fkicad-packages3D/repository/files/";
pub const LIBRARY_TAG: &str = "10.0.8";
const MANIFEST: &str = "stock.tsv";
const PARTIAL: &str = ".kelvin-part.";
const NOT_IN_LIBRARY: &str = "not in KiCad's model library";
const WORKERS: usize = 4;
pub const MAX_MODEL_BYTES: u64 = 100_000_000;
static PARTIALS: AtomicUsize = AtomicUsize::new(0);

pub fn cache_dir() -> Option<PathBuf> {
    Some(user_cache_base()?.join("kelvin").join("10.0").join("3d").join("stock"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wanted {
    pub relative: String,
    pub names: Vec<String>,
    pub parts: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    pub wanted: Vec<Wanted>,
    pub unmatched: Vec<(String, String)>,
}

impl Plan {
    pub fn part_count(&self) -> usize {
        let mut parts: Vec<&str> = self.wanted.iter().flat_map(|wanted| wanted.parts.iter().map(String::as_str)).collect();
        parts.sort_unstable();
        parts.dedup();
        parts.len()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Manifest {
    pub files: BTreeMap<String, (String, u64)>,
    pub names: BTreeMap<String, String>,
    pub absent: BTreeSet<String>,
}

pub fn read_manifest(dir: &Path) -> Manifest {
    let mut manifest = Manifest::default();
    let Ok(text) = fs::read_to_string(dir.join(MANIFEST)) else { return manifest };
    for line in text.lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        match fields.as_slice() {
            ["file", relative, sha256, size] => {
                if let Ok(size) = size.parse() {
                    manifest.files.insert((*relative).to_owned(), ((*sha256).to_owned(), size));
                }
            }
            ["name", name, relative] => {
                manifest.names.insert((*name).to_owned(), (*relative).to_owned());
            }
            ["absent", tag, relative] if *tag == LIBRARY_TAG => {
                manifest.absent.insert((*relative).to_owned());
            }
            _ => {}
        }
    }
    manifest
}

fn write_manifest(dir: &Path, manifest: &Manifest) -> std::io::Result<()> {
    let mut text = String::new();
    for (relative, (sha256, size)) in &manifest.files {
        text.push_str(&format!("file\t{relative}\t{sha256}\t{size}\n"));
    }
    for (name, relative) in &manifest.names {
        text.push_str(&format!("name\t{name}\t{relative}\n"));
    }
    for relative in &manifest.absent {
        text.push_str(&format!("absent\t{LIBRARY_TAG}\t{relative}\n"));
    }
    atomic_write(&dir.join(MANIFEST), text.as_bytes())
}

pub fn forget_absent(dir: &Path) -> std::io::Result<usize> {
    let mut manifest = read_manifest(dir);
    let forgotten = manifest.absent.len();
    if forgotten > 0 {
        manifest.absent.clear();
        write_manifest(dir, &manifest)?;
    }
    Ok(forgotten)
}

fn is_plain_relative(relative: &str) -> bool {
    !relative.is_empty() && relative.split(['/', '\\']).all(|part| !part.is_empty() && part != "." && part != ".." && !part.contains(':'))
}

pub fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn stem_and_extension(name: &str) -> (&str, Option<&str>) {
    match name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, Some(extension)),
        _ => (name, None),
    }
}

pub fn stock_footprint_dir() -> Option<PathBuf> {
    stock_data_dir().map(|dir| dir.join("footprints")).filter(|dir| dir.is_dir())
}

fn footprint_libraries(root: &Path) -> Vec<PathBuf> {
    let mut libraries: Vec<PathBuf> = fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|extension| extension == "pretty"))
        .collect();
    libraries.sort();
    libraries
}

fn model_lines(text: &str) -> impl Iterator<Item = &str> {
    text.match_indices("(model ").filter_map(|(at, _)| {
        let rest = text[at + 7..].trim_start();
        let rest = rest.strip_prefix('"')?;
        rest.find('"').map(|end| &rest[..end])
    })
}

pub fn stock_model_named(libraries: &[PathBuf], name: &str) -> Option<String> {
    let (stem, extension) = stem_and_extension(name);
    if !is_plain_relative(stem) || stem.contains(['/', '\\']) {
        return None;
    }
    let wanted_extension = extension.filter(|extension| matches!(extension.to_ascii_lowercase().as_str(), "step" | "stp" | "wrl"));
    libraries.iter().find_map(|library| {
        let text = fs::read_to_string(library.join(format!("{stem}.kicad_mod"))).ok()?;
        let relative = model_lines(&text).filter_map(library_relative).find(|relative| stem_and_extension(file_name(relative)).0 == stem)?;
        let relative = relative.replace('\\', "/");
        Some(match wanted_extension {
            Some(extension) => format!("{}.{}", stem_and_extension(&relative).0, extension.to_ascii_lowercase()),
            None => relative,
        })
    })
}

pub fn plan(board: &Board, cache: &ModelCache, stock_footprints: Option<&Path>) -> Plan {
    let libraries = stock_footprints.map(footprint_libraries).unwrap_or_default();
    let mut by_relative: BTreeMap<String, Wanted> = BTreeMap::new();
    let mut unmatched = Vec::new();
    let mut looked_up: BTreeMap<String, Option<String>> = BTreeMap::new();
    for footprint in &board.footprints {
        let origin = cache.origin(board, footprint);
        for model in footprint.models.iter().filter(|model| model.show && !model.filename.is_empty()) {
            if cache.not_found(&model.filename, &origin).is_none() {
                continue;
            }
            let reference = footprint.reference().to_owned();
            let (relative, name) = match library_relative(&model.filename) {
                Some(relative) if is_plain_relative(relative) => (Some(relative.replace('\\', "/")), None),
                Some(_) => (None, None),
                None => {
                    let name = file_name(&model.filename).to_owned();
                    let found = looked_up.entry(name.clone()).or_insert_with(|| stock_model_named(&libraries, &name)).clone();
                    (found, Some(name))
                }
            };
            let Some(relative) = relative.filter(|relative| is_plain_relative(relative) && !cache.absent_from_stock_library(relative)) else {
                unmatched.push((reference, model.filename.clone()));
                continue;
            };
            let wanted = by_relative.entry(relative.clone()).or_insert_with(|| Wanted { relative, names: Vec::new(), parts: Vec::new() });
            if let Some(name) = name.filter(|name| !wanted.names.contains(name)) {
                wanted.names.push(name);
            }
            if !wanted.parts.contains(&reference) {
                wanted.parts.push(reference);
            }
        }
    }
    Plan { wanted: by_relative.into_values().collect(), unmatched }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub base: String,
    pub tag: String,
}

impl Source {
    pub fn kicad() -> Source {
        Source { base: REPOSITORY.to_owned(), tag: LIBRARY_TAG.to_owned() }
    }

    pub fn url(&self, relative: &str) -> String {
        format!("{}{}/raw?ref={}", self.base, encode(relative), self.tag)
    }
}

fn encode(path: &str) -> String {
    path.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (byte as char).to_string(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedFile {
    pub relative: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Outcome {
    pub fetched: Vec<FetchedFile>,
    pub present: usize,
    pub failed: Vec<(String, String)>,
    pub cancelled: bool,
    pub seconds: f64,
}

impl Outcome {
    pub fn bytes(&self) -> u64 {
        self.fetched.iter().map(|file| file.size).sum()
    }

    pub fn lacked(&self) -> usize {
        self.failed.iter().filter(|(_, reason)| reason.starts_with(NOT_IN_LIBRARY)).count()
    }

    pub fn offline(&self) -> bool {
        self.fetched.is_empty() && !self.failed.is_empty() && self.failed.iter().all(|(_, reason)| is_offline_reason(reason))
    }
}

fn is_offline_reason(reason: &str) -> bool {
    [crate::offline::REFUSAL, "Could not resolve host", "Couldn't connect", "SSL connect error", "timed out"].iter().any(|sign| reason.contains(sign))
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
}

fn not_in_library(tag: &str) -> String {
    format!("{NOT_IN_LIBRARY} {tag}")
}

fn verified(status: u16, headers: &[(String, String)], body: &[u8], tag: &str) -> Result<String, String> {
    match status {
        200 => {}
        404 => return Err(not_in_library(tag)),
        status => return Err(format!("the server answered HTTP {status}")),
    }
    let sha256 = sha256_hex(body);
    match header(headers, "x-gitlab-content-sha256") {
        Some(expected) if expected.eq_ignore_ascii_case(&sha256) => {}
        Some(_) => return Err("the download does not match the library's checksum".to_owned()),
        None => return Err("the server sent no checksum".to_owned()),
    }
    match header(headers, "x-gitlab-size").map(|size| size.parse::<usize>()) {
        Some(Ok(size)) if size == body.len() => {}
        Some(Ok(size)) => return Err(format!("the download has {} bytes, the library {size}", body.len())),
        _ => return Err("the server sent no size".to_owned()),
    }
    Ok(sha256)
}

fn loads(path: &Path) -> bool {
    PluginManager::default()
        .load_3d_model(path)
        .and_then(|mut scene| {
            scene.swap_parents_as_cached();
            scene.get_model()
        })
        .is_some_and(|model| !model.meshes.is_empty())
}

fn store(dir: &Path, relative: &str, body: &[u8]) -> Result<(), String> {
    let target = dir.join(relative);
    if !is_plain_relative(relative) || !target.starts_with(dir) {
        return Err("the model path leaves the cache folder".to_owned());
    }
    let parent = target.parent().ok_or("the model path has no folder")?;
    fs::create_dir_all(parent).map_err(|error| format!("the cache folder cannot be made: {error}"))?;
    let name = file_name(relative);
    let (stem, extension) = stem_and_extension(name);
    let partial = parent.join(format!("{stem}{PARTIAL}{}-{}.{}", std::process::id(), PARTIALS.fetch_add(1, Ordering::Relaxed), extension.unwrap_or("bin")));
    fs::write(&partial, body).map_err(|error| format!("the model cannot be written: {error}"))?;
    if !loads(&partial) {
        let _ = fs::remove_file(&partial);
        return Err("the download is not a readable 3D model".to_owned());
    }
    fs::rename(&partial, &target).map_err(|error| {
        let _ = fs::remove_file(&partial);
        format!("the model cannot be written: {error}")
    })
}

fn alternatives(relative: &str) -> Vec<String> {
    let (stem, extension) = stem_and_extension(relative);
    match extension.map(str::to_ascii_lowercase).as_deref() {
        Some("wrl") => vec![relative.to_owned(), format!("{stem}.step")],
        Some("stp") => vec![relative.to_owned(), format!("{stem}.step")],
        _ => vec![relative.to_owned()],
    }
}

fn fetch_one(source: &Source, dir: &Path, relative: &str, cancel: &AtomicBool) -> Result<FetchedFile, String> {
    let mut last = String::new();
    for candidate in alternatives(relative) {
        let (status, headers, body) = get_from_one_host(&source.url(&candidate), MAX_MODEL_BYTES, cancel)?;
        match verified(status, &headers, &body, &source.tag) {
            Ok(sha256) => {
                store(dir, &candidate, &body)?;
                return Ok(FetchedFile { relative: candidate, size: body.len() as u64, sha256 });
            }
            Err(reason) if status == 404 => last = reason,
            Err(reason) => return Err(reason),
        }
    }
    Err(last)
}

pub fn fetch(plan: &Plan, source: &Source, dir: &Path, installed: &[PathBuf], cancel: &AtomicBool, progress: &(dyn Fn(usize, usize) + Sync)) -> Outcome {
    let started = Instant::now();
    let total = plan.wanted.len();
    let next = AtomicUsize::new(0);
    let done = AtomicUsize::new(0);
    let results: Mutex<Vec<(usize, Result<Option<FetchedFile>, String>)>> = Mutex::new(Vec::new());
    let mut searched: Vec<PathBuf> = installed.to_vec();
    if !searched.iter().any(|path| path == dir) {
        searched.push(dir.to_path_buf());
    }
    progress(0, total);
    std::thread::scope(|scope| {
        for _ in 0..WORKERS.min(total) {
            scope.spawn(|| {
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some(wanted) = plan.wanted.get(at) else { break };
                    let result = match locate(&searched, &wanted.relative) {
                        Some(_) => Ok(None),
                        None => fetch_one(source, dir, &wanted.relative, cancel).map(Some),
                    };
                    results.lock().expect("no worker panics while holding the results").push((at, result));
                    progress(done.fetch_add(1, Ordering::Relaxed) + 1, total);
                }
            });
        }
    });
    let mut results = results.into_inner().expect("the workers are joined");
    results.sort_by_key(|(at, _)| *at);
    let mut outcome = Outcome::default();
    let mut manifest = read_manifest(dir);
    for (at, result) in results {
        let wanted = &plan.wanted[at];
        let relative = match result {
            Ok(Some(file)) => {
                manifest.files.insert(file.relative.clone(), (file.sha256.clone(), file.size));
                let relative = file.relative.clone();
                if !outcome.fetched.iter().any(|fetched| fetched.relative == file.relative) {
                    outcome.fetched.push(file);
                }
                relative
            }
            Ok(None) => {
                outcome.present += 1;
                wanted.relative.clone()
            }
            Err(reason) => {
                if source.tag == LIBRARY_TAG && reason == not_in_library(&source.tag) {
                    manifest.absent.insert(wanted.relative.clone());
                }
                outcome.failed.push((wanted.relative.clone(), reason));
                continue;
            }
        };
        for name in &wanted.names {
            manifest.names.insert(name.clone(), relative.clone());
        }
    }
    if (!outcome.fetched.is_empty() || outcome.present > 0 || manifest.absent != read_manifest(dir).absent)
        && let Err(error) = fs::create_dir_all(dir).and_then(|_| write_manifest(dir, &manifest))
    {
        outcome.failed.push((MANIFEST.to_owned(), format!("the cache list cannot be written: {error}")));
    }
    outcome.cancelled = cancel.load(Ordering::Relaxed);
    outcome.seconds = started.elapsed().as_secs_f64();
    outcome
}

pub fn cache_size(dir: &Path) -> u64 {
    fn walk(dir: &Path) -> u64 {
        fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| match entry.file_type() {
                Ok(kind) if kind.is_dir() => walk(&entry.path()),
                Ok(kind) if kind.is_file() => entry.metadata().map_or(0, |metadata| metadata.len()),
                _ => 0,
            })
            .sum()
    }
    walk(dir)
}

pub fn clear(dir: &Path) -> std::io::Result<u64> {
    let size = cache_size(dir);
    match fs::remove_dir_all(dir) {
        Ok(()) => Ok(size),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(error),
    }
}

pub fn megabytes(bytes: u64) -> String {
    let mb = bytes as f64 / 1_000_000.0;
    if mb >= 10.0 { format!("{mb:.0} MB") } else if mb >= 0.1 { format!("{mb:.1} MB") } else { format!("{} kB", bytes.div_ceil(1000)) }
}

#[cfg(test)]
#[path = "stock_tests.rs"]
mod tests;
