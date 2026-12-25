// Port of KiCad 10.0.8 pcbnew/import_gfx/dialog_import_graphics.cpp (the options of the dialog and their order of use).

use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::pcb::layer::PcbLayerId;
use serde_json::{Value, json};

use crate::dialogs::{Button, Control, Dialog, Picker, Values, given, on, text};
use crate::shell::State;
use crate::shell::palette::form::Form;
use crate::shell::palette::form_import::{self, ImportDraft};

const UNITS: [&str; 5] = ["Inches", "Feet", "Millimeters", "Centimeter", "Mils"];
const LAYERS_SHOWN: usize = 7;
const PLACEMENTS: [&str; 2] = ["pointer", "position"];

static CONTROLS: [Control; 14] = [
    Control::new(ArgDef::new("file", ArgKind::Text, "The SVG or DXF file.").required(), "File", "")
        .help("Only vectors are imported. Bitmaps and fonts are ignored."),
    Control::new(ArgDef::new("scale", ArgKind::Number, "The import scale.").default("1.0"), "Import scale", "Size")
        .help("The file is multiplied by this number. An SVG file is read at 96 dpi, a DXF file in its own units."),
    Control::new(ArgDef::new("width", ArgKind::Integer, "A length in nanometres."), "Width", "Size").help("The width of the imported items. Type the width that you want and the scale follows."),
    Control::new(ArgDef::new("height", ArgKind::Integer, "A length in nanometres."), "Height", "Size").help("The height of the imported items. Type the height that you want and the scale follows."),
    Control::new(ArgDef::new("layer", ArgKind::Text, "The layer of the graphics."), "Layer", "Where").picker(Picker::Layer("Active layer")).help("Without a choice the graphics go on the layer that is active in the board editor."),
    Control::new(ArgDef::new("placement", ArgKind::Text, "Where the graphics go.").values(&PLACEMENTS).default("\"pointer\""), "Placement", "Where")
        .choices(&["Place with the pointer", "Place at position"])
        .help("With the pointer, the items follow it until you click. At a position, they land at once with the origin of the file at that position."),
    Control::new(ArgDef::new("x", ArgKind::Integer, "A length in nanometres."), "X", "Where").help("The X coordinate of the origin of the file on the board."),
    Control::new(ArgDef::new("y", ArgKind::Integer, "A length in nanometres."), "Y", "Where").help("The Y coordinate of the origin of the file on the board."),
    Control::new(ArgDef::new("group", ArgKind::Bool, "Put the items in one group.").default("true"), "Group imported items", "Options").help("Add all imported items to a new group."),
    Control::new(ArgDef::new("fix_discontinuities", ArgKind::Bool, "Join open shapes.").default("true"), "Fix discontinuities", "Options")
        .help("Trim or extend open shapes, or add segments, so that the ends of shapes meet."),
    Control::new(ArgDef::new("tolerance", ArgKind::Integer, "A length in nanometres.").default("1000000"), "Tolerance", "Options").help("Ends that are closer than this distance meet."),
    Control::new(
        ArgDef::new("units", ArgKind::Text, "The unit of a DXF file.").values(&UNITS).default("\"Inches\""),
        "DXF default units",
        "Options",
    )
    .choices(&UNITS)
    .help("Used when the DXF file has no unit set."),
    Control::new(ArgDef::new("line_width", ArgKind::Integer, "A length in nanometres.").default("200000"), "DXF default line width", "Options").help("Used when the items of the DXF file have no line thickness set."),
    Control::new(ArgDef::new("recent", ArgKind::Text, "The files that were imported last."), "Recent files", ""),
];

pub static IMPORT_GRAPHICS: Dialog = Dialog {
    title: "Import Graphics",
    command: "board.import_graphics",
    controls: &CONTROLS,
    args,
    shown,
    changed,
    key: |_| "Import Graphics".to_owned(),
    apply: "Import",
    buttons: &[Button { label: "Centre position", press: centre_position }],
    load,
    ..Dialog::PLAIN
};

fn board_centre(s: &State) -> (i64, i64) {
    if s.ui.view == crate::shell::View::Footprint {
        return (0, 0);
    }
    let Some(board) = s.engine.as_ref().and_then(|engine| engine.design().board.as_ref()).map(|(_, board)| &**board) else { return (0, 0) };
    (((board.page.width_mils * 25_400.0) / 2.0).round() as i64, ((board.page.height_mils * 25_400.0) / 2.0).round() as i64)
}

fn centre_position(s: &mut State) {
    let (x, y) = board_centre(s);
    if let Some(form) = s.palette.form.as_mut() {
        form.fill_length("x", x);
        form.fill_length("y", y);
    }
    crate::shell::palette::form::check(s);
}

fn is_dxf(values: &Values) -> bool {
    values.get("file").and_then(Value::as_str).is_some_and(|file| file.trim().to_ascii_lowercase().ends_with(".dxf"))
}

fn shown(values: &Values, name: &str) -> bool {
    match name {
        "x" | "y" => text(values, "placement") == "position",
        "tolerance" => on(values, "fix_discontinuities"),
        "units" | "line_width" => is_dxf(values),
        "recent" => false,
        _ => true,
    }
}

fn changed(form: &mut Form, name: &str) {
    form_import::link_size(form, name);
}

fn load(s: &State, form: &mut Form) {
    let footprint = s.ui.view == crate::shell::View::Footprint;
    let active = s.doc.layer(s.doc.active_layer).map(|row| if footprint { PcbLayerId(i32::from(row.id.0)).name() } else { row.name.clone() }).unwrap_or_default();
    let dir = s.engine.as_ref().map(|engine| engine.design().dir.clone()).unwrap_or_default();
    if let Some(field) = form.fields.iter_mut().find(|field| field.def.name == "layer") {
        field.hint = Some(format!("Active layer ({active})"));
        field.picks_shown = LAYERS_SHOWN;
    }
    form.import = Some(Box::new(ImportDraft::new(dir, active)));
    form.document = if footprint { s.footprint_editor.open.clone() } else { None };
    let (centre_x, centre_y) = board_centre(s);
    form.fill_length("x", centre_x);
    form.fill_length("y", centre_y);
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    args.extend(given(values, ["file", "scale", "units", "group", "fix_discontinuities", "tolerance"]));
    if let Some(nm) = values.get("line_width").and_then(Value::as_i64) {
        args.insert("line_width".to_owned(), json!(nm as f64 / 1e6));
    }
    if let Some(document) = &form.document {
        args.insert("document".to_owned(), json!(document));
    }
    let chosen = values.get("layer").and_then(Value::as_str).filter(|name| !name.is_empty()).map(str::to_owned);
    if let Some(layer) = chosen.or_else(|| form.import.as_ref().map(|draft| draft.active_layer.clone())) {
        args.insert("layer".to_owned(), json!(layer));
    }
    if text(values, "placement") == "position" {
        let nm = |name: &str| values.get(name).and_then(Value::as_i64).unwrap_or(0);
        args.insert("origin".to_owned(), json!([nm("x"), nm("y")]));
    }
    args
}
