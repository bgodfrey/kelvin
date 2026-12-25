// Port of KiCad 10.0.8 eeschema/dialogs/dialog_symbol_fields_table.cpp: OnAddField, OnRenameField, OnRemoveField, and the label column of the view controls.

use kelvin_engine::core::Call;
use rune::{TextEdit, Tx};
use serde_json::json;

use super::{FieldsTable, MANDATORY, cell_key, table};
use crate::shell::State;

fn duplicates(a: &str, b: &str) -> bool {
    let mandatory = |name: &str| MANDATORY.iter().any(|m| m.eq_ignore_ascii_case(name));
    if mandatory(a) || mandatory(b) { a.eq_ignore_ascii_case(b) } else { a == b }
}

impl FieldsTable {
    fn named(&self, name: &str) -> bool {
        self.columns.iter().any(|c| duplicates(&c.name, name))
    }
}

impl State {
    pub fn fields_table_select_field(&mut self, at: usize) {
        self.fields_table_commit_label();
        self.fields_table_commit_name();
        let t = table(self);
        if t.field_error.is_some() {
            return;
        }
        if t.selected == Some(at) {
            t.selected = None;
            return;
        }
        let Some(c) = t.columns.get(at) else { return };
        t.name_edit = TextEdit::new(&c.name);
        t.label_edit = TextEdit::new(&c.label);
        t.selected = Some(at);
    }

    pub fn fields_table_commit_label(&mut self) {
        let t = table(self);
        let Some(at) = t.selected else { return };
        let label = t.label_edit.text.clone();
        let Some(c) = t.columns.get_mut(at) else { return };
        if c.label != label {
            c.label = label;
            self.fields_table_load();
        }
    }

    pub fn fields_table_commit_name(&mut self) {
        let t = table(self);
        let Some(at) = t.selected else { return };
        let Some(c) = t.columns.get(at).filter(|c| c.user_field()).cloned() else { return };
        let name = t.name_edit.text.clone();
        if name == c.name {
            t.field_error = None;
            return;
        }
        if name.is_empty() {
            t.field_error = Some("Field must have a name.".into());
            return;
        }
        if t.named(&name) {
            t.field_error = Some(format!("Field name {name} already exists."));
            return;
        }
        if name.starts_with("${") {
            t.field_error = Some("A name in ${\u{2026}} is a variable, not a field.".into());
            return;
        }
        let call = Call { command: "symbol.rename_field".into(), args: json!({ "from": c.name, "to": name, "keep_empty": true }) };
        match self.engine_apply(call) {
            Ok(done) => {
                let t = table(self);
                if let Some(column) = t.columns.get_mut(at) {
                    if column.label == c.name {
                        column.label = name.clone();
                        t.label_edit = TextEdit::new(name.clone());
                    }
                    column.name = name.clone();
                }
                t.field_error = None;
                if done.is_some() {
                    t.say(format!("Renamed field {} to {name}.", c.name), true);
                }
                self.fields_table_load();
            }
            Err(error) => table(self).field_error = Some(error),
        }
    }

    pub fn fields_table_move_field(&mut self, forward: bool) {
        self.fields_table_commit_label();
        let t = table(self);
        let Some(at) = t.selected else { return };
        let to = if forward { at + 1 } else { at.wrapping_sub(1) };
        if to >= t.columns.len() {
            return;
        }
        t.columns.swap(at, to);
        t.selected = Some(to);
        self.fields_table_load();
    }

    pub fn fields_table_remove_field(&mut self) {
        let t = table(self);
        let Some(at) = t.selected else { return };
        let Some(c) = t.columns.get(at).filter(|c| c.user_field()).cloned() else { return };
        let call = Call { command: "symbol.remove_field".into(), args: json!({ "name": c.name }) };
        match self.engine_apply(call) {
            Ok(Some(_)) => {
                let t = table(self);
                t.columns.remove(at);
                t.selected = None;
                t.field_error = None;
                t.say(format!("Removed field {}.", c.name), true);
                self.fields_table_load();
            }
            Ok(None) => table(self).field_error = Some(format!("No symbol has the field {}: the project's field name templates list it.", c.name)),
            Err(error) => table(self).field_error = Some(error),
        }
    }

    pub fn fields_table_add_field(&mut self, tx: &mut Tx) {
        let t = table(self);
        let name = t.new_field.text.clone();
        if name.is_empty() {
            t.new_error = Some("Field must have a name.".into());
            return;
        }
        if t.named(&name) {
            t.new_error = Some(format!("Field name '{name}' already in use."));
            return;
        }
        if name.starts_with("${") {
            t.new_error = Some("A name in ${\u{2026}} is a variable, not a field.".into());
            return;
        }
        let call = Call { command: "symbol.add_field".into(), args: json!({ "name": name }) };
        match self.engine_apply(call) {
            Ok(_) => {
                let t = table(self);
                t.columns.push(super::Column { name: name.clone(), label: name.clone(), show: true, group_by: false });
                t.new_field = TextEdit::new("");
                t.new_error = None;
                t.selected = None;
                t.say(format!("Added field {name} to every symbol."), true);
                self.fields_table_load();
                let t = table(self);
                if let Some(column) = t.columns.iter().position(|c| c.name == name) {
                    t.active = (t.active.0, column);
                    tx.focus_when_shown(cell_key(t.active.0, column), true);
                }
            }
            Err(error) => table(self).new_error = Some(error),
        }
    }
}
