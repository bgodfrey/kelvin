// Port of the file lookups of KiCad 10.0.8 common/project.cpp, common/paths.cpp and common/libraries/library_manager.cpp,
// and of PROJECT_FILE::LoadFromFile of common/project/project_file.cpp (the default top-level sheet of a project without one).

use std::collections::BTreeMap;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::path::{Path, PathBuf};

use super::drawing_sheet::DrawingSheet;
use crate::library::tables::add_common_settings;
use super::env_vars::{Environment, KICAD_MAJOR_VERSION, stock_data_dir};
use super::library_table::{LibraryTable, LibraryTableError, LibraryTableType};
use super::local_settings::LocalSettings;
use super::project_file::{ProjectFile, ProjectFileError};

#[derive(Debug)]
pub enum ProjectError {
    Io { path: PathBuf, message: String },
    ProjectFile { path: PathBuf, error: ProjectFileError },
    LocalSettings { path: PathBuf, error: ProjectFileError },
    LibraryTable { path: PathBuf, error: LibraryTableError },
}

impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProjectError::Io { path, message } => write!(f, "{}: {message}", path.display()),
            ProjectError::ProjectFile { path, error } | ProjectError::LocalSettings { path, error } => {
                write!(f, "{}: {error}", path.display())
            }
            ProjectError::LibraryTable { path, error } => write!(f, "{}: {error}", path.display()),
        }
    }
}

impl std::error::Error for ProjectError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibraryScope {
    Project,
    Global,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LoadedTable {
    pub path: PathBuf,
    pub scope: LibraryScope,
    pub table: LibraryTable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedLibrary {
    pub nickname: String,
    pub library_type: String,
    pub scope: LibraryScope,
    pub path: PathBuf,
    pub exists: bool,
    pub disabled: bool,
}

impl LoadedTable {
    pub fn resolve(&self, environment: &Environment) -> Vec<ResolvedLibrary> {
        let base_dir = self.path.parent().unwrap_or(Path::new(""));
        self.table
            .rows
            .iter()
            .map(|row| {
                let path = row.resolved_uri(environment, base_dir);
                ResolvedLibrary {
                    nickname: row.nickname.clone(),
                    library_type: row.library_type.clone(),
                    scope: self.scope,
                    exists: path.exists(),
                    path,
                    disabled: row.disabled,
                }
            })
            .collect()
    }
}

pub const EMBED_PREFIX: &str = "kicad-embed://";

#[derive(Debug, Clone)]
pub struct Project {
    pub path: PathBuf,
    pub name: String,
    pub file: ProjectFile,
    pub local_settings: Option<LocalSettings>,
    pub board_file: Option<PathBuf>,
    pub root_schematics: Vec<PathBuf>,
    pub board_drawing_sheet_file: Option<PathBuf>,
    pub schematic_drawing_sheet_file: Option<PathBuf>,
    pub board_embedded_sheets: BTreeMap<String, PathBuf>,
    pub schematic_embedded_sheets: BTreeMap<String, PathBuf>,
    pub symbol_tables: Vec<LoadedTable>,
    pub footprint_tables: Vec<LoadedTable>,
    pub environment: Environment,
    pub problems: Vec<String>,
}

static USER_SETTINGS_PROTECTED: AtomicBool = AtomicBool::new(false);

pub fn protect_user_settings() {
    USER_SETTINGS_PROTECTED.store(true, Ordering::Relaxed);
}

pub fn user_settings_protected() -> bool {
    USER_SETTINGS_PROTECTED.load(Ordering::Relaxed)
}

pub fn user_settings_dir() -> Option<PathBuf> {
    let version = format!("{KICAD_MAJOR_VERSION}.0");
    if let Some(home) = std::env::var_os("KICAD_CONFIG_HOME").filter(|home| !home.is_empty()) {
        let home = PathBuf::from(home);
        return Some(crate::backplane::settings_folder(&home).unwrap_or_else(|| home.join(version)));
    }
    if user_settings_protected() {
        return None;
    }
    let config_root = if cfg!(windows) {
        PathBuf::from(std::env::var_os("APPDATA")?)
    } else if cfg!(target_os = "macos") {
        PathBuf::from(std::env::var_os("HOME")?).join("Library/Preferences")
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))?
    };
    Some(config_root.join(crate::settings::settings_manager::KELVIN_CONFIG_DIR).join(version))
}

