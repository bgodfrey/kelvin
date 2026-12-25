// Port of KiCad 10.0.8 common/dialogs/dialog_page_settings.cpp (the paper, the custom size, the title block, OnDateApplyClick), eeschema/dialogs/dialog_eeschema_page_settings.cpp (Export to other sheets) and pcbnew/dialogs/dialog_pcb_page_settings.cpp.

use kelvin_engine::drawing_sheet::{PageInfo, PageSizeType, TitleBlock};
use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::drawing_sheet::Clock;
use kelvin_engine::project::drawing_sheet::DrawingSheet;
use kelvin_engine::project::{EMBED_PREFIX, read_drawing_sheet};
use kelvin_render::library::page_preview;
use serde_json::{Value, json};

use super::{Button, Control, Dialog, Picker, Values, on, text};
use crate::shell::{PREVIEW, State};
use crate::shell::palette::form::{self, Form};
use crate::shell::feedback::Kind;

const PAPERS: [&str; 15] = ["A5", "A4", "A3", "A2", "A1", "A0", "A", "B", "C", "D", "E", "USLetter", "USLegal", "USLedger", "User"];
const PAPER_LABELS: [&str; 15] = [
    "A5 (8.27 x 5.83 in)",
    "A4 (11.69 x 8.27 in)",
    "A3 (16.54 x 11.69 in)",
    "A2 (23.39 x 16.54 in)",
    "A1 (33.11 x 23.39 in)",
    "A0 (46.81 x 33.11 in)",
    "A (11 x 8.5 in)",
    "B (17 x 11 in)",
    "C (22 x 17 in)",
    "D (34 x 22 in)",
    "E (44 x 34 in)",
    "USLetter (11 x 8.5 in)",
    "USLegal (14 x 8.5 in)",
    "USLedger (17 x 11 in)",
    "User (Custom)",
];
const MIN_USER_SIZE_MM: f64 = 25.4;
const MAX_USER_SIZE_MM: f64 = 3048.0;
const LENGTH: &str = "A length in nanometres.";
const COMMENTS: [&str; 9] = ["comment1", "comment2", "comment3", "comment4", "comment5", "comment6", "comment7", "comment8", "comment9"];
const COMMENT_LABELS: [&str; 9] = ["Comment1", "Comment2", "Comment3", "Comment4", "Comment5", "Comment6", "Comment7", "Comment8", "Comment9"];
const EXPORTS: [(&str, &str); 14] = [
    ("export_paper", "Paper"),
    ("export_date", "Issue Date"),
    ("export_revision", "Revision"),
    ("export_title", "Title"),
    ("export_company", "Company"),
    ("export_comment1", "Comment1"),
    ("export_comment2", "Comment2"),
    ("export_comment3", "Comment3"),
    ("export_comment4", "Comment4"),
    ("export_comment5", "Comment5"),
    ("export_comment6", "Comment6"),
    ("export_comment7", "Comment7"),
    ("export_comment8", "Comment8"),
    ("export_comment9", "Comment9"),
];

const fn text_field(name: &'static str, label: &'static str) -> Control {
    Control::new(ArgDef::new(name, ArgKind::Text, "").default("\"\""), label, "Title Block Parameters")
}

