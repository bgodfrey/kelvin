// Port of KiCad 10.0.8 eeschema/files-io.cpp (SCH_EDIT_FRAME::OnImportProject, importFile): File > Import > Non-KiCad Schematic as the form of the schematic import into the open project.

use std::path::Path;

use kelvin_engine::core::{ArgDef, ArgKind, Engine, project_op};
use kelvin_engine::import::pads::sch_io::can_read_schematic_file as pads_can_read;
use kelvin_engine::import::schematic_format::{SchematicFileType, guess_schematic_file_type};
use rune::{Cursor, El, col, el, row, text};
use serde_json::{Value, json};

use super::palette::form::{ExportSpec, Form, JobSpec, always, no_preview, Runner};
use super::{State, View};
use crate::shell::feedback::Kind;
use crate::theme::{radius, space, step, text as ty};

pub(crate) enum ImportStep {
    Choose { choices: Vec<(String, String)>, selected: usize },
    Layers(Box<Form>),
}

pub(super) fn step_back(s: &mut State) -> bool {
    let Some(step) = s.palette.import_step.take() else { return false };
    if let ImportStep::Layers(form) = step {
        s.palette.form = Some(*form);
        s.palette.import_layers = None;
    }
    super::palette::form::check(s);
    true
}

pub(super) fn enter_choose(s: &mut State) {
    if let Some(ImportStep::Choose { choices, selected }) = &s.palette.import_step
        && let Some((id, _)) = choices.get(*selected)
    {
        if let Some(form) = s.palette.form.as_mut() {
            form.fill("sch_id", id);
        }
        s.palette.import_step = None;
    }
}

pub(super) fn step_fields(s: &State, fields: El) -> El {
    let Some(ImportStep::Choose { choices, selected }) = &s.palette.import_step else { return fields };
    let c = &s.theme.c;
    let rows = choices.iter().enumerate().map(|(index, (id, name))| {
        let on = index == *selected;
        let dot = el().size(16.0, 16.0).radius(radius::FULL).border(0.5, c.edge).center().children(on.then(|| el().size(8.0, 8.0).radius(radius::FULL).fill(c.accent)));
        row().key(format!("import-pair-{index}"))
            .h(36.0)
            .px(space::DIALOG_PAD)
            .gap(step::S2H)
            .items_center()
            .radius(radius::ROW)
            .fill(if on { c.accent_wash } else { rune::Color::TRANSPARENT })
            .hover(c.hover).press(c.pressed)
            .cursor(Cursor::Pointer)
            .focusable(true)
            .role("radio")
            .checked(on)
            .label(format!("{name} ({id})"))
            .child(dot)
            .child(super::chrome::Cut::Middle.text(name.to_owned()).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink).grow(1.0).min_w(0.0))
            .child(super::chrome::Cut::Middle.text(id.to_owned()).font(ty::MONO).color(c.ink_muted))
            .on_press(move |s: &mut State| {
                if let Some(ImportStep::Choose { selected, .. }) = &mut s.palette.import_step {
                    *selected = index;
                }
            })
    });
    col().key("import-choose").w_full().gap(step::S1H).py(step::S2H)
        .child(text("This project file contains multiple board and schematic combinations. Choose which one to import.").font(ty::LABEL).color(c.ink_muted).wrap().px(space::DIALOG_PAD))
        .children(rows)
}

const ARGS: [ArgDef; 2] = [
    ArgDef::new("show_import_issues", ArgKind::Bool, "Shows the messages of the loader when the import is done.").default("true"),
    ArgDef::new("sch_id", ArgKind::Text, "EasyEDA Pro project with several PCB and schematic pairs: the id of the schematic to import. Left empty, the import names the ids."),
];

const JOB: JobSpec = JobSpec {
    title: "Import Non-KiCad Schematic",
    name: "project.import_schematic",
    args: &ARGS,
    output: "Schematic to import",
    output_note: "",
    default_output: |_| Some(String::new()),
    notice,
    run: Runner::Now(run),
    opens: true,
    report: "Report",
    options: |_| Vec::new(),
    file: true,
    verb: "Import",
    placeholder: "Path of the schematic file",
    preview: no_preview,
    suffix: |_| None,
    asks_before_replacing: None,
    extras: None,
};

const SPEC: ExportSpec = ExportSpec {
    shown: always,
    job: Some(&JOB),
    query: "",
    files: &[],
    initial: &[],
    about: "Reads an Altium, CADSTAR, Eagle, EasyEDA, EasyEDA Pro, gEDA, LTspice or PADS Logic schematic into the open project. The format comes from the file.",
    labels: &[("show_import_issues", "Show import issues"), ("sch_id", "Schematic id")],
    choices: &[],
};

fn notice(engine: &Engine) -> Option<String> {
    let schematic = engine.design().schematic.as_ref()?;
    let root = schematic.screens.first()?;
    (!root.screen.items.is_empty()).then(|| "This operation replaces the contents of the current schematic, which will be permanently lost.".to_owned())
}

fn choose_words(words: String) -> String {
    match words.split_once("set sch_id to one of: ") {
        Some((_, choices)) => format!("This project file contains multiple board and schematic combinations. Enter the id of the one to import in Schematic id: {choices}"),
        None => words,
    }
}

pub(super) fn project_choices(message: &str) -> Option<Vec<(String, String)>> {
    let (_, choices) = message.split_once("combinations. Enter the id of the one to import in Schematic id: ")?;
    choices
        .split("), ")
        .map(|choice| {
            let (id, name) = choice.trim_end_matches(')').split_once(" (")?;
            Some((id.to_owned(), name.to_owned()))
        })
        .collect()
}

pub(super) fn choose_project(s: &mut State, choices: Vec<(String, String)>) {
    super::palette::form::check(s);
    s.palette.import_step = Some(ImportStep::Choose { choices, selected: 0 });
}

