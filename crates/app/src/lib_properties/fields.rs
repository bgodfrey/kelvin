// Port of KiCad 10.0.8 eeschema/dialogs/dialog_lib_symbol_properties.cpp (OnAddField, OnDeleteField, OnMoveUp, OnMoveDown and the part of TransferDataFromWindow that saves the fields grid).

use kelvin_engine::sch::common::{HAlign, VAlign};
use kelvin_engine::sch::field::Field;
use rune::TextEdit;
use serde_json::{Value, json};

use super::{LibProperties, props};
use crate::shell::State;
use crate::shell::model::{Units, field_length};
use crate::shell::palette::form::length_nm;
use kelvin_engine::core::Call;

pub const H_ALIGN: [&str; 3] = ["left", "center", "right"];
pub const V_ALIGN: [&str; 3] = ["top", "center", "bottom"];
const NEW_SIZE_NM: i64 = 1_270_000;
const MANDATORY: usize = 5;

#[derive(Clone, Debug, PartialEq)]
pub struct FieldValues {
    pub name: String,
    pub text: String,
    pub visible: bool,
    pub show_name: bool,
    pub h: usize,
    pub v: usize,
    pub italic: bool,
    pub bold: bool,
    pub size: i64,
    pub vertical: bool,
}

pub struct FieldDraft {
    pub mandatory: bool,
    pub position: usize,
    pub name: TextEdit,
    pub text: TextEdit,
    pub visible: bool,
    pub show_name: bool,
    pub h: usize,
    pub v: usize,
    pub italic: bool,
    pub bold: bool,
    pub size: TextEdit,
    pub vertical: bool,
    pub original: Option<FieldValues>,
}

impl FieldDraft {
    pub fn of(field: &Field, position: usize, display: Units) -> FieldDraft {
        let text = &field.text;
        let h = match text.h_align {
            HAlign::Left => 0,
            HAlign::Center => 1,
            HAlign::Right => 2,
        };
        let v = match text.v_align {
            VAlign::Top => 0,
            VAlign::Center => 1,
            VAlign::Bottom => 2,
        };
        let draft = FieldDraft {
            mandatory: field.id.is_mandatory(),
            position,
            name: TextEdit::new(field.display_name()),
            text: TextEdit::new(&text.text),
            visible: text.visible,
            show_name: field.show_name,
            h,
            v,
            italic: text.italic,
            bold: text.bold,
            size: TextEdit::new(field_length(i64::from(text.size.x) * 100, display)),
            vertical: text.angle.rem_euclid(180.0) != 0.0,
            original: None,
        };
        let original = draft.values(display).ok();
        FieldDraft { original, ..draft }
    }

    pub fn added(display: Units) -> FieldDraft {
        FieldDraft {
            mandatory: false,
            position: usize::MAX,
            name: TextEdit::new(""),
            text: TextEdit::new(""),
            visible: false,
            show_name: false,
            h: 1,
            v: 1,
            italic: false,
            bold: false,
            size: TextEdit::new(field_length(NEW_SIZE_NM, display)),
            vertical: false,
            original: None,
        }
    }

    pub fn values(&self, display: Units) -> Result<FieldValues, String> {
        let size = length_nm(self.size.text.trim(), display).filter(|size| *size > 0).ok_or_else(|| format!("The text size of the field '{}' must be a length above 0.", self.name.text))?;
        Ok(FieldValues {
            name: self.name.text.trim().to_owned(),
            text: self.text.text.clone(),
            visible: self.visible,
            show_name: self.show_name,
            h: self.h,
            v: self.v,
            italic: self.italic,
            bold: self.bold,
            size,
            vertical: self.vertical,
        })
    }

    pub fn changed(&self, display: Units) -> bool {
        self.values(display).ok() != self.original
    }
}

pub fn name_edit(s: &mut State, at: usize) -> &mut TextEdit {
    &mut props(s).fields[at].name
}

pub fn text_edit(s: &mut State, at: usize) -> &mut TextEdit {
    &mut props(s).fields[at].text
}

pub fn size_edit(s: &mut State, at: usize) -> &mut TextEdit {
    &mut props(s).fields[at].size
}

fn arguments(now: &FieldValues, before: &FieldValues, force: bool) -> serde_json::Map<String, Value> {
    let mut args = serde_json::Map::new();
    let mut put = |key: &str, changed: bool, value: Value| {
        if changed || force {
            args.insert(key.to_owned(), value);
        }
    };
    put("text", now.text != before.text, json!(now.text));
    put("visible", now.visible != before.visible, json!(now.visible));
    put("show_name", now.show_name != before.show_name, json!(now.show_name));
    put("h_align", now.h != before.h, json!(H_ALIGN[now.h]));
    put("v_align", now.v != before.v, json!(V_ALIGN[now.v]));
    put("italic", now.italic != before.italic, json!(now.italic));
    put("bold", now.bold != before.bold, json!(now.bold));
    put("size", now.size != before.size, json!(now.size));
    put("orientation", now.vertical != before.vertical, json!(if now.vertical { "vertical" } else { "horizontal" }));
    args
}

