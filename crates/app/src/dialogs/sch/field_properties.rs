// Port of KiCad 10.0.8 eeschema/dialogs/dialog_field_properties.cpp (the Text Item Properties of one field), with the field attributes of eeschema/fields_grid_table.cpp.

use kelvin_engine::core::{ArgDef, ArgKind, Call};
use kelvin_engine::font::strings::{EscapeContext, escape_string};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::properties::field_justify::{effective_horiz, effective_vert};
use kelvin_engine::properties::symbol_view::{Owner, SymbolView};
use kelvin_engine::sch::annotate::symbol_ref;
use kelvin_engine::sch::bounding_box::field_drawn_pos;
use kelvin_engine::sch::common::{Color, HAlign, KiidPath, VAlign, unescape_string};
use kelvin_engine::sch::field::{Field, FieldId, FieldParent, is_generated_field};
use kelvin_engine::sch::lib_symbol::LibSymbol;
use kelvin_engine::sch::screen::SchItem;
use serde_json::{Value, json};

use super::text;
use crate::dialogs::{Button, Control, Dialog, Picker, Values, given, subject_line};
use crate::shell::State;
use crate::shell::palette::form::Form;
use crate::shell::feedback::Kind;

const LENGTH: &str = "A length in nanometres.";
const DEFAULT_FONT: &str = "Default Font";

static CONTROLS: [Control; 17] = [
    Control::new(ArgDef::new("field", ArgKind::Text, ""), "Field", "").help("The field of the item to edit."),
    Control::new(ArgDef::new("text", ArgKind::Text, ""), "Text", ""),
    Control::new(ArgDef::new("unit", ArgKind::Text, ""), "Unit", "").help("The unit of a multi-unit symbol that this symbol is on the sheet."),
    Control::new(ArgDef::new("visible", ArgKind::Bool, "").default("true"), "Visible", "Appearance"),
    Control::new(ArgDef::new("show_name", ArgKind::Bool, "").default("false"), "Show field name", "Appearance"),
    Control::new(ArgDef::new("can_autoplace", ArgKind::Bool, "").default("true"), "Allow automatic placement", "Appearance"),
    Control::new(ArgDef::new("private", ArgKind::Bool, "").default("false"), "Private", "Appearance"),
    Control::new(ArgDef::new("font", ArgKind::Text, ""), "Font", "Text").help("Type to narrow the list.").picker(Picker::Font(DEFAULT_FONT)),
    Control::new(ArgDef::new("size", ArgKind::Integer, LENGTH), "Text size", "Text"),
    Control::new(ArgDef::new("color", ArgKind::Text, ""), "Color", "Text").help("#rrggbb or #rrggbbaa, or the word default for the default color."),
    Control::new(ArgDef::new("bold", ArgKind::Bool, "").default("false"), "Bold", "Text"),
    Control::new(ArgDef::new("italic", ArgKind::Bool, "").default("false"), "Italic", "Text"),
    Control::new(ArgDef::new("orientation", ArgKind::Text, "").values(&["horizontal", "vertical"]).default("\"horizontal\""), "Orientation", "Placement")
        .choices(&["Horizontal", "Vertical"]),
    Control::new(ArgDef::new("h_align", ArgKind::Text, "").values(&["left", "center", "right"]).default("\"left\""), "H align", "Placement")
        .choices(&["Left", "Center", "Right"]),
    Control::new(ArgDef::new("v_align", ArgKind::Text, "").values(&["top", "center", "bottom"]).default("\"center\""), "V align", "Placement")
        .choices(&["Top", "Center", "Bottom"]),
    Control::new(ArgDef::new("x", ArgKind::Integer, LENGTH), "Position X", "Placement"),
    Control::new(ArgDef::new("y", ArgKind::Integer, LENGTH), "Position Y", "Placement"),
];

static BUTTONS: [Button; 3] = [Button { label: "Add Field", press: add_field }, Button { label: "Delete Field", press: delete_field }, Button { label: "Choose Footprint", press: choose_footprint }];

static ITEM_BUTTONS: [Button; 5] = [
    Button { label: "Choose Footprint", press: choose_footprint },
    Button { label: "Add Field", press: add_field },
    Button { label: "Delete Field", press: delete_field },
    Button { label: "Move Up", press: move_up },
    Button { label: "Move Down", press: move_down },
];

pub static ITEM_FIELD_PROPERTIES: Dialog = Dialog {
    title: "Text Item Properties",
    command: "field.set",
    controls: &CONTROLS,
    args,
    shown,
    changed,
    check,
    apply: "Save text changes",
    buttons: &ITEM_BUTTONS,
    selection: true,
    load,
    ..Dialog::PLAIN
};

