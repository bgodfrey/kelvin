// Port of KiCad 10.0.8 eeschema/dialogs/dialog_symbol_fields_table.cpp (SetUserBomPresets, rebuildBomPresetsWidget, syncBomPresetSelection, onBomPresetChanged, savePresetsToSchematic): the BOM presets of the table.

use kelvin_engine::core::Call;
use kelvin_engine::settings::bom_settings::BomPreset;
use kelvin_engine::settings::params::ParamValue;
use rune::TextEdit;
use serde_json::{Map, Value, json};

use super::{Column, FieldsTable, TITLE, table};
use crate::shell::State;
use crate::shell::feedback::Kind;

#[derive(Clone, Debug, PartialEq)]
pub struct Preset {
    pub name: String,
    pub read_only: bool,
    pub value: Value,
}

pub fn listed(saved: &Value) -> Vec<Preset> {
    let mut presets: Vec<Preset> = BomPreset::built_in_presets().iter().map(|p| Preset { name: p.name.clone(), read_only: true, value: p.to_json() }).collect();
    for value in saved["bom_presets"].as_array().into_iter().flatten() {
        let Some(name) = value["name"].as_str().filter(|name| !presets.iter().any(|p| p.name == *name)) else { continue };
        presets.push(Preset { name: name.to_owned(), read_only: false, value: value.clone() });
    }
    presets.sort_by(|a, b| a.name.cmp(&b.name));
    presets
}

fn shown_fields(fields: &Value) -> Vec<(String, String, bool, bool)> {
    let text = |field: &Value, key: &str| field[key].as_str().unwrap_or_default().to_owned();
    let flag = |field: &Value, key: &str| field[key].as_bool().unwrap_or(false);
    fields.as_array().into_iter().flatten().filter(|f| flag(f, "show") || flag(f, "group_by")).map(|f| (text(f, "name"), text(f, "label"), flag(f, "show"), flag(f, "group_by"))).collect()
}

impl FieldsTable {
    pub fn view_json(&self, name: &str) -> Value {
        let mut view = self.preset();
        let object = view.as_object_mut().expect("a preset is an object");
        object.insert("name".into(), json!(name));
        object.entry("sort_field").or_insert(json!("Reference"));
        object.entry("sort_asc").or_insert(json!(true));
        object.entry("filter_string").or_insert(json!(""));
        object.entry("group_symbols").or_insert(json!(false));
        object.entry("exclude_dnp").or_insert(json!(false));
        object.entry("include_excluded_from_bom").or_insert(json!(false));
        view
    }

    pub fn current_preset(&self) -> Option<usize> {
        let view = self.view_json("");
        let mine = shown_fields(&view["fields_ordered"]);
        let sort_field = |preset: &Value| preset["sort_field"].as_str().filter(|name| !name.is_empty()).unwrap_or("Reference").to_owned();
        self.presets.iter().position(|preset| {
            let value = &preset.value;
            ["sort_asc", "filter_string", "group_symbols", "exclude_dnp", "include_excluded_from_bom"].iter().all(|key| value[*key] == view[*key] || (value[*key].is_null() && view[*key] == json!(false)))
                && sort_field(value) == sort_field(&view)
                && shown_fields(&value["fields_ordered"]) == mine
        })
    }
}

impl State {
    pub(super) fn fields_table_load_presets(&mut self) {
        let saved = self.engine.as_ref().and_then(|engine| engine.query("setup", &json!({ "page": "bom_presets" })).ok()).unwrap_or_default();
        table(self).presets = listed(&saved);
    }

    pub fn fields_table_apply_preset(&mut self, name: &str) {
        if !self.fields_table_settle() {
            return;
        }
        let t = table(self);
        let Some(preset) = t.presets.iter().find(|p| p.name == name).cloned() else { return };
        let mut settings: Map<String, Value> = preset.value.as_object().cloned().unwrap_or_default();
        let fields = settings.remove("fields_ordered");
        t.columns = fields
            .as_ref()
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|f| Column {
                name: f["name"].as_str().unwrap_or_default().to_owned(),
                label: f["label"].as_str().unwrap_or_default().to_owned(),
                show: f["show"].as_bool().unwrap_or(false),
                group_by: f["group_by"].as_bool().unwrap_or(false),
            })
            .collect();
        t.filter = TextEdit::new(settings.get("filter_string").and_then(Value::as_str).unwrap_or_default());
        t.settings = settings;
        t.status = None;
        self.fields_table_load();
    }

    pub fn fields_table_begin_preset(&mut self) {
        let t = table(self);
        t.preset_error = None;
        let name = t.current_preset().and_then(|at| t.presets.get(at)).filter(|p| !p.read_only).map(|p| p.name.clone()).unwrap_or_default();
        t.naming = Some(crate::cells::selected_edit(name));
    }

    pub fn fields_table_cancel_preset(&mut self) {
        let t = table(self);
        t.naming = None;
        t.preset_error = None;
    }

    pub fn fields_table_save_preset(&mut self) {
        let t = table(self);
        let Some(name) = t.naming.as_ref().map(|edit| edit.text.trim().to_owned()).filter(|name| !name.is_empty()) else { return };
        if t.presets.iter().any(|p| p.read_only && p.name == name) {
            let refusal = self.tr_as("Default presets cannot be modified. Use a different name.", "Default presets cannot be modified.\nPlease use a different name.").replace('\n', " ");
            table(self).preset_error = Some(refusal);
            return;
        }
        let replaced = t.presets.iter().any(|p| p.name == name);
        let mut list: Vec<Value> = t.presets.iter().filter(|p| !p.read_only && p.name != name).map(|p| p.value.clone()).collect();
        list.push(t.view_json(&name));
        list.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        let text = self.tr_with(if replaced { "Preset %s replaced." } else { "Preset %s saved." }, &[&name]);
        self.fields_table_write_presets(list, text);
    }

    pub fn fields_table_delete_preset(&mut self, name: &str) {
        let t = table(self);
        let Some(preset) = t.presets.iter().find(|p| p.name == name && !p.read_only).cloned() else { return };
        let list: Vec<Value> = t.presets.iter().filter(|p| !p.read_only && p.name != preset.name).map(|p| p.value.clone()).collect();
        let done = self.tr_with("Preset %s deleted.", &[&preset.name]);
        self.fields_table_write_presets(list, done);
    }

    fn fields_table_write_presets(&mut self, list: Vec<Value>, done: String) {
        let result = self.engine_apply(Call { command: "bom_presets.set".into(), args: json!({ "bom_presets": list }) });
        match result {
            Ok(_) => {
                self.fields_table_load_presets();
                let t = table(self);
                t.naming = None;
                t.preset_error = None;
                t.say(done, true);
            }
            Err(error) => table(self).refuse(error),
        }
    }

    pub(super) fn fields_table_persist_view(&mut self) {
        if self.engine.as_ref().is_some_and(|engine| engine.project.is_none()) {
            return;
        }
        let Some(t) = self.fields_table.as_ref() else { return };
        let view = t.view_json("");
        if t.opened_with.as_ref().is_none_or(|opened| *opened == view) {
            return;
        }
        match self.engine_apply(Call { command: "bom_presets.set".into(), args: json!({ "bom_settings": view.clone() }) }) {
            Ok(_) => table(self).opened_with = Some(view),
            Err(error) => self.say(Kind::Refusal { near: None }, TITLE, error),
        }
    }
}
