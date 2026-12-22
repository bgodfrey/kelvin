// Port of KiCad 10.0.8 eeschema/files-io.cpp (SCH_EDIT_FRAME::SaveProject with aSaveAs and the "Create a new
// project for this schematic" box of FILEDLG_HOOK_SAVE_PROJECT, saving under the same name: the sheet list of the
// hierarchy, then SETTINGS_MANAGER::SaveProjectAs of the project that SCH_EDIT_FRAME::OpenProjectFiles loaded read-only,
// whose schematic.bus_aliases SCHEMATIC::updateProjectBusAliases filled on load; and the plain save of a schematic beside a
// legacy <name>.pro, whose project OpenProjectFiles leaves writable: PROJECT_FILE::LoadFromFile migrates the .pro and adds
// the default top-level sheet, and SaveProject writes it with the hierarchy's sheet list through saveProjectSettings).

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::design_block::FileOp;
use crate::project::local_settings::LocalSettings;
use crate::project::project_file::ProjectFile;
use crate::sch::Schematic;
use crate::sch::bus_aliases::project_bus_aliases;

use super::args::Args;
use super::commit::Commit;
use super::{CommandError, Design, Engine, SaveError};

pub const CREATE_PROJECT_CALL: &str = "project.create";

pub(super) fn hierarchy_sheets(schematic: &Schematic, top_names: &[String]) -> Value {
    let pairs = schematic.hierarchy.iter().filter_map(|path| {
        let uuid = *path.path.0.last()?;
        let name = match path.path.0.len() {
            1 => {
                let top = schematic.hierarchy.iter().filter(|top| top.path.0.len() == 1).position(|top| top.path.0[0] == uuid)?;
                top_names.get(top).cloned().unwrap_or_else(|| "Root".to_string())
            }
            depth => {
                let parent = schematic.hierarchy.iter().find(|parent| parent.path.0[..] == path.path.0[..depth - 1])?;
                schematic.screens[parent.screen].screen.sheets().find(|sheet| sheet.uuid == uuid)?.name().to_string()
            }
        };
        Some(json!([uuid.to_string(), name]))
    });
    Value::Array(pairs.collect())
}

fn new_project_texts(schematic: &Schematic, stem: &str, legacy_project: Option<(&str, &Path)>) -> (String, String) {
    let mut project = match legacy_project {
        Some((text, legacy_file)) => ProjectFile::migrate_from_legacy(text, legacy_file),
        None => ProjectFile::parse("{}").expect("an empty object parses"),
    };
    project.set("meta.filename", json!(format!("{stem}.kicad_pro")));
    project.set("schematic.bus_aliases", json!(project_bus_aliases(&schematic.bus_aliases)));
    project.set("sheets", hierarchy_sheets(schematic, &[]));
    project.apply_defaults(false, true);
    for key in ["net_settings.net_colors", "net_settings.netclass_assignments"] {
        if project.get(key).is_some_and(Value::is_null) {
            project.set(key, json!({}));
        }
    }
    project.set("meta.version", json!(3));
    let top_level_sheets = match legacy_project {
        Some(_) => json!([{ "filename": format!("{stem}.kicad_sch"), "name": stem, "uuid": "00000000-0000-0000-0000-000000000000" }]),
        None => json!([]),
    };
    project.set("schematic.top_level_sheets", top_level_sheets);
    let mut local = LocalSettings::new_default("");
    local.apply_defaults();
    local.set("meta.filename", json!(format!("{stem}.kicad_prl")));
    (project.write(), local.write())
}

fn root_file(schematic: &Schematic) -> &Path {
    &schematic.screens[schematic.top_levels[0].screen].file
}

pub(super) fn create(commit: &mut Commit, _: &Args) -> Result<(), CommandError> {
    if commit.project().is_some() {
        return Err(CommandError::Refused("the design has a project file already".into()));
    }
    let Some(schematic) = commit.design().schematic.as_ref() else {
        return Err(CommandError::Refused("only a schematic opened without a project file gets a new one".into()));
    };
    let root = root_file(schematic);
    let (project_file, local_file) = (root.with_extension("kicad_pro"), root.with_extension("kicad_prl"));
    if project_file.exists() {
        return Err(CommandError::Refused(format!("{} exists already", project_file.display())));
    }
    let stem = root.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    let (project_text, local_text) = new_project_texts(schematic, &stem, None);
    let names = [&project_file, &local_file].map(|path| path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default());
    commit.stage_files(vec![FileOp::Write { path: project_file, text: project_text }, FileOp::Write { path: local_file, text: local_text }]);
    commit.output(json!({ "written": names }));
    Ok(())
}

