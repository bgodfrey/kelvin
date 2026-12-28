
use kelvin_engine::core::{args::schema, ArgDef, Call, CommandDef, CommandError, Diff, find_command};
use kelvin_engine::properties::CoordType;
use kelvin_engine::settings::color4d::{COLOR_REFS, Color4d, NBCOLORS};
use kelvin_engine::settings::footprint_editor_settings::new_footprint_editor_settings;
use rune::{Color, Cursor, El, Key, TextEdit, col, edit_access, el, row, text, text_input};
use serde_json::{Map, Value, json};

use super::super::dialog_shell::{Primary, Spec, dialog_with};
use super::form_footer::{footer, primary_of};
use super::form_import::{self, ImportDraft};
use super::form_alternates::{self, AlternatesDraft};
use super::form_table::{self, TableDraft};
use super::{form_apply, form_export};
pub use super::form_job::*;
pub use super::form_report::Details;
use super::form_report::with_report;
use super::super::model::{Units, field_angle, field_length};
pub(crate) use super::super::model::{delay_ps, length_nm};
use super::super::origin::OriginTransforms;
use super::super::{PREVIEW, State, View, parts};
use kelvin_app::canvas::CANVAS_MARK;
use crate::dialogs::{Dialog, Picker, Values};
use crate::theme::{Colors, motion, radius, space, text as ty};

mod fields;

pub(super) const FIELD_H: f32 = 32.0;
pub(super) const DIALOG_LABEL_W: f32 = 190.0;
const DIALOG_INPUT_W: f32 = 180.0;
const DIALOG_INLINE_W: f32 = 84.0;

pub enum Input {
    Text(TextEdit),
    Toggle(Option<bool>),
    Choice(Option<usize>),
    Many(Vec<bool>),
}

pub struct Field {
    pub def: &'static ArgDef,
    schema: Value,
    pub input: Input,
    pub error: Option<String>,
    pub label: String,
    pub(crate) choice_labels: Vec<String>,
    pub(super) follows: Vec<(&'static str, Vec<String>)>,
    pub hint: Option<String>,
    pub unit_text: Option<&'static str>,
    pub picks: Vec<Pick>,
    pub pick_empty: &'static str,
    pub picks_shown: usize,
    pub source: Option<Pick>,
    pub by_label: bool,
    selected_pick: Option<usize>,
    pub movable: bool,
    pub layer_commands: bool,
    pub swatch: bool,
    pub browse: bool,
    pub three_state: bool,
    pub read_only: bool,
    pub(crate) coordinate: Option<(OriginTransforms, CoordType)>,
    pub(super) named: super::form_names::Named,
}

pub struct Pick {
    pub value: String,
    pub label: String,
    pub color: Option<Color>,
}

impl Pick {
    fn same(word: String) -> Pick {
        Pick { label: word.clone(), value: word, color: None }
    }
}

pub enum Outcome {
    Missing(Vec<String>),
    Preview(Diff),
    Ready(String),
    Invalid,
    Failed(String),
}

pub struct Creating {
    pub command: &'static str,
    pub base: Value,
    pub layer: kelvin_engine::pcb::layer::PcbLayerId,
    pub net: i32,
    pub flat: bool,
}

pub struct Form {
    pub name: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub fields: Vec<Field>,
    pub units: Units,
    pub outcome: Outcome,
    pub dialog: Option<&'static Dialog>,
    pub ids: Vec<String>,
    pub document: Option<String>,
    pub page: Option<String>,
    pub export: Option<Box<Export>>,
    pub import: Option<Box<ImportDraft>>,
    pub table: Option<Box<TableDraft>>,
    pub alternates: Option<Box<AlternatesDraft>>,
    pub creating: Option<Box<Creating>>,
    pub messages: Vec<(String, String)>,
    pub summary: Option<String>,
    pub pool: Vec<String>,
    pub filter: usize,
    pub changed: Option<usize>,
    pub cursor: Option<usize>,
    pub rows: Vec<usize>,
    pub zone_names: std::collections::BTreeMap<usize, (String, TextEdit)>,
    pub picker: Option<usize>,
    pub details: Option<Box<Details>>,
    pub targets: Vec<(String, [i64; 2], Vec<String>)>,
    pub checker: Option<Box<Checker>>,
    pub own_steps: Vec<(usize, usize)>,
    pub applying: bool,
    pub subject: String,
    pub effect: bool,
    pub help: Option<crate::syntax_help::Document>,
}

#[derive(Default)]
pub struct Checker {
    pub excluded: Vec<String>,
    pub selected: Option<String>,
    pub descriptions: Vec<(String, Vec<String>)>,
    pub removed: Option<crate::dialogs::pcb::footprint_checker::Removed>,
}

fn friendly_label(name: &str) -> String {
    match name {
        "ids" => "Items".to_owned(),
        "id" => "Item".to_owned(),
        "dx" => "X offset".to_owned(),
        "dy" => "Y offset".to_owned(),
        _ => {
            let spaced = name.replace('_', " ");
            let mut letters = spaced.chars();
            letters.next().map_or(String::new(), |first| first.to_uppercase().chain(letters).collect())
        }
    }
}

impl Field {
    fn has_picker(&self) -> bool {
        !self.pick_empty.is_empty() || !self.picks.is_empty()
    }

    pub(super) fn new(def: &'static ArgDef, schema: Value) -> Field {
        let default: Option<Value> = def.default.and_then(|d| serde_json::from_str(d).ok());
        let mut field = Field { def, schema, input: Input::Toggle(None), error: None, label: friendly_label(def.name), choice_labels: Vec::new(), follows: Vec::new(), hint: None, unit_text: None, picks: Vec::new(), pick_empty: "", picks_shown: PICKS_SHOWN, source: None, by_label: false, selected_pick: None, movable: false, layer_commands: false, swatch: false, browse: false, three_state: false, read_only: false, coordinate: None, named: Vec::new() };
        field.input = if field.kind() == Some("boolean") {
            Input::Toggle(default.and_then(|d| d.as_bool()).or(def.required.then_some(false)))
        } else if !field.choices().is_empty() {
            Input::Choice(default.and_then(|d| field.choices().iter().position(|c| *c == d)))
        } else {
            Input::Text(TextEdit::new(""))
        };
        field
    }

    pub(super) fn set_many(&mut self, picks: Vec<Pick>, ticked: Vec<bool>) {
        self.picks = picks;
        self.input = Input::Many(ticked);
    }

    pub(crate) fn set_layer_names(&mut self, layers: &[kelvin_engine::pcb::layer::PcbLayerId], board: &kelvin_engine::pcb::board::Board) {
        self.named = layers.iter().map(|&layer| (layer.name(), crate::shell::names::layer_name(board, layer))).collect();
    }

    pub(crate) fn set_choices(&mut self, values: &[String], chosen: Option<usize>) {
        self.schema = json!({ "type": "string", "enum": values });
        self.input = Input::Choice(chosen);
    }

    fn set_text(&mut self, value: &str) -> bool {
        let Input::Text(edit) = &mut self.input else { return false };
        self.selected_pick = if self.by_label { self.picks.iter().position(|pick| pick.value == value) } else { None };
        *edit = TextEdit::new(self.selected_pick.map_or(value, |at| self.picks[at].label.as_str()));
        true
    }

    fn kind(&self) -> Option<&str> {
        self.schema.get("type").and_then(Value::as_str)
    }

    pub(crate) fn choices(&self) -> &[Value] {
        self.schema.get("enum").and_then(Value::as_array).map_or(&[], Vec::as_slice)
    }

    fn is_length(&self) -> bool {
        self.kind() == Some("integer") && self.def.description.contains("nanometre")
    }

    fn holds_ids(&self) -> bool {
        self.schema.pointer("/items/format").and_then(Value::as_str) == Some("uuid")
    }

    fn holds_points(&self) -> bool {
        is_point_list(&self.schema) || self.schema.get("items").is_some_and(is_point_list)
    }

    pub fn unit(&self, units: Units) -> Option<&'static str> {
        if let Some(unit) = self.unit_text {
            return Some(unit);
        }
        if self.is_length() || self.holds_points() || matches!(self.def.name, "hatch_offsets" | "primitives") {
            Some(units.short_name())
        } else if self.def.name == "min_island_area" {
            Some(super::super::model::area_unit(units.eda()))
        } else if self.kind() == Some("number") && self.def.description.contains("degrees") {
            Some("°")
        } else if matches!(self.kind(), Some("integer" | "number")) && self.def.description.contains("percent") {
            Some("%")
        } else {
            None
        }
    }

    fn is_number(&self) -> bool {
        matches!(self.kind(), Some("integer" | "number"))
    }

    fn note(&self, units: Units) -> String {
        match self.unit(units) {
            Some(unit) => self.def.description.replace("nanometres", unit),
            None => self.def.description.to_owned(),
        }
    }

