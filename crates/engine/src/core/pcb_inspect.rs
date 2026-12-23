// Port of KiCad 10.0.8 pcbnew/tools/board_inspection_tool.cpp (ShowBoardStatistics),
// pcbnew/dialogs/dialog_board_statistics.cpp (getDataFromPCB, saveReportClicked) and
// common/preview_items/ruler_item.cpp (RULER_ITEM::GetDimensionStrings) as queries.

use crate::kicad11::{blocks_route, Output, refusal};
use crate::core::FileArg;
use crate::core::{Effect, ReadScope};
use serde_json::{Value as Json, json};

use crate::geom::eda_angle::EdaAngle;
use crate::geom::vector2d::V2D;

use crate::pcb::export::board_statistics_report::{BoardStatisticsOptions, Units, board_statistics};
use crate::pcb::export::export_hyperlynx::write_hyperlynx;
use crate::jobs::{ExportPcb3d, MillimetresInFile, VrmlUnits};
use crate::pcb::export::vrml::board_vrml_text;
use crate::pcb::export::{Reporter, Severity};
use crate::pcb::export::export_idf::{board_reference_point, export_idf3, IdfModels, IdfOptions};
use crate::pcb::model3d::resolver::FilenameResolver;
use crate::project::env_vars::Environment;
use crate::pcb::export::idf_common::IdfUnit;
use crate::pcb::export::DateTime;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::text_vars::set_project;
use crate::pcb::units::mm_to_iu;
use crate::specctra::export::export_board_to_specctra_file;

use super::args::{ArgDef, ArgKind, Args};
use super::design::DocId;
use super::queries::QueryDef;
use super::{CommandError, Engine};

pub(super) const STATISTICS: QueryDef = QueryDef {
    name: "board.statistics",
    effects: &[],
    scope: ReadScope::Board,
    title: "Board statistics",
    description: "Returns the board statistics as `kicad-cli pcb export stats --format json` writes them: \
                  board size and areas, minimum track width, clearance and drill, footprint counts by type and side, \
                  pad and via counts by type, and the drill holes. Values carry their units as text.",
    args: &[
        ArgDef::new("units", ArgKind::Text, "The units of the values.").default("\"mm\"").values(&["mm", "mil", "in"]),
        ArgDef::new("exclude_footprints_without_pads", ArgKind::Bool, "Leave out footprints that have no pad.").default("false"),
        ArgDef::new("subtract_holes_from_board", ArgKind::Bool, "Subtract the holes from the board area.").default("false"),
        ArgDef::new("subtract_holes_from_copper", ArgKind::Bool, "Subtract the holes from the copper areas.").default("false"),
        ArgDef::new("format", ArgKind::Text, "json returns the values as an object; text returns {\"text\":...}, the same statistics as a plain text report.").default("\"json\"").values(&["json", "text"]),
    ],
    run: statistics,
};

fn statistics(engine: &Engine, args: &Args) -> Result<Json, CommandError> {
    let design = engine.design();
    if design.connectivity().is_none() {
        return Err(CommandError::Refused("the design has no board".to_string()));
    }
    let options = BoardStatisticsOptions {
        exclude_footprints_without_pads: args.bool("exclude_footprints_without_pads"),
        subtract_holes_from_board_area: args.bool("subtract_holes_from_board"),
        subtract_holes_from_copper_areas: args.bool("subtract_holes_from_copper"),
    };
    let units = match args.text("units") {
        "mm" => Units::Mm,
        "mil" => Units::Mil,
        _ => Units::Inch,
    };
    let board_name = design.file(DocId::Board).file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    let project_name = engine.project.as_ref().map_or_else(|| board_name.clone(), |project| project.name.clone());
    let default_clearance = engine
        .project
        .as_ref()
        .and_then(|project| project.file.net_settings().classes.into_iter().find(|class| class.name == "Default"))
        .and_then(|class| class.clearance)
        .unwrap_or(0.2);
    let json = args.text("format") == "json";
    if let Some(message) = refusal(&design.pcb().unread(), Output::Statistics) {
        return Err(CommandError::Refused(message));
    }
    let report = board_statistics(design.pcb(), &options, mm_to_iu(default_clearance), units, json, &project_name, &board_name);
    if json {
        return Ok(serde_json::from_str(&report).expect("the statistics writer writes JSON"));
    }
    Ok(json!({ "text": report }))
}

pub(super) const HYPERLYNX: QueryDef = QueryDef {
    name: "board.export_hyperlynx",
    effects: &[],
    scope: ReadScope::Board,
    title: "Export Hyperlynx",
    description: "The HyperLynx layout (.hyp) that KiCad's File > Export > Hyperlynx writes for the board: outline, stackup, \
                  devices, pad stacks and the copper of each net, in inches. `errors` holds what KiCad logs, such as a \
                  malformed board outline; KiCad still writes the file then.",
    args: &[],
    run: hyperlynx,
};

