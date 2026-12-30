// Port of KiCad 10.0.8 pcbnew/board.cpp (BOARD::SetProject: with m_LegacyNetclassesLoaded the net classes of the board
// replace those of the project, and with m_LegacyDesignSettingsLoaded the design settings of the board, which hold the
// constructor values of pcbnew/board_design_settings.cpp and the values of the board file, replace the keys that they
// own in those of the project, as NESTED_SETTINGS::SaveToFile merges them with update()), pcbnew/files.cpp
// (PCB_EDIT_FRAME::OpenProjectFiles: the legacy view moves to the local settings and the inferred copper edge
// clearance; PCB_EDIT_FRAME::SavePcbFile: a board without a project file gets <name>.kicad_pro and
// <name>.kicad_prl through SETTINGS_MANAGER::SaveProjectAs) and common/project/project_file.cpp (the project of a
// board that has only a legacy <name>.pro).

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::pcb::board::Board;
use crate::pcb::legacy_settings::{LAYER_CLASS_COUNT, class_line_default, class_text_defaults};
use crate::pcb::net_settings::NetSettings;
use crate::project::local_settings::LocalSettings;
use crate::project::project_file::ProjectFile;

use super::{DocId, Engine, OpenError, SaveError};
use super::project_import_settings::{apply_loaded_net_settings, legacy_rules};

const DESIGN_SETTINGS: &str = "board.design_settings";
const CLASS_KEYS: [(&str, bool); LAYER_CLASS_COUNT] =
    [("silk", true), ("copper", true), ("board_outline", false), ("courtyard", false), ("fab", true), ("other", true)];

fn mm(value: i32) -> Value {
    json!(f64::from(value) / 1e6)
}

fn legacy_netclasses_loaded(board: &Board) -> bool {
    !board.legacy.net_classes.is_empty() || board.legacy.loaded_net_settings.is_some()
}

pub(super) fn legacy_settings_loaded(board: &Board) -> bool {
    legacy_netclasses_loaded(board) || board.legacy.design_settings_loaded
}

fn store_legacy_design_settings(project: &mut ProjectFile, board: &Board) {
    let legacy = &board.legacy;
    let set = |project: &mut ProjectFile, key: &str, value: Value| project.set(&format!("{DESIGN_SETTINGS}.{key}"), value);
    let owned = crate::project::project_file::defaults::board_design_settings();
    let mut kept: serde_json::Map<String, Value> = project.get(DESIGN_SETTINGS).and_then(Value::as_object).cloned().unwrap_or_default();
    kept.retain(|key, _| owned.get(key).is_none());
    kept.insert("meta".into(), json!({ "filename": "board_design_settings.json" }));
    project.set(DESIGN_SETTINGS, Value::Object(kept));
    for (key, value) in legacy_rules(board).into_iter().chain([("max_error", Some(board.design.max_error))]) {
        if let Some(value) = value {
            set(project, &format!("rules.{key}"), mm(value));
        }
    }
    for (class, (key, has_text)) in CLASS_KEYS.iter().enumerate() {
        set(project, &format!("defaults.{key}_line_width"), mm(legacy.line_thickness[class].unwrap_or_else(|| class_line_default(class))));
        if !has_text {
            continue;
        }
        let (size, thickness) = class_text_defaults(class);
        let (h, v) = legacy.text_size[class].unwrap_or((size.x, size.y));
        set(project, &format!("defaults.{key}_text_size_h"), mm(h));
        set(project, &format!("defaults.{key}_text_size_v"), mm(v));
        set(project, &format!("defaults.{key}_text_thickness"), mm(legacy.text_thickness[class].unwrap_or(thickness)));
        set(project, &format!("defaults.{key}_text_italic"), json!(legacy.text_italic[class]));
        set(project, &format!("defaults.{key}_text_upright"), json!(legacy.text_upright[class]));
    }
    if let Some(units) = legacy.dimension_units {
        set(project, "defaults.dimension_units", json!(units));
    }
    if let Some(precision) = legacy.dimension_precision {
        set(project, "defaults.dimension_precision", json!(precision));
    }
    let (width, height) = legacy.pad_size.unwrap_or((1_270_000, 1_270_000));
    set(project, "defaults.pads", json!({ "width": mm(width), "height": mm(height), "drill": mm(legacy.pad_drill.unwrap_or(800_000)) }));
    if let Some(clearance) = legacy.zone_clearance {
        set(project, "defaults.zones.min_clearance", mm(clearance));
    }
    set(project, "track_widths", Value::Array(legacy.track_widths.iter().map(|&width| mm(width)).collect()));
    let vias = legacy.via_dimensions.iter().map(|&(diameter, drill)| json!({ "diameter": mm(diameter), "drill": mm(drill) }));
    set(project, "via_dimensions", Value::Array(vias.collect()));
    let pairs = legacy.diff_pair_dimensions.iter().map(|&(width, gap, via_gap)| json!({ "gap": mm(gap), "via_gap": mm(via_gap), "width": mm(width) }));
    set(project, "diff_pair_dimensions", Value::Array(pairs.collect()));
}

