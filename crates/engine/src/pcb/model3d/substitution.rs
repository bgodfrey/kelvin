// Port of KiCad 10.0.8 3d-viewer/3d_cache/model_substitution_helpers.cpp (STEP_CATALOG) and common/gestfich.cpp (CollectFilesLoopSafe).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use crate::settings::common_settings::new_common_settings;
use crate::project::user_settings_dir;

use super::resolver::normalize;

const STEP_SUFFIXES: [&str; 7] = [".step", ".stp", ".stpz", ".step.gz", ".stp.gz", ".iges", ".igs"];
const STRIPPED_SUFFIXES: [&str; 9] = [".step.gz", ".stp.gz", ".wrl", ".wrz", ".step", ".stp", ".stpz", ".iges", ".igs"];

pub fn is_wrl_extension(file_name: &str) -> bool {
    matches!(file_name.rsplit('.').next().map(str::to_ascii_lowercase).as_deref(), Some("wrl" | "wrz"))
}

pub fn has_step_extension(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    STEP_SUFFIXES.iter().any(|suffix| lower.len() > suffix.len() && lower.ends_with(suffix))
}

pub fn normalize_stem(name: &str) -> String {
    let mut stem = name.to_string();
    for suffix in STRIPPED_SUFFIXES {
        if stem.len() > suffix.len() && stem.to_ascii_lowercase().ends_with(suffix) {
            stem.truncate(stem.len() - suffix.len());
            break;
        }
    }
    stem.to_lowercase().replace(['-', ' '], "_")
}

pub fn full_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

pub fn parent_dir_name(path: &str) -> &str {
    let mut parts = path.split(['/', '\\']).collect::<Vec<_>>();
    parts.pop();
    parts.into_iter().rev().find(|part| !part.is_empty()).unwrap_or("")
}

fn is_directory(entry: &fs::DirEntry) -> bool {
    match entry.file_type() {
        Ok(file_type) if !file_type.is_symlink() => file_type.is_dir(),
        _ => entry.path().is_dir(),
    }
}

fn collect_files(directory: &Path, visited: &mut HashSet<PathBuf>, files: &mut Vec<PathBuf>) {
    let Ok(canonical) = fs::canonicalize(directory) else { return };
    if !visited.insert(canonical) {
        return;
    }
    let mut entries: Vec<(String, PathBuf, bool)> = fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| (entry.file_name().to_string_lossy().to_lowercase(), entry.path(), is_directory(&entry)))
        .collect();
    entries.sort();
    files.extend(entries.iter().filter(|entry| !entry.2).map(|entry| entry.1.clone()));
    for (_, path, _) in entries.iter().filter(|entry| entry.2) {
        collect_files(path, visited, files);
    }
}

fn scan_directories(project_path: &str, search_directories: &[String]) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    let project_models = if project_path.is_empty() { None } else { Some(Path::new(project_path).join("3dshapes").to_string_lossy().into_owned()) };
    let mut common = new_common_settings();
    let _ = common.load_from_file(user_settings_dir().as_deref());
    let extra_directories = common.values.system_extra_3d_search_dirs;
    for directory in search_directories.iter().cloned().chain(project_models).chain(extra_directories) {
        if directory.is_empty() {
            continue;
        }
        let normalized = normalize(Path::new(&directory));
        if seen.insert(normalized.to_string_lossy().to_lowercase()) && normalized.is_dir() {
            result.push(normalized);
        }
    }
    result
}

pub fn step_files(project_path: &str, search_directories: &[String]) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for directory in scan_directories(project_path, search_directories) {
        let mut files = Vec::new();
        collect_files(&directory, &mut HashSet::new(), &mut files);
        for file in files {
            if has_step_extension(&file.to_string_lossy()) && seen.insert(file.to_string_lossy().to_lowercase()) {
                result.push(file);
            }
        }
    }
    result
}

#[derive(Default)]
pub struct StepCatalog {
    by_stem: HashMap<String, Vec<PathBuf>>,
}

impl StepCatalog {
    pub fn build(project_path: &str, search_directories: &[String]) -> StepCatalog {
        let mut catalog = StepCatalog::default();
        for directory in scan_directories(project_path, search_directories) {
            let mut files = Vec::new();
            collect_files(&directory, &mut HashSet::new(), &mut files);
            for file in files {
                let text = file.to_string_lossy();
                if !has_step_extension(&text) {
                    continue;
                }
                let stem = normalize_stem(full_name(&text));
                if !stem.is_empty() {
                    catalog.by_stem.entry(stem).or_default().push(file.clone());
                }
            }
        }
        catalog
    }

    pub fn find_match_for(&self, missing_wrl: &str) -> Option<PathBuf> {
        if !is_wrl_extension(missing_wrl) {
            return None;
        }
        let stem = normalize_stem(full_name(missing_wrl));
        let candidates = self.by_stem.get(&stem).filter(|candidates| !candidates.is_empty())?;
        let wrl_parent = parent_dir_name(missing_wrl);
        if !wrl_parent.is_empty() {
            let same_parent = candidates.iter().find(|candidate| parent_dir_name(&candidate.to_string_lossy()).eq_ignore_ascii_case(wrl_parent));
            if let Some(candidate) = same_parent {
                return Some(candidate.clone());
            }
        }
        candidates.first().cloned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_catalog_built_from_folders_matches_a_missing_wrl_by_its_normalized_stem() {
        let root = crate::test_ref::scratch("views-step-catalog");
        for relative in ["a/Package_SO.3dshapes/SOIC-8 Wide.step", "b/Other.3dshapes/SOIC_8_wide.stp", "b/Other.3dshapes/Part.wrl", "b/Other.3dshapes/readme.txt"] {
            let path = root.join(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"").unwrap();
        }
        let catalog = StepCatalog::build("", &[root.to_string_lossy().into_owned()]);
        let preferred = catalog.find_match_for("${KICAD10_3DMODEL_DIR}/Other.3dshapes/SOIC_8_Wide.wrl").unwrap();
        assert_eq!(preferred.file_name().unwrap(), "SOIC_8_wide.stp");
        let first = catalog.find_match_for("x/Elsewhere.3dshapes/soic-8-wide.WRZ").unwrap();
        assert_eq!(first.file_name().unwrap(), "SOIC-8 Wide.step");
        assert_eq!(catalog.find_match_for("x/Part.wrl"), None);
        let _ = fs::remove_dir_all(&root);
    }

}