pub static FIELD_PROPERTIES: Dialog = Dialog {
    title: "Text Item Properties",
    command: "field.set",
    controls: &CONTROLS,
    args,
    shown,
    changed,
    check,
    apply: "Save text changes",
    buttons: &BUTTONS,
    selection: true,
    load,
    ..Dialog::PLAIN
};

pub(crate) fn color_text(color: Color) -> String {
    if color == Color::UNSPECIFIED {
        return "default".to_owned();
    }
    let byte = |value: f64| (value * 255.0).round() as u8;
    let opaque = format!("#{:02x}{:02x}{:02x}", byte(color.r), byte(color.g), byte(color.b));
    if color.a < 1.0 { format!("{opaque}{:02x}", byte(color.a)) } else { opaque }
}

fn align_h(align: HAlign) -> &'static str {
    match align {
        HAlign::Left => "left",
        HAlign::Center => "center",
        HAlign::Right => "right",
    }
}

fn align_v(align: VAlign) -> &'static str {
    match align {
        VAlign::Top => "top",
        VAlign::Center => "center",
        VAlign::Bottom => "bottom",
    }
}

fn shown(values: &Values, name: &str) -> bool {
    name != "unit" || (text(values, "field") == "Reference" && !text(values, "unit").is_empty())
}

fn row(field: &Field, parent: FieldParent, text: String, owner: &Owner, at: kelvin_engine::geom::V2) -> Value {
    let name = if parent == FieldParent::Symbol { field.display_name() } else { field.canonical_name(parent).into() };
    json!({
        "name": name,
        "text": unescape_string(&text),
        "visible": field.text.visible,
        "show_name": field.show_name,
        "can_autoplace": field.can_autoplace,
        "private": field.private,
        "font": if field.text.font.is_empty() { DEFAULT_FONT } else { field.text.font.as_str() },
        "size": i64::from(field.text.size.y) * 100,
        "color": color_text(field.text.color),
        "bold": field.text.bold,
        "italic": field.text.italic,
        "orientation": if (field.text.angle.rem_euclid(180.0) - 90.0).abs() < 1e-9 { "vertical" } else { "horizontal" },
        "h_align": align_h(effective_horiz(field, owner)),
        "v_align": align_v(effective_vert(field, owner)),
        "x": i64::from(at.x) * 100,
        "y": i64::from(at.y) * 100,
    })
}

fn rows(item: &SchItem, path: &KiidPath, lib: Option<&LibSymbol>) -> Vec<Value> {
    match item {
        SchItem::Symbol(symbol) => {
            let owner = Owner { position: symbol.position, transform: symbol.transform };
            let view = lib.map(SymbolView::of).filter(SymbolView::is_multi_unit);
            symbol
                .fields
                .iter()
                .map(|field| {
                    let text = if field.id == FieldId::Reference { symbol_ref(symbol, path) } else { field.text.text.clone() };
                    let mut row = row(field, FieldParent::Symbol, text, &owner, field_drawn_pos(symbol, field.text.pos));
                    if let (FieldId::Reference, Some(view)) = (field.id, &view) {
                        let unit = symbol.instance(path).map_or(symbol.unit, |instance| instance.unit);
                        row["units"] = (1..=view.unit_count).map(|unit| view.unit_display_name(unit)).collect();
                        row["unit"] = json!(view.unit_display_name(unit.clamp(1, view.unit_count)));
                    }
                    row
                })
                .collect()
        }
        SchItem::Sheet(sheet) => sheet.fields.iter().map(|field| row(field, FieldParent::Sheet, field.text.text.clone(), &Owner::default(), field.text.pos)).collect(),
        SchItem::Label(label) => {
            let parent = if label.kind == kelvin_engine::sch::label::LabelKind::Global { FieldParent::GlobalLabel } else { FieldParent::Label };
            label.fields.iter().map(|field| row(field, parent, field.text.text.clone(), &Owner::default(), field.text.pos)).collect()
        }
        _ => Vec::new(),
    }
}

pub(crate) fn selected_rows(s: &State, id: Kiid) -> Vec<Value> {
    let (Some(engine), Some(sheets)) = (s.engine.as_ref(), s.sheets.as_ref()) else { return Vec::new() };
    let Some(schematic) = engine.design().schematic.as_ref() else { return Vec::new() };
    let path = &schematic.hierarchy[sheets.current].path;
    let design = engine.design();
    let Some(item) = sheets.screen(schematic).items.iter().find(|item| item.uuid() == id) else { return Vec::new() };
    let lib = match item {
        SchItem::Symbol(symbol) => sheets.screen(schematic).lib_symbols.get(&symbol.sch_symbol_library_name()),
        _ => None,
    };
    let mut rows = rows(item, path, lib);
    if let SchItem::Symbol(symbol) = item {
        let owner = Owner { position: symbol.position, transform: symbol.transform };
        for (name, visible) in design.drawing.template_field_names.iter().filter(|(name, _)| symbol.fields.iter().all(|field| field.display_name() != *name)) {
            let mut field = Field::new(FieldId::User, name, symbol.next_field_ordinal());
            field.text.size.x = design.drawing.default_text_size;
            field.text.size.y = design.drawing.default_text_size;
            field.text.visible = *visible;
            rows.push(row(&field, FieldParent::Symbol, String::new(), &owner, symbol.position));
        }
    }
    rows
}

