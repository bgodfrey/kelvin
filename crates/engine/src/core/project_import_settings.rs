// Port of KiCad 10.0.8 pcbnew/board.cpp (BOARD::SetProject) for the settings that a loaded board hands to its project:
// m_LegacyNetclassesLoaded moves the net classes and the pattern assignments to the net settings of the project, and
// m_LegacyDesignSettingsLoaded keeps the design rules of the board in the board settings of the project; and of
// pcbnew/files.cpp (PCB_EDIT_FRAME::inferLegacyEdgeClearance), which gives a board without a copper edge clearance the half of its widest Edge.Cuts line.

use std::fs;
use std::path::Path;

use serde_json::json;

use crate::pcb::board::Board;
use crate::pcb::item::Drawing;
use crate::pcb::legacy_settings::LoadedNetSettings;
use crate::pcb::layer::EDGE_CUTS;
use crate::project::local_settings::LocalSettings;
use crate::project::project_file::{NetClassPattern, ProjectFile};

use super::project_import::write;
use super::setup::net_classes::project_net_class;
use super::{CommandError, refused};

const NM_PER_MM: f64 = 1e6;

fn infer_legacy_edge_clearance(board: &Board) -> i32 {
    let edge_shapes = board.drawings.iter().chain(board.footprints.iter().flat_map(|footprint| footprint.drawings.iter()));
    let widest = edge_shapes
        .filter_map(|drawing| match drawing {
            Drawing::Shape(shape) if shape.layer == EDGE_CUTS => Some(shape.base.width()),
            _ => None,
        })
        .max()
        .unwrap_or(-1);
    (widest / 2).max(0)
}

fn store_legacy_view(project_file: &Path, board: &mut Board) -> Result<(), CommandError> {
    let (layers, items) = (board.legacy.visible_layers.take(), board.legacy.visible_items.take());
    if layers.is_none() && items.is_none() {
        return Ok(());
    }
    let local_path = project_file.with_extension("kicad_prl");
    let mut local = match fs::read_to_string(&local_path) {
        Ok(text) => LocalSettings::parse(&text).map_err(refused)?,
        Err(_) => LocalSettings::new_default(&local_path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()),
    };
    local.set_legacy_view(layers, items.as_ref());
    write(&local_path, &local.write())
}

pub fn apply_loaded_net_settings(project: &mut ProjectFile, loaded: LoadedNetSettings, default_priority: i32) {
    let mut settings = project.net_settings();
    let mut default = loaded.default_net_class;
    default.priority = default_priority;
    settings.classes = std::iter::once(default).chain(loaded.net_classes.into_values()).map(|class| project_net_class(&class)).collect();
    settings.netclass_patterns = loaded.pattern_assignments.into_iter().map(|(pattern, netclass)| NetClassPattern { pattern, netclass }).collect();
    project.set_net_settings(&settings);
}

pub(super) fn legacy_rules(board: &Board) -> [(&'static str, Option<i32>); 10] {
    let legacy = &board.legacy;
    [
        ("min_clearance", legacy.min_clearance),
        ("min_track_width", legacy.track_min_width),
        ("min_via_annular_width", legacy.vias_min_annular_width),
        ("min_via_diameter", legacy.vias_min_size),
        ("min_through_hole_diameter", legacy.min_through_drill),
        ("min_hole_to_hole", legacy.hole_to_hole_min),
        ("min_microvia_diameter", legacy.micro_vias_min_size),
        ("min_microvia_drill", legacy.micro_vias_min_drill),
        ("min_copper_edge_clearance", legacy.copper_edge_clearance.or_else(|| Some(infer_legacy_edge_clearance(board)))),
        ("min_hole_clearance", legacy.hole_clearance),
    ]
}

pub(super) fn store_loaded_settings(project_file: &Path, board: &mut Board) -> Result<(), CommandError> {
    store_legacy_view(project_file, board)?;
    let loaded = board.legacy.loaded_net_settings.take();
    if loaded.is_none() && !board.legacy.design_settings_loaded {
        return Ok(());
    }
    let mut project = ProjectFile::parse(&fs::read_to_string(project_file).map_err(refused)?).map_err(refused)?;
    if let Some(loaded) = loaded {
        apply_loaded_net_settings(&mut project, loaded, i32::MAX);
    }
    if board.legacy.design_settings_loaded {
        for (key, value) in legacy_rules(board) {
            if let Some(value) = value {
                project.set(&format!("board.design_settings.rules.{key}"), json!(f64::from(value) / NM_PER_MM));
            }
        }
    }
    write(project_file, &project.write())
}
