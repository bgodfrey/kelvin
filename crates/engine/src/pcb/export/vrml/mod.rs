// Port of KiCad 10.0.8 pcbnew/pcbnew_jobs_handler.cpp (JobExportStep for the VRML format).

pub mod exporter_vrml;
pub mod layer_contours;
pub mod libtess;
pub mod vrml_layer;

use crate::kicad11::{Output, refused};
use std::fs;
use std::path::Path;

use crate::jobs::{ExportPcb3d, VrmlUnits};
use crate::pcb::board::Board;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::model3d::board_centre_mm;
use crate::pcb::model3d::resolver::FilenameResolver;
use crate::project::env_vars::Environment;
use crate::project::Project;
use crate::project::project_file::ProjectFile;

use super::jobs::{ensure_path_exists, full_output_path, get_board_in, ERR_INVALID_INPUT_FILE, ERR_INVALID_OUTPUT_CONFLICT, ERR_UNKNOWN, OK};
use super::{ExportError, Reporter, Severity};
use exporter_vrml::{BoardScene, ExporterPcbVrml, ModelOptions, VrmlOptions};

pub fn loaded_board(board: &Board, project: Option<&ProjectFile>) -> (Board, ConnectivityData) {
    loaded_board_owned(board.clone(), project)
}

pub fn loaded_board_owned(mut board: Board, project: Option<&ProjectFile>) -> (Board, ConnectivityData) {
    board.design.max_error = BoardDesignSettings::load(project, &board).max_error;
    if let Some(project) = project {
        board.project.get_or_insert_default().vars.text_vars = project.text_variables().into_iter().collect();
    }
    let connectivity = ConnectivityData::build(&mut board);
    (board, connectivity)
}

pub fn export_board_scene(
    board: &Board,
    project: Option<&ProjectFile>,
    mm_to_wrml_unit: f64,
    origin_mm: Option<(f64, f64)>,
    reporter: &mut Reporter,
) -> Result<BoardScene, ExportError> {
    let (board, connectivity) = loaded_board(board, project);
    let (x_ref, y_ref) = origin_mm.unwrap_or_else(|| board_centre_mm(&board));
    ExporterPcbVrml::new(&board, &connectivity).export(&VrmlOptions { mm_to_wrml_unit, x_ref, y_ref }, reporter)
}

pub fn board_vrml_text(
    board: &Board,
    board_path: &Path,
    project: Option<&Project>,
    job: &ExportPcb3d,
    out_path: &Path,
    substitute_missing_wrl: bool,
    reporter: &mut Reporter,
) -> Result<Option<String>, ExportError> {
    let scale = job.vrml_scale.unwrap_or(match job.vrml_units {
        VrmlUnits::Mm => 1.0,
        VrmlUnits::Meters => 0.001,
        VrmlUnits::Tenths => 10.0 / 25.4,
        VrmlUnits::Inch => 1.0 / 25.4,
    });
    let (board, connectivity) = loaded_board(board, project.map(|project| &project.file));
    let (x_ref, y_ref) = if job.has_user_origin { (job.origin_x.0 / 1e6, job.origin_y.0 / 1e6) } else { board_centre_mm(&board) };
    let options = VrmlOptions { mm_to_wrml_unit: scale, x_ref, y_ref };
    let board_dir = board_path.parent().unwrap_or(Path::new("")).to_path_buf();
    let environment = project.map_or_else(Environment::from_process, |project| project.environment.clone());
    let out_dir = out_path.parent().unwrap_or(Path::new("")).to_path_buf();
    let mut resolver = FilenameResolver::new(environment, Some(&board_dir)).with_text_vars(project.map(|project| &project.file), &job.base.var_overrides);
    resolver.substitute_missing_wrl = substitute_missing_wrl;
    let models = ModelOptions {
        resolver,
        footprint_libraries: project
            .map(|project| project.footprint_libraries().into_iter().map(|library| (library.nickname, library.path)).collect())
            .unwrap_or_default(),
        include_unspecified: job.include_unspecified,
        include_dnp: job.include_dnp,
        variant: job.variant.clone(),
        subdir: std::path::absolute(out_dir.join(&job.vrml_model_dir)).unwrap_or_else(|_| out_dir.join(&job.vrml_model_dir)),
        relative_paths: job.vrml_relative_paths,
    };
    let exporter = ExporterPcbVrml::new(&board, &connectivity).with_models(&models);
    if job.vrml_model_dir.is_empty() {
        exporter.export(&options, reporter).map(|scene| Some(scene.scene.write_vrml()))
    } else if !models.subdir.is_dir() && fs::create_dir(&models.subdir).is_err() {
        Ok(None)
    } else {
        exporter.export_inline(&options, &out_path.to_string_lossy(), reporter).map(Some)
    }
}

pub fn job_export_vrml(job: &ExportPcb3d, reporter: &mut Reporter) -> i32 {
    let Some((board, board_file)) = get_board_in(job.base.board_cache.as_ref(), &job.filename, reporter) else { return ERR_INVALID_INPUT_FILE };
    if refused(&board.unread(), Output::Model3d, reporter) {
        return ERR_INVALID_OUTPUT_CONFLICT;
    }
    let mut base = job.base.clone();
    if base.output_path.is_empty() {
        base.working_output_path = format!("{}.wrl", board_file.name());
    }
    let out_path = full_output_path(&base);
    if !ensure_path_exists(&out_path, true) {
        reporter.report("Failed to create output directory\n", Severity::Error);
        return ERR_INVALID_OUTPUT_CONFLICT;
    }
    let project = Project::open(&board_file.path.with_extension("kicad_pro")).ok();
    let written = board_vrml_text(&board, &board_file.path, project.as_ref(), job, &out_path, true, reporter)
        .map(|text| text.is_some_and(|text| crate::atomic_file::write(&out_path, text.as_bytes()).is_ok()));
    match written {
        Ok(true) => {
            reporter.report(format!("Successfully exported VRML to {}", out_path.to_string_lossy()), Severity::Info);
            OK
        }
        Ok(false) => {
            reporter.report("Error exporting VRML", Severity::Error);
            ERR_UNKNOWN
        }
        Err(error) => {
            reporter.report(error.message, Severity::Error);
            reporter.report("Error exporting VRML", Severity::Error);
            ERR_UNKNOWN
        }
    }
}
