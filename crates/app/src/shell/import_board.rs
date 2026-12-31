// Port of KiCad 10.0.8 pcbnew/files.cpp (BOARD_EDITOR_CONTROL::OpenNonKicadBoard, AskLoadBoardFileName): File > Import > Non-KiCad Board File as the form of the board import into the open project.

use std::path::{Path, PathBuf};

use kelvin_engine::core::{ArgDef, Engine, project_op};
use kelvin_engine::import::check::check_import;
use serde_json::{Value, json};

use super::palette::form::{ExportSpec, JobSpec, Runner};
use super::State;
use super::palette::ImportLayers;

const ARGS: [ArgDef; 0] = [];

const JOB: JobSpec = JobSpec {
    output: "Board to import",
    notice,
    opens: true,
    report: "Report",
    verb: "Import",
    placeholder: "Path of the board file",
    ..JobSpec::to_file("Import Non-KiCad Board File", "project.import_board", &ARGS, |_| Some(String::new()), Runner::Now(run))
};

const SPEC: ExportSpec = ExportSpec {
    job: Some(&JOB),
    about: "Replaces the board of the open project with a board that Allegro, Altium Designer, Altium Circuit Maker, Altium Circuit Studio, CADSTAR, EasyEDA Std, EasyEDA Pro, Eagle, Fabmaster, gEDA PCB, P-CAD, PADS or SolidWorks wrote, or with the board in an ODB++ package (.zip or .tgz, or the matrix file of an unpacked one). The format comes from the file.",
    ..ExportSpec::EMPTY
};

fn notice(engine: &Engine) -> Option<String> {
    let (_, board) = engine.design().board.as_ref()?;
    let used = !board.footprints.is_empty() || !board.tracks.is_empty() || !board.zones.is_empty() || !board.drawings.is_empty();
    used.then(|| "This operation replaces the contents of the current board, which will be permanently lost.".to_owned())
}

fn run(engine: &Engine, values: &Value, source: &Path) -> Result<(Vec<String>, Vec<String>), String> {
    let project = &engine.project.as_ref().ok_or("Open a project first.")?.path;
    let source = std::path::absolute(source).map_err(|error| error.to_string())?;
    let mut args = json!({ "project": project, "input": source });
    for key in ["layer_mapping", "keep_kicad_layer_names"] {
        if let Some(value) = values.get(key) {
            args[key] = value.clone();
        }
    }
    let result = project_op("project.import_board", &args).map_err(|error| error.to_string())?;
    let mut log: Vec<String> = result["log"].as_array().into_iter().flatten().filter_map(|line| line.as_str().map(str::to_owned)).collect();
    log.extend(super::old_files::summary_lines(&check_import(&source, &project.with_extension("kicad_pcb"), None), &source));
    Ok((vec![project.to_string_lossy().into_owned()], log))
}

pub(super) fn wants_layer_dialog(s: &mut State) -> bool {
    let Some(export) = s.palette.form.as_ref().and_then(|form| form.export.as_ref()) else { return false };
    if export.spec.job.map(|job| job.name) != Some(JOB.name) || s.ui.advanced.import_skip_layer_mapping {
        return false;
    }
    let file = PathBuf::from(export.path.text.trim());
    if file.as_os_str().is_empty() || s.palette.import_layers.as_ref().is_some_and(|pending| pending.file == file && pending.chosen.is_some()) {
        return false;
    }
    let Some(engine) = s.engine.as_ref() else { return false };
    let Ok(input) = std::path::absolute(&file) else { return false };
    let Ok(listed) = engine.query("board.import_layers", &json!({ "input": input })) else { return false };
    let layers = listed["layers"].as_array().cloned().unwrap_or_default();
    if layers.is_empty() {
        return false;
    }
    let Some(form) = s.palette.form.take() else { return false };
    s.palette.import_step = Some(super::import::ImportStep::Layers(Box::new(form)));
    s.palette.import_layers = Some(ImportLayers { file, layers, chosen: None });
    crate::dialogs::open(s, &crate::dialogs::pcb::IMPORTED_LAYERS);
    true
}

