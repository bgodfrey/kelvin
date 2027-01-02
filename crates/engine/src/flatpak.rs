use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const CLI: &str = "flatpak run --command=kelvin dev.kelvin.Kelvin";

pub fn running() -> bool {
    static RUNNING: OnceLock<bool> = OnceLock::new();
    *RUNNING.get_or_init(|| cfg!(target_os = "linux") && Path::new("/.flatpak-info").is_file())
}

fn doc_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR").filter(|dir| !dir.is_empty()) {
        roots.push(Path::new(&runtime).join("doc"));
    }
    roots.push(PathBuf::from("/run/flatpak/doc"));
    roots
}

fn in_doc_root(path: &Path) -> Option<PathBuf> {
    doc_roots().into_iter().find_map(|root| path.strip_prefix(root).ok().map(Path::to_path_buf))
}

pub(crate) fn absolute(path: &Path) -> std::io::Result<PathBuf> {
    std::path::absolute(path).or_else(|error| {
        #[cfg(target_os = "linux")]
        if path.is_relative() && running() && error.kind() == std::io::ErrorKind::NotFound
            && let Ok(dir) = std::fs::read_link("/proc/self/cwd")
            && in_doc_root(&dir).is_some()
        {
            use std::os::unix::ffi::OsStrExt;

            if crate::same_file_on_disk(&dir, Path::new(".")) {
                return Ok(dir.join(path));
            }
            // Forced by Linux: the document portal can invalidate a directory entry while the same directory remains mounted.
            if let Some(bytes) = dir.as_os_str().as_bytes().strip_suffix(b" (deleted)")
                && let original = Path::new(std::ffi::OsStr::from_bytes(bytes))
                && crate::same_file_on_disk(original, Path::new("."))
            {
                return Ok(original.join(path));
            }
        }
        Err(error)
    })
}

pub fn shared_alone(path: &Path) -> bool {
    running() && in_doc_root(path).is_some_and(|inside| inside.components().count() == 2) && !path.is_dir()
}

#[cfg(unix)]
pub fn kept_private(folder: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;

    if !running() || in_doc_root(folder).is_some() {
        return false;
    }
    if folder.starts_with("/tmp") {
        return true;
    }
    let Some(existing) = folder.ancestors().find(|path| path.exists()) else { return false };
    if existing == Path::new("/") {
        return true;
    }
    let Some(data) = std::env::var_os("XDG_DATA_HOME").filter(|dir| !dir.is_empty()) else { return false };
    let Some(app) = Path::new(&data).parent().and_then(|path| path.metadata().ok()) else { return false };
    let key = (app.dev(), app.ino());
    existing.ancestors().filter_map(|path| path.metadata().ok()).any(|meta| (meta.dev(), meta.ino()) == key)
}

#[cfg(not(unix))]
pub fn kept_private(_folder: &Path) -> bool {
    false
}
