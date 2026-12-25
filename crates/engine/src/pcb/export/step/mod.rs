// Port of KiCad 10.0.8 pcbnew/pcbnew_jobs_handler.cpp (JobExportStep for the OpenCASCADE formats) and pcbnew/exporters/step/exporter_step.cpp (Export).

pub mod arc_approx;
pub mod brep;
pub mod collect;
pub mod colors;
pub mod component;
pub mod cuts;
pub mod exact;
pub mod mesh;
pub mod mesh_formats;
pub mod prism;
pub mod pdf3d;
pub mod model;
pub mod step_writer;
pub mod u3d;
pub mod u3d_stream;
pub mod wire_check;
pub mod zplace;
#[cfg(test)]
mod tests;

use crate::kicad11::{Output, refused};
use crate::jobs::{Export3dFormat, ExportPcb3d};
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::model3d::cache::ModelCache;
use crate::project::Project;

use super::jobs::{ensure_path_exists, full_output_path, get_board_in, native, ERR_INVALID_INPUT_FILE, ERR_INVALID_OUTPUT_CONFLICT, ERR_UNKNOWN, OK};
use super::vrml::loaded_board_owned;
use crate::threads::DropLater;
use super::{Reporter, Severity};

fn default_extension(format: Export3dFormat) -> &'static str {
    match format {
        Export3dFormat::Step => "step",
        Export3dFormat::Stpz => "stpz",
        Export3dFormat::Brep => "brep",
        Export3dFormat::Xao => "xao",
        Export3dFormat::Glb => "glb",
        Export3dFormat::Ply => "ply",
        Export3dFormat::Stl => "stl",
        Export3dFormat::U3d => "u3d",
        _ => "pdf",
    }
}

pub fn job_export_occt(job: &ExportPcb3d, reporter: &mut Reporter) -> i32 {
    let started = std::time::Instant::now();
    let Some((board, board_file)) = get_board_in(job.base.board_cache.as_ref(), &job.filename, reporter) else { return ERR_INVALID_INPUT_FILE };
    if refused(&board.unread(), Output::Model3d, reporter) {
        return ERR_INVALID_OUTPUT_CONFLICT;
    }
    let mut base = job.base.clone();
    if base.output_path.is_empty() {
        base.working_output_path = format!("{}.{}", board_file.name(), default_extension(job.format));
    }
    let out_path = full_output_path(&base);
    if !ensure_path_exists(&out_path, true) {
        reporter.report("Failed to create output directory\n", Severity::Error);
        return ERR_INVALID_OUTPUT_CONFLICT;
    }
    let project = Project::open(&board_file.path.with_extension("kicad_pro")).ok();
    let (board, connectivity): (_, ConnectivityData) = loaded_board_owned(board, project.as_ref().map(|project| &project.file));
    let (board, connectivity) = (DropLater::new(board), DropLater::new(connectivity));
    let mesh_format = matches!(job.format, Export3dFormat::Glb | Export3dFormat::Ply | Export3dFormat::Stl | Export3dFormat::U3d | Export3dFormat::Pdf);
    let board_directory = board_file.path.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
    let mut cache = ModelCache::new(project.as_ref(), &board_directory).substituting_missing_wrl().with_text_vars(project.as_ref(), &job.base.var_overrides);
    let built = match collect::build_board_3d_shapes(&board, &connectivity, job, &board_file.name(), &mut cache, mesh_format) {
        Ok(built) => built,
        Err(error) => {
            reporter.report(format!("{}\n", error.message), Severity::Error);
            return ERR_UNKNOWN;
        }
    };
    for (severity, message) in &built.messages {
        reporter.report(message.clone(), *severity);
    }
    let origin = collect::origin_for(&board, job);
    let file_name = out_path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = out_path.file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let bytes = match write_format(job.format, &built.bodies, &built.pad_points, origin, &mesh_formats::OutputName { file_name: &file_name, stem: &stem }) {
        Ok(bytes) => bytes,
        Err(message) => {
            reporter.report(format!("{message}\n"), Severity::Error);
            return ERR_UNKNOWN;
        }
    };
    if crate::atomic_file::write(&out_path, &bytes).is_err() {
        reporter.report(format!("Could not write {}\n", out_path.to_string_lossy()), Severity::Error);
        return ERR_UNKNOWN;
    }
    reporter.report(format!("{} file '{}' created.\n", format_name(job.format), native(&out_path)), Severity::Action);
    reporter.report(format!("\nExport time {:.3} s\n", started.elapsed().as_secs_f64()), Severity::Info);
    if built.messages.iter().any(|(severity, _)| *severity == Severity::Error) { ERR_UNKNOWN } else { OK }
}

fn format_name(format: Export3dFormat) -> &'static str {
    match format {
        Export3dFormat::Step => "STEP",
        Export3dFormat::Stpz => "STPZ",
        Export3dFormat::Brep => "BREP",
        Export3dFormat::Xao => "XAO",
        Export3dFormat::Glb => "Binary GLTF",
        Export3dFormat::Ply => "PLY",
        Export3dFormat::Stl => "STL",
        Export3dFormat::U3d => "Universal 3D",
        _ => "PDF",
    }
}

pub(crate) const GENERATOR: &str = "KiCad 10.0.8-kelvin";

fn write_format(format: Export3dFormat, bodies: &[model::Body], pad_points: &[model::PadPoint], origin: crate::geom::V2, name: &mesh_formats::OutputName<'_>) -> Result<Vec<u8>, String> {
    match format {
        Export3dFormat::Stl => Ok(mesh_formats::write_stl(bodies, origin)),
        Export3dFormat::Ply => Ok(mesh_formats::write_ply(bodies, origin, name, GENERATOR)),
        Export3dFormat::Glb => Ok(mesh_formats::write_glb(bodies, origin, name, GENERATOR)),
        Export3dFormat::Step => Ok(step_writer::write_step(bodies, origin, &step_writer::StepNames { file_name: name.file_name, product_name: name.stem }, GENERATOR)),
        Export3dFormat::Brep => Ok(brep::write_brep(bodies, origin)),
        Export3dFormat::Xao => Ok(brep::write_xao(bodies, pad_points, origin, name.stem)),
        Export3dFormat::U3d => Ok(u3d::write_u3d(bodies, origin).bytes),
        Export3dFormat::Pdf => Ok(pdf3d::write_pdf(bodies, origin, name.file_name)),
        Export3dFormat::Stpz => Ok(step_writer::gzip(&step_writer::write_step(bodies, origin, &step_writer::StepNames { file_name: name.file_name, product_name: name.stem }, GENERATOR))),
        _ => Err(format!("{} is not ported to Kelvin's 3D export", default_extension(format))),
    }
}
