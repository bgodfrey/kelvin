use super::*;
use kelvin_engine::project::backup::sha256_hex;

const FOLDERS: [&str; 3] = ["case", "fab", "firmware"];
const SKIPPED: [&str; 3] = ["build", "node_modules", "target"];
const MOST_FILES: usize = 1000;
const MOST_BYTES: u64 = 64 << 20;

pub(super) type Hashes = BTreeMap<PathBuf, String>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MadeFile {
    pub path: PathBuf,
    pub data: Option<Vec<u8>>,
    pub(super) before: Option<String>,
}

fn listed(root: &Path, folder: &Path, found: &mut Vec<PathBuf>) -> Result<bool, String> {
    let place = root.join(folder);
    let entries = match place.symlink_metadata() {
        Ok(meta) if meta.is_dir() => fs::read_dir(&place).map_err(|error| words("read", &place, error))?,
        _ => return Ok(true),
    };
    for entry in entries {
        let entry = entry.map_err(|error| words("read", &place, error))?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let meta = entry.metadata().map_err(|error| words("read", &entry.path(), error))?;
        if name.starts_with('.') || meta.is_dir() && SKIPPED.contains(&&*name) { continue; }
        let path = folder.join(&*name);
        if meta.is_dir() {
            if !listed(root, &path, found)? { return Ok(false); }
        } else if meta.is_file() && meta.len() <= MOST_BYTES {
            found.push(path);
        }
        if found.len() > MOST_FILES { return Ok(false); }
    }
    Ok(true)
}

fn files(root: &Path, access: Option<Job>) -> Result<Vec<PathBuf>, String> {
    let mut all = Vec::new();
    for folder in FOLDERS.into_iter().filter(|folder| access.is_none_or(|job| matches!(job, Job::Design | Job::Whole) || job.folder() == Some(folder))) {
        let mut found = Vec::new();
        if listed(root, Path::new(folder), &mut found)? { all.extend(found); }
    }
    Ok(all)
}

pub(super) fn read(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::read(path) {
        Ok(data) => Ok(Some(data)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(words("read", path, error)),
    }
}

pub(super) fn hashes(root: &Path) -> Result<Hashes, String> {
    files(root, None)?.into_iter().map(|path| {
        let data = fs::read(root.join(&path)).map_err(|error| words("read", &path, error))?;
        Ok((path, sha256_hex(&data)))
    }).collect()
}

pub(super) fn copy_in(from: &Path, design: &Path) -> Result<Hashes, String> {
    let mut known = Hashes::new();
    for path in files(from, None)? {
        let target = design.join(&path);
        let data = fs::read(from.join(&path)).map_err(|error| words("read", &path, error))?;
        directory(target.parent().unwrap_or(design), true).map_err(|error| words("make", &target, error))?;
        kelvin_engine::atomic_file::write(&target, &data).map_err(|error| words("write", &target, error))?;
        known.insert(path, sha256_hex(&data));
    }
    Ok(known)
}

pub(super) fn changed(before: &Hashes, root: &Path, access: Option<Job>) -> Result<Vec<MadeFile>, String> {
    let mut made = Vec::new();
    for path in files(root, access)? {
        let data = fs::read(root.join(&path)).map_err(|error| words("read", &path, error))?;
        let old = before.get(&path);
        if old != Some(&sha256_hex(&data)) { made.push(MadeFile { before: old.cloned(), path, data: Some(data) }); }
    }
    for (path, old) in before {
        if !root.join(path).exists() { made.push(MadeFile { path: path.clone(), data: None, before: Some(old.clone()) }); }
    }
    Ok(made)
}

pub(super) fn put(files: &[MadeFile], root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut kept = Vec::new();
    for file in files {
        let target = root.join(&file.path);
        let present = read(&target)?;
        if present == file.data { continue; }
        if present.as_deref().map(sha256_hex) != file.before {
            kept.push(file.path.clone());
            continue;
        }
        if let Some(data) = &file.data {
            let folder = target.parent().unwrap_or(root);
            fs::create_dir_all(folder).map_err(|error| words("make", folder, error))?;
            let (inside, whole) = (fs::canonicalize(folder), fs::canonicalize(root));
            if !matches!((inside, whole), (Ok(inside), Ok(whole)) if inside.starts_with(&whole)) {
                return Err(format!("{} points outside the project.", folder.display()));
            }
            kelvin_engine::atomic_file::write(&target, data).map_err(|error| words("write", &target, error))?;
        } else {
            fs::remove_file(&target).map_err(|error| words("remove", &target, error))?;
        }
    }
    Ok(kept)
}

fn receipt(crew_dir: &Path) -> PathBuf {
    crew_dir.join("made.json")
}

pub(super) fn delivered(crew_dir: &Path) -> Result<Option<Hashes>, String> {
    load(&receipt(crew_dir))
}

pub(super) fn deliver(crew_dir: &Path, known: &Hashes) -> Result<(), String> {
    store(&receipt(crew_dir), known)
}

pub fn put_files(crew_dir: &Path, files: &[MadeFile], project: &Path) -> Result<Vec<PathBuf>, String> {
    let kept = put(files, project)?;
    let mut known = delivered(crew_dir)?.unwrap_or_default();
    for file in files.iter().filter(|file| !kept.contains(&file.path)) {
        match &file.data {
            Some(data) => { known.insert(file.path.clone(), sha256_hex(data)); }
            None => { known.remove(&file.path); }
        }
    }
    deliver(crew_dir, &known)?;
    Ok(kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bot_never_brings_back_a_file_the_user_deleted_nor_overwrites_one_the_user_edited() {
        let root = std::env::temp_dir().join(format!("kelvin-made-{}", std::process::id()));
        fs::create_dir_all(root.join("case")).unwrap();
        for (name, text) in [("edited", "mine"), ("old", "before")] { fs::write(root.join("case").join(name), text).unwrap(); }
        let was = Some(sha256_hex(b"before"));
        let file = |name: &str, before: &Option<String>| MadeFile { path: Path::new("case").join(name), data: Some(b"after".to_vec()), before: before.clone() };
        let kept = put(&[file("deleted", &was), file("edited", &was), file("old", &was), file("new", &None)], &root).unwrap();
        let now = ["deleted", "edited", "old", "new"].map(|name| fs::read_to_string(root.join("case").join(name)).ok());
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(kept, ["deleted", "edited"].map(|name| Path::new("case").join(name)));
        assert_eq!(now, [None, Some("mine"), Some("after"), Some("after")].map(|text| text.map(str::to_owned)));
    }
}