    fn placeholder(&self, units: Units) -> String {
        let default: Option<Value> = self.def.default.and_then(|d| serde_json::from_str(d).ok());
        match (default, self.is_length()) {
            (Some(Value::Number(n)), true) => n.as_i64().map_or_else(|| n.to_string(), |nm| field_length(nm, units)),
            (Some(Value::String(text)), _) => text,
            (Some(Value::Null) | None, _) => self.hint().to_owned(),
            (Some(value), _) => value.to_string(),
        }
    }

    fn hint(&self) -> &'static str {
        if self.holds_ids() {
            "Ids, separated by commas"
        } else if self.schema.pointer("/items/type").and_then(Value::as_str) == Some("string") {
            "Separated by commas"
        } else if self.schema.pointer("/items/items").is_some_and(is_point_list) {
            "x, y; x, y; \u{2026}"
        } else if is_point_list(&self.schema) && self.schema.get("maxItems") == Some(&Value::from(2)) {
            "x, y"
        } else if is_point_list(&self.schema) {
            "x1, y1, x2, y2"
        } else if self.schema.get("oneOf").is_some() {
            "x, y or REF:PIN"
        } else {
            ""
        }
    }

    fn internal(&self, value: Value) -> Value {
        match (self.coordinate, value.as_f64()) {
            (Some((origin, coord)), Some(shown)) if self.is_length() => Value::from(origin.from_display(shown, coord).round() as i64),
            _ => value,
        }
    }

    pub(super) fn value(&self, units: Units) -> Option<Value> {
        match &self.input {
            Input::Toggle(on) => on.map(Value::Bool),
            Input::Choice(index) => index.map(|i| self.choices()[i].clone()),
            Input::Many(ticked) => Some(Value::Array(self.picks.iter().zip(ticked).filter(|(_, on)| **on).map(|(pick, _)| Value::String(pick.value.clone())).collect())),
            Input::Text(edit) => {
                let mapped;
                let mut raw = edit.text.trim();
                if !self.named.is_empty() {
                    mapped = super::form_names::ids_of(&self.named, raw);
                    raw = &mapped;
                }
                if self.by_label {
                    let selected = self.selected_pick.and_then(|at| self.picks.get(at)).filter(|pick| pick.label == raw);
                    if let Some(pick) = selected.or_else(|| self.picks.iter().find(|pick| pick.label == raw)) {
                        return Some(Value::String(pick.value.clone()));
                    }
                }
                (!raw.is_empty()).then(|| self.internal(convert(&self.schema, raw, self.is_length(), units)))
            }
        }
    }
}

fn is_point_list(schema: &Value) -> bool {
    schema.get("type").and_then(Value::as_str) == Some("array") && schema.pointer("/items/type").and_then(Value::as_str) == Some("integer")
}

fn trim_zeros(number: &str) -> String {
    if number.contains('.') { number.trim_end_matches('0').trim_end_matches('.').to_owned() } else { number.to_owned() }
}

fn numbers(raw: &str, units: Units) -> Option<Value> {
    raw.split([',', ' ']).filter(|part| !part.trim().is_empty()).map(|part| length_nm(part.trim(), units).map(Value::from)).collect::<Option<Vec<_>>>().map(Value::Array)
}

fn convert(schema: &Value, raw: &str, is_length: bool, units: Units) -> Value {
    let text = || Value::String(raw.to_owned());
    if let Some(alternatives) = schema.get("oneOf").and_then(Value::as_array) {
        let as_point = alternatives.iter().any(is_point_list).then(|| numbers(raw, units)).flatten();
        return as_point.unwrap_or_else(text);
    }
    match schema.get("type").and_then(Value::as_str) {
        Some("string") => text(),
        Some("boolean") => match raw {
            "true" | "yes" | "on" => Value::Bool(true),
            "false" | "no" | "off" => Value::Bool(false),
            _ => text(),
        },
        Some("integer") if is_length => length_nm(raw, units).map_or_else(text, Value::from),
        Some("integer" | "number") => serde_json::from_str::<Value>(raw).ok().filter(Value::is_number).unwrap_or_else(text),
        Some("array") if schema.pointer("/items/format").and_then(Value::as_str) == Some("uuid") => {
            Value::Array(raw.split([',', ' ', ';']).filter(|id| !id.is_empty()).map(|id| Value::String(id.to_owned())).collect())
        }
        Some("array") if schema.pointer("/items/type").and_then(Value::as_str) == Some("string") && !raw.starts_with('[') => {
            Value::Array(raw.split(',').map(str::trim).filter(|part| !part.is_empty()).map(|part| Value::String(part.to_owned())).collect())
        }
        Some("array") if is_point_list(schema) => numbers(raw, units).unwrap_or_else(text),
        Some("array") if schema.get("items").is_some_and(|items| is_point_list(items) || items.get("oneOf").is_some()) => {
            let items = &schema["items"];
            Value::Array(raw.split(';').filter(|part| !part.trim().is_empty()).map(|part| convert(items, part.trim(), false, units)).collect())
        }
        _ => serde_json::from_str(raw).unwrap_or_else(|_| text()),
    }
}

fn apply_editing_options(s: &State, command: &str, fields: &mut [Field]) {
    let field = |name: &str, fields: &mut [Field]| fields.iter_mut().position(|f| f.def.name == name);
    match command {
        "board_item.rotate" => {
            let decidegrees = if s.ui.view == View::Footprint { crate::dialogs::app_settings(new_footprint_editor_settings).editing_rotation_angle } else { s.ui.pcbnew.editing_rotation_angle };
            if let Some(at) = field("angle", fields)
                && let Input::Text(edit) = &mut fields[at].input
            {
                *edit = TextEdit::new(field_angle(f64::from(decidegrees) / 10.0));
            }
        }
        "board_item.set_vertices" => {
            let units = s.doc.cursor.units;
            let id = s.shown_selection().iter().next().map(ToString::to_string);
            let listed = id.and_then(|id| s.engine.as_ref()?.query("board_item.vertices", &serde_json::json!({ "id": id })).ok());
            let text = listed.and_then(|listed| {
                let vertices = listed["vertices"].as_array()?;
                let at = |value: &Value| trim_zeros(&field_length(value.as_i64().unwrap_or(0), units));
                Some(vertices.iter().filter_map(|vertex| Some(format!("{}, {}", at(&vertex[0]), at(&vertex[1])))).collect::<Vec<_>>().join("; "))
            });
            if let (Some(text), Some(at)) = (text, field("vertices", fields))
                && let Input::Text(edit) = &mut fields[at].input
            {
                *edit = TextEdit::new(&text);
            }
        }
        "board_item.flip" => {
            let direction = if s.ui.pcbnew.editing_flip_left_right { "left_right" } else { "top_bottom" };
            if let Some(at) = field("direction", fields) {
                let position = fields[at].choices().iter().position(|choice| choice == direction);
                fields[at].input = Input::Choice(position);
            }
        }
        "item.autoplace_fields" => {
            let settings = &s.ui.eeschema;
            for (name, on) in [("allow_rejustify", settings.autoplace_fields_allow_rejustify), ("align_to_grid", settings.autoplace_fields_align_to_grid)] {
                if let Some(at) = field(name, fields) {
                    fields[at].input = Input::Toggle(Some(on));
                }
            }
        }
        "item.repeat" => {
            let settings = &s.ui.eeschema;
            let units = s.doc.cursor.units;
            let offset = |mils: i32| trim_zeros(&field_length(i64::from(mils) * 25_400, units));
            let seeds = [("dx", offset(settings.drawing_default_repeat_offset_x)), ("dy", offset(settings.drawing_default_repeat_offset_y)), ("increment", settings.drawing_repeat_label_increment.to_string())];
            for (name, text) in seeds {
                if let Some(at) = field(name, fields)
                    && let Input::Text(edit) = &mut fields[at].input
                {
                    *edit = TextEdit::new(&text);
                }
            }
        }
        _ => {}
    }
}

