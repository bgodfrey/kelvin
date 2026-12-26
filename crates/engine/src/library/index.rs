use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use serde::{Deserialize, Serialize};

use crate::project::pcm::user_cache_base;

use super::footprint::{FOOTPRINT_EXTENSION, FootprintLibrary};
use super::pattern::SearchTerm;
use super::symbol::SymbolLibrary;
use super::tables::LibraryRow;
use super::LibraryKind;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexEntry {
    pub name: String,
    pub description: String,
    pub keywords: String,
    pub pins: usize,
    pub pads: usize,
    pub units: i32,
    pub power: bool,
    pub terms: Vec<SearchTerm>,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    key: u64,
    entries: Vec<IndexEntry>,
}

pub(super) enum Listing {
    Symbols(Arc<SymbolLibrary>),
    Footprints(Arc<FootprintLibrary>),
    Indexed(Arc<Vec<IndexEntry>>),
}

pub(super) struct Entry<'a> {
    pub(super) name: &'a str,
    pub(super) description: &'a str,
    pub(super) keywords: &'a str,
    pub(super) terms: &'a [SearchTerm],
    pub(super) pins: usize,
    pub(super) pads: usize,
    pub(super) units: i32,
    pub(super) power: bool,
}

impl Listing {
    pub(super) fn len(&self) -> usize {
        match self {
            Listing::Symbols(library) => library.infos.len(),
            Listing::Footprints(library) => library.infos.len(),
            Listing::Indexed(entries) => entries.len(),
        }
    }

    pub(super) fn entry(&self, at: usize) -> Entry<'_> {
        match self {
            Listing::Symbols(library) => {
                let info = &library.infos[at];
                Entry { name: &info.name, description: &info.description, keywords: &info.keywords, terms: &library.terms[at], pins: info.pins, pads: 0, units: info.units, power: info.power }
            }
            Listing::Footprints(library) => {
                let info = &library.infos[at];
                Entry { name: &info.name, description: &info.description, keywords: &info.keywords, terms: &library.terms[at], pins: info.unique_pad_count, pads: info.pad_count, units: 0, power: false }
            }
            Listing::Indexed(entries) => {
                let entry = &entries[at];
                Entry { name: &entry.name, description: &entry.description, keywords: &entry.keywords, terms: &entry.terms, pins: entry.pins, pads: entry.pads, units: entry.units, power: entry.power }
            }
        }
    }

    pub(super) fn each(&self, mut keep: impl FnMut(&str, &str, &str, &[SearchTerm], usize)) {
        for entry in (0..self.len()).map(|at| self.entry(at)) {
            keep(entry.name, entry.description, entry.keywords, entry.terms, entry.pins);
        }
    }

    pub(super) fn names(&self) -> Box<dyn Iterator<Item = &str> + '_> {
        match self {
            Listing::Symbols(library) => Box::new(library.infos.iter().map(|info| info.name.as_str())),
            Listing::Footprints(library) => Box::new(library.infos.iter().map(|info| info.name.as_str())),
            Listing::Indexed(entries) => Box::new(entries.iter().map(|entry| entry.name.as_str())),
        }
    }

    fn entries(&self) -> Vec<IndexEntry> {
        (0..self.len())
            .map(|at| {
                let Entry { name, description, keywords, terms, pins, pads, units, power } = self.entry(at);
                IndexEntry { name: name.to_string(), description: description.to_string(), keywords: keywords.to_string(), pins, pads, units, power, terms: terms.to_vec() }
            })
            .collect()
    }
}

pub(super) fn default_dir() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    Some(user_cache_base()?.join("kelvin").join("10.0").join("search"))
}

fn build_stamp() -> Option<(u64, std::time::SystemTime)> {
    static STAMP: OnceLock<Option<(u64, std::time::SystemTime)>> = OnceLock::new();
    *STAMP.get_or_init(|| {
        let metadata = std::fs::metadata(std::env::current_exe().ok()?).ok()?;
        Some((metadata.len(), metadata.modified().ok()?))
    })
}

fn file_key(kind: LibraryKind, row: &LibraryRow) -> Option<u64> {
    if row.library_type != "KiCad" {
        return None;
    }
    let mut hasher = DefaultHasher::new();
    build_stamp()?.hash(&mut hasher);
    (kind.name(), &row.nickname, &row.path).hash(&mut hasher);
    match kind {
        LibraryKind::Symbol => hash_file(&mut hasher, &row.path, &std::fs::metadata(&row.path).ok().filter(std::fs::Metadata::is_file)?),
        LibraryKind::Footprint => {
            let mut files = Vec::new();
            for entry in std::fs::read_dir(&row.path).ok()? {
                let entry = entry.ok()?;
                let path = entry.path();
                if path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case(FOOTPRINT_EXTENSION)) {
                    files.push((path, entry.metadata().ok()?));
                }
            }
            files.sort_by(|a, b| a.0.cmp(&b.0));
            for (path, metadata) in &files {
                hash_file(&mut hasher, path, metadata);
            }
        }
    }
    Some(hasher.finish())
}

fn hash_file(hasher: &mut DefaultHasher, path: &Path, metadata: &std::fs::Metadata) {
    (path.file_name(), metadata.len(), metadata.modified().ok()).hash(hasher);
}

fn stored_path(dir: &Path, kind: LibraryKind, row: &LibraryRow) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    (&row.nickname, &row.path).hash(&mut hasher);
    dir.join(format!("{}-{:016x}.json", kind.name(), hasher.finish()))
}

fn store(path: &Path, stored: &Stored) -> std::io::Result<()> {
    let text = serde_json::to_vec(stored)?;
    std::fs::create_dir_all(path.parent().unwrap_or(path))?;
    let beside = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&beside, text)?;
    std::fs::rename(&beside, path)
}

pub(super) fn indexed<E>(dir: Option<&Path>, kind: LibraryKind, row: &LibraryRow, load: impl FnOnce() -> Result<Listing, E>) -> Result<Arc<Vec<IndexEntry>>, E> {
    let cache = dir.and_then(|dir| Some((stored_path(dir, kind, row), file_key(kind, row)?)));
    if let Some((path, key)) = &cache
        && let Some(stored) = std::fs::read(path).ok().and_then(|text| serde_json::from_slice::<Stored>(&text).ok())
        && stored.key == *key
    {
        return Ok(Arc::new(stored.entries));
    }
    let listing = load()?;
    let entries = listing.entries();
    let Some((path, key)) = cache else { return Ok(Arc::new(entries)) };
    let stored = Stored { key, entries };
    if let Err(error) = store(&path, &stored) {
        eprintln!("kelvin: the library search index {} was not saved: {error}", path.display());
    }
    Ok(Arc::new(stored.entries))
}