impl Engine {
    pub fn bus_aliases_lost_without_project(&self) -> Vec<String> {
        match (&self.project, &self.design.schematic) {
            (None, Some(schematic)) if !root_file(schematic).with_extension("pro").exists() => project_bus_aliases(&schematic.bus_aliases).into_keys().collect(),
            _ => Vec::new(),
        }
    }

    pub fn save_drops_bus_aliases(&self, editor: super::Editor) -> Vec<String> {
        if self.writes_every_sheet(editor) { self.bus_aliases_lost_without_project() } else { Vec::new() }
    }

    pub fn save_warning(&self, written: &[PathBuf]) -> Option<String> {
        let lost = self.bus_aliases_lost_without_project();
        let wrote_a_sheet = written.iter().any(|path| path.extension().is_some_and(|extension| extension == "kicad_sch"));
        (wrote_a_sheet && !lost.is_empty()).then(|| {
            format!(
                "This schematic has no project file, and KiCad keeps bus aliases only there, so the saved sheets do not hold its {} bus alias{} ({}). Run the command {CREATE_PROJECT_CALL}, then save again to keep them.",
                lost.len(),
                if lost.len() == 1 { "" } else { "es" },
                lost.join(", ")
            )
        })
    }

    pub(super) fn save_legacy_schematic_project(&mut self) -> Result<Vec<PathBuf>, SaveError> {
        let Some(schematic) = self.design.schematic.as_ref().filter(|_| self.project.is_none()) else { return Ok(Vec::new()) };
        let root = root_file(schematic);
        let (legacy_file, project_file, local_file) = (root.with_extension("pro"), root.with_extension("kicad_pro"), root.with_extension("kicad_prl"));
        if project_file.exists() {
            self.adopt_created_project_warn(&project_file);
            return Ok(Vec::new());
        }
        let Ok(bytes) = std::fs::read(&legacy_file) else { return Ok(Vec::new()) };
        let stem = root.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let (project_text, local_text) = new_project_texts(schematic, &stem, Some((&String::from_utf8_lossy(&bytes), &legacy_file)));
        crate::atomic_file::write(&project_file, project_text.as_bytes()).map_err(|error| SaveError { path: project_file.clone(), error })?;
        crate::atomic_file::write(&local_file, local_text.as_bytes()).map_err(|error| SaveError { path: local_file.clone(), error })?;
        self.disk.note([project_file.as_path(), local_file.as_path()]);
        self.adopt_created_project_warn(&project_file);
        Ok(vec![project_file, local_file])
    }

    pub(super) fn created_project(&self, files: &[FileOp]) -> Option<PathBuf> {
        let expected = root_file(self.design.schematic.as_ref()?).with_extension("kicad_pro");
        files.iter().find_map(|op| match op {
            FileOp::Write { path, .. } if self.project.is_none() && *path == expected => Some(path.clone()),
            _ => None,
        })
    }

    pub(super) fn adopt_created_project(&mut self, project_file: &Path) -> Result<(), SaveError> {
        let project = crate::project::Project::open(project_file).map_err(|error| SaveError { path: project_file.to_path_buf(), error: std::io::Error::other(error.to_string()) })?;
        super::read_project_settings(&mut self.design, &project.file);
        self.disk.note([project_file]);
        self.project = Some(project);
        self.note_settings_read();
        self.project_modified = false;
        self.settings_moved = false;
        Ok(())
    }

    pub(super) fn adopt_created_project_warn(&mut self, project_file: &Path) {
        if let Err(error) = self.adopt_created_project(project_file) {
            let cause = error.error.to_string();
            let cause = cause.strip_prefix(&format!("{}: ", project_file.display())).unwrap_or(&cause);
            let named = project_file.display().to_string();
            if !self.load_errors.iter().any(|message| message.starts_with(&named)) {
                self.load_errors.push(format!("{named}: the new project file could not be read: {cause}"));
            }
        }
    }
}

pub(super) fn update_project_bus_aliases(design: &Design, file: &mut ProjectFile) -> bool {
    let Some(schematic) = &design.schematic else { return false };
    let aliases = json!(project_bus_aliases(&schematic.bus_aliases));
    if file.get("schematic.bus_aliases").unwrap_or(&json!({})) == &aliases {
        return false;
    }
    file.set("schematic.bus_aliases", aliases);
    true
}

pub(super) fn reload_bus_aliases(design: &mut Design, file: &ProjectFile) {
    let project = file.bus_aliases();
    if let Some(schematic) = &mut design.schematic
        && project_bus_aliases(&schematic.bus_aliases) != project
    {
        schematic.bus_aliases = crate::sch::bus_aliases::load_bus_aliases_from_project(&project);
    }
}