impl Form {
    pub fn new(s: &State, command: &'static CommandDef) -> Form {
        let properties = schema(command.args)["properties"].clone();
        let units = s.doc.cursor.units;
        let selected: Vec<String> = s.shown_selection().iter().map(ToString::to_string).collect();
        let open_symbol = if s.ui.view == View::Symbol { s.symbol_editor.open.as_deref().and_then(|lib_id| lib_id.split_once(':')) } else { None };
        let mut fields: Vec<Field> = command
            .args
            .iter()
            .map(|def| {
                let mut field = Field::new(def, properties[def.name].clone());
                let prefill = match (def.name, field.kind(), field.holds_ids()) {
                    (_, Some("array"), true) => selected.join(", "),
                    (_, Some("string"), _) if field.schema.get("format").is_some() && selected.len() == 1 => selected[0].clone(),
                    ("document", Some("string"), _) if command.name.starts_with("board.add_") => s.footprint_editor.open.clone().filter(|_| s.ui.view == View::Footprint).unwrap_or_default(),
                    ("document", Some("string"), _) => current_document(s).unwrap_or_default(),
                    ("library", Some("string"), _) if open_symbol.is_some() => open_symbol.map_or("", |(nickname, _)| nickname).to_owned(),
                    ("symbol", Some("string"), _) if open_symbol.is_some() => open_symbol.map_or("", |(_, name)| name).to_owned(),
                    _ => String::new(),
                };
                let ids = field.holds_ids() || (field.kind() == Some("string") && field.schema.get("format").and_then(Value::as_str) == Some("uuid"));
                if ids && !selected.is_empty() && prefill == selected.join(", ") {
                    field.named = super::form_names::named_selection(s, &selected);
                    if let Input::Text(edit) = &mut field.input {
                        *edit = TextEdit::new(super::form_names::shown(&field.named));
                    }
                } else if let Input::Text(edit) = &mut field.input {
                    *edit = TextEdit::new(&prefill);
                }
                field
            })
            .collect();
        if command.name == "board.add_microwave_polygon" && let Some(at) = fields.iter().position(|f| f.def.name == "at") {
            use kelvin_engine::core::ArgKind;
            static XY: [ArgDef; 2] = [
                ArgDef::new("x", ArgKind::Integer, "A length in nanometres.").default("0"),
                ArgDef::new("y", ArgKind::Integer, "A length in nanometres.").default("0"),
            ];
            static WIDTH: ArgDef = ArgDef::new("track_width", ArgKind::Integer, "Pad width in nanometres.");
            if let Some(width) = fields.iter_mut().find(|f| f.def.name == WIDTH.name) {
                width.def = &WIDTH;
            }
            let properties = schema(&XY);
            fields.splice(at..=at, XY.iter().map(|def| {
                let mut field = Field::new(def, properties["properties"][def.name].clone());
                field.input = Input::Text(TextEdit::new("0"));
                field
            }));
        }
        apply_editing_options(s, command.name, &mut fields);
        form_apply::write_on_apply(command.name, &mut fields);
        Form { import: form_import::ImportDraft::for_command(s, command.name), ..Form::with_fields(command.name, command.title, command.description, fields, units) }
    }

    pub(super) fn with_fields(name: &'static str, title: &'static str, description: &'static str, fields: Vec<Field>, units: Units) -> Form {
        Form {
            name,
            title,
            description,
            fields,
            units,
            outcome: Outcome::Missing(Vec::new()),
            dialog: None,
            ids: Vec::new(),
            document: None,
            page: None,
            export: None,
            import: None,
            table: None,
            alternates: None,
            creating: None,
            messages: Vec::new(),
            summary: None,
            pool: Vec::new(),
            filter: 0,
            changed: None,
            cursor: None,
            rows: Vec::new(),
            zone_names: Default::default(),
            picker: None,
            details: None,
            targets: Vec::new(),
            checker: None,
            own_steps: Vec::new(),
            applying: false,
            subject: String::new(),
            effect: true,
            help: None,
        }
    }

    pub fn retranslate(&mut self, s: &State) {
        let Some(dialog) = self.dialog else { return };
        for (field, control) in self.fields.iter_mut().zip(dialog.controls) {
            field.label = s.tr(control.label).to_owned();
            field.choice_labels = control.choices.iter().map(|choice| s.tr(choice).to_owned()).collect();
        }
    }

