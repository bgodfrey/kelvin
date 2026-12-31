// Port of KiCad 10.0.8 common/filename_resolver.cpp (ResolvePath, createPathList, GetKicadPaths, SplitAlias).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use std::sync::OnceLock;

use crate::library::{LibraryKind, LibraryManager};
use crate::pcb::board::Board;
use crate::pcb::embedded::EmbeddedFile;
use crate::pcb::footprint::Footprint;
use crate::project::embedded_sheet::embedded_file_path;
use crate::project::env_vars::{versioned_env_var_name, Environment};
use crate::project::project_file::ProjectFile;
use crate::project::{Project, EMBED_PREFIX};

use super::substitution::{is_wrl_extension, StepCatalog};

struct SearchPath {
    alias: String,
    path_exp: String,
}

#[derive(Default)]
pub struct ModelOrigin<'a> {
    pub folder: String,
    pub owner: Option<(&'a Board, &'a Footprint)>,
}

impl<'a> ModelOrigin<'a> {
    pub fn of(board: &'a Board, footprint: &'a Footprint, libraries: &[(String, PathBuf)]) -> ModelOrigin<'a> {
        let library = libraries.iter().find(|(nickname, _)| *nickname == footprint.fpid.library);
        ModelOrigin { folder: library.map(|(_, path)| path.to_string_lossy().into_owned()).unwrap_or_default(), owner: Some((board, footprint)) }
    }
}

pub fn footprint_library_folders(project: Option<&Project>, board_dir: &Path) -> Vec<(String, PathBuf)> {
    let libraries = match project {
        Some(project) => LibraryManager::for_project(project),
        None => LibraryManager::for_directory(Some(board_dir).filter(|dir| !dir.as_os_str().is_empty())),
    };
    libraries.rows(LibraryKind::Footprint).iter().map(|row| (row.nickname.clone(), row.path.clone())).collect()
}

fn embedded_file<'a>(board: &'a Board, footprint: &'a Footprint, link: &str) -> Option<&'a EmbeddedFile> {
    let name = link.strip_prefix(EMBED_PREFIX)?;
    footprint.embedded_files.get(name).or_else(|| board.embedded_files.get(name))
}

pub fn model_key<'a>(board: &'a Board, footprint: &'a Footprint, file_name: &'a str) -> &'a str {
    embedded_file(board, footprint, file_name).map_or(file_name, |file| &file.data_hash)
}

pub struct FilenameResolver {
    environment: Environment,
    paths: Vec<SearchPath>,
    pub substitute_missing_wrl: bool,
    catalog: OnceLock<StepCatalog>,
}

impl FilenameResolver {
    pub fn new(environment: Environment, project_dir: Option<&Path>) -> FilenameResolver {
        let mut environment = environment;
        let project = project_dir.map(|dir| dir.to_string_lossy().into_owned()).unwrap_or_default();
        if !project.is_empty() {
            environment.set("KIPRJMOD", &project);
        }
        let mut paths = vec![SearchPath { alias: "${KIPRJMOD}".into(), path_exp: project }];
        for name in kicad_paths(&environment) {
            let value = environment.expand(&format!("${{{name}}}"), false);
            let path_exp = if value.is_empty() { String::new() } else { value.trim_end_matches(['/', '\\']).to_string() };
            paths.push(SearchPath { alias: name.clone(), path_exp: path_exp.clone() });
            paths.push(SearchPath { alias: format!("${{{name}}}"), path_exp });
        }
        FilenameResolver { environment, paths, substitute_missing_wrl: false, catalog: OnceLock::new() }
    }

    pub fn with_text_vars(self, project: Option<&ProjectFile>, overrides: &BTreeMap<String, String>) -> FilenameResolver {
        let mut variables = project.map(ProjectFile::text_variables).unwrap_or_default();
        variables.extend(overrides.iter().map(|(name, value)| (name.clone(), value.clone())));
        if variables.is_empty() {
            return self;
        }
        let mut environment = self.environment;
        for (name, value) in &variables {
            environment.set(name, value);
        }
        let project_dir = PathBuf::from(&self.paths[0].path_exp);
        let mut resolver = FilenameResolver::new(environment, (!self.paths[0].path_exp.is_empty()).then_some(project_dir.as_path()));
        resolver.substitute_missing_wrl = self.substitute_missing_wrl;
        resolver
    }

    fn expand(&self, text: &str) -> String {
        self.environment.expand(text, false)
    }

    pub fn resolve_path(&self, file_name: &str, origin: &ModelOrigin) -> Option<PathBuf> {
        if file_name.is_empty() {
            return None;
        }
        let tname = self.expand(file_name);
        if tname.starts_with(EMBED_PREFIX) {
            let (board, footprint) = origin.owner?;
            return embedded_file_path(embedded_file(board, footprint, &tname)?);
        }
        if Path::new(&tname).is_file() {
            return Some(normalize(Path::new(&tname)));
        }
        if file_name.starts_with("${") || file_name.starts_with("$(") {
            if tname == file_name {
                return self.resolve_unexpanded_alias(file_name);
            }
            return None;
        }
        let project = &self.paths[0].path_exp;
        if !project.is_empty() && !tname.starts_with(':') {
            let full = self.expand(&format!("{}{}{}", project, std::path::MAIN_SEPARATOR, tname));
            if Path::new(&full).is_file() {
                return Some(normalize(Path::new(&full)));
            }
        }
        if !origin.folder.is_empty() && !tname.starts_with(':') {
            let full = Path::new(&origin.folder).join(&tname);
            if full.is_file() {
                return Some(normalize(&full));
            }
        }
        if !tname.starts_with(':') {
            let full = self.expand(&format!("${{{}}}{}{}", versioned_env_var_name("3DMODEL_DIR"), std::path::MAIN_SEPARATOR, tname));
            if Path::new(&full).is_file() {
                return Some(normalize(Path::new(&full)));
            }
        }
        let (alias, rel_path) = split_alias(&tname)?;
        self.find_in_alias(alias, rel_path)
    }

