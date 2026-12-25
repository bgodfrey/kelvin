// Port of KiCad 10.0.8 eeschema/import_gfx/dialog_import_gfx_sch_base.cpp (the options of the dialog and their order of use).

use kelvin_engine::core::{ArgDef, ArgKind};
use serde_json::{Value, json};

use crate::dialogs::{Control, Dialog, Values, given, text};
use crate::shell::State;
use crate::shell::palette::form::Form;
use crate::shell::palette::form_import::ImportDraft;

const UNITS: [&str; 5] = ["Inches", "Feet", "Millimeters", "Centimeter", "Mils"];
const PLACEMENTS: [&str; 2] = ["pointer", "position"];

static CONTROLS: [Control; 7] = [
    Control::new(ArgDef::new("file", ArgKind::Text, "The SVG or DXF file.").required(), "File", "")
        .help("Only vectors are imported. Bitmaps and fonts are ignored."),
    Control::new(ArgDef::new("scale", ArgKind::Number, "The import scale.").default("1.0"), "Import scale", "Size")
        .help("The file is multiplied by this number. An SVG file is read at 96 dpi, a DXF file in its own units."),
    Control::new(ArgDef::new("placement", ArgKind::Text, "Where the graphics go.").values(&PLACEMENTS).default("\"pointer\""), "Placement", "Where")
        .choices(&["Place at the pointer", "Place at position"])
        .help("At the pointer, the origin of the file lands on the last point of the pointer on the sheet. At a position, it lands on the point below."),
    Control::new(ArgDef::new("x", ArgKind::Integer, "A length in nanometres."), "X", "Where").help("The X coordinate of the origin of the file."),
    Control::new(ArgDef::new("y", ArgKind::Integer, "A length in nanometres."), "Y", "Where").help("The Y coordinate of the origin of the file."),
    Control::new(ArgDef::new("units", ArgKind::Text, "The unit of a DXF file.").values(&UNITS).default("\"Inches\""), "DXF default units", "Options")
        .choices(&UNITS)
        .help("Used when the DXF file has no unit set."),
    Control::new(ArgDef::new("line_width", ArgKind::Integer, "A length in nanometres.").default("200000"), "DXF default line width", "Options")
        .help("Used when the items of the DXF file have no line thickness set."),
];

pub static IMPORT_GRAPHICS: Dialog = dialog("graphics.import");
pub static LIB_IMPORT_GRAPHICS: Dialog = dialog("lib_graphics.import");

const fn dialog(command: &'static str) -> Dialog {
    Dialog {
        title: "Import Vector Graphics File",
        command,
        controls: &CONTROLS,
        args,
        shown,
        key: |_| "Import Vector Graphics File".to_owned(),
        apply: "Import",
        load,
        ..Dialog::PLAIN
    }
}

fn is_dxf(values: &Values) -> bool {
    values.get("file").and_then(Value::as_str).is_some_and(|file| file.trim().to_ascii_lowercase().ends_with(".dxf"))
}

fn shown(values: &Values, name: &str) -> bool {
    match name {
        "x" | "y" => text(values, "placement") == "position",
        "units" | "line_width" => is_dxf(values),
        _ => true,
    }
}

fn load(s: &State, form: &mut Form) {
    let dir = s.engine.as_ref().map(|engine| engine.design().dir.clone()).unwrap_or_default();
    form.import = Some(Box::new(ImportDraft::new(dir, String::new())));
    form.document = if form.name == "lib_graphics.import" { s.symbol_editor.open.clone() } else { crate::shell::palette::form::current_document(s) };
    form.fill("x", "0");
    form.fill("y", "0");
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    args.extend(given(values, ["file", "scale", "units"]));
    if let Some(nm) = values.get("line_width").and_then(Value::as_i64) {
        args.insert("line_width".to_owned(), json!(nm as f64 / 1e6));
    }
    if text(values, "placement") == "position" {
        let nm = |name: &str| values.get(name).and_then(Value::as_i64).unwrap_or(0);
        args.insert("origin".to_owned(), json!([nm("x"), nm("y")]));
    }
    match (form.name, form.document.as_deref()) {
        ("lib_graphics.import", Some(lib_id)) => {
            if let Some((library, symbol)) = lib_id.split_once(':') {
                args.insert("library".to_owned(), json!(library));
                args.insert("symbol".to_owned(), json!(symbol));
            }
        }
        (_, Some(document)) => {
            args.insert("document".to_owned(), json!(document));
        }
        _ => {}
    }
    args
}