    pub fn of_dialog(s: &State, dialog: &'static Dialog) -> Option<Form> {
        let (name, title, description) = match find_command(dialog.command) {
            Some(command) => (command.name, command.title, command.description),
            None => match kelvin_engine::core::find_route_step(dialog.command) {
                Some(step) => (step.name, step.title, step.description),
                None => {
                    let query = kelvin_engine::core::find_query(dialog.command)?;
                    (query.name, query.title, query.description)
                }
            },
        };
        let units = s.doc.cursor.units;
        let fields = dialog
            .controls
            .iter()
            .map(|control| {
                let schema = schema(std::slice::from_ref(&control.def))["properties"][control.def.name].clone();
                let mut field = Field::new(&control.def, schema);
                field.label = s.tr(control.label).to_owned();
                field.choice_labels = control.choices.iter().map(|choice| s.tr(choice).to_owned()).collect();
                field.three_state = control.three_state;
                field.read_only = control.read_only;
                field.coordinate = (control.coord != CoordType::NotACoord).then(|| (s.display_origin_transforms(), control.coord));
                field.source = control.source.and_then(|slot| {
                    let copper: Vec<_> = s.shown_layers().iter().filter(|layer| kelvin_engine::settings::layer_id::is_copper_layer(i32::from(layer.id.0))).collect();
                    let layer = if slot == 31 { copper.last() } else if slot + 1 < copper.len() { copper.get(slot) } else { None }?;
                    Some(Pick { value: layer.name.clone(), label: layer.name.clone(), color: Some(s.layer_color(layer.id)) })
                });
                if let Some(row) = control.row {
                    field.source = s.shown_layers().get(row).map(|layer| Pick { value: layer.name.clone(), label: layer.name.clone(), color: Some(s.layer_color(layer.id)) });
                }
                if let Some(zone) = control.zone {
                    field.source = crate::dialogs::pcb::zone_manager_pick(s, zone);
                }
                match control.picker {
                    Picker::None => {}
                    Picker::Layer(any) => {
                        field.pick_empty = any;
                        field.picks = s.shown_layers().iter().map(|layer| Pick { value: layer.name.clone(), label: layer.name.clone(), color: Some(s.layer_color(layer.id)) }).collect();
                    }
                    Picker::Copper(stay) => {
                        field.pick_empty = stay;
                        field.picks = s
                            .doc
                            .layers
                            .iter()
                            .filter(|layer| kelvin_engine::settings::layer_id::is_copper_layer(i32::from(layer.id.0)))
                            .map(|layer| Pick { value: layer.name.clone(), label: layer.name.clone(), color: Some(s.layer_color(layer.id)) })
                            .collect();
                    }
                    Picker::NonCopper(none) => {
                        field.pick_empty = none;
                        field.picks = s
                            .doc
                            .layers
                            .iter()
                            .filter(|layer| !kelvin_engine::settings::layer_id::is_copper_layer(i32::from(layer.id.0)))
                            .map(|layer| Pick { value: layer.name.clone(), label: layer.name.clone(), color: Some(s.layer_color(layer.id)) })
                            .collect();
                    }
                    Picker::Net(any) => {
                        field.by_label = true;
                        field.pick_empty = any;
                        let mut nets: Vec<_> = s.doc.nets.iter().filter(|net| !net.name.is_empty()).collect();
                        nets.sort_by_key(|net| net.label().to_lowercase());
                        field.picks = nets.into_iter().map(|net| Pick { value: net.name.clone(), label: net.label(), color: None }).collect();
                    }
                    Picker::NetClass(any) => {
                        field.pick_empty = any;
                        let classes: std::collections::BTreeSet<_> = s.doc.nets.iter().map(|net| net.class.clone()).collect();
                        field.picks = classes.into_iter().map(Pick::same).collect();
                    }
                    Picker::Sheets(none) => {
                        field.pick_empty = none;
                        let board = s.board();
                        let names: std::collections::BTreeSet<_> = board.into_iter().flat_map(|board| board.footprints.iter().map(|footprint| footprint.sheetname.clone())).filter(|name| !name.is_empty()).collect();
                        field.picks = names.into_iter().map(Pick::same).collect();
                    }
                    Picker::ComponentClasses(none) => {
                        field.pick_empty = none;
                        let listed = s.engine.as_ref().and_then(|engine| engine.query("board.rule_area_sources", &serde_json::json!({})).ok());
                        let names: std::collections::BTreeSet<String> = listed.iter().flat_map(|listed| listed["sources"].as_array().into_iter().flatten()).filter(|source| source["kind"] == "component_class").filter_map(|source| source["key"].as_str().map(str::to_owned)).collect();
                        field.picks = names.into_iter().map(Pick::same).collect();
                    }
                    Picker::Groups(none) => {
                        field.pick_empty = none;
                        let board = s.board();
                        let names: std::collections::BTreeSet<_> = board.into_iter().flat_map(|board| board.groups.iter().map(|group| group.name.clone())).filter(|name| !name.is_empty()).collect();
                        field.picks = names.into_iter().map(Pick::same).collect();
                    }
                    Picker::Footprints(none) => {
                        field.pick_empty = none;
                        field.by_label = true;
                        let board = s.board();
                        let mut footprints: Vec<_> = board.into_iter().flat_map(|board| board.footprints.iter()).collect();
                        footprints.sort_by(|left, right| left.reference().cmp(right.reference()));
                        field.picks = footprints.into_iter().map(|footprint| Pick { label: format!("{}  {}", footprint.reference(), footprint.value()), value: footprint.uuid.to_string(), color: None }).collect();
                    }
                    Picker::References => {
                        let board = s.board();
                        let mut footprints: Vec<_> = board.into_iter().flat_map(|board| board.footprints.iter()).collect();
                        footprints.sort_by(|left, right| left.reference().cmp(right.reference()));
                        field.picks = footprints.into_iter().map(|footprint| Pick { label: format!("{}  {}", footprint.reference(), footprint.value()), value: footprint.reference().to_owned(), color: None }).collect();
                    }
                    Picker::Lengths(presets) => {
                        let mut values: Vec<i32> = presets.iter().copied().chain(s.palette.recent_lengths.get(control.def.name).into_iter().flatten().copied()).collect();
                        values.sort_unstable();
                        values.dedup();
                        field.picks = values
                            .into_iter()
                            .map(|nm| Pick::same(field_length(i64::from(nm), units)))
                            .collect();
                    }
                    Picker::Colors(none) => {
                        field.pick_empty = none;
                        field.swatch = true;
                        field.picks_shown = NBCOLORS as usize + 1;
                        field.picks = std::iter::once(Pick { value: "default".to_owned(), label: "Default".to_owned(), color: None })
                            .chain(COLOR_REFS.iter().map(|entry| Pick { value: format!("#{:02X}{:02X}{:02X}", entry.red, entry.green, entry.blue), label: entry.color_name.to_owned(), color: Some(display_color([f64::from(entry.red) / 255.0, f64::from(entry.green) / 255.0, f64::from(entry.blue) / 255.0, 1.0])) }))
                            .collect();
                    }
                    Picker::DrawingSheets(none) => {
                        field.pick_empty = none;
                        field.browse = true;
                        let mut names: Vec<String> = s.engine.as_ref().and_then(|engine| std::fs::read_dir(&engine.design().dir).ok()).into_iter().flatten().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned()).filter(|name| name.ends_with(".kicad_wks")).collect();
                        names.sort();
                        field.picks = names.into_iter().map(Pick::same).collect();
                    }
                    Picker::LibrarySymbols(none) => {
                        field.pick_empty = none;
                        let names: Vec<String> = s
                            .symbol_library_target()
                            .and_then(|(library, _)| s.engine.as_ref()?.design().library_view(&library).ok().map(|lib| lib.symbols.iter().map(|symbol| kelvin_engine::font::strings::unescape_string(&symbol.name)).collect()))
                            .unwrap_or_default();
                        field.picks = names.into_iter().map(Pick::same).collect();
                    }
                    Picker::Font(none) => {
                        field.pick_empty = none;
                        field.picks = kelvin_engine::font::font_choices(false).into_iter().map(Pick::same).collect();
                    }
                }
                let first = if control.def.default.is_some() { field.placeholder(units) } else { String::new() };
                if let Input::Text(edit) = &mut field.input {
                    *edit = TextEdit::new(&first);
                }
                field
            })
            .collect();
        let ids = s.shown_selection().iter().map(ToString::to_string).collect();
        let (document, page) = sheet_of(s);
        Some(Form { dialog: Some(dialog), ids, document, page, ..Form::with_fields(name, title, description, fields, units) })
    }

    pub fn values(&self) -> Values {
        let first = |f: &Field| f.def.default.and_then(|d| serde_json::from_str(d).ok());
        self.fields.iter().filter_map(|f| Some((f.def.name.to_owned(), f.value(self.units).or_else(|| first(f))?))).collect()
    }

    pub fn saved(&self) -> Values {
        let saved = |f: &Field| match &f.input {
            Input::Text(edit) if f.is_length() => length_nm(edit.text.trim(), self.units).map(Value::from),
            Input::Text(_) if f.by_label => f.value(self.units).or_else(|| Some(Value::String(String::new()))),
            Input::Text(edit) => Some(Value::String(edit.text.clone())),
            Input::Toggle(on) => on.map(Value::Bool),
            Input::Choice(index) => index.map(Value::from),
            Input::Many(_) => f.value(self.units),
        };
        self.fields.iter().filter_map(|f| Some((f.def.name.to_owned(), saved(f)?))).collect()
    }

    pub fn restore(&mut self, saved: &Values) {
        let units = self.units;
        for f in &mut self.fields {
            let (is_length, choices) = (f.is_length(), f.choices().len());
            if let (Input::Many(ticked), Some(Value::Array(names))) = (&mut f.input, saved.get(f.def.name)) {
                for (on, pick) in ticked.iter_mut().zip(&f.picks) {
                    *on = names.iter().any(|name| name.as_str() == Some(pick.value.as_str()));
                }
                continue;
            }
            if !is_length && let Some(Value::String(text)) = saved.get(f.def.name) {
                f.set_text(text);
                continue;
            }
            match (&mut f.input, saved.get(f.def.name)) {
                (Input::Text(edit), Some(Value::Number(n))) if is_length => {
                    if let Some(nm) = n.as_i64() {
                        *edit = TextEdit::new(field_length(nm, units));
                    }
                }
                (Input::Toggle(on), Some(Value::Bool(saved))) => *on = Some(*saved),
                (Input::Choice(index), Some(Value::Number(n))) => {
                    if let Some(i) = n.as_u64().map(|i| i as usize).filter(|&i| i < choices) {
                        *index = Some(i);
                    }
                }
                _ => {}
            }
        }
    }

    pub fn fill_length(&mut self, name: &str, nm: i64) {
        let shown = match self.fields.iter().find(|f| f.def.name == name).and_then(|f| f.coordinate) {
            Some((origin, coord)) => origin.to_display(nm as f64, coord).round() as i64,
            None => nm,
        };
        let text = field_length(shown, self.units);
        self.fill(name, &text);
    }

    pub fn fill_number(&mut self, name: &str, value: f64) {
        self.fill(name, &trim_zeros(&format!("{value:.6}")));
    }

    pub fn fill_angle(&mut self, name: &str, degrees: f64) {
        self.fill(name, &field_angle(degrees));
    }

    pub fn toggle(&mut self, name: &str, on: bool) {
        if let Some(Input::Toggle(state)) = self.fields.iter_mut().find(|f| f.def.name == name).map(|f| &mut f.input) {
            *state = Some(on);
        }
    }

    pub fn set_ticks(&mut self, name: &str, picks: Vec<Pick>, ticked: Vec<bool>) {
        if let Some(field) = self.fields.iter_mut().find(|f| f.def.name == name) {
            field.set_many(picks, ticked);
        }
    }

    pub fn ticks(&self, name: &str) -> Vec<(&str, bool)> {
        let Some(field) = self.fields.iter().find(|f| f.def.name == name) else { return Vec::new() };
        let Input::Many(ticked) = &field.input else { return Vec::new() };
        field.picks.iter().zip(ticked).map(|(pick, on)| (pick.value.as_str(), *on)).collect()
    }

    pub fn tick(&mut self, name: &str, value: &str, on: bool) -> bool {
        let Some(field) = self.fields.iter_mut().find(|f| f.def.name == name) else { return false };
        let Input::Many(ticked) = &mut field.input else { return false };
        let Some(at) = field.picks.iter().position(|pick| pick.value == value) else { return false };
        ticked[at] = on;
        true
    }

    pub fn tick_all(&mut self, name: &str, on: bool) {
        if let Some(Input::Many(ticked)) = self.fields.iter_mut().find(|f| f.def.name == name).map(|f| &mut f.input) {
            ticked.iter_mut().for_each(|tick| *tick = on);
        }
    }

    pub fn choose(&mut self, name: &str, value: &str) {
        if let Some(field) = self.fields.iter_mut().find(|f| f.def.name == name) {
            let at = field.choices().iter().position(|c| c.as_str() == Some(value));
            if let (Input::Choice(index), Some(at)) = (&mut field.input, at) {
                *index = Some(at);
            }
        }
    }

    pub fn fill(&mut self, name: &str, text: &str) -> bool {
        self.fields.iter_mut().find(|f| f.def.name == name).is_some_and(|field| field.set_text(text))
    }

    pub fn call(&self) -> Call {
        let mut args: Map<String, Value> = match self.dialog {
            Some(dialog) => (dialog.args)(&self.values(), self),
            None => self.fields.iter().filter_map(|f| Some((f.def.name.to_owned(), f.value(self.units)?))).collect(),
        };
        super::form_names::clean_net_name(self.name, &mut args);
        if self.name == "board.add_microwave_polygon" {
            let at = ["x", "y"].map(|name| args.remove(name).unwrap_or(Value::from(0)));
            args.insert("at".into(), json!(at));
            return Call { command: self.name.into(), args: Value::Object(args) };
        }
        match &self.creating {
            Some(creating) => {
                args.remove("selection");
                let mut call = creating.base.clone();
                if creating.flat {
                    call.as_object_mut().expect("the base is an object").extend(args);
                } else {
                    call["settings"] = Value::Object(args);
                }
                Call { command: creating.command.to_owned(), args: call }
            }
            None => Call { command: self.name.to_owned(), args: Value::Object(args) },
        }
    }

    fn refusal(&self) -> Option<(usize, String)> {
        let values = self.values();
        let unreadable = self.fields.iter().position(|f| {
            self.dialog.is_none_or(|dialog| (dialog.shown)(&values, f.def.name)) && f.is_number() && matches!(f.value(self.units), Some(Value::String(_)))
        });
        if let Some(i) = unreadable {
            let what = if self.fields[i].is_length() { "Enter a length such as 2.54, 100mil or 1.5in." } else { "The text is not a number." };
            return Some((i, what.to_owned()));
        }
        let (control, message) = (self.dialog?.check)(&values)?;
        Some((self.fields.iter().position(|f| f.def.name == control)?, message))
    }

    pub fn preset_point(&mut self, name: &str, nm: [i64; 2]) {
        let units = self.units;
        let raw = nm.iter().map(|&v| trim_zeros(&field_length(v, units))).collect::<Vec<_>>().join(", ");
        if let Some(Input::Text(edit)) = self.fields.iter_mut().find(|f| f.def.name == name).map(|f| &mut f.input) {
            *edit = TextEdit::new(&raw);
        }
    }

    pub fn preset_choice(&mut self, name: &str, value: &str) {
        if let Some(field) = self.fields.iter_mut().find(|f| f.def.name == name) {
            let index = field.choices().iter().position(|c| c.as_str() == Some(value));
            if let (Input::Choice(chosen), Some(index)) = (&mut field.input, index) {
                *chosen = Some(index);
            }
        }
    }

    pub fn first_focus(&self) -> Option<String> {
        let texts = || self.fields.iter().filter(|f| matches!(f.input, Input::Text(_)));
        let empty = texts().find(|f| f.def.required && f.value(self.units).is_none());
        match (empty, &self.export) {
            (None, Some(_)) => Some("arg-output".to_owned()),
            (empty, _) => empty.or_else(|| texts().next()).map(|f| format!("arg-{}", f.def.name)),
        }
    }

    pub(super) fn missing(&self) -> Vec<String> {
        self.fields.iter().filter(|f| f.def.required && (f.value(self.units).is_none() || matches!(&f.input, Input::Many(ticked) if !ticked.contains(&true)))).map(|f| f.label.clone()).collect()
    }
}