fn read_text(path: &Path) -> Result<String, ProjectError> {
    std::fs::read_to_string(path).map_err(|error| ProjectError::Io { path: path.to_path_buf(), message: error.to_string() })
}

fn existing(path: PathBuf) -> Option<PathBuf> {
    path.is_file().then_some(path)
}

fn load_table(path: &Path, scope: LibraryScope, expected: LibraryTableType) -> Result<Option<LoadedTable>, ProjectError> {
    if !path.is_file() {
        return Ok(None);
    }
    let table = LibraryTable::read(path, expected).map_err(|error| ProjectError::LibraryTable { path: path.to_path_buf(), error })?;
    Ok(Some(LoadedTable { path: path.to_path_buf(), scope, table }))
}

fn add_project_variables(environment: &mut Environment, dir: &Path, name: &str, file: &ProjectFile) {
    environment.set("KIPRJMOD", &dir.to_string_lossy());
    environment.set("PROJECTNAME", name);
    for (variable, value) in file.text_variables() {
        environment.variables.insert(variable, value);
    }
}

fn drawing_sheet_path(dir: &Path, environment: &Environment, name: String) -> Option<PathBuf> {
    (!name.is_empty() && !name.starts_with(EMBED_PREFIX)).then(|| dir.join(environment.expand(&name, true)))
}

impl Project {
    pub fn dir(&self) -> &Path {
        self.path.parent().unwrap_or(Path::new(""))
    }

    pub fn drawing_sheet_path(&self, name: &str) -> Option<PathBuf> {
        drawing_sheet_path(self.dir(), &self.environment, name.to_owned())
    }

    pub fn board_drawing_sheet_path(&self, name: &str) -> Option<PathBuf> {
        match name.strip_prefix(EMBED_PREFIX) {
            Some(embedded) => self.board_embedded_sheets.get(embedded).cloned(),
            None => self.drawing_sheet_path(name),
        }
    }

    pub fn schematic_drawing_sheet_path(&self, name: &str) -> Option<PathBuf> {
        match name.strip_prefix(EMBED_PREFIX) {
            Some(embedded) => self.schematic_embedded_sheets.get(embedded).cloned(),
            None => self.drawing_sheet_path(name),
        }
    }

    pub fn resolve_drawing_sheets(&mut self) -> bool {
        let board = self.board_drawing_sheet_path(&self.file.board_drawing_sheet_file());
        let schematic = self.schematic_drawing_sheet_path(&self.file.schematic_drawing_sheet_file());
        let changed = board != self.board_drawing_sheet_file || schematic != self.schematic_drawing_sheet_file;
        self.board_drawing_sheet_file = board;
        self.schematic_drawing_sheet_file = schematic;
        changed
    }

    pub fn reload_environment(&mut self, settings_dir: Option<&Path>) {
        let mut environment = Environment::from_process();
        add_common_settings(&mut environment, settings_dir);
        add_project_variables(&mut environment, self.dir(), &self.name, &self.file);
        self.environment = environment;
    }

    pub fn open(project_file: &Path) -> Result<Project, ProjectError> {
        Project::open_with(project_file, Environment::from_process(), user_settings_dir(), stock_data_dir())
    }

    pub fn open_with(
        project_file: &Path,
        environment: Environment,
        settings_dir: Option<PathBuf>,
        stock_dir: Option<PathBuf>,
    ) -> Result<Project, ProjectError> {
        let text = read_text(project_file)?;
        Project::from_text(project_file, &text, environment, settings_dir, stock_dir)
    }

    pub(crate) fn unwritten(project_file: &Path, text: &str) -> Result<Project, ProjectError> {
        Project::from_text(project_file, text, Environment::from_process(), user_settings_dir(), stock_data_dir())
    }