pub(super) fn add_layer_mapping(pending: &mut Option<ImportLayers>, file: &Path, args: &mut Value, saved_keep: bool) {
    args["keep_kicad_layer_names"] = Value::Bool(saved_keep);
    if !pending.as_ref().is_some_and(|pending| pending.file == file) {
        return;
    }
    let Some((mapping, keep)) = pending.take().and_then(|pending| pending.chosen) else { return };
    args["layer_mapping"] = mapping;
    args["keep_kicad_layer_names"] = Value::Bool(keep);
}

pub(super) fn layers_settled(s: &mut State, args: &Value) {
    let Some(super::import::ImportStep::Layers(form)) = s.palette.import_step.take() else { return };
    let Some(pending) = s.palette.import_layers.as_mut() else { return };
    let keep = args["keep_kicad_layer_names"].as_bool().unwrap_or(false);
    pending.chosen = Some((args["layers"].clone(), keep));
    s.ui.pcbnew.import_keep_kicad_layer_names = keep;
    crate::dialogs::save_app_settings(kelvin_engine::settings::pcbnew_settings::new_pcbnew_settings, &s.ui.pcbnew);
    s.palette.form = Some(*form);
    super::palette::form::check(s);
    super::palette::form_export::run(s);
}

impl State {
    pub(super) fn open_non_kicad_board(&mut self) {
        self.open_export_form(&SPEC, "Import", "Open a project first.");
    }
}

pub mod scenes {
    use rune::TextEdit;

    use super::super::palette::form;
    use super::super::{State, View};

    pub fn open(s: &mut State) {
        s.set_view(View::Board);
        s.open_non_kicad_board();
    }

    fn staged(s: &mut State, scene: &str, relative: &str) -> Option<std::path::PathBuf> {
        let Some(reference) = std::env::var_os("KELVIN_REF").map(std::path::PathBuf::from) else {
            eprintln!("kelvin: scene set-up {scene}: KELVIN_REF is not set");
            return None;
        };
        let source = reference.join(relative);
        if !source.is_file() {
            eprintln!("kelvin: scene set-up {scene}: {} is missing", source.display());
            return None;
        }
        let Some(project_dir) = s
            .engine
            .as_ref()
            .and_then(|engine| engine.project.as_ref())
            .and_then(|project| project.path.parent().map(std::path::Path::to_path_buf))
        else {
            eprintln!("kelvin: scene set-up {scene}: no project is open");
            return None;
        };
        let target = project_dir.join(source.file_name().expect("the staged file has a name"));
        if let Err(error) = std::fs::copy(&source, &target) {
            eprintln!("kelvin: scene set-up {scene}: cannot stage {}: {error}", source.display());
            return None;
        }
        Some(target)
    }

    fn fill(s: &mut State, scene: &str, relative: &str) -> bool {
        let Some(staged) = staged(s, scene, relative) else { return false };
        let Some(export) = s.palette.form.as_mut().and_then(|f| f.export.as_mut()) else {
            eprintln!("kelvin: scene set-up {scene}: the import form is not open");
            return false;
        };
        export.path = TextEdit::new(staged.to_string_lossy().into_owned());
        true
    }

    pub fn layers(s: &mut State) {
        open(s);
        if !fill(s, "import-non-kicad-board-layers", "kicad/qa/data/pcbnew/plugins/altium/eDP_adapter_dvt1_source/eDP_adapter_dvt1.PcbDoc") {
            return;
        }
        form::check(s);
        form::apply(s);
    }

    pub fn eagle(s: &mut State) {
        open(s);
        if !fill(s, "import-non-kicad-board-ready", "kicad/qa/data/pcbnew/plugins/eagle/test_eagle_23016/test_eagle.brd") {
            return;
        }
        form::check(s);
    }
}