pub use super::form_names::{current_document, sheet_of};

pub fn check(s: &mut State) {
    crate::dialogs::page_settings::draw_preview(s);
    crate::dialogs::pcb::zone_manager::draw_preview(s);
    let (Some(form), Some(engine)) = (s.palette.form.as_mut(), s.engine.as_mut()) else { return };
    let components = &s.doc.components;
    if form.export.is_some() {
        form_export::check(form, engine);
        return;
    }
    for field in &mut form.fields {
        field.error = None;
    }
    form_import::measure(form, engine);
    let missing = form.missing();
    if !missing.is_empty() {
        form.outcome = Outcome::Missing(missing);
        return;
    }
    if let Some((i, message)) = form.refusal() {
        form.fields[i].error = Some(message);
        form.outcome = Outcome::Invalid;
        return;
    }
    if form.dialog.is_some_and(|dialog| dialog.command == "project.remap_symbols") && let Some((_, message)) = form.messages.first() {
        form.outcome = Outcome::Failed(message.clone());
        return;
    }
    form.changed = None;
    form.effect = true;
    let untried = form.dialog.is_some_and(|dialog| dialog.command == "clipboard.paste" || kelvin_engine::core::find_query(dialog.command).is_some());
    if untried || form_apply::searches_long(form.name) || form.creating.as_ref().is_some_and(|creating| creating.command.starts_with("route.") || creating.command == "board.place_tuning_pattern") {
        form.outcome = Outcome::Preview(Diff::default());
        return;
    }
    let mut calls = vec![form.call()];
    calls.extend(crate::dialogs::pcb::zone_manager::renames(form));
    form.outcome = match engine.preview_batch_output(&calls) {
        Ok((diff, output, writes_files)) => {
            form.changed = output.first().and_then(|answer| answer["changed"].as_u64()).map(|n| n as usize);
            form.effect = writes_files || !diff.is_empty() || form.changed.is_some_and(|n| n > 0) || form.dialog.is_none();
            Outcome::Preview(diff)
        }
        Err(failure) => {
            let error = failure.error.leading();
            let at = match &error {
                CommandError::Argument { name, .. } => form.dialog
                    .map_or(Some(name.as_str()), |d| d.control(name))
                    .and_then(|c| form.fields.iter().position(|f| f.def.name == c)),
                _ => None,
            };
            match (at, error) {
                (Some(i), CommandError::Argument { reason, .. }) => {
                    form.fields[i].error = Some(crate::shell::words::field_note(&crate::shell::words::Names { components, design: Some(engine.design()) }, &reason));
                    Outcome::Invalid
                }
                (_, error) => {
                    let names = crate::shell::words::Names { components, design: Some(engine.design()) };
                    eprintln!("kelvin: {} refused: {error}", failure.command);
                    Outcome::Failed(crate::dialogs::refusal_words(form.dialog.map(|dialog| dialog.command), crate::shell::words::command_error(&names, &error)))
                }
            }
        }
    };
    debug_assert!(!matches!(form.outcome, Outcome::Invalid) || form.fields.iter().any(|field| field.error.is_some()));
}

pub fn apply(s: &mut State) {
    if s.palette.form.as_ref().is_some_and(|f| f.export.is_some()) {
        form_export::run(s);
        return;
    }
    check(s);
    let Some(form) = s.palette.form.as_ref() else { return };
    if !matches!(form.outcome, Outcome::Preview(_)) || form.applying {
        return;
    }
    let call = form.call();
    if call.command == "board.import_netlist"
        && let Some(form) = s.palette.form.as_mut()
    {
        form_import::remember_file(form);
    }
    let Some(form) = s.palette.form.as_ref() else { return };
    if call.command == "board.filter_selection" {
        crate::dialogs::remember(s);
        s.palette.form = None;
        s.ui.palette_open = false;
        crate::dialogs::pcb::filter_selection::apply(s, call.args);
        return;
    }
    if matches!(call.command.as_str(), "label.add" | "text.add") && matches!(&s.tools.active, Some(crate::shell::tools::Active::SheetDraw(d)) if d.stages()) {
        crate::dialogs::remember(s);
        s.palette.form = None;
        s.ui.palette_open = false;
        crate::shell::tools::stage_label(s, call);
        return;
    }
    if call.command == "lib_text.add" && matches!(&s.tools.active, Some(crate::shell::tools::Active::SymbolDraw(_))) {
        crate::dialogs::remember(s);
        s.palette.form = None;
        s.ui.palette_open = false;
        s.symbol_placed(call);
        return;
    }
    if call.command == "lib_symbol.create" && form.dialog.is_some() {
        crate::dialogs::sch::new_symbol::create(s, call.args);
        return;
    }
    if call.command == "clipboard.paste" && form.dialog.is_some() {
        crate::dialogs::remember(s);
        s.palette.form = None;
        s.ui.palette_open = false;
        s.paste_special_apply(&call.args);
        return;
    }
    if call.command == "board.import_layers" {
        crate::dialogs::remember(s);
        crate::shell::import_board::layers_settled(s, &call.args);
        return;
    }
    if call.command == "board.import_graphics" {
        if let Some(form) = s.palette.form.as_mut() {
            form_import::remember_file(form);
        }
        crate::dialogs::remember(s);
        s.palette.form = None;
        s.ui.palette_open = false;
        crate::shell::tools::begin_import(s, call.args);
        return;
    }
    if crate::shell::import_sheet::is_sheet_import(&call.command) {
        if let Some(form) = s.palette.form.as_mut() {
            form_import::remember_file(form);
        }
        crate::dialogs::remember(s);
        s.palette.form = None;
        s.ui.palette_open = false;
        s.import_sheet_graphics(call);
        return;
    }
    if let Some(creating) = &form.creating {
        let command = creating.command;
        let settings = if creating.flat { call.args.clone() } else { call.args["settings"].clone() };
        crate::dialogs::remember(s);
        s.palette.form = None;
        s.ui.palette_open = false;
        if command == "footprint.renumber_pads" {
            crate::shell::tools::pad_tool::settled(s, settings);
        } else if command == "board.place_tuning_pattern" {
            crate::shell::tools::tuning_settings_settled(s, settings);
        } else if command == "board_item.convert_to_zone" {
            s.engine_call(call);
        } else if command.starts_with("route.") {
            crate::shell::tools::route_settings_settled(s, command, settings);
        } else {
            crate::shell::tools::zone_settings::settled(s, settings);
        }
        return;
    }
    let target = super::Target::Engine(form.name);
    let modeless = form.dialog.is_some_and(|d| d.modeless);
    let delete_markers = call.command == "board.delete_items" && form.values().get("markers") == Some(&Value::Bool(true));
    if call.command == "text_box.add" {
        crate::shell::tools::remember_placed(s, &call);
    }
    if call.command == "board_item.outset" {
        crate::dialogs::pcb::outset::save_recent_values(s, &call.args);
    }
    s.palette.remember(target);
    let placed = (s.ui.view == View::Board).then(|| placed_kind(&call.command)).flatten().map(|shows_layer| (shows_layer, call.args["layer"].as_str().map(str::to_owned)));
    let carried = call.clone();
    let was_placed = placed.is_some();
    if call.command == "footprint.import"
        && let Some(file) = call.args["file"].as_str()
    {
        s.remember_footprint_import_directory(std::path::Path::new(file));
    }
    let wizard = carried.command == "footprint.wizard";
    if wizard {
        s.last_output = Default::default();
    }
    let then_steps = move |s: &mut State| {
        if carried.command == "field.set" && carried.args["field"] == "Footprint" {
            if let (Some(id), Some(text)) = (carried.args["id"].as_str().and_then(kelvin_engine::kiid::Kiid::parse), carried.args["text"].as_str()) {
                let text = kelvin_engine::font::strings::unescape_string(text);
                super::super::footprint_offer::offer_for_symbol(s, id, &text);
            }
        }
        if delete_markers {
            s.delete_board_markers();
        }
        if wizard && let Some(lib_id) = s.last_output["footprint"].as_str().map(str::to_owned) {
            s.open_library_footprint(lib_id, true);
        }
        if let Some((shows_layer, layer)) = placed {
            select_placed(s, shows_layer.then_some(layer).flatten());
        }
        if was_placed && carries_with_cursor(&carried.command) && s.ui.view == View::Board {
            crate::shell::tools::carry_placed(s, carried);
        }
        if modeless {
            record_messages(s);
            check(s);
        }
    };
    super::form_apply::send_checked(s, call, then_steps);
}