const fn base() -> [Control; 20] {
    let mut controls = [text_field("title", "Title"); 20];
    controls[0] = Control::new(ArgDef::new("paper", ArgKind::Text, "").values(&PAPERS).default("\"A4\""), "Paper", "Paper").choices(&PAPER_LABELS);
    controls[1] = Control::new(ArgDef::new("orientation", ArgKind::Text, "").values(&["landscape", "portrait"]).default("\"landscape\""), "Orientation", "Paper").choices(&["Landscape", "Portrait"]);
    controls[2] = Control::new(ArgDef::new("width", ArgKind::Integer, LENGTH).default("0"), "Width", "Custom paper size");
    controls[3] = Control::new(ArgDef::new("height", ArgKind::Integer, LENGTH).default("0"), "Height", "Custom paper size");
    controls[4] = Control::new(ArgDef::new("drawing_sheet", ArgKind::Text, "").default("\"\""), "Drawing sheet file", "Drawing Sheet").picker(Picker::DrawingSheets("Default drawing sheet")).help("A .kicad_wks file of the project folder.");
    controls[5] = Control::new(ArgDef::new("embed_drawing_sheet", ArgKind::Bool, "").default("false"), "Embed file", "Drawing Sheet").help("Browse keeps a copy of the chosen file in the file of the document.");
    controls[6] = Control::new(ArgDef::new("drawing_sheet_source", ArgKind::Text, "").default("\"\""), "Embedded source", "Drawing Sheet");
    controls[7] = text_field("title", "Title");
    controls[8] = text_field("date", "Issue Date");
    controls[9] = text_field("revision", "Revision");
    controls[10] = text_field("company", "Company");
    let mut number = 0;
    while number < 9 {
        controls[11 + number] = text_field(COMMENTS[number], COMMENT_LABELS[number]);
        number += 1;
    }
    controls
}

const fn with_exports() -> [Control; 36] {
    let mut controls = [text_field("title", "Title"); 36];
    let base = base();
    let mut index = 0;
    while index < 20 {
        controls[index + 2] = base[index];
        index += 1;
    }
    controls[0] = Control::new(ArgDef::new("sheet_count", ArgKind::Text, "").default("\"\""), "Number of sheets", "Sheet").read_only();
    controls[1] = Control::new(ArgDef::new("sheet_number", ArgKind::Text, "").default("\"\""), "Sheet number", "Sheet").read_only();
    let mut export = 0;
    while export < 14 {
        let (name, label) = EXPORTS[export];
        controls[22 + export] = Control::new(ArgDef::new(name, ArgKind::Bool, "").default("false"), label, "Export to other sheets");
        export += 1;
    }
    controls
}

static BOARD_CONTROLS: [Control; 20] = base();
static SCHEMATIC_CONTROLS: [Control; 36] = with_exports();

static BUTTONS: [Button; 1] = [Button { label: "Set the issue date to today (<<<)", press: date_today }];

pub static SCHEMATIC: Dialog = dialog("schematic.set_page_settings", &SCHEMATIC_CONTROLS, load_schematic);
pub static BOARD: Dialog = dialog("board.set_page_settings", &BOARD_CONTROLS, load_board);

const fn dialog(command: &'static str, controls: &'static [Control], load: fn(&State, &mut Form)) -> Dialog {
    Dialog {
        title: "Page Settings",
        command,
        controls,
        args,
        shown,
        apply: "Save page settings",
        buttons: &BUTTONS,
        load,
        ..Dialog::PLAIN
    }
}

fn shown(values: &Values, name: &str) -> bool {
    let custom = text(values, "paper") == "User";
    match name {
        "width" | "height" => custom,
        "orientation" => !custom,
        "drawing_sheet_source" => false,
        _ => true,
    }
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    let paper = values.get("paper").and_then(Value::as_str).unwrap_or("A4");
    args.insert("paper".into(), json!(paper));
    if paper == "User" {
        for name in ["width", "height"] {
            if let Some(nm) = values.get(name).and_then(Value::as_i64) {
                args.insert(name.into(), json!(nm as f64 / 1e6));
            }
        }
    } else {
        args.insert("portrait".into(), json!(text(values, "orientation") == "portrait"));
    }
    let sheet = text(values, "drawing_sheet");
    match embedded_source(values) {
        Some(source) => args.insert("drawing_sheet_embed".into(), json!(source)),
        None => args.insert("drawing_sheet".into(), json!(sheet)),
    };
    for name in ["title", "date", "revision", "company"].into_iter().chain(COMMENTS) {
        args.insert(name.into(), json!(values.get(name).and_then(Value::as_str).unwrap_or_default()));
    }
    let exported: Vec<&str> = EXPORTS.iter().filter(|(name, _)| on(values, name)).map(|(name, _)| &name["export_".len()..]).collect();
    if !exported.is_empty() {
        args.insert("export".into(), json!(exported));
    }
    if let Some(document) = &form.document {
        args.insert("document".into(), json!(document));
    }
    args
}

