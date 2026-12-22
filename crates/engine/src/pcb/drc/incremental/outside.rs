use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::Path;

use crate::project::EMBED_PREFIX;
use crate::project::project_file::ProjectFile;

use super::super::super::board::Board;
use super::super::super::export::jobs::absolute;
use super::super::job::drawing_sheet_file;
use super::super::library_parity::{FootprintLibraries, Lookup};

pub(super) fn outside_digest(path: &Path, board: &Board, project: Option<&ProjectFile>, environment: impl IntoIterator<Item = (OsString, OsString)>) -> blake3::Hash {
    let full = absolute(path);
    let mut hasher = blake3::Hasher::new();
    let mut environment: Vec<(OsString, OsString)> = environment.into_iter().collect();
    environment.sort();
    for (name, value) in &environment {
        hash_bytes(&mut hasher, name.as_encoded_bytes());
        hash_bytes(&mut hasher, value.as_encoded_bytes());
    }
    for extension in ["kicad_pro", "pro", "kicad_prl"] {
        hash_file(&mut hasher, &full.with_extension(extension));
    }
    let sheet = project.map(ProjectFile::board_drawing_sheet_file).unwrap_or_default();
    match sheet.strip_prefix(EMBED_PREFIX) {
        Some(embedded) => hash_bytes(&mut hasher, board.embedded_files.get(embedded).map_or("", |file| file.data_hash.as_str()).as_bytes()),
        None if !sheet.is_empty() => hash_file(&mut hasher, &drawing_sheet_file(path, &sheet)),
        None => {}
    }
    let libraries = FootprintLibraries::load(full.parent().unwrap_or(Path::new("")));
    hash_bytes(&mut hasher, format!("{libraries:?}").as_bytes());
    let linked: BTreeSet<(&str, &str)> = board.footprints.iter().map(|footprint| (footprint.fpid.library.as_str(), footprint.fpid.item.as_str())).filter(|(library, _)| !library.is_empty()).collect();
    for (library, footprint) in linked {
        hash_bytes(&mut hasher, library.as_bytes());
        hash_bytes(&mut hasher, footprint.as_bytes());
        match libraries.lookup(library) {
            Lookup::Loaded(dir) => hash_file(&mut hasher, &dir.join(format!("{footprint}.kicad_mod"))),
            Lookup::NoRow => hash_bytes(&mut hasher, b"no row"),
            Lookup::NotEnabled => hash_bytes(&mut hasher, b"not enabled"),
        }
    }
    hasher.finalize()
}

fn hash_bytes(hasher: &mut blake3::Hasher, bytes: &[u8]) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_outside_digest_changes_with_any_environment_variable_and_not_with_their_order() {
        let board = Board::default();
        let path = Path::new("missing/board.kicad_pcb");
        let vars = |pairs: &[(&str, &str)]| pairs.iter().map(|(name, value)| (OsString::from(name), OsString::from(value))).collect::<Vec<_>>();
        let digest = |pairs: &[(&str, &str)]| outside_digest(path, &board, None, vars(pairs));
        assert_eq!(digest(&[("A", "1"), ("B", "2")]), digest(&[("B", "2"), ("A", "1")]));
        assert_ne!(digest(&[("A", "1"), ("B", "2")]), digest(&[("A", "1"), ("B", "3")]));
        assert_ne!(digest(&[("A", "1"), ("B", "2")]), digest(&[("A", "1")]));
        assert_ne!(digest(&[("AB", "")]), digest(&[("A", "B")]));
    }
}