pub fn open(s: &mut State) {
    let ids = s.shown_selection();
    if let [id] = ids.as_slice()
        && let Some((owner, _)) = crate::shell::tools::owner_of_field(s, *id)
    {
        s.set_selection([owner].into_iter().collect());
        open(s);
        s.set_selection([*id].into_iter().collect());
        return;
    }
    let [id] = ids.as_slice() else {
        s.say(Kind::Refusal { near: None }, FIELD_PROPERTIES.title, "Select one symbol, sheet or label first.");
        return;
    };
    if selected_rows(s, *id).is_empty() {
        s.say(Kind::Refusal { near: None }, FIELD_PROPERTIES.title, "The selected item has no fields.");
        return;
    }
    crate::dialogs::open(s, if is_symbol(s, *id) { &FIELD_PROPERTIES } else { &ITEM_FIELD_PROPERTIES });
}

fn is_symbol(s: &State, id: Kiid) -> bool {
    s.engine.as_ref().and_then(|engine| engine.design().schematic.as_ref()).is_some_and(|schematic| {
        s.sheets.as_ref().is_some_and(|sheets| sheets.screen(schematic).items.iter().any(|item| item.uuid() == id && matches!(item, SchItem::Symbol(_))))
    })
}

pub fn open_field(s: &mut State, name: &str) {
    open(s);
    if s.palette.form.is_some() {
        reload(s, Some(name));
    }
}

fn load(s: &State, form: &mut Form) {
    let Some(id) = form.ids.first().and_then(|id| Kiid::parse(id)) else { return };
    let rows = selected_rows(s, id);
    let shown = |name: &str| rows.iter().find(|row| row["name"].as_str() == Some(name)).and_then(|row| row["text"].as_str()).unwrap_or_default();
    form.subject = subject_line([shown("Reference"), shown("Value")]);
    let names: Vec<String> = rows.iter().filter_map(|row| row["name"].as_str()).map(str::to_owned).collect();
    if let Some(field) = form.fields.iter_mut().find(|field| field.def.name == "field") {
        field.set_choices(&names, (!names.is_empty()).then_some(0));
    }
    form.pool = rows.iter().map(Value::to_string).collect();
    changed(form, "field");
}

fn reload(s: &mut State, pick: Option<&str>) {
    let Some(mut form) = s.palette.form.take() else { return };
    load(s, &mut form);
    if let Some(name) = pick {
        form.choose("field", name);
        changed(&mut form, "field");
    }
    s.palette.form = Some(form);
}

fn add_field(s: &mut State) {
    let Some(id) = s.palette.form.as_ref().and_then(|form| form.ids.first().cloned()) else { return };
    let known = s.palette.form.as_ref().map_or(0, |form| form.pool.len());
    s.engine_call(Call { command: "symbol.field_add".into(), args: json!({ "id": id }) });
    let added = Kiid::parse(&id).and_then(|id| {
        let rows = selected_rows(s, id);
        if is_symbol(s, id) { Some(format!("Field{known}")) } else { rows.last().and_then(|row| row["name"].as_str()).map(str::to_owned) }
    });
    reload(s, added.as_deref());
}

fn delete_field(s: &mut State) {
    let Some(form) = s.palette.form.as_ref() else { return };
    let (Some(id), field) = (form.ids.first().cloned(), text(&form.values(), "field").to_owned()) else { return };
    s.engine_call(Call { command: "symbol.field_delete".into(), args: json!({ "id": id, "field": field }) });
    reload(s, None);
}

fn choose_footprint(s: &mut State) {
    let Some(form) = s.palette.form.as_ref() else { return };
    if text(&form.values(), "field") != "Footprint" {
        s.say(Kind::Refusal { near: None }, "Not the Footprint field", "Choose the Footprint field, then choose a footprint for it.");
        return;
    }
    crate::shell::chooser::open_for_field(s, "text");
}

fn move_up(s: &mut State) {
    move_field(s, "up");
}

fn move_down(s: &mut State) {
    move_field(s, "down");
}

fn move_field(s: &mut State, direction: &str) {
    let Some(form) = s.palette.form.as_ref() else { return };
    let (Some(id), field) = (form.ids.first().cloned(), text(&form.values(), "field").to_owned()) else { return };
    s.engine_call(Call { command: "symbol.field_move".into(), args: json!({ "id": id, "field": field, "direction": direction }) });
    reload(s, Some(&field));
}