fn embedded_source(values: &Values) -> Option<&str> {
    let text = |name: &str| values.get(name).and_then(Value::as_str).unwrap_or_default();
    let name = text("drawing_sheet").strip_prefix(EMBED_PREFIX)?;
    let source = text("drawing_sheet_source");
    let path = std::path::Path::new(source);
    (path.is_file() && path.file_name().is_some_and(|file| file == name)).then_some(source)
}

fn fill_title_block(form: &mut Form, title: &str, date: &str, revision: &str, company: &str, comments: &[String; 9]) {
    for (name, text) in [("title", title), ("date", date), ("revision", revision), ("company", company)] {
        form.fill(name, text);
    }
    for (name, text) in COMMENTS.into_iter().zip(comments) {
        form.fill(name, text);
    }
}

fn fill_page(form: &mut Form, paper: &str, portrait: bool, width_mils: f64, height_mils: f64) {
    form.choose("paper", paper);
    form.choose("orientation", if portrait { "portrait" } else { "landscape" });
    for (name, mils) in [("width", width_mils), ("height", height_mils)] {
        let size = crate::shell::model::field_length((mils * 25_400.0).round() as i64, form.units);
        form.fill(name, &size);
        if let Some(field) = form.fields.iter_mut().find(|f| f.def.name == name) {
            field.hint = Some(size);
        }
    }
}

fn load_schematic(s: &State, form: &mut Form) {
    let (Some(engine), Some(sheets)) = (s.engine.as_ref(), s.sheets.as_ref()) else { return };
    let Some(schematic) = &engine.design().schematic else { return };
    let screen = sheets.screen(schematic);
    let (page, block) = (&screen.page, &screen.title_block);
    fill_page(form, page.page_type.name(), page.portrait, page.width_mils, page.height_mils);
    fill_title_block(form, &block.title, &block.date, &block.revision, &block.company, &block.comments);
    form.fill("drawing_sheet", &engine.project.as_ref().map(|project| project.file.schematic_drawing_sheet_file()).unwrap_or_default());
    form.fill("sheet_count", &schematic.hierarchy.len().to_string());
    form.fill("sheet_number", &schematic.hierarchy.get(sheets.current).map_or(1, |path| path.virtual_page_number).to_string());
}

fn load_board(s: &State, form: &mut Form) {
    let Some((_, board)) = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()) else { return };
    let (page, block) = (&board.page, &board.title_block);
    fill_page(form, page.type_as_string(), page.portrait, page.width_mils, page.height_mils);
    fill_title_block(form, &block.title, &block.date, &block.revision, &block.company, &block.comments);
    form.fill("drawing_sheet", &s.engine.as_ref().and_then(|engine| engine.project.as_ref()).map(|project| project.file.board_drawing_sheet_file()).unwrap_or_default());
}

pub const PREVIEW_SIZE: (u32, u32) = (540, 300);

pub fn file_options(s: &State) -> rune::FileDialogOptions {
    let directory = s.engine.as_ref().and_then(|engine| engine.project.as_ref()).map(|project| project.dir().to_path_buf());
    rune::FileDialogOptions { title: "Drawing Sheet File".into(), directory, ..rune::FileDialogOptions::default() }.filter("Drawing sheet files", &["kicad_wks"])
}

pub fn browse(s: &State, tx: &mut rune::Tx) {
    tx.open_file(file_options(s), |s: &mut State, result: rune::FileDialogResult, _: &mut rune::Tx| {
        if let Ok(Some(path)) = result {
            chosen(s, &path);
        }
    });
}