    fn from_text(project_file: &Path, text: &str, mut environment: Environment, settings_dir: Option<PathBuf>, stock_dir: Option<PathBuf>) -> Result<Project, ProjectError> {
        let mut file = ProjectFile::parse(text).map_err(|error| ProjectError::ProjectFile { path: project_file.to_path_buf(), error })?;
        file.migrate();
        let dir = project_file.parent().unwrap_or(Path::new("")).to_path_buf();
        let name = project_file.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();

        add_common_settings(&mut environment, settings_dir.as_deref());
        add_project_variables(&mut environment, &dir, &name, &file);

        let local_path = dir.join(format!("{name}.kicad_prl"));
        let mut problems = Vec::new();
        let local_settings = match existing(local_path) {
            Some(path) => match read_text(&path).and_then(|text| LocalSettings::parse(&text).map_err(|error| ProjectError::LocalSettings { path: path.clone(), error })) {
                Ok(local) => Some(local),
                Err(error) => {
                    problems.push(format!("{error}. Kelvin uses the default view settings; the file is left as it is."));
                    None
                }
            },
            None => None,
        };

        let top_level: Vec<PathBuf> = file.top_level_sheets().into_iter().map(|sheet| dir.join(sheet.filename)).collect();
        let root_schematics = if top_level.is_empty() { existing(dir.join(format!("{name}.kicad_sch"))).into_iter().collect() } else { top_level };
        if file.top_level_sheets().is_empty() {
            let sheet = serde_json::json!({ "filename": format!("{name}.kicad_sch"), "name": name, "uuid": "00000000-0000-0000-0000-000000000000" });
            file.set("schematic.top_level_sheets", serde_json::json!([sheet]));
        }

        let tables = |file_name: &str, expected: LibraryTableType| -> Vec<LoadedTable> {
            let mut loaded = Vec::new();
            loaded.extend(load_table(&dir.join(file_name), LibraryScope::Project, expected).ok().flatten());
            let user = settings_dir.as_ref().map(|settings| settings.join(file_name));
            let stock = stock_dir.as_ref().map(|stock| stock.join("template").join(file_name));
            let global = [user, stock].into_iter().flatten().find(|path| path.is_file());
            if let Some(global) = global {
                loaded.extend(load_table(&global, LibraryScope::Global, expected).ok().flatten());
            }
            loaded
        };

        Ok(Project {
            board_file: existing(dir.join(format!("{name}.kicad_pcb"))),
            root_schematics,
            board_drawing_sheet_file: drawing_sheet_path(&dir, &environment, file.board_drawing_sheet_file()),
            schematic_drawing_sheet_file: drawing_sheet_path(&dir, &environment, file.schematic_drawing_sheet_file()),
            board_embedded_sheets: BTreeMap::new(),
            schematic_embedded_sheets: BTreeMap::new(),
            symbol_tables: tables("sym-lib-table", LibraryTableType::Symbol),
            footprint_tables: tables("fp-lib-table", LibraryTableType::Footprint),
            local_settings,
            path: project_file.to_path_buf(),
            name,
            file,
            environment,
            problems,
        })
    }

    pub fn text_variables(&self) -> BTreeMap<String, String> {
        self.file.text_variables()
    }

    pub fn symbol_libraries(&self) -> Vec<ResolvedLibrary> {
        self.symbol_tables.iter().flat_map(|table| table.resolve(&self.environment)).collect()
    }

    pub fn footprint_libraries(&self) -> Vec<ResolvedLibrary> {
        self.footprint_tables.iter().flat_map(|table| table.resolve(&self.environment)).collect()
    }
}

pub fn read_drawing_sheet(path: Option<&Path>) -> Result<DrawingSheet, ProjectError> {
    match path {
        Some(path) => DrawingSheet::parse(&read_text(path)?).map_err(|error| ProjectError::Io { path: path.to_path_buf(), message: error.to_string() }),
        None => Ok(DrawingSheet::default_sheet()),
    }
}