pub(super) fn set_project(project: &mut ProjectFile, board: &Board) {
    if board.legacy.design_settings_loaded {
        store_legacy_design_settings(project, board);
    }
    if legacy_netclasses_loaded(board) {
        apply_loaded_net_settings(project, NetSettings::load(None, &board.legacy).loaded(), -1);
        for key in ["net_settings.net_colors", "net_settings.netclass_assignments"] {
            if project.get(key).is_some_and(Value::is_null) {
                project.set(key, json!({}));
            }
        }
    }
}

pub(super) fn new_project_files(board: &Board, stem: &str, legacy_project: Option<(&str, &Path)>) -> (String, String) {
    let mut project = match legacy_project {
        Some((text, legacy_file)) => {
            let mut migrated = ProjectFile::migrate_from_legacy(text, legacy_file);
            migrated.load_migrated_board_settings();
            migrated
        }
        None => ProjectFile::parse("{}").expect("an empty object parses"),
    };
    project.set("meta.filename", json!(format!("{stem}.kicad_pro")));
    project.set(&format!("{DESIGN_SETTINGS}.defaults.pads"), json!({ "width": 1.27, "height": 1.27, "drill": 0.8 }));
    set_project(&mut project, board);
    project.complete_for_save(stem);
    project.set("meta.version", json!(3));
    if legacy_project.is_none() {
        project.set("schematic.top_level_sheets", json!([]));
    }
    let mut local = LocalSettings::new_default("");
    local.set_legacy_view(board.legacy.visible_layers, board.legacy.visible_items.as_ref());
    local.apply_defaults();
    local.set("meta.filename", json!(format!("{stem}.kicad_prl")));
    (project.write(), local.write())
}

impl Engine {
    pub(crate) fn holds_unwritten_project(&self) -> bool {
        self.board_project_pending && self.project.is_some()
    }

    pub fn open_again(&self, path: &Path) -> Result<Engine, OpenError> {
        let mut again = Engine::open(path)?;
        if self.holds_unwritten_project() {
            again.start_board_project();
        }
        again.view_only = self.view_only();
        Ok(again)
    }

    pub fn start_board_project(&mut self) {
        if !self.board_project_pending || self.project.is_some() {
            return;
        }
        let board_file = self.design.file(DocId::Board).to_path_buf();
        let project_file = board_file.with_extension("kicad_pro");
        if project_file.exists() {
            return;
        }
        let Some(board) = self.design.board_snapshot() else { return };
        let stem = board_file.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let (text, _) = new_project_files(&board, &stem, None);
        if !board_file.with_extension("pro").exists()
            && let Ok(project) = crate::project::Project::unwritten(&project_file, &text)
        {
            super::read_project_settings(&mut self.design, &project.file);
            self.project = Some(project);
        }
    }

    pub(super) fn save_board_project_into(&mut self, later: Option<&mut super::save::LaterWrites>) -> Result<Vec<PathBuf>, SaveError> {
        let mut written = Vec::new();
        if self.local_settings_moved
            && let Some(project) = &mut self.project
            && let Some(local) = &mut project.local_settings
        {
            let path = project.path.with_extension("kicad_prl");
            local.apply_defaults();
            let text = local.write();
            match later {
                Some(later) => later.push_text(super::save::TextKind::Local, path.clone(), text),
                None => {
                    crate::atomic_file::write(&path, text.as_bytes()).map_err(|error| SaveError { path: path.clone(), error })?;
                    self.disk.note([path.as_path()]);
                }
            }
            written.push(path);
            self.local_settings_moved = false;
        }
        let board_file = self.design.file(DocId::Board).to_path_buf();
        let project_file = board_file.with_extension("kicad_pro");
        if self.board_project_pending
            && !(self.project.is_some() && self.project_modified)
            && !project_file.exists()
            && let Some(board) = self.design.board_snapshot()
        {
            let stem = board_file.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
            let legacy_file = board_file.with_extension("pro");
            let legacy_text = std::fs::read(&legacy_file).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
            let (project_text, local_text) = new_project_files(&board, &stem, legacy_text.as_deref().map(|text| (text, legacy_file.as_path())));
            let local_file = board_file.with_extension("kicad_prl");
            crate::atomic_file::write(&project_file, project_text.as_bytes()).map_err(|error| SaveError { path: project_file.clone(), error })?;
            crate::atomic_file::write(&local_file, local_text.as_bytes()).map_err(|error| SaveError { path: local_file.clone(), error })?;
            self.disk.note([project_file.as_path(), local_file.as_path()]);
            self.adopt_created_project_warn(&project_file);
            written.extend([project_file.clone(), local_file]);
        } else if self.board_project_pending && self.project.is_none() && project_file.exists() {
            self.adopt_created_project_warn(&project_file);
        }
        self.board_project_pending &= self.project.is_none() || !project_file.exists();
        Ok(written)
    }
}