fn changed(form: &mut Form, name: &str) {
    if name != "field" {
        return;
    }
    let values = form.values();
    let chosen = text(&values, "field").to_owned();
    let Some(row) = form.pool.iter().filter_map(|row| serde_json::from_str::<Value>(row).ok()).find(|row| row["name"] == chosen.as_str()) else { return };
    let string = |key: &str| row[key].as_str().unwrap_or_default().to_owned();
    let units: Vec<String> = row["units"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
    if let Some(field) = form.fields.iter_mut().find(|field| field.def.name == "unit") {
        field.set_choices(&units, (!units.is_empty()).then_some(0));
    }
    form.choose("unit", &string("unit"));
    for key in ["text", "font", "color"] {
        form.fill(key, &string(key));
    }
    if let Some(field) = form.fields.iter_mut().find(|field| field.def.name == "text") {
        field.read_only = is_generated_field(&chosen);
    }
    for key in ["size", "x", "y"] {
        form.fill_length(key, row[key].as_i64().unwrap_or_default());
    }
    for key in ["visible", "show_name", "can_autoplace", "private", "bold", "italic"] {
        form.toggle(key, row[key].as_bool().unwrap_or_default());
    }
    for key in ["orientation", "h_align", "v_align"] {
        form.choose(key, &string(key));
    }
}

fn check(values: &Values) -> Option<(&'static str, String)> {
    (text(values, "field") == "Sheetfile").then(|| ("field", "The sheet file can only be modified in the Sheet Properties.".to_owned()))
}

fn args(values: &Values, form: &Form) -> Values {
    let mut args = Values::new();
    if let Some(id) = form.ids.first() {
        args.insert("id".into(), json!(id));
    }
    args.insert("field".into(), json!(text(values, "field")));
    args.insert("text".into(), json!(escape_string(text(values, "text"), EscapeContext::QuotedStr)));
    args.extend(given(values, ["visible", "show_name", "can_autoplace", "private", "bold", "italic"]));
    for name in ["font", "color", "size", "orientation", "h_align", "v_align"] {
        if let Some(value) = values.get(name).filter(|value| !value.is_null()) {
            args.insert(name.into(), value.clone());
        }
    }
    let unit = text(values, "unit");
    let at = form.fields.iter().find(|field| field.def.name == "unit").and_then(|field| field.choices().iter().position(|choice| choice.as_str() == Some(unit)));
    let present = form.pool.iter().filter_map(|row| serde_json::from_str::<Value>(row).ok()).find(|row| row["name"] == "Reference").and_then(|row| row["unit"].as_str().map(str::to_owned));
    if let (Some(at), "Reference") = (at, text(values, "field"))
        && present.as_deref() != Some(unit)
    {
        args.insert("unit".into(), json!(at + 1));
    }
    if let (Some(x), Some(y)) = (values.get("x").and_then(Value::as_i64), values.get("y").and_then(Value::as_i64)) {
        args.insert("at".into(), json!([x, y]));
    }
    args
}

pub fn scene(s: &mut State) {
    s.set_view(crate::shell::View::Schematic);
    let symbol = s.engine.as_ref().and_then(|engine| {
        let schematic = engine.design().schematic.as_ref()?;
        s.sheets.as_ref()?.screen(schematic).items.iter().find_map(|item| if let SchItem::Symbol(symbol) = item { Some(symbol.uuid) } else { None })
    });
    s.set_selection(symbol.into_iter().collect());
    open(s);
    if let Some(form) = s.palette.form.as_mut() {
        form.choose("field", "Value");
        changed(form, "field");
    }
}

pub fn scene_unit(s: &mut State) {
    s.set_view(crate::shell::View::Schematic);
    let symbol = s.engine.as_ref().and_then(|engine| {
        let schematic = engine.design().schematic.as_ref()?;
        let screen = s.sheets.as_ref()?.screen(schematic);
        screen.items.iter().find_map(|item| match item {
            SchItem::Symbol(symbol) if screen.lib_symbols.get(&symbol.sch_symbol_library_name()).is_some_and(|lib| lib.unit_count > 1) => Some(symbol.uuid),
            _ => None,
        })
    });
    s.set_selection(symbol.into_iter().collect());
    open(s);
}

pub fn scene_footprint_chooser(s: &mut State) {
    scene(s);
    if let Some(form) = s.palette.form.as_mut() {
        form.choose("field", "Footprint");
        changed(form, "field");
    }
    choose_footprint(s);
    if let Some(chooser) = s.chooser.as_mut() {
        chooser.filter = rune::TextEdit::new("R_0603");
    }
    crate::shell::chooser::search_again(s);
}