pub fn chosen(s: &mut State, path: &std::path::Path) {
    let embed = s.palette.form.as_ref().filter(|form| form.dialog.is_some_and(is_page_settings)).is_some_and(|form| form.values().get("embed_drawing_sheet") == Some(&Value::Bool(true)));
    if let Err(error) = read_drawing_sheet(Some(path)) {
        s.say(Kind::Refusal { near: None }, "Drawing sheet", format!("The drawing sheet could not be loaded: {error}."));
        return;
    }
    let Some(project) = s.engine.as_ref().and_then(|engine| engine.project.as_ref()) else { return };
    let project_dir = project.dir().to_string_lossy().replace('\\', "/");
    let full = path.to_string_lossy().replace('\\', "/");
    let short = if full.starts_with(&project_dir) {
        kelvin_engine::project::env_paths::normalize_path_for_project(&full, &project.environment, &project_dir, false)
    } else {
        kelvin_engine::design_block::library::normalize_path(path, &project.environment, None)
    };
    let embedded_name = path.file_name().map(|name| format!("{EMBED_PREFIX}{}", name.to_string_lossy()));
    if let Some(form) = s.palette.form.as_mut().filter(|form| form.dialog.is_some_and(is_page_settings)) {
        match embedded_name.filter(|_| embed) {
            Some(link) => {
                form.fill("drawing_sheet", &link);
                form.fill("drawing_sheet_source", &full);
            }
            None => {
                form.fill("drawing_sheet", &short);
                form.fill("drawing_sheet_source", "");
            }
        }
    }
    form::check(s);
}

pub fn is_page_settings(dialog: &Dialog) -> bool {
    std::ptr::eq(dialog, &SCHEMATIC) || std::ptr::eq(dialog, &BOARD)
}

pub fn draw_preview(s: &mut State) {
    let Some(form) = s.palette.form.as_ref().filter(|form| form.dialog.is_some_and(is_page_settings)) else { return };
    let values = form.values();
    let text = |name: &str| values.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
    let kind = PageSizeType::from_name(&text("paper")).unwrap_or(PageSizeType::A4);
    let mut page = PageInfo::with_user_size(kind);
    if kind == PageSizeType::User {
        let millimetres = |name: &str| (values.get(name).and_then(Value::as_i64).unwrap_or_default() as f64 / 1e6).clamp(MIN_USER_SIZE_MM, MAX_USER_SIZE_MM);
        page.set_user_size_mm(millimetres("width"), millimetres("height"));
    }
    page.set_portrait(text("orientation") == "portrait");
    let block = TitleBlock { title: text("title"), date: text("date"), revision: text("revision"), company: text("company"), comments: COMMENTS.map(text) };
    let name = text("drawing_sheet");
    let project = s.engine.as_ref().and_then(|engine| engine.project.as_ref());
    let sheet = match (embedded_source(&values), project) {
        (Some(source), _) => Some(std::path::PathBuf::from(source)),
        (None, Some(project)) if std::ptr::eq(form.dialog.expect("the filter keeps a dialog"), &SCHEMATIC) => project.schematic_drawing_sheet_path(&name),
        (None, Some(project)) => project.board_drawing_sheet_path(&name),
        (None, None) => None,
    };
    let drawing_sheet = read_drawing_sheet(sheet.as_deref()).unwrap_or_else(|_| DrawingSheet::default_sheet());
    let Some(shown) = page_preview(&page, &block, drawing_sheet, PREVIEW_SIZE) else { return };
    let canvas = &mut s.canvases[PREVIEW];
    canvas.scene = shown.scene;
    canvas.jump_to((shown.camera.center, shown.camera.pixels_per_nm));
}

fn date_today(s: &mut State) {
    if let Some(form) = s.palette.form.as_mut() {
        form.fill("date", &Clock::now().date);
    }
    form::check(s);
}
