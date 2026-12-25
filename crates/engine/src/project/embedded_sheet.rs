// Port of KiCad 10.0.8 common/embedded_files.cpp (EMBEDDED_FILES::GetTemporaryFileName) and common/filename_resolver.cpp (the kicad-embed:// link of FILENAME_RESOLVER::ResolvePath).

use std::path::{Path, PathBuf};

use crate::import::common::embedded_files::decompress_and_decode;
use crate::pcb::embedded::EmbeddedFile;

use super::EMBED_PREFIX;

pub fn embedded_file_path(file: &EmbeddedFile) -> Option<PathBuf> {
    let directory = std::env::temp_dir().join("kelvin-embed");
    let extension = Path::new(&file.name).extension().unwrap_or_default();
    let path = directory.join(format!("kicad_embedded_{}", file.data_hash)).with_extension(extension);
    if !path.is_file() {
        let (data, _) = decompress_and_decode(&file.compressed_encoded_data, &file.data_hash, false)?;
        std::fs::create_dir_all(&directory).ok()?;
        let _ = crate::atomic_file::write(&path, &data);
        path.is_file().then_some(())?;
    }
    Some(path)
}

pub fn embedded_sheet_path<'a>(link: &str, find: impl FnOnce(&str) -> Option<&'a EmbeddedFile>) -> Option<(String, PathBuf)> {
    let name = link.strip_prefix(EMBED_PREFIX)?;
    Some((name.to_owned(), embedded_file_path(find(name)?)?))
}