fn bubble(mut current: Vec<String>, desired: &[String]) -> Vec<(String, &'static str)> {
    let mut moves = Vec::new();
    for (target, name) in desired.iter().enumerate() {
        let Some(mut at) = current.iter().position(|candidate| candidate == name) else { continue };
        while at > target {
            moves.push((name.clone(), "up"));
            current.swap(at - 1, at);
            at -= 1;
        }
    }
    moves
}

pub fn calls(p: &LibProperties, symbol: &str, on: &impl Fn(&str, &str, Value) -> Call) -> Result<Vec<Call>, String> {
    let mut calls = Vec::new();
    for name in &p.removed {
        calls.push(on(symbol, "lib_field.remove", json!({ "field": name })));
    }
    let new_baseline = FieldValues {
        name: String::new(),
        text: String::new(),
        visible: false,
        show_name: false,
        h: 1,
        v: 1,
        italic: false,
        bold: false,
        size: NEW_SIZE_NM,
        vertical: false,
    };
    let power_value = |draft: &FieldDraft, index: usize| p.is_power() && draft.mandatory && index == 1;
    let (mut existing, mut added, mut desired) = (Vec::new(), Vec::new(), Vec::new());
    for (index, draft) in p.fields.iter().enumerate() {
        let mut now = draft.values(p.display)?;
        match &draft.original {
            Some(before) => {
                let mut args = arguments(&now, before, false);
                if power_value(draft, index) {
                    args.remove("text");
                }
                if now.name != before.name && !draft.mandatory {
                    args.insert("name".to_owned(), json!(now.name));
                }
                if !args.is_empty() {
                    args.insert("field".to_owned(), json!(before.name));
                    calls.push(on(symbol, "lib_field.set", Value::Object(args)));
                }
                if !draft.mandatory {
                    existing.push((draft.position, now.name.clone()));
                    desired.push(now.name);
                }
            }
            None => {
                if now.name.is_empty() && now.text.is_empty() {
                    continue;
                }
                if now.name.is_empty() {
                    now.name = "untitled".to_owned();
                }
                let mut args = arguments(&now, &new_baseline, false);
                args.insert("field".to_owned(), json!(now.name));
                args.entry("text").or_insert(json!(now.text));
                args.entry("visible").or_insert(json!(now.visible));
                calls.push(on(symbol, "lib_field.set", Value::Object(args)));
                added.push(now.name.clone());
                desired.push(now.name);
            }
        }
    }
    existing.sort_by_key(|(position, _)| *position);
    let current: Vec<String> = existing.into_iter().map(|(_, name)| name).chain(added).collect();
    for (name, direction) in bubble(current, &desired) {
        calls.push(on(symbol, "lib_field.move", json!({ "field": name, "direction": direction })));
    }
    Ok(calls)
}

impl State {
    pub fn lib_properties_edit_sim_model(&mut self) {
        self.lib_properties_tab(crate::lib_properties::Tab::Simulation);
    }

    pub fn lib_properties_add_field(&mut self) {
        let p = props(self);
        let draft = FieldDraft::added(p.display);
        p.fields.push(draft);
        p.active_field = p.fields.len() - 1;
    }

    pub fn lib_properties_delete_field(&mut self, at: usize) {
        let p = props(self);
        if p.fields.get(at).is_none_or(|field| field.mandatory) {
            return;
        }
        let draft = p.fields.remove(at);
        if let Some(original) = draft.original {
            p.removed.push(original.name);
        }
        p.active_field = p.active_field.min(p.fields.len().saturating_sub(1));
    }

    pub fn lib_properties_move_field(&mut self, at: usize, down: bool) {
        let p = props(self);
        let to = if down { at + 1 } else { at.wrapping_sub(1) };
        if at < MANDATORY || to < MANDATORY || to >= p.fields.len() || p.fields[at].mandatory || p.fields[to].mandatory {
            return;
        }
        p.fields.swap(at, to);
        p.active_field = to;
    }

    pub fn lib_properties_field_flag(&mut self, at: usize, which: &'static str) {
        let Some(field) = props(self).fields.get_mut(at) else { return };
        match which {
            "visible" => field.visible = !field.visible,
            "show_name" => field.show_name = !field.show_name,
            "italic" => field.italic = !field.italic,
            "bold" => field.bold = !field.bold,
            _ => field.vertical = !field.vertical,
        }
    }

    pub fn lib_properties_field_align(&mut self, at: usize, vertical: bool, choice: usize) {
        let Some(field) = props(self).fields.get_mut(at) else { return };
        if vertical {
            field.v = choice;
        } else {
            field.h = choice;
        }
    }
}