fn carries_with_cursor(command: &str) -> bool {
    matches!(command, "board.add_microwave_gap" | "board.add_microwave_stub" | "board.add_microwave_stub_arc" | "board.add_microwave_polygon" | "board.add_reference_image")
}

fn placed_kind(command: &str) -> Option<bool> {
    match command {
        "board.add_text" | "board.add_text_box" | "board.add_barcode" => Some(true),
        "board.add_reference_image" | "board.add_microwave_gap" | "board.add_microwave_stub" | "board.add_microwave_stub_arc" | "board.add_microwave_polygon" | "board.add_microwave_inductor" => Some(false),
        _ => None,
    }
}

fn select_placed(s: &mut State, shown_layer: Option<String>) {
    let added = std::mem::take(&mut s.last_added).into_iter().collect();
    s.set_selection(added);
    if let Some(row) = shown_layer.and_then(|name| s.shown_layers_mut().iter_mut().find(|row| row.name == name)) {
        row.visible = true;
        s.show_layers();
    }
}

pub(crate) fn creating_summary(form: &Form) -> String {
    let Some(creating) = &form.creating else { return String::new() };
    if creating.command == "footprint.renumber_pads" {
        return "Click the pads in the order of the numbers. Pad names hold 4 characters at most.".into();
    }
    if creating.command == "route.set_settings" {
        return "The router takes these options at once. They stay for the next routes.".into();
    }
    if creating.command == "board.place_tuning_pattern" {
        return "The next tuning patterns take these settings.".into();
    }
    if creating.command == "route.set_sizes" {
        return "The pair keeps these dimensions for the next routes.".into();
    }
    if creating.command == "board_item.convert_to_zone" {
        let count = creating.base["ids"].as_array().map_or(0, Vec::len);
        return format!("Converts the {count} selected {} into a zone.", if count == 1 { "item" } else { "items" });
    }
    let what = if creating.command == "board.add_rule_area" { "rule area" } else { "zone" };
    format!("Draws a {what} on {}. Its outline follows.", creating.base["layer"].as_str().unwrap_or_default())
}

pub fn record_messages(s: &mut State) {
    let command = s.palette.form.as_ref().and_then(|form| form.dialog).map_or("", |dialog| dialog.command);
    record_report(s, command, false);
}

pub fn record_report(s: &mut State, command: &str, dry_run: bool) {
    let summary = super::form_report::summary_line(command, &s.last_output, dry_run);
    let rows = s.last_output["messages"].as_array().or_else(|| s.last_output["report"].as_array());
    let messages = rows.into_iter().flatten()
        .filter_map(|message| super::form_names::report(s, command, message)).collect();
    let details = Details::of(&s.last_output["details"]);
    let descriptions: Vec<(String, Vec<String>)> = rows
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let lines: Vec<String> = row["descriptions"].as_array()?.iter().filter_map(|line| line.as_str().map(str::to_owned)).collect();
            Some((row["message"].as_str()?.to_owned(), lines))
        })
        .collect();
    let targets: Vec<(String, [i64; 2], Vec<String>)> = rows
        .into_iter()
        .flatten()
        .filter_map(|row| {
            let at = row["at"].as_array()?;
            let items = row["items"].as_array().into_iter().flatten().filter_map(|id| id.as_str().map(str::to_owned)).collect();
            Some((row["message"].as_str()?.to_owned(), [at.first()?.as_i64()?, at.get(1)?.as_i64()?], items))
        })
        .collect();
    if let Some(form) = s.palette.form.as_mut().filter(|form| form.dialog.is_some_and(|d| !d.report.is_empty())) {
        form.messages = messages;
        form.changed = Some(s.last_changed);
        form.summary = summary;
        form.details = details;
        form.targets = targets;
        form.checker = (form.name == "footprint.checker").then(|| Box::new(Checker { descriptions, ..Checker::default() }));
    }
}

pub fn enter(s: &mut State) {
    let running = s.palette.form.as_ref().is_some_and(|form| form_export::is_running(&s.palette.exports, form));
    if s.palette.form.as_ref().is_some_and(|form| matches!(primary_of(form, running, false), Primary::Blocked { .. })) {
        return;
    }
    crate::shell::import::enter_choose(s);
    match s.palette.form.as_ref().and_then(|f| f.dialog).and_then(|d| Some(&d.buttons[d.default?])) {
        Some(button) => (button.press)(s),
        None => apply(s),
    }
}

pub fn close(s: &mut State) {
    crate::dialogs::remember(s);
    crate::dialogs::pcb::zone_manager::cancelled(s);
    let creating = s.palette.form.as_ref().is_some_and(|f| f.creating.is_some());
    let from_list = std::mem::take(&mut s.palette.form_from_list);
    if s.palette.form.take().is_some_and(|f| !from_list || f.dialog.is_some() || f.export.as_ref().is_some_and(|export| export.log.is_some())) {
        s.ui.palette_open = false;
    }
    if creating {
        crate::shell::tools::zone_settings::abandon(s);
    }
}

pub(crate) fn changed(s: &mut State, name: &'static str) {
    if let Some(form) = s.palette.form.as_mut()
        && let Some(dialog) = form.dialog
    {
        (dialog.changed)(form, name);
    }
    if let Some(form) = s.palette.form.as_mut().filter(|form| form.name == "pcb.export_ipc2581") {
        crate::shell::board_files::ipc_changed(form, name);
    }
    check(s);
    crate::dialogs::sch::assign_netclass::sync_highlight(s);
    crate::dialogs::sch::change_symbols::sync_user_fields(s, name);
    crate::dialogs::sch::bus_migration::sync_sheet(s, name);
}

fn focus_on_press(label: El, name: &'static str) -> El {
    label.on_press_tx(move |_: &mut State, tx| tx.focus(format!("arg-{name}"), false))
}

fn step_field(s: &mut State, index: usize, name: &'static str, up: bool, tens: bool) -> bool {
    let Some(form) = s.palette.form.as_mut() else { return false };
    let unit = form.fields[index].unit(form.units);
    let Input::Text(edit) = &mut form.fields[index].input else { return false };
    let Some(next) = super::super::number_step::step_field(&edit.text, unit, up, tens) else { return false };
    edit.text = next;
    let end = edit.text.len();
    edit.set_selection(0, end);
    changed(s, name);
    true
}

pub(super) fn text_field(field: &Field, index: usize, edit: &TextEdit, units: Units, c: &Colors) -> El {
    let name = field.def.name;
    let stepping = field.is_number();
    let face = if field.coordinate.is_some() || field.holds_points() { ty::MONO } else if stepping { ty::FIGURE } else { ty::BODY };
    let input = text_input(edit, face).color(c.ink)
        .key(format!("arg-{}", field.def.name))
        .label(field.label.clone())
        .description(field.def.description)
        .invalid(field.error.is_some())
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .placeholder(field.hint.clone().unwrap_or_else(|| field.placeholder(units)), c.ink_muted)
        .caret(c.accent, c.text_selection)
        .on_edit(edit_access(move |s: &mut State| match s.palette.form.as_mut().map(|f| &mut f.fields[index].input) {
            Some(Input::Text(edit)) => edit,
            _ => &mut s.palette.spare,
        }))
        .on_input_change(move |s: &mut State, _| {
            open_picker(s, index);
            changed(s, name)
        })
        .on_input_key(move |s: &mut State, ev, tx| match ev.key {
            Key::Enter => {
                tx.instant();
                enter(s);
                true
            }
            Key::Escape => {
                tx.instant();
                super::dismiss(s);
                true
            }
            Key::Up | Key::Down if stepping => step_field(s, index, name, ev.key == Key::Up, ev.mods.shift),
            _ => {
                open_picker(s, index);
                false
            }
        });
    let edge = if field.error.is_some() { c.error } else { c.edge };
    let percent = (name == "custom_scale").then(|| {
        use kelvin_engine::print::{MAX_SCALE, MIN_SCALE};
        let scale = field.value(units).map_or(Some(1.0), |value| value.as_f64())?.clamp(MIN_SCALE, MAX_SCALE);
        Some(text(format!("= {}%", trim_zeros(&kelvin_engine::plot::fmt::fixed(scale * 100.0, 4)))).font(ty::FIGURE).color(c.ink))
    }).flatten();
    let boxed = super::super::chrome::field_state(
        row().key(format!("arg-box-{}", field.def.name))
            .h(FIELD_H)
            .w_full()
            .px(crate::theme::step::S2H)
            .gap(8.0)
            .items_center()
            .radius(radius::ROW)
            .border(0.5, edge)
            .focus_within_ring(2.0, -2.0, c.focus_ring)
            .child(input)
            .children(percent)
            .children(field.unit(units).map(|u| text(u).font(ty::LABEL).color(c.ink_muted))), c, super::super::chrome::FieldState::Editable);
    if edit.text.is_empty() { boxed.fill(c.overlay) } else { boxed }
}