fn hyperlynx(engine: &Engine, _args: &Args) -> Result<Json, CommandError> {
    let design = engine.design();
    if design.board.is_none() {
        return Err(CommandError::Refused("the design has no board".to_string()));
    }
    if let Some(message) = refusal(&design.pcb().unread(), Output::BoardOutline) {
        return Err(CommandError::Refused(message));
    }
    let file_name = design.file(DocId::Board).to_string_lossy().into_owned();
    let (text, errors) = write_hyperlynx(design.pcb(), &file_name);
    Ok(json!({ "text": text, "errors": errors }))
}

pub(super) const IDF: QueryDef = QueryDef {
    name: "board.export_idf",
    effects: &[],
    scope: ReadScope::Board,
    title: "Export IDFv3",
    description: "The IDFv3 board (.emn) and library (.emp) files that KiCad's File > Export > IDFv3 writes for the board: \
                  the board outline and its cutouts (oval holes become cutouts), the drilled holes, and the footprints with \
                  an .idf 3D model as placed component outlines. Coordinates are in mm (or thou) from the reference \
                  point, y up.",
    args: &[
        ArgDef::new("units", ArgKind::Text, "The output units.").default("\"mm\"").values(&["mm", "thou"]),
        ArgDef::new("reference_point", ArgKind::Point, "The board reference point, [x, y] in nanometres. Without it, the centre of the board edges."),
        ArgDef::new("include_unspecified", ArgKind::Bool, "Export footprints that are neither through-hole nor SMD.").default("true"),
        ArgDef::new("include_dnp", ArgKind::Bool, "Export footprints marked Do not populate.").default("true"),
    ],
    run: idf,
};

fn idf(engine: &Engine, args: &Args) -> Result<Json, CommandError> {
    let design = engine.design();
    if design.board.is_none() {
        return Err(CommandError::Refused("the design has no board".to_string()));
    }
    let board = design.pcb();
    let (x_ref, y_ref) = match args.opt_point("reference_point") {
        Some([x, y]) => (x as f64 / 1e6, y as f64 / 1e6),
        None => board_reference_point(board),
    };
    let unit = if args.text("units") == "thou" { IdfUnit::Thou } else { IdfUnit::Mm };
    let options = IdfOptions { unit, x_ref, y_ref, include_unspecified: args.bool("include_unspecified"), include_dnp: args.bool("include_dnp") };
    let board_path = design.file(DocId::Board);
    let environment = engine.project.as_ref().map_or_else(Environment::from_process, |project| project.environment.clone());
    let resolver = FilenameResolver::new(environment, board_path.parent());
    let footprint_libraries: Vec<(String, std::path::PathBuf)> = engine
        .project
        .as_ref()
        .map(|project| project.footprint_libraries().into_iter().map(|library| (library.nickname, library.path)).collect())
        .unwrap_or_default();
    if let Some(message) = refusal(&board.unread(), Output::BoardOutline) {
        return Err(CommandError::Refused(message));
    }
    let models = IdfModels { resolver: &resolver, footprint_libraries: &footprint_libraries };
    let files = export_idf3(board, board_path, &options, &models, &DateTime::now()).map_err(|error| CommandError::Refused(format!("IDF Export Failed:\n{error}")))?;
    Ok(json!({ "emn": files.board, "emp": files.library }))
}

pub(super) const VRML: QueryDef = QueryDef {
    name: "board.export_vrml",
    effects: &[Effect::CopiesModelFiles],
    scope: ReadScope::Board,
    title: "Export VRML",
    description: "The VRML file that `kicad-cli pcb export vrml` writes for the board as it is now, with the edits that are not \
                  saved: the board body, the copper, the silkscreen and the footprint 3D models. `text` is the file; `messages` \
                  holds what KiCad reports. With `models_dir`, the model files are copied into that directory (a relative path \
                  is relative to the directory of `path`) and the file links them, as `--models-dir` does.",
    args: &[
        ArgDef::new("units", ArgKind::Text, "The units of the file.").default("\"mm\"").values(&["mm", "m", "tenths", "in"]),
        ArgDef::new("origin", ArgKind::Point, "The user origin, [x, y] in nanometres. Omit to use the centre of the board edges."),
        ArgDef::new("include_unspecified", ArgKind::Bool, "Export footprints that are neither through-hole nor SMD.").default("true"),
        ArgDef::new("include_dnp", ArgKind::Bool, "Export footprints marked Do not populate.").default("true"),
        ArgDef::new("variant", ArgKind::Text, "The design variant; empty for the default variant.").default("\"\""),
        ArgDef::new("copy_models", ArgKind::Bool, "true copies the 3D model files into models_dir and links them; false puts the models inside the file and ignores models_dir and relative_paths.").default("true"),
        ArgDef::new("models_dir", ArgKind::Text, "The directory for the model files; empty puts the models into the file.").file(FileArg::Target).default("\"\""),
        ArgDef::new("relative_paths", ArgKind::Bool, "With copied models: link them with paths relative to the file.").default("false"),
        ArgDef::new("path", ArgKind::Text, "The path that the file will have, used for relative links; nothing is written. Omit for the board file with extension .wrl.").file(FileArg::TextPath),
    ],
    run: vrml,
};

