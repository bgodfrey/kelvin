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
        if !self.fields_table_settle() {
            return;
        }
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
        if !self.fields_table_settle() {
            return;
        }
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
        if !self.fields_table_settle() {
            return;
        }
        let t = table(self);
        let Some(at) = t.selected else { return };
        let Some(c) = t.columns.get(at).filter(|c| c.user_field()).cloned() else { return };
        let name = t.name_edit.text.clone();
        if name == c.name {
            t.field_error = None;
            return;
        }
        if name.is_empty() {
            let refusal = self.tr("Field must have a name.").to_owned();
            table(self).field_error = Some(refusal);
            return;
        }
        if t.named(&name) {
            let refusal = self.tr_with("Field name %s already exists.", &[&name]);
            table(self).field_error = Some(refusal);
            return;
        }
        if name.starts_with("${") {
            let refusal = self.tr("A name in ${\u{2026}} is a variable, not a field.").to_owned();
            table(self).field_error = Some(refusal);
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
                    self.fields_table_say("Renamed field %s to %s.", &[&c.name, &name], true);
                }
                self.fields_table_load();
            }
            Err(error) => table(self).field_error = Some(error),
        }
    }

    pub fn fields_table_move_field(&mut self, forward: bool) {
        if !self.fields_table_settle() {
            return;
        }
        self.fields_table_commit_label();
        let t = table(self);
        let Some(at) = t.selected else { return };
        let to = if forward { at + 1 } else { at.wrapping_sub(1) };
        if to >= t.columns.len() {
            return;
        }
        t.move_column(at, to);
        t.selected = Some(to);
    }

    pub fn fields_table_remove_field(&mut self) {
        if !self.fields_table_settle() {
            return;
        }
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
                self.fields_table_say("Removed field %s.", &[&c.name], true);
                self.fields_table_load();
            }
            Ok(None) => {
                let refusal = self.tr_with("No symbol has the field %s: the project's field name templates list it.", &[&c.name]);
                table(self).field_error = Some(refusal);
            }
            Err(error) => table(self).field_error = Some(error),
        }
    }

    pub fn fields_table_add_field(&mut self, tx: &mut Tx) {
        if !self.fields_table_settle() {
            return;
        }
        let t = table(self);
        let name = t.new_field.as_ref().map(|edit| edit.text.trim().to_owned()).unwrap_or_default();
        if name.is_empty() {
            let refusal = self.tr("Field must have a name.").to_owned();
            table(self).new_error = Some(refusal);
            return;
        }
        if t.named(&name) {
            let refusal = self.tr_with("Field name '%s' already in use.", &[&name]);
            table(self).new_error = Some(refusal);
            return;
        }
        if name.starts_with("${") {
            let refusal = self.tr("A name in ${\u{2026}} is a variable, not a field.").to_owned();
            table(self).new_error = Some(refusal);
            return;
        }
        let call = Call { command: "symbol.add_field".into(), args: json!({ "name": name }) };
        match self.engine_apply(call) {
            Ok(_) => {
                let t = table(self);
                t.columns.push(super::Column { name: name.clone(), label: name.clone(), show: true, group_by: false });
                t.new_field = None;
                t.new_error = None;
                t.selected = None;
                self.fields_table_say("Added field %s to every symbol.", &[&name], true);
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
