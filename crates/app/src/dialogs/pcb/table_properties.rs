// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_table_properties.cpp (the Table Properties of the board editor: cell contents, layer, border and separators).

use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::layer::LayerType;
use kelvin_engine::pcb::text_cross_refs::convert_kiids_to_cross_references;
use serde_json::json;

use super::LENGTH;
use crate::dialogs::table_borders::{STYLES, STYLE_LABELS, border_args, shown};
use crate::dialogs::{Button, Control, Dialog, Picker, Values, subject_line};
use crate::shell::State;
use crate::shell::palette::form::Form;
use crate::shell::palette::form_table::TableDraft;

const WIDTH_HELP: &str = "Empty: the line width of the layer.";

static CONTROLS: [Control; 10] = [
    Control::new(ArgDef::new("layer", ArgKind::Text, ""), "Layer", "Table").picker(Picker::Layer("Keep")).help("Type to narrow the list."),
    Control::new(ArgDef::new("locked", ArgKind::Bool, "").default("false"), "Locked", "Table"),
    Control::new(ArgDef::new("external_border", ArgKind::Bool, "").default("false"), "External border", "Border"),
    Control::new(ArgDef::new("header_border", ArgKind::Bool, "").default("false"), "Header border", "Border").help("The line under the first row."),
    Control::new(ArgDef::new("border_width", ArgKind::Integer, LENGTH), "Width", "Border").help(WIDTH_HELP),
    Control::new(ArgDef::new("border_style", ArgKind::Text, "").values(&STYLES).default("\"solid\""), "Style", "Border").choices(&STYLE_LABELS),
    Control::new(ArgDef::new("row_lines", ArgKind::Bool, "").default("false"), "Row lines", "Separators"),
    Control::new(ArgDef::new("column_lines", ArgKind::Bool, "").default("false"), "Column lines", "Separators"),
    Control::new(ArgDef::new("separators_width", ArgKind::Integer, LENGTH), "Width", "Separators").help(WIDTH_HELP),
    Control::new(ArgDef::new("separators_style", ArgKind::Text, "").values(&STYLES).default("\"solid\""), "Style", "Separators").choices(&STYLE_LABELS),
];

static BUTTONS: [Button; 1] = [Button { label: "Syntax help", press: syntax_help }];

pub static TABLE_PROPERTIES: Dialog = Dialog {
    title: "Table Properties",
    command: "board.edit_table",
    controls: &CONTROLS,
    args,
    shown,
    apply: "Save table changes",
    buttons: &BUTTONS,
    selection: true,
    load,
    ..Dialog::PLAIN
};

pub fn syntax_help(s: &mut State) {
    s.open_syntax_help(crate::syntax_help::Document::PcbText);
}

fn load(s: &State, form: &mut Form) {
    let Some(engine) = s.engine.as_ref() else { return };
    let board = if s.ui.view == crate::shell::View::Footprint { s.footprint_editor.board.as_ref() } else { engine.design().board.as_ref().map(|(_, board)| &**board) };
    let Some(board) = board else { return };
    let id = form.ids.first().and_then(|id| Kiid::parse(id));
    let Some(table) = board.drawings.iter().chain(board.footprints.iter().flat_map(|footprint| footprint.drawings.iter())).find_map(|drawing| match drawing {
        Drawing::Table(table) if id.is_some_and(|id| table.uuid == id || table.cells.iter().any(|cell| cell.textbox.uuid == id)) => Some(table),
        _ => None,
    }) else {
        return;
    };
    form.ids = vec![table.uuid.to_string()];
    form.subject = subject_line([&format!("{} \u{d7} {} table", table.row_count(), table.col_count), &table.layer.name()]);
    if let Some(row) = s.shown_layers().iter().find(|row| i32::from(row.id.0) == table.layer.0) {
        form.fill("layer", &row.name);
    }
    form.toggle("locked", table.locked);
    form.toggle("external_border", table.stroke_external);
    form.toggle("header_border", table.stroke_header_separator);
    form.toggle("row_lines", table.stroke_rows && table.separators_stroke.width >= 0);
    form.toggle("column_lines", table.stroke_columns && table.separators_stroke.width >= 0);
    if table.border_stroke.width >= 0 {
        form.fill_length("border_width", i64::from(table.border_stroke.width));
    }
    if table.separators_stroke.width >= 0 {
        form.fill_length("separators_width", i64::from(table.separators_stroke.width));
    }
    form.choose("border_style", table.border_stroke.style.or_solid().token());
    form.choose("separators_style", table.separators_stroke.style.or_solid().token());
    let back = table.layer.is_back() || board.layer_type(table.layer) == LayerType::Back;
    form.table = Some(Box::new(TableDraft::new(table, back, |text| convert_kiids_to_cross_references(board, text))));
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    if let Some(id) = form.ids.first() {
        args.insert("id".to_owned(), json!(id));
    }
    args.extend(border_args(values, &["layer", "locked", "external_border", "header_border", "border_style", "row_lines", "column_lines", "separators_style"]));
    if let Some(table) = &form.table {
        args.insert("cells".to_owned(), json!(table.texts()));
    }
    args
}
