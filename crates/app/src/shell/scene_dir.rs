use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNT: AtomicUsize = AtomicUsize::new(0);

pub struct SceneDir(PathBuf);

impl SceneDir {
    pub fn new(tag: &str) -> SceneDir {
        let dir = match std::env::var_os("KELVIN_SCENE_DIR") {
            Some(root) if !root.is_empty() => PathBuf::from(root).join(tag),
            _ => std::env::temp_dir().join(format!("kelvin-{tag}-scene-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed))),
        };
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        SceneDir(dir)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for SceneDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}


pub fn copy_files(from: impl AsRef<Path>, to: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(from)?.flatten().filter(|entry| entry.path().is_file()) {
        std::fs::copy(entry.path(), to.join(entry.file_name()))?;
    }
    Ok(())
}