    pub fn expanded(&self, file_name: &str) -> String {
        self.expand(file_name)
    }

    pub fn resolve_for_load(&self, file_name: &str, origin: &ModelOrigin) -> Option<PathBuf> {
        self.resolve_path(file_name, origin).or_else(|| {
            if !self.substitute_missing_wrl || !is_wrl_extension(file_name) {
                return None;
            }
            let project = &self.paths[0].path_exp;
            let directories: Vec<String> = self.paths.iter().map(|path| path.path_exp.clone()).collect();
            self.catalog.get_or_init(|| StepCatalog::build(project, &directories)).find_match_for(file_name)
        })
    }

    pub fn search_directories(&self) -> Vec<String> {
        self.paths.iter().map(|path| path.path_exp.clone()).collect()
    }

    pub fn available_directories(&self) -> Vec<String> {
        let project = &self.paths[0].path_exp;
        let others: std::collections::BTreeSet<&String> = self.paths.iter().skip(1).map(|path| &path.path_exp).filter(|path| !path.is_empty() && *path != project).collect();
        let mut found: Vec<String> = Vec::new();
        if !project.is_empty() {
            found.push(project.clone());
        }
        found.extend(others.into_iter().cloned());
        found
    }

    pub fn environment(&self) -> &Environment {
        &self.environment
    }

    pub fn project_path(&self) -> &str {
        &self.paths[0].path_exp
    }

    pub fn shorten_path(&self, full_path_name: &str) -> String {
        let mut file_name = full_path_name.to_string();
        for path in &self.paths {
            if path.path_exp.is_empty() {
                continue;
            }
            let base = if path.alias.starts_with("${") || path.alias.starts_with("$(") {
                let expanded = self.expand(&path.alias);
                if expanded.is_empty() {
                    continue;
                }
                expanded
            } else {
                path.path_exp.clone()
            };
            let mut prefix = base.trim_end_matches(['/', '\\']).to_string();
            if cfg!(windows) {
                prefix = prefix.replace('/', "\\");
            }
            prefix.push(std::path::MAIN_SEPARATOR);
            if let Some(rest) = file_name.strip_prefix(&prefix) {
                let rest = if cfg!(windows) { rest.replace('\\', "/") } else { rest.to_string() };
                return if path.alias.starts_with("${") || path.alias.starts_with("$(") { format!("{}/{rest}", path.alias) } else { format!("${{{}}}/{rest}", path.alias) };
            }
        }
        if cfg!(windows) {
            file_name = file_name.replace('\\', "/");
        }
        file_name
    }

    fn resolve_unexpanded_alias(&self, file_name: &str) -> Option<PathBuf> {
        let brace = file_name.starts_with("${");
        let alias_end = file_name.find(if brace { '}' } else { ')' })?;
        if alias_end <= 2 {
            return None;
        }
        let alias = &file_name[2..alias_end];
        let mut rel_start = alias_end + 1;
        if file_name[rel_start..].starts_with(['/', '\\']) {
            rel_start += 1;
        }
        self.find_in_alias(alias, &file_name[rel_start..])
    }

    fn find_in_alias(&self, alias: &str, rel_path: &str) -> Option<PathBuf> {
        self.paths
            .iter()
            .filter(|path| !path.alias.starts_with("${") && !path.alias.starts_with("$(") && path.alias == alias && !path.path_exp.is_empty())
            .map(|path| PathBuf::from(self.expand(&format!("{}{}{}", path.path_exp, std::path::MAIN_SEPARATOR, rel_path))))
            .find(|full| full.is_file())
            .map(|full| normalize(&full))
    }
}

fn kicad_paths(environment: &Environment) -> Vec<String> {
    let mut names: Vec<String> = environment
        .variables
        .iter()
        .filter(|(name, value)| is_kicad_path_variable(name) && !value.contains("://"))
        .filter(|(name, _)| name.as_str() != "KICAD_PTEMPLATES" && !(name.starts_with("KICAD") && name.ends_with("_FOOTPRINT_DIR")))
        .map(|(name, _)| name.clone())
        .collect();
    if !names.iter().any(|name| name.starts_with("KICAD") && name.ends_with("_3DMODEL_DIR")) {
        names.push(versioned_env_var_name("3DMODEL_DIR"));
    }
    names
}

fn is_kicad_path_variable(name: &str) -> bool {
    name.starts_with("KICAD") && (name.ends_with("_DIR") || name.ends_with("_3RD_PARTY") || name == "KICAD_PTEMPLATES")
}

fn split_alias(file_name: &str) -> Option<(&str, &str)> {
    let start = usize::from(file_name.starts_with(':'));
    let tag = start + file_name[start..].find(':')?;
    if tag == start || tag + 1 >= file_name.len() {
        return None;
    }
    Some((&file_name[start..tag], &file_name[tag + 1..]))
}

pub(super) fn normalize(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut out = PathBuf::new();
    for part in absolute.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}
