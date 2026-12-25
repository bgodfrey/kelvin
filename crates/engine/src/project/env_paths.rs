// Port of KiCad 10.0.8 common/env_paths.cpp (MakeRelativePath, NormalizePathForProject).

use std::path::{Component, Path};

use crate::design_block::library::normalize_path;
use crate::project::env_vars::Environment;

fn parts(path: &str) -> (Option<String>, Vec<String>) {
    let mut volume = None;
    let mut dirs = Vec::new();
    for component in Path::new(path).components() {
        match component {
            Component::Prefix(prefix) => volume = Some(prefix.as_os_str().to_string_lossy().into_owned()),
            Component::RootDir | Component::CurDir => {}
            other => dirs.push(other.as_os_str().to_string_lossy().into_owned()),
        }
    }
    (volume, dirs)
}

fn is_absolute(path: &str) -> bool {
    Path::new(path).is_absolute()
}

fn same_volume(a: &Option<String>, b: &Option<String>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
        (None, None) => true,
        _ => false,
    }
}

pub fn make_relative_path(path: &str, base_dir: &str) -> String {
    if base_dir.is_empty() || !is_absolute(path) || !is_absolute(base_dir) {
        return path.to_owned();
    }
    let (path_volume, path_dirs) = parts(path);
    let (base_volume, base_dirs) = parts(base_dir);
    if !same_volume(&path_volume, &base_volume) {
        return path.to_owned();
    }
    let is_directory = path.ends_with(['/', '\\']);
    let common = path_dirs.iter().zip(&base_dirs).take_while(|(a, b)| if cfg!(windows) { a.eq_ignore_ascii_case(b) } else { a == b }).count();
    if is_directory && common == base_dirs.len() && common == path_dirs.len() {
        return ".".to_owned();
    }
    let mut relative: Vec<&str> = vec![".."; base_dirs.len() - common];
    relative.extend(path_dirs[common..].iter().map(String::as_str));
    let mut text = relative.join("/");
    if is_directory && !text.is_empty() {
        text.push('/');
    }
    text
}

pub fn normalize_path_for_project(path: &str, environment: &Environment, project_dir: &str, allow_parent_dirs: bool) -> String {
    if !is_absolute(path) {
        return path.to_owned();
    }
    let relative = make_relative_path(path, project_dir);
    if relative != path && relative != ".." && !relative.starts_with("../") {
        return relative;
    }
    let normalized = normalize_path(Path::new(path), environment, None);
    if normalized != path || !allow_parent_dirs {
        return normalized;
    }
    relative
}

#[cfg(test)]
mod tests {
    use super::*;

    fn environment() -> Environment {
        let mut environment = Environment::new();
        environment.set("KICAD10_SYMBOL_DIR", &std::env::temp_dir().to_string_lossy());
        environment
    }

    #[test]
    fn a_path_inside_the_project_becomes_a_relative_path_and_the_project_folder_a_dot() {
        let project = std::env::temp_dir().join("env-paths-project");
        let project = project.to_string_lossy().into_owned();
        let inside = format!("{project}/out/release.zip");
        assert_eq!(normalize_path_for_project(&inside, &environment(), &project, false), "out/release.zip");
        assert_eq!(normalize_path_for_project(&format!("{project}/"), &environment(), &project, false), ".");
        assert_eq!(normalize_path_for_project(&format!("{project}/out/"), &environment(), &project, false), "out/");
        assert_eq!(normalize_path_for_project("out/release.zip", &environment(), &project, false), "out/release.zip");
    }

}
