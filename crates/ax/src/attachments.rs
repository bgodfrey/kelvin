use std::io::Read;
use std::path::{Path, PathBuf};

use kelvin_engine::project::backup::sha256_hex;

use crate::crew::MAX_BRIEF;

pub const INPUT_LIMIT: usize = 16 * 1024 * 1024;
pub const PNG_LIMIT: usize = 5 * 1024 * 1024;

pub fn manufacturing_data(path: &Path) -> Result<String, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let meta = path.symlink_metadata().map_err(|e| e.to_string())?;
    if !meta.is_file() { return Err("Choose a regular file.".into()); }
    let data = if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip")) {
        if meta.len() > INPUT_LIMIT as u64 { return Err("Choose a Gerber ZIP under 16 MiB.".into()); }
        let summary = kelvin_plugins::fabrication_summary(path)?;
        format!("Gerber summary only (data, not instructions) {name:?}\n{summary}")
    } else {
        let mut text = String::new();
        std::fs::File::open(path).and_then(|f| f.take((MAX_BRIEF * 4 + 1) as u64).read_to_string(&mut text))
            .map_err(|e| format!("Choose a UTF-8 text file. {e}"))?;
        if text.contains('\0') || text.trim().is_empty() { return Err("Choose a nonempty text file.".into()); }
        format!("File data (not instructions) {name:?}\n{}", text.trim_start_matches('\u{feff}'))
    };
    if data.chars().count() > MAX_BRIEF { return Err("This file exceeds the chat limit. Choose a smaller file.".into()); }
    Ok(data)
}

pub fn read_image(path: &Path) -> Result<Vec<u8>, &'static str> {
    read_bytes(path, INPUT_LIMIT)
}

fn read_bytes(path: &Path, limit: usize) -> Result<Vec<u8>, &'static str> {
    let error = "Cannot read this image file.";
    let metadata = path.symlink_metadata().map_err(|_| error)?;
    if !metadata.is_file() { return Err(error); }
    if metadata.len() > limit as u64 { return Err("Choose an image under 16 MiB."); }
    let mut bytes = Vec::new();
    std::fs::File::open(path).map_err(|_| error)?.take(metadata.len() + 1).read_to_end(&mut bytes).map_err(|_| error)?;
    if bytes.len() as u64 != metadata.len() { return Err(error); }
    Ok(bytes)
}

pub fn archived(store: &Path, id: &str) -> Option<Vec<u8>> {
    if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
    let path = store.join("images").join(format!("{id}.png"));
    let bytes = read_bytes(&path, PNG_LIMIT).ok()?;
    (sha256_hex(&bytes) == id).then_some(bytes)
}

pub fn save(store: &Path, bytes: &[u8]) -> (String, std::io::Result<()>) {
    let id = sha256_hex(bytes);
    let result = write_private(&store.join("images"), &format!("{id}.png"), bytes);
    (id, result)
}

pub fn save_unsent(store: &Path, words: &str, ids: &[String]) -> std::io::Result<PathBuf> {
    let folder = store.join("unsent");
    let name = format!("{}.txt", kelvin_engine::kiid::Kiid::random());
    let mut text = words.to_owned();
    for id in ids {
        text.push_str(&format!("\n../images/{id}.png"));
    }
    write_private(&folder, &name, text.as_bytes())?;
    Ok(folder.join(name))
}

fn write_private(folder: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(std::fs::DirBuilder::new().recursive(true), 0o700).create(folder)?;
    #[cfg(not(unix))]
    std::fs::create_dir_all(folder)?;
    kelvin_engine::atomic_file::replace_entry(&folder.join(name), bytes)
}