fn vrml(engine: &Engine, args: &Args) -> Result<Json, CommandError> {
    let design = engine.design();
    if design.board.is_none() {
        return Err(CommandError::Refused("the design has no board".to_string()));
    }
    let board_path = design.file(DocId::Board);
    let out_path = args.opt_text("path").map_or_else(|| board_path.with_extension("wrl"), std::path::PathBuf::from);
    let mut job = ExportPcb3d::default();
    job.vrml_units = match args.text("units") {
        "m" => VrmlUnits::Meters,
        "tenths" => VrmlUnits::Tenths,
        "in" => VrmlUnits::Inch,
        _ => VrmlUnits::Mm,
    };
    if let Some([x, y]) = args.opt_point("origin") {
        job.has_user_origin = true;
        job.origin_x = MillimetresInFile(x as f64);
        job.origin_y = MillimetresInFile(y as f64);
    }
    job.include_unspecified = args.bool("include_unspecified");
    job.include_dnp = args.bool("include_dnp");
    job.variant = args.text("variant").to_string();
    let copy = args.bool("copy_models");
    job.vrml_model_dir = if copy { args.text("models_dir").to_string() } else { String::new() };
    job.vrml_relative_paths = copy && args.bool("relative_paths");
    if let Some(message) = refusal(&design.pcb().unread(), Output::Model3d) {
        return Err(CommandError::Refused(message));
    }
    let mut reporter = Reporter::default();
    let text = board_vrml_text(design.pcb(), board_path, engine.project.as_ref(), &job, &out_path, false, &mut reporter)
        .map_err(|error| CommandError::Refused(error.message))?
        .ok_or_else(|| CommandError::Refused("the model directory could not be made".to_string()))?;
    let messages: Vec<String> = reporter.messages.iter().filter(|(severity, _)| *severity != Severity::Info).map(|(_, message)| message.clone()).collect();
    Ok(json!({ "text": text, "messages": messages }))
}

pub(super) const SPECCTRA_DSN: QueryDef = QueryDef {
    name: "board.export_specctra_dsn",
    effects: &[],
    scope: ReadScope::Board,
    title: "Export Specctra DSN",
    description: "The Specctra DSN file that KiCad's File > Export > Specctra DSN writes for the board, for an external \
                  autorouter such as Freerouting: copper layers, outline, rules, planes, keepouts, the footprints as images \
                  and places, padstacks, nets, net classes, and the existing wires and vias, in micrometres with y up. The \
                  file names its own path as the pcb name. `errors` holds what KiCad logs, such as a malformed board \
                  outline; KiCad still writes the file then.",
    args: &[ArgDef::new("path", ArgKind::Text, "The output path that the file names as the pcb name. Without it, the board file with the extension .dsn.").file(FileArg::TextPath)],
    run: specctra_dsn,
};

fn specctra_dsn(engine: &Engine, args: &Args) -> Result<Json, CommandError> {
    let design = engine.design();
    if design.board.is_none() {
        return Err(CommandError::Refused("the design has no board".to_string()));
    }
    let path = args.opt_text("path").map_or_else(|| design.file(DocId::Board).with_extension("dsn").to_string_lossy().into_owned(), str::to_string);
    let project = engine.project.as_ref().map(|project| &project.file);
    if let Some(message) = blocks_route(&design.pcb().unread()) {
        return Err(CommandError::Refused(message));
    }
    let mut board = design.pcb().clone();
    set_project(&mut board, &design.file(DocId::Board));
    board.design.max_error = BoardDesignSettings::load(project, &board).max_error;
    let export = export_board_to_specctra_file(&board, project, &path);
    let errors: Vec<&str> = if export.outline_ok { Vec::new() } else { vec!["Board outline is malformed. Run DRC for a full analysis."] };
    Ok(json!({ "text": export.text, "errors": errors }))
}

pub(super) const MEASURE: QueryDef = QueryDef {
    name: "board.measure",
    effects: &[],
    scope: ReadScope::Board,
    title: "Measure",
    description: "The values that KiCad's measure tool shows between two points: x and y, the distances along the axes                   in nanometres; r, the length; angle, in degrees counterclockwise on screen from the x axis. The tool                   snaps its points first; board.snap gives the snapped points.",
    args: &[
        ArgDef::new("from", ArgKind::Point, "The first point, [x, y] in nanometres.").required(),
        ArgDef::new("to", ArgKind::Point, "The second point, [x, y] in nanometres.").required(),
    ],
    run: measure,
};

fn measure(_engine: &Engine, args: &Args) -> Result<Json, CommandError> {
    let ([from_x, from_y], [to_x, to_y]) = (args.point("from"), args.point("to"));
    let ruler = V2D::new((to_x - from_x) as f64, (to_y - from_y) as f64);
    let angle = 0.0 - EdaAngle::from_vector_d(ruler).as_degrees();
    Ok(json!({ "x": ruler.x, "y": ruler.y, "r": ruler.euclidean_norm(), "angle": angle }))
}
