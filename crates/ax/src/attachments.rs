use std::io::Read;
use std::path::Path;

use kelvin_engine::project::backup::sha256_hex;

pub const INPUT_LIMIT: usize = 16 * 1024 * 1024;
pub const PNG_LIMIT: usize = 5 * 1024 * 1024;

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
    let result = write(store, &id, bytes);
    (id, result)
}

fn write(store: &Path, id: &str, bytes: &[u8]) -> std::io::Result<()> {
    let folder = store.join("images");
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(std::fs::DirBuilder::new().recursive(true), 0o700).create(&folder)?;
    #[cfg(not(unix))]
    std::fs::create_dir_all(&folder)?;
    let path = folder.join(format!("{id}.png"));
    kelvin_engine::atomic_file::replace_entry(&path, bytes)
}