pub(crate) fn chip(key: String, label: String, on: bool, c: &Colors) -> El {
    let face = el().key(key)
        .label(label.clone())
        .h(28.0)
        .px(crate::theme::step::S2H)
        .center()
        .radius(radius::ROW)
        .border(0.5, if on { c.edge } else { c.rule })
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("radio")
        .checked(on)
        .motion(motion::FAST)
        .child(text(label).font(ty::LABEL_STRONG).color(if on { c.ink } else { c.ink_muted }));
    super::super::chrome::row_state(face, c, if on { super::super::chrome::RowState::Selected } else { super::super::chrome::RowState::Rest })
}

fn field_view(form: &Form, index: usize, t: &crate::theme::Theme) -> El {
    let c = &t.c;
    let field = &form.fields[index];
    if let Some(file) = form_import::file_row(form, index, t) {
        return file;
    }
    if let (Some(_), Input::Toggle(on)) = (&form.export, &field.input) {
        return row()
            .key(format!("field-{}", field.def.name))
            .gap(crate::theme::step::S2H)
            .items_center()
            .w_full()
            .help(field.def.description)
            .child(fields::toggle_field(field, index, *on, &t.kit, c))
            .child(text(field.label.clone()).font(ty::LABEL).color(c.ink).grow(1.0).min_w(0.0).wrap());
    }
    let control = match &field.input {
        Input::Text(edit) => fields::text_control(form, index, edit, c),
        Input::Choice(chosen) => fields::choice_field(field, index, *chosen, None, c),
        Input::Toggle(on) => fields::toggle_field(field, index, *on, &t.kit, c),
        Input::Many(ticked) => super::form_many::many_field(field, index, ticked, &t.kit, c),
    };
    if form.name == "board.add_microwave_polygon" {
        let label = el().w(DIALOG_LABEL_W).child(text(field.label.clone()).font(ty::LABEL).color(c.ink_muted));
        let error = field.error.as_ref().map(|reason| text(reason).font(ty::LABEL).color(c.error).wrap());
        return col().key(format!("field-{}", field.def.name)).w_full().child(parts::field_row(label, control.grow(1.0).min_w(0.0), false)).children(error);
    }
    let head = if matches!(field.input, Input::Text(_)) { focus_on_press(row(), field.def.name) } else { row() }
        .gap(crate::theme::step::S1H)
        .items_center()
        .child(text(field.label.clone()).font(ty::LABEL_STRONG).color(c.ink))
        .children((field.def.required && form.name != "pcb.plot").then(|| text("required").font(ty::LABEL).color(c.ink_muted)));
    let note = match &field.error {
        None if form.name == "pcb.plot" && field.def.name == "layers" && !form.ticks("layers").contains(&("Edge.Cuts", true)) => {
            Some(text("No outline: fab cannot cut the board.").font(ty::LABEL).color(c.warning).wrap())
        }
        Some(error) => Some(text(error).font(ty::LABEL).color(c.error).wrap()),
        None => Some(field.note(form.units)).filter(|note| !note.is_empty()).map(|note| text(note).font(ty::LABEL).color(c.ink_muted).wrap()),
    };
    col().key(format!("field-{}", field.def.name)).gap(crate::theme::step::S1H).w_full().child(head).child(control).children(note)
}

fn inline_input(form: &Form, name: &str, c: &Colors) -> El {
    let at = form.fields.iter().position(|f| f.def.name == name).expect("an inline input is a control of the dialog");
    let field = &form.fields[at];
    let Input::Text(edit) = &field.input else { unreachable!("an inline input is a text field") };
    text_field(field, at, edit, form.units, c).w(DIALOG_INLINE_W)
}

pub(super) const PICKS_SHOWN: usize = 12;

use fields::open_picker;

pub(in crate::shell) fn swatch_color(text: &str) -> Option<Color> {
    let text = text.trim();
    if text.is_empty() || text == "default" {
        return None;
    }
    let parsed = Color4d::from_string(text);
    (parsed.m_text.is_none() && parsed != Color4d::UNSPECIFIED).then(|| display_color([parsed.r, parsed.g, parsed.b, parsed.a]))
}

fn display_color([r, g, b, a]: [f64; 4]) -> Color {
    Color { r: rune::color::srgb_decode(r as f32), g: rune::color::srgb_decode(g as f32), b: rune::color::srgb_decode(b as f32), a: a as f32 }
}

fn swatch_preview(name: &'static str, index: usize, text: &str, c: &Colors) -> El {
    let shown = swatch_color(text);
    el().key(format!("swatch-{name}"))
        .size(FIELD_H, FIELD_H)
        .radius(radius::ROW)
        .fill(shown.unwrap_or(Color::TRANSPARENT))
        .border(0.5, if shown.is_some() { c.edge } else { c.rule })
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("button")
        .label("Show the colors")
        .on_press(move |s: &mut State| {
            if let Some(form) = s.palette.form.as_mut() {
                form.picker = if form.picker == Some(index) { None } else { Some(index) };
            }
        })
}

const THREE_STATE_CYCLE: [usize; 3] = [2, 0, 1];

pub(in crate::shell) fn three_state_next(chosen: Option<usize>) -> usize {
    THREE_STATE_CYCLE[chosen.unwrap_or(0).min(2)]
}

pub(super) fn dialog_label_w(dialog: &Dialog, form: &Form) -> f32 {
    let values = form.values();
    let widest = dialog.controls.iter().filter(|control| (dialog.shown)(&values, control.def.name)).map(|control| control.label.chars().count()).max().unwrap_or(0);
    ((widest as f32) * 6.2).clamp(88.0, DIALOG_LABEL_W)
}

pub(super) fn dialog_row(form: &Form, index: usize, help: &'static str, inline: Option<(usize, &'static str)>, browse: Option<fn(&mut State)>, t: &crate::theme::Theme, label_w: f32) -> El {
    let c = &t.c;
    let field = &form.fields[index];
    if let Some(file) = form_import::file_row(form, index, t) {
        return file;
    }
    let control = match &field.input {
        Input::Text(edit) if field.read_only => text(edit.text.clone()).font(ty::LABEL).color(c.read_only_ink).grow(1.0).min_w(0.0),
        Input::Text(edit) if field.has_picker() => fields::text_control(form, index, edit, c),
        Input::Text(edit) if field.def.kind == kelvin_engine::core::ArgKind::Text => text_field(field, index, edit, form.units, c).grow(1.0).min_w(0.0),
        Input::Text(edit) => text_field(field, index, edit, form.units, c).w(DIALOG_INPUT_W),
        Input::Choice(chosen) if field.three_state => fields::three_state_field(field, index, *chosen, &t.kit, c),
        Input::Choice(chosen) if field.def.name == "paper" && form.dialog.is_some_and(crate::dialogs::page_settings::is_page_settings) => fields::paper_list(field, index, *chosen, c),
        Input::Choice(chosen) => fields::choice_field(field, index, *chosen, inline.map(|(at, input)| (at, inline_input(form, input, c))), c).grow(1.0).min_w(0.0),
        Input::Toggle(on) => fields::toggle_field(field, index, *on, &t.kit, c),
        Input::Many(ticked) => col().grow(1.0).min_w(0.0).child(super::form_many::many_field(field, index, ticked, &t.kit, c)),
    };
    let control = match browse {
        Some(press) => row().gap(crate::theme::step::S1H).items_center().grow(1.0).min_w(0.0).child(control).child(super::hotkeys::button(&format!("browse-{}", field.def.name), "Browse…", false, &t.kit).on_press(press)),
        None => control,
    };
    let control = if form.name == "route.set_settings" && matches!(field.def.name, "shove_vias" | "jump_over_obstacles")
        && form.values().get("mode").and_then(Value::as_str) != Some("shove")
    {
        control.inert().disabled(true).opacity(crate::theme::motion::DISABLED_OPACITY)
    } else {
        control
    };
    let first_line = ((matches!(field.input, Input::Choice(_)) && !field.three_state) || field.has_picker()).then(|| if inline.is_some() { FIELD_H } else { 28.0 });
    let mut label = row().w(label_w).items_center().gap(crate::theme::step::S1H);
    label = match &field.source {
        Some(source) => label.children(source.color.map(|color| el().size(10.0, 10.0).radius(radius::MARK).fill(color).border(0.5, c.rule))).child(text(source.label.clone()).font(ty::LABEL).color(c.ink).grow(1.0).min_w(0.0).wrap()),
        None => label.child(text(field.label.clone()).font(ty::LABEL).color(c.ink).w_full().wrap()),
    };
    if let Some(height) = first_line {
        label = label.h(height);
    }
    if matches!(field.input, Input::Text(_)) && !field.read_only {
        label = focus_on_press(label, field.def.name);
    }
    if !help.is_empty() {
        label = label.help(help);
    }
    let inline_error = inline.and_then(|(_, name)| form.fields.iter().find(|f| f.def.name == name)).and_then(|f| f.error.as_ref());
    let error = field.error.as_ref().or(inline_error).map(|error| row().pl(label_w + 16.0).child(text(error).font(ty::LABEL).color(c.error).wrap()));
    col().key(format!("field-{}", field.def.name))
        .gap(4.0)
        .w_full()
        .child(parts::field_row(label, control, first_line.is_some()))
        .children(error)
}

