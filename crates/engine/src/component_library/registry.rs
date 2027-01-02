use std::path::{Path, PathBuf};

use crate::settings::settings_manager::{Platform, calculate_user_settings_path};

use super::{ComponentLibrary, LibraryError, io};

pub fn settings_file() -> PathBuf {
    calculate_user_settings_path(
        Platform::current(),
        &|name| std::env::var(name).ok(),
        true,
        true,
    )
    .join("component-libraries.json")
}

pub fn read_paths() -> Result<Vec<PathBuf>, LibraryError> {
    let path = settings_file();
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(io(&path, error)),
    };
    let value: serde_json::Value = serde_json::from_str(&text).map_err(|error| io(&path, error))?;
    let Some(rows) = value.as_array() else {
        return Err(io(
            &path,
            "the file is not a JSON array of absolute folder paths",
        ));
    };
    let mut out = Vec::new();
    for row in rows {
        let Some(text) = row.as_str() else {
            return Err(io(
                &path,
                "the file is not a JSON array of absolute folder paths",
            ));
        };
        let folder = PathBuf::from(text);
        if !folder.is_absolute() {
            return Err(io(&path, format!("{text:?} is not absolute")));
        }
        out.push(folder);
    }
    Ok(out)
}

pub fn write_paths(paths: &[PathBuf]) -> Result<(), LibraryError> {
    let path = settings_file();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|error| io(parent, error))?;
    }
    let text = serde_json::to_string_pretty(paths).expect("paths serialise") + "\n";
    crate::atomic_file::write_text(&path, &text).map_err(|error| io(&path, error))
}

pub fn add(path: &Path) -> Result<(), LibraryError> {
    let path = std::path::absolute(path).map_err(|error| io(path, error))?;
    ComponentLibrary::open(&path)?;
    let mut paths = read_paths()?;
    if !paths.contains(&path) {
        paths.push(path);
    }
    write_paths(&paths)
}

pub fn remove(name_or_path: &str) -> Result<PathBuf, LibraryError> {
    let mut paths = read_paths()?;
    let target = registered(&paths, name_or_path)?;
    let index = paths.iter().position(|path| *path == target)
        .ok_or_else(|| LibraryError::NotFound(name_or_path.to_owned()))?;
    let removed = paths.remove(index);
    write_paths(&paths)?;
    Ok(removed)
}

pub fn listed() -> Result<Vec<ComponentLibrary>, LibraryError> {
    read_paths()?
        .iter()
        .map(|path| ComponentLibrary::open(path))
        .collect()
}

pub fn resolve(name_or_path: &str) -> Result<ComponentLibrary, LibraryError> {
    let given = Path::new(name_or_path);
    if given.is_absolute()
        || name_or_path.contains(std::path::MAIN_SEPARATOR)
        || name_or_path.contains('/')
    {
        return ComponentLibrary::open(given);
    }
    ComponentLibrary::open(&registered(&read_paths()?, name_or_path)?)
}

fn registered(paths: &[PathBuf], name: &str) -> Result<PathBuf, LibraryError> {
    let given = Path::new(name);
    if given.is_absolute() || given.components().count() > 1 {
        return std::path::absolute(given).map_err(|error| io(given, error));
    }
    let mut found = paths.iter().filter(|path| {
        path.file_name().is_some_and(|file| file == name)
            || ComponentLibrary::open(path).is_ok_and(|library| library.name == name)
    }).cloned().collect::<Vec<_>>();
    match found.len() {
        0 => Err(LibraryError::NotFound(name.to_owned())),
        1 => Ok(found.remove(0)),
        _ => Err(LibraryError::AmbiguousName { name: name.to_owned(), paths: found }),
    }
}

pub fn create(path: &Path, name: &str, categories: &[super::Category]) -> Result<(), LibraryError> {
    super::validate_header(&path.join("library.json"), name, categories)?;
    super::not_symlink(path)?;
    if path.try_exists().map_err(|error| io(path, error))? {
        let mut entries = path.read_dir().map_err(|error| io(path, error))?;
        if entries.next().transpose().map_err(|error| io(path, error))?.is_some() {
            return Err(LibraryError::Refused(format!("{} is not empty", path.display())));
        }
    } else {
        std::fs::create_dir_all(path).map_err(|error| io(path, error))?;
    }
    let parts = path.join("parts");
    std::fs::create_dir(&parts).map_err(|error| io(&parts, error))?;
    for category in categories {
        let folder = parts.join(&category.id);
        std::fs::create_dir(&folder).map_err(|error| io(&folder, error))?;
        let mut head = "id,status,value,description,symbol,footprint,datasheet".to_string();
        for field in &category.fields {
            head.push(',');
            head.push_str(&String::from_utf8_lossy(&super::table::quote(field)));
        }
        head.push('\n');
        crate::atomic_file::write_text(
            &folder.join("components.csv"),
            &head,
        )
        .map_err(|error| io(path, error))?;
    }
    let json = serde_json::json!({"format":1,"name":name,"categories":categories});
    crate::atomic_file::write_text(
        &path.join("library.json"),
        &(serde_json::to_string_pretty(&json).expect("library json serialises") + "\n"),
    )
    .map_err(|error| io(path, error))
}
