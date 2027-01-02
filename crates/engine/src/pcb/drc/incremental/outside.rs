use std::collections::{BTreeSet, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::project::EMBED_PREFIX;
use crate::project::project_file::ProjectFile;

use super::super::super::board::Board;
use super::super::super::export::jobs::absolute;
use super::super::job::drawing_sheet_file;
use super::super::library_parity::{FootprintLibraries, Lookup};

pub(super) fn outside_digest(path: &Path, board: &Board, project: Option<&ProjectFile>, environment: impl IntoIterator<Item = (OsString, OsString)>) -> blake3::Hash {
    let mut hasher = blake3::Hasher::new();
    Outside::of(path, board, project).hash(&mut hasher, path, environment);
    hasher.finalize()
}

#[derive(Debug, Clone, PartialEq)]
enum Sheet {
    None,
    Embedded(String),
    File(PathBuf),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Outside {
    sheet: Sheet,
    linked: BTreeSet<(String, String)>,
}

impl Outside {
    pub fn of(path: &Path, board: &Board, project: Option<&ProjectFile>) -> Outside {
        let name = project.map(ProjectFile::board_drawing_sheet_file).unwrap_or_default();
        let sheet = match name.strip_prefix(EMBED_PREFIX) {
            Some(embedded) => Sheet::Embedded(board.embedded_files.get(embedded).map_or(String::new(), |file| file.data_hash.clone())),
            None if !name.is_empty() => Sheet::File(drawing_sheet_file(path, &name)),
            None => Sheet::None,
        };
        let linked = board.footprints.iter().map(|footprint| (footprint.fpid.library.clone(), footprint.fpid.item.clone())).filter(|(library, _)| !library.is_empty()).collect();
        Outside { sheet, linked }
    }

    pub fn hash(&self, hasher: &mut blake3::Hasher, path: &Path, environment: impl IntoIterator<Item = (OsString, OsString)>) {
        let full = absolute(path);
        let mut environment: Vec<(OsString, OsString)> = environment.into_iter().collect();
        environment.sort();
        for (name, value) in &environment {
            hash_bytes(hasher, name.as_encoded_bytes());
            hash_bytes(hasher, value.as_encoded_bytes());
        }
        for extension in ["kicad_pro", "pro", "kicad_prl"] {
            hash_file(hasher, &full.with_extension(extension));
        }
        match &self.sheet {
            Sheet::Embedded(hash) => hash_bytes(hasher, hash.as_bytes()),
            Sheet::File(file) => hash_file(hasher, file),
            Sheet::None => {}
        }
        let libraries = FootprintLibraries::load(full.parent().unwrap_or(Path::new("")));
        hash_bytes(hasher, format!("{libraries:?}").as_bytes());
        let mut hashed = HashSet::new();
        for (library, footprint) in &self.linked {
            hash_bytes(hasher, library.as_bytes());
            hash_bytes(hasher, footprint.as_bytes());
            match libraries.lookup(library) {
                Lookup::Loaded(dir) => hash_file(hasher, &dir.join(format!("{footprint}.kicad_mod"))),
                Lookup::Foreign(row) => {
                    if hashed.insert(library) {
                        hash_file(hasher, &row.path);
                    }
                }
                Lookup::NoRow => hash_bytes(hasher, b"no row"),
                Lookup::NotEnabled => hash_bytes(hasher, b"not enabled"),
            }
        }
    }
}

pub fn hash_bytes(hasher: &mut blake3::Hasher, bytes: &[u8]) {
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

fn hash_file(hasher: &mut blake3::Hasher, path: &Path) {
    hash_bytes(hasher, path.as_os_str().as_encoded_bytes());
    match std::fs::read(path) {
        Ok(bytes) => {
            hasher.update(b"F");
            hash_bytes(hasher, &bytes);
        }
        Err(_) => {
            hasher.update(b"M");
        }
    }
}