fn run(engine: &Engine, args: &Value, source: &Path) -> Result<(Vec<String>, Vec<String>), String> {
    let project = engine.project.as_ref().ok_or("Open a project first.")?.path.clone();
    let source = std::path::absolute(source).map_err(|error| error.to_string())?;
    if !source.is_file() {
        return Err(format!("No loader can read the specified file: '{}'.", source.display()));
    }
    if std::fs::File::open(&source).is_err() {
        return Err(format!("Insufficient permissions to read file '{}'.", source.display()));
    }
    let guessed = guess_schematic_file_type(&source).ok_or_else(|| format!("No loader can read the specified file: '{}'.", source.display()))?;
    let kind = if guessed == SchematicFileType::Ltspice && pads_can_read(&source) { SchematicFileType::Pads } else { guessed };
    if matches!(kind, SchematicFileType::Kicad | SchematicFileType::Legacy) {
        return Err("This is a KiCad schematic. Open it from the project tree; the import reads the schematics of other tools.".to_owned());
    }
    let mut call = json!({ "project": project, "format": kind.name(), "input": source });
    if let Some(id) = args["sch_id"].as_str().map(str::trim).filter(|id| !id.is_empty()) {
        call["sch_id"] = json!(id);
    }
    let result = project_op("project.import_schematic", &call).map_err(|error| choose_words(error.to_string()))?;
    let shown = args["show_import_issues"].as_bool().unwrap_or(true);
    let log = if shown { result["log"].as_array().into_iter().flatten().filter_map(|line| line.as_str().map(str::to_owned)).collect() } else { Vec::new() };
    Ok((vec![project.to_string_lossy().into_owned()], log))
}

impl State {
    pub(super) fn import_non_kicad_schematic(&mut self) {
        if self.ui.view != View::Schematic {
            self.say(Kind::Refusal { near: None }, "Import", "Import works in the schematic editor.");
            return;
        }
        let Some(form) = Form::of_export(self, &SPEC) else {
            self.say(Kind::Refusal { near: None }, "Import", "Open a project first.");
            return;
        };
        self.ui.palette_open = true;
        self.palette.form = Some(form);
    }
}

pub mod scenes {
    use rune::TextEdit;

    use super::super::palette::form;
    use super::super::{State, View};

    pub fn open(s: &mut State) {
        s.set_view(View::Schematic);
        s.import_non_kicad_schematic();
    }

    fn enter_path(s: &mut State, path: &str) {
        open(s);
        if let Some(export) = s.palette.form.as_mut().and_then(|f| f.export.as_mut()) {
            export.path = TextEdit::new(path);
        }
        form::check(s);
        form::enter(s);
    }

    pub fn refused(s: &mut State) {
        let Some(path) = s
            .engine
            .as_ref()
            .and_then(|engine| engine.project.as_ref())
            .map(|project| project.path.to_string_lossy().into_owned())
        else {
            eprintln!("kelvin: scene set-up import-non-kicad-refused: no project is open");
            return;
        };
        enter_path(s, &path);
    }

    pub fn choose(s: &mut State) {
        let path = crate::test_ref::corpus("kicad/qa/data/pcbnew/plugins/easyedapro/ProProject_Scanning Tunneling Microscope OpenSTM_2023-09-02.zip");
        enter_path(s, path);
    }

    pub fn report(s: &mut State) {
        enter_path(s, crate::test_ref::corpus("kicad/qa/data/eeschema/plugins/altium/issue22943/1_cover.SchDoc"));
    }

    pub fn done(s: &mut State) {
        open(s);
        if let Some(export) = s.palette.form.as_mut().and_then(|f| f.export.as_mut()) {
            export.path = TextEdit::new(crate::test_ref::corpus("kicad/qa/data/eeschema/plugins/altium/issue22943/1_cover.SchDoc"));
        }
        if let Some(form) = s.palette.form.as_mut() {
            form.toggle("show_import_issues", false);
        }
        form::check(s);
        kelvin_engine::kiid::with_scene_ids(|| form::enter(s));
    }
}

#[cfg(test)]
mod tests {
    use super::ImportStep;

    #[test]
    fn the_whole_path_of_a_project_with_several_schematics_refuses_lists_and_imports_the_chosen_one() {
        let source = crate::test_ref::reference("kicad/qa/data/pcbnew/plugins/easyedapro/ProProject_Scanning Tunneling Microscope OpenSTM_2023-09-02.zip");
        let dir = crate::test_ref::scratch("import-choose");
        std::fs::write(dir.join("p.kicad_pro"), "{}
").unwrap();
        std::fs::write(dir.join("p.kicad_sch"), "(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\") (uuid \"dddddddd-0000-4000-8000-0000000000ff\") (paper \"A4\") (lib_symbols) (sheet_instances (path \"/\" (page \"1\"))) (embedded_fonts no))
").unwrap();
        let mut s = crate::shell::State::blank();
        s.install(crate::shell::open::open(&dir.join("p.kicad_pro"), s.look(), None).unwrap());
        s.set_view(crate::shell::View::Schematic);
        s.import_non_kicad_schematic();
        s.palette.form.as_mut().and_then(|form| form.export.as_mut()).expect("the import form is open").path = rune::TextEdit::new(source.to_string_lossy().into_owned());
        crate::shell::palette::form::check(&mut s);
        crate::shell::palette::form::enter(&mut s);
        assert!(matches!(s.palette.import_step, Some(ImportStep::Choose { .. })), "the refusal opens the choose step");
        crate::shell::palette::form::enter(&mut s);
        assert!(dir.join("Scanning T-easyedapro.kicad_sym").is_file(), "the second run imported the chosen combination");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
