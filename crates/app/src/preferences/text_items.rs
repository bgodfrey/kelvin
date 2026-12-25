// Port of KiCad 10.0.8 pcbnew/dialogs/panel_fp_editor_field_defaults.cpp (OnAddTextItem, OnDeleteTextItem, TransferDataFromWindow: the grid of text items of new footprints).

use rune::TextEdit;
use serde_json::{Value, json};

use super::pages::File;
use super::{Preferences, panel};
use crate::shell::State;

pub const PATH: &str = "design_settings.default_footprint_text_items";
pub const FIELD_ROWS: usize = 2;
const FIRST_LAYER: &str = "F.SilkS";

pub fn text_item_of(s: &mut State, item: usize) -> &mut TextEdit {
    &mut panel(s).text_items[item]
}

impl Preferences {
    pub fn text_items_of(&self) -> Vec<TextEdit> {
        let items = self.footprint_editor.doc.get_json(PATH).and_then(Value::as_array);
        items.into_iter().flatten().skip(FIELD_ROWS).map(|item| TextEdit::new(item.get(0).and_then(Value::as_str).unwrap_or_default())).collect()
    }

    pub fn text_item_layer(&self, item: usize) -> &str {
        let items = self.footprint_editor.doc.get_json(PATH).and_then(Value::as_array);
        items.and_then(|items| items.get(FIELD_ROWS + item)).and_then(|row| row.get(2)).and_then(Value::as_str).unwrap_or(FIRST_LAYER)
    }

    fn put_text_items(&mut self, items: Vec<Value>) {
        self.put(File::FootprintEditor, PATH, Value::Array(items));
    }

    fn all_text_items(&self) -> Vec<Value> {
        self.footprint_editor.doc.get_json(PATH).and_then(Value::as_array).cloned().unwrap_or_default()
    }
}

impl State {
    pub fn preferences_text_item_add(&mut self) {
        let preferences = panel(self);
        let mut items = preferences.all_text_items();
        let layer = items.get(FIELD_ROWS..).and_then(<[Value]>::last).and_then(|row| row.get(2)).and_then(Value::as_str).unwrap_or(FIRST_LAYER);
        items.push(json!(["", true, layer]));
        preferences.put_text_items(items);
        preferences.text_items.push(TextEdit::new(""));
    }

    pub fn preferences_text_item_delete(&mut self, item: usize) {
        let preferences = panel(self);
        let mut items = preferences.all_text_items();
        if FIELD_ROWS + item >= items.len() {
            return;
        }
        items.remove(FIELD_ROWS + item);
        preferences.put_text_items(items);
        preferences.text_items.remove(item);
    }

    pub fn preferences_text_item_layer(&mut self, item: usize, layer: &'static str) {
        let preferences = panel(self);
        let mut items = preferences.all_text_items();
        let Some(row) = items.get_mut(FIELD_ROWS + item).and_then(Value::as_array_mut) else { return };
        row.resize(3, Value::Null);
        row[2] = Value::String(layer.to_owned());
        row[1] = Value::Bool(true);
        preferences.put_text_items(items);
    }

    pub fn preferences_text_item_edited(&mut self, item: usize) {
        let preferences = panel(self);
        let mut items = preferences.all_text_items();
        let text = preferences.text_items[item].text.clone();
        let Some(row) = items.get_mut(FIELD_ROWS + item).and_then(Value::as_array_mut) else { return };
        row.resize(3, Value::Null);
        row[0] = Value::String(text);
        row[1] = Value::Bool(true);
        preferences.put_text_items(items);
    }
}
