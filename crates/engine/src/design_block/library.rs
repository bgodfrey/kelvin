// Port of KiCad 10.0.8 common/design_block_library_adapter.cpp, the design block rows of
// common/libraries/library_manager.cpp, DESIGN_BLOCK_PANE::AddDesignBlockLibrary (common/widgets/design_block_pane.cpp)
// and NormalizePath (common/env_paths.cpp).

use std::path::{Path, PathBuf};

use crate::io_error::IoError;
use super::{DesignBlock, FileOp, LIBRARY_EXTENSION};
use crate::project::env_vars::{Environment, stock_data_dir, versioned_env_var_name};
use crate::project::library_table::{LibraryTable, LibraryTableRow, LibraryTableType};
use crate::project::{LibraryScope, Project, user_settings_dir};

pub const TABLE_FILE_NAME: &str = "design-block-lib-table";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Library {
    pub nickname: String,
    pub path: PathBuf,
    pub description: String,
    pub scope: LibraryScope,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Libraries {
    pub libraries: Vec<Library>,
    pub errors: Vec<String>,
}

impl Libraries {
    pub fn find(&self, nickname: &str) -> Result<&Library, IoError> {
        self.libraries
            .iter()
            .find(|library| library.nickname == nickname)
            .ok_or_else(|| IoError::new(format!("Design block library '{nickname}' not found.")))
    }

    pub fn load(&self, nickname: &str, name: &str) -> Result<DesignBlock, IoError> {
        let library = self.find(nickname)?;
        let mut block = super::load(&library.path, name)?;
        block.lib_id.lib_nickname = nickname.to_string();
        Ok(block)
    }
}

pub fn table_paths(project_dir: Option<&Path>) -> Vec<(PathBuf, LibraryScope)> {
    let mut paths = Vec::new();
    if let Some(dir) = project_dir {
        paths.push((dir.join(TABLE_FILE_NAME), LibraryScope::Project));
    }
    let user = user_settings_dir().map(|dir| dir.join(TABLE_FILE_NAME));
    let stock = stock_data_dir().map(|dir| dir.join("template").join(TABLE_FILE_NAME));
    if let Some(global) = [user, stock].into_iter().flatten().find(|path| path.is_file()) {
        paths.push((global, LibraryScope::Global));
    }
    paths
}

pub fn libraries(project: Option<&Project>) -> Libraries {
    let environment = project.map_or_else(design_block_environment, |project| {
        let mut environment = project.environment.clone();
        add_design_block_dir(&mut environment);
        environment
    });
    let project_dir = project.and_then(|project| project.path.parent());
    let mut found = Libraries::default();
    for (path, scope) in table_paths(project_dir) {
        if !path.is_file() {
            continue;
        }
        let table = match LibraryTable::read(&path, LibraryTableType::DesignBlock) {
            Ok(table) => table,
            Err(error) => {
                found.errors.push(format!("{}: {error}", path.display()));
                continue;
            }
        };
        let base_dir = path.parent().unwrap_or(Path::new(""));
        for row in table.rows.iter().filter(|row| !row.disabled) {
            if row.library_type == "Table" {
                continue;
            }
            if !row.library_type.eq_ignore_ascii_case("KiCad") {
                found.errors.push(format!("{}: Unknown library type {} ", row.nickname, row.library_type));
                continue;
            }
            if found.libraries.iter().any(|library| library.nickname == row.nickname) {
                continue;
            }
            found.libraries.push(Library {
                nickname: row.nickname.clone(),
                path: row.resolved_uri(&environment, base_dir),
                description: row.description.clone(),
                scope,
            });
        }
    }
    found
}

fn design_block_environment() -> Environment {
    let mut environment = Environment::from_process();
    add_design_block_dir(&mut environment);
    environment
}

fn add_design_block_dir(environment: &mut Environment) {
    let name = versioned_env_var_name("DESIGN_BLOCK_DIR");
    if environment.get(&name).is_none()
        && let Some(stock) = stock_data_dir()
    {
        environment.set(&name, &stock.join("blocks").to_string_lossy());
    }
}

pub fn create_library(
    project: Option<&Project>,
    path: &Path,
    scope: LibraryScope,
    description: &str,
    overwrite: bool,
) -> Result<Vec<FileOp>, IoError> {
    let mut ops = Vec::new();
    if path.exists() {
        if !super::is_library_writable(path) {
            return Err(IoError::new(format!("Library {} is read only.", path.display())));
        }
        if !overwrite {
            return Err(IoError::new(format!("Library {} already exists.", path.display())));
        }
        check_deletable(path)?;
        ops.push(FileOp::RemoveDir(path.to_path_buf()));
    }
    ops.push(FileOp::CreateLibrary(path.to_path_buf()));

    let mut nickname = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    if path.extension().and_then(|extension| extension.to_str()) != Some(LIBRARY_EXTENSION) {
        nickname = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    }
    if nickname.is_empty() {
        return Err(IoError::new(format!("{}: the library path has no name", path.display())));
    }
    let project_dir = project.and_then(|project| project.path.parent());
    let table_path = match scope {
        LibraryScope::Project => {
            project_dir.ok_or_else(|| IoError::new("A project library needs an open project."))?.join(TABLE_FILE_NAME)
        }
        LibraryScope::Global => user_settings_dir()
            .ok_or_else(|| IoError::new("The user settings folder is unknown."))?
            .join(TABLE_FILE_NAME),
    };
    let mut table = if table_path.is_file() {
        LibraryTable::read(&table_path, LibraryTableType::DesignBlock).map_err(|error| IoError::new(format!("{}: {error}", table_path.display())))?
    } else {
        LibraryTable { table_type: LibraryTableType::DesignBlock, version: None, rows: Vec::new() }
    };
    let environment = project.map_or_else(design_block_environment, |project| project.environment.clone());
    table.rows.push(LibraryTableRow {
        nickname,
        library_type: "KiCad".to_string(),
        uri: normalize_path(path, &environment, project_dir),
        description: description.to_string(),
        ..LibraryTableRow::default()
    });
    ops.push(FileOp::WriteText { path: table_path, text: table.write() });
    Ok(ops)
}

fn check_deletable(path: &Path) -> Result<(), IoError> {
    let entries = std::fs::read_dir(path).map_err(|_| IoError::new(format!("Insufficient permissions to delete folder '{}'.", path.display())))?;
    for entry in entries.filter_map(Result::ok) {
        let entry_path = entry.path();
        if !entry_path.is_dir() {
            return Err(IoError::new(format!("Library folder '{}' has unexpected files.", path.display())));
        }
    }
    Ok(())
}

pub fn normalize_path(path: &Path, environment: &Environment, project_dir: Option<&Path>) -> String {
    let file_dirs = dirs_of(path.parent().unwrap_or(Path::new("")));
    let mut best: Option<(usize, String, Vec<String>)> = None;
    for (name, value) in &environment.variables {
        if name == "KIPRJMOD" || !is_path_variable(name) || !Path::new(value).is_dir() {
            continue;
        }
        let env_dirs = dirs_of(Path::new(value));
        if let Some(rest) = remaining(&env_dirs, &file_dirs)
            && best.as_ref().is_none_or(|(depth, _, _)| env_dirs.len() > *depth)
        {
            best = Some((env_dirs.len(), name.clone(), rest));
        }
    }
    if best.is_none()
        && let Some(project_dir) = project_dir
        && let Some(rest) = remaining(&dirs_of(project_dir), &file_dirs)
    {
        best = Some((0, "KIPRJMOD".to_string(), rest));
    }
    let file_name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    match best {
        None => path.to_string_lossy().into_owned(),
        Some((_, name, rest)) => {
            let mut out = format!("${{{name}}}/");
            for dir in rest {
                out.push_str(&dir);
                out.push('/');
            }
            out.push_str(&file_name);
            out
        }
    }
}

fn is_path_variable(name: &str) -> bool {
    name == "KICAD_USER_TEMPLATE_DIR"
        || ["3DMODEL_DIR", "DESIGN_BLOCK_DIR", "FOOTPRINT_DIR", "SYMBOL_DIR", "TEMPLATE_DIR", "3RD_PARTY"]
            .iter()
            .any(|base| name == versioned_env_var_name(base))
}

fn dirs_of(path: &Path) -> Vec<String> {
    path.components().map(|component| component.as_os_str().to_string_lossy().trim_end_matches(['/', '\\']).to_string()).collect()
}

fn remaining(base: &[String], file: &[String]) -> Option<Vec<String>> {
    if base.len() > file.len() {
        return None;
    }
    let same_volume = |a: &String, b: &String| if cfg!(windows) { a.eq_ignore_ascii_case(b) } else { a == b };
    if !base.iter().zip(file).enumerate().all(|(at, (a, b))| if at == 0 { same_volume(a, b) } else { a == b }) {
        return None;
    }
    Some(file[base.len()..].to_vec())
}
