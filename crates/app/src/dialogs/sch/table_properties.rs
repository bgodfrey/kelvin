// Port of KiCad 10.0.8 eeschema/dialogs/dialog_table_properties.cpp (the Table Properties of the schematic editor: cell contents, border and separators).

use kelvin_engine::core::sch_properties::convert_kiids_to_refs;
use kelvin_engine::core::{ArgDef, ArgKind};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::items::Table;
use kelvin_engine::sch::screen::SchItem;
use serde_json::json;

use super::field_properties::color_text;
use crate::dialogs::table_borders::{STYLES, STYLE_LABELS, border_args, shown};
use crate::dialogs::{Button, Control, Dialog, Values};
use crate::shell::State;
use crate::shell::palette::form::Form;
use crate::shell::palette::form_table::TableDraft;

const LENGTH: &str = "A length in nanometres.";
const WIDTH_HELP: &str = "Empty: the default line width.";
const COLOR_HELP: &str = "#rrggbb or #rrggbbaa, or the word default for the default color.";

static CONTROLS: [Control; 10] = [
    Control::new(ArgDef::new("external_border", ArgKind::Bool, "").default("false"), "External border", "Border"),
    Control::new(ArgDef::new("header_border", ArgKind::Bool, "").default("false"), "Header border", "Border").help("The line under the first row."),
    Control::new(ArgDef::new("border_width", ArgKind::Integer, LENGTH), "Width", "Border").help(WIDTH_HELP),
    Control::new(ArgDef::new("border_style", ArgKind::Text, "").values(&STYLES).default("\"solid\""), "Style", "Border").choices(&STYLE_LABELS),
    Control::new(ArgDef::new("border_color", ArgKind::Text, ""), "Color", "Border").help(COLOR_HELP),
    Control::new(ArgDef::new("row_lines", ArgKind::Bool, "").default("false"), "Row lines", "Separators"),
    Control::new(ArgDef::new("column_lines", ArgKind::Bool, "").default("false"), "Column lines", "Separators"),
    Control::new(ArgDef::new("separators_width", ArgKind::Integer, LENGTH), "Width", "Separators").help(WIDTH_HELP),
    Control::new(ArgDef::new("separators_style", ArgKind::Text, "").values(&STYLES).default("\"solid\""), "Style", "Separators").choices(&STYLE_LABELS),
    Control::new(ArgDef::new("separators_color", ArgKind::Text, ""), "Color", "Separators").help(COLOR_HELP),
];

static BUTTONS: [Button; 1] = [Button { label: "Syntax help", press: syntax_help }];

fn syntax_help(s: &mut State) {
    s.open_syntax_help(crate::syntax_help::Document::SchText);
}

pub static TABLE_PROPERTIES: Dialog = Dialog {
    title: "Table Properties",
    command: "table.edit",
    controls: &CONTROLS,
    args,
    shown,
    apply: "Save table changes",
    buttons: &BUTTONS,
    selection: true,
    load,
    ..Dialog::PLAIN
};

fn table_of_cell(s: &State, cell: Kiid) -> Option<&Table> {
    s.engine.as_ref()?.design().schematic().screens.iter().flat_map(|loaded| loaded.screen.items.iter()).find_map(|item| match item {
        SchItem::Table(table) if table.cells.iter().any(|candidate| candidate.uuid == cell) => Some(table),
        _ => None,
    })
}

fn load(s: &State, form: &mut Form) {
    let Some(table) = form.ids.first().and_then(|id| Kiid::parse(id)).and_then(|id| table_of_cell(s, id)) else { return };
    let Some(engine) = s.engine.as_ref() else { return };
    form.subject = format!("{} \u{d7} {} table", table.row_count(), table.column_count);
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
    form.fill("border_color", &color_text(table.border_stroke.color));
    form.fill("separators_color", &color_text(table.separators_stroke.color));
    let design = engine.design();
    form.table = Some(Box::new(TableDraft::of_sch(table, |text| convert_kiids_to_refs(design, text))));
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    args.insert("ids".to_owned(), json!(form.ids));
    args.extend(border_args(values, &["external_border", "header_border", "border_style", "border_color", "row_lines", "column_lines", "separators_style", "separators_color"]));
    if let Some(table) = &form.table {
        args.insert("cells".to_owned(), json!(table.texts()));
    }
    args
}
