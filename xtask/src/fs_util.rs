use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::{env, fs};

pub(crate) fn ref_dir() -> PathBuf {
    PathBuf::from(env::var("KELVIN_REF").expect("KELVIN_REF is set in .cargo/config.toml"))
}

pub(crate) fn kicad_ref() -> PathBuf {
    ref_dir().join("kicad")
}

pub(crate) fn oracle_root() -> PathBuf {
    PathBuf::from(env::var("KELVIN_ORACLE").expect("KELVIN_ORACLE is set in .cargo/config.toml"))
}

pub(crate) fn oracle_dir(name: &str) -> PathBuf {
    oracle_root().join(name)
}

fn named<'a>(doing: &'a str, path: &'a Path) -> impl Fn(std::io::Error) -> std::io::Error + 'a {
    move |error| std::io::Error::new(error.kind(), format!("cannot {doing} {}: {error}", path.display()))
}

pub(crate) fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir_all(to).map_err(named("create", to))?;
    for entry in fs::read_dir(from).map_err(named("read", from))? {
        let entry = entry.map_err(named("read", from))?;
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target).map_err(named("copy", &entry.path()))?;
        }
    }
    Ok(())
}

pub(crate) fn make_writable(path: &Path) -> std::io::Result<()> {
    let mut permissions = fs::metadata(path)?.permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    fs::set_permissions(path, permissions)
}

pub(crate) fn copy_writable(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::copy(from, to)?;
    make_writable(to)
}

pub(crate) fn copy_folder_files(design: &Path, work: &Path, wanted: impl Fn(&Path) -> bool) -> PathBuf {
    let _ = fs::remove_dir_all(work);
    fs::create_dir_all(work).expect("create work directory");
    let folder = design.parent().expect("a file has a directory");
    for entry in fs::read_dir(folder).expect("read project directory").flatten() {
        if entry.path().is_file() && wanted(&entry.path()) {
            fs::copy(entry.path(), work.join(entry.file_name())).expect("copy project file");
        }
    }
    work.join(design.file_name().expect("a design file has a name"))
}

pub(crate) fn corpus_name(path: &Path) -> String {
    path.strip_prefix(kicad_ref()).unwrap_or(path).to_string_lossy().replace('\\', "/")
}

pub(crate) fn is_lock_file(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('~'))
}

pub(crate) fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| extensions.contains(&e.to_ascii_lowercase().as_str()))
}

pub(crate) fn corpus_files(roots: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = roots;
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).unwrap_or_else(|e| panic!("{}: {e}", dir.display())).flatten() {
            let path = entry.path();
            if path.is_dir() { pending.push(path) } else { files.push(path) }
        }
    }
    files.sort();
    files
}

pub(crate) fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() { pending.push(path) } else { files.push(path) }
        }
    }
    files.sort();
    files
}

pub(crate) fn relative_files(root: &Path) -> BTreeSet<String> {
    files_under(root)
        .iter()
        .filter(|path| !path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.')))
        .map(|path| path.strip_prefix(root).expect("below the root").to_string_lossy().replace('\\', "/"))
        .collect()
}