fn page_preview(c: &Colors) -> El {
    let (width, height) = crate::dialogs::page_settings::PREVIEW_SIZE;
    row().key("page-settings-preview").w_full().h(height as f32 + 16.0).py(8.0).justify_center().border_sides([0.5, 0.0, 0.0, 0.0], c.rule).child(rune::effect(CANVAS_MARK + PREVIEW as u32).w(width as f32).h(height as f32))
}

fn dialog_fields(s: &State, form: &Form, dialog: &Dialog, c: &Colors, window: [f32; 2]) -> El {
    let label_w = dialog_label_w(dialog, form);
    let values = form.values();
    let mut fields = col().key("arg-fields").w_full().px(space::DIALOG_PAD).py(crate::theme::step::S2H).gap(8.0);
    fields = fields.children(form_table::grid(form, c, window));
    let mut section = "";
    let mut hinted: Vec<&str> = Vec::new();
    for (i, control) in dialog.controls.iter().enumerate() {
        if control.section == form_alternates::SECTION {
            continue;
        }
        if control.zone.is_some() || !(dialog.shown)(&values, control.def.name) || dialog.controls.iter().any(|other| other.beside.is_some_and(|(_, name)| name == control.def.name)) {
            if !control.hidden_hint.is_empty() && !hinted.contains(&control.section) {
                hinted.push(control.section);
                fields = parts::headed(fields, control.section, &mut section, c).child(text(control.hidden_hint).font(ty::LABEL).color(c.ink_muted).wrap());
            }
            continue;
        }
        fields = parts::headed(fields, control.section, &mut section, c);
        fields = fields.child(dialog_row(form, i, control.help, control.beside, control.browse, &s.theme, label_w));
        if dialog.command == "board.place_tuning_pattern" && matches!(control.def.name, "target_length" | "target_delay")
            && let Some(caption) = super::super::tools::meander::target_caption(s, &values, control.def.name)
        {
            fields = fields.child(text(caption).font(ty::FIGURE).color(c.ink_muted).wrap());
        }
    }
    fields = fields.children(form_alternates::section(form, dialog, &s.theme));
    let zones = crate::dialogs::pcb::zone_manager::order(s, form);
    if !form.rows.is_empty() {
        if zones.is_empty() {
            fields = fields.child(text("No zones match this filter.").font(ty::LABEL).color(c.ink_muted));
        } else {
            if form.cursor.is_some_and(|at| zones.contains(&at)) {
                fields = fields.child(super::form_zone::preview(c));
            }
            fields = fields.child(super::form_zone::toolbar(&s.theme)).children(zones.iter().map(|&at| super::form_zone::zone_row(s, form, at, c)));
        }
    }
    if dialog.command == "board.find_footprint" {
        fields = fields.child(text("Then click to place it back.").font(ty::LABEL).color(c.ink_muted));
    }
    if dialog.command == "netclass.assign" {
        let setup = if s.ui.view == View::Board { "Edit net classes in Board Setup" } else { "Edit net classes in Schematic Setup" };
        fields = fields.child(super::hotkeys::button("netclass-setup", setup, false, &s.theme.kit)
            .on_press(crate::dialogs::sch::assign_netclass::setup));
    }
    fields
}

pub(crate) fn about_text(form: &Form) -> String {
    if form.name == "board.add_microwave_polygon" {
        return "Choose a shape file. Its X and Y scales set the polygon size.".into();
    }
    let unit = form.units.short_name();
    form.description.replace("in nanometres", &format!("in {unit}")).replace("nanometres", unit)
}

pub fn view(s: &State, form: &Form, window: [f32; 2], top: Option<f32>) -> El {
    let c = &s.theme.c;
    let about = (s.palette.import_step.is_none() && form.dialog.is_none() && !form.export.as_ref().is_some_and(|export| export.log.is_some())).then(|| el().w_full().px(space::DIALOG_PAD).pt(8.0).child(text(about_text(form)).font(ty::LABEL).color(c.ink_muted).w_full().wrap()));
    let reported = form.export.as_ref().is_some_and(|export| export.log.is_some());
    let below = form.export.as_ref().and_then(|export| export.spec.job).and_then(|job| job.extras).and_then(|extras| (extras.below)(s, c));
    let mut layer = Vec::new();
    let fields = match form.dialog {
        Some(dialog) if dialog.controls.is_empty() && form.table.is_none() => col().key("arg-fields"),
        Some(dialog) => dialog_fields(s, form, dialog, c, window),
        None if reported => col().key("arg-fields"),
        None => {
            let values = Value::Object(form.values());
            let compact = matches!(form.name, "pcb.drill" | "pcb.position" | "pcb.export_ipc2581" | "pcb.export_odb" | "pcb.export_gencad" | "pcb.export_3d" | "board.export_idf" | "board.export_vrml" | "sch.netlist");
            let visible = form.fields.iter().enumerate().filter(|(_, field)| {
                form.export.as_ref().is_none_or(|e| (e.spec.shown)(&values, field.def.name))
                    && !(form.import.is_some() && field.def.name == "document")
            });
            col().key("arg-fields").w_full().px(space::DIALOG_PAD).py(crate::theme::step::S2H)
                .gap(if compact { space::ROW_PAD } else { crate::theme::step::S3H })
                .children(form_export::output_field(form, c))
                .children(visible.map(|(i, field)| {
                    if compact && let Some(select) = form_export::format_select(form, i, &s.theme.kit, &mut layer) {
                        let label = text(field.label.clone()).font(ty::LABEL).color(c.ink_muted).grow(1.0).min_w(0.0).wrap();
                        parts::field_row(label, select, false).key(format!("field-{}", field.def.name)).w_full()
                    } else {
                        field_view(form, i, &s.theme)
                    }
                }))
        }
    };
    let fields = if form.applying { fields.inert().opacity(crate::theme::motion::DISABLED_OPACITY) } else { fields };
    let empty = (form.fields.is_empty() && form.export.is_none() && form.dialog.is_none_or(|d| d.report.is_empty())).then(|| el().px(space::DIALOG_PAD).py(crate::theme::step::S2H).child(text("This command takes no arguments.").font(ty::BODY).color(c.ink_muted)));
    let content = if form.dialog.is_some_and(|dialog| dialog.modeless) { col().autofocus() } else { col() }
        .w_full()
        .children(about)
        .child(crate::shell::import::step_fields(s, fields))
        .children(form.dialog.filter(|dialog| crate::dialogs::page_settings::is_page_settings(dialog)).map(|_| page_preview(c)))
        .children(below.map(|(line, _)| row().px(space::DIALOG_PAD).py(8.0).border_sides([0.5, 0.0, 0.0, 0.0], c.rule).child(line)))
        .children(empty);
    let spec = Spec {
        key: "palette",
        scrim: "palette-scrim",
        content: "arg-form",
        role: "dialog",
        title: s.tr(form.dialog.map_or(form.title, |d| d.title)).to_owned(),
        subject: Some(form.subject.clone()).filter(|subject| !subject.is_empty()),
        width: crate::syntax_help::width(super::WIDTH, form.help.is_some()),
        height_hint: None,
        top,
        click_outside: true,
        close: Some(super::dismiss),
    };
    let modal = form.dialog.is_none_or(|dialog| !dialog.modeless);
    let at = form.dialog.filter(|dialog| dialog.command == "board_item.create_array").map(|_| {
        let (width, _) = super::super::dialog_shell::fit(window, &spec.width, space::HEADER_H, space::DIALOG_FOOTER_H);
        [(window[0] - width).max(0.0), super::super::frame::BAR_H]
    });
    dialog_with(s, window, spec, with_report(s, form, content), footer(s, form), modal, at).on_key(|s: &mut State, ev, tx| match ev.key {
        Key::Enter => {
            tx.instant();
            enter(s);
            true
        }
        Key::Escape => {
            tx.instant();
            super::dismiss(s);
            true
        }
        _ => false,
    }).children(layer)
}

#[cfg(test)]
#[path = "form_tests.rs"]
mod tests;
