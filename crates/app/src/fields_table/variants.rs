// Port of KiCad 10.0.8 eeschema/dialogs/dialog_symbol_fields_table.cpp (onAddVariant, onDeleteVariant, onRenameVariant, onCopyVariant, onEditVariantDescription, syncVariantSelection): the variant strip of the table in Kelvin's look, a choice with Add, Rename, Copy, Description and Delete.

use crate::shell::chrome::Cut;
use kelvin_engine::core::Call;
use rune::{El, Key, TextEdit, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Select, SelectAppearance, TextInput};
use serde_json::{Map, Value, json};

use super::{FieldsTable, table};
use crate::shell::State;
use crate::theme::{Colors, text as ty};

pub const DEFAULT: &str = "< Default >";
pub const STRIP_H: f32 = 44.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Add,
    Rename,
    Copy,
    Description,
}

impl Action {
    fn label(self) -> &'static str {
        match self {
            Action::Add => "New variant name",
            Action::Rename => "New name of the variant",
            Action::Copy => "Name of the copy",
            Action::Description => "Description of the variant",
        }
    }

    fn command(self) -> &'static str {
        match self {
            Action::Add => "variant.add",
            Action::Rename => "variant.rename",
            Action::Copy => "variant.copy",
            Action::Description => "variant.set_description",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub action: Action,
    pub input: TextEdit,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct Variants {
    pub names: Vec<String>,
    pub descriptions: Map<String, Value>,
    pub current: String,
    pub menu: bool,
    pub entry: Option<Entry>,
}

impl Variants {
    fn labels(&self) -> Vec<&str> {
        std::iter::once(DEFAULT).chain(self.names.iter().map(String::as_str)).collect()
    }

    fn current_label(&self) -> &str {
        if self.current.is_empty() { DEFAULT } else { &self.current }
    }

    pub fn is_default(&self) -> bool {
        self.current.is_empty()
    }
}

pub fn strip(t: &FieldsTable, c: &Colors, layer: &mut Vec<El>, compact: bool) -> El {
    let k = &t.kit;
    let v = &t.variants;
    let labels = v.labels();
    let choice = Select::new("fields-variant", &labels)
        .appearance(SelectAppearance::Field)
        .width(if compact { 124.0 } else { 190.0 })
        .current(Some(v.current_label()))
        .label("Variant")
        .open(v.menu)
        .on_toggle(|s: &mut State| {
            let v = &mut table(s).variants;
            v.menu = !v.menu;
        })
        .on_close(|s: &mut State| table(s).variants.menu = false)
        .on_choose(|s: &mut State, chosen, _| s.fields_table_choose_variant(chosen))
        .build(k, layer);
    let title = text("Variant").font(ty::MICRO).color(c.ink_muted);
    let line = row().h(STRIP_H).px(16.0).gap(if compact { 4.0 } else { 8.0 }).items_center().border_sides([0.0, 0.0, 0.5, 0.0], c.rule).child(title).child(choice);
    match &v.entry {
        None => {
            let button = |label: &'static str, key: &'static str, help: &'static str, disabled: bool, action: Option<Action>| {
                Button::new(label)
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Regular)
                    .disabled(disabled)
                    .help(help)
                    .on_press(move |s: &mut State| match action {
                        Some(action) => s.fields_table_variant_begin(action),
                        None => s.fields_table_variant_delete(),
                    })
                    .build(k)
                    .key(key)
            };
            let default = v.is_default();
            line.child(button("Add", "fields-variant-add", "Add a variant and make it the current one.", false, Some(Action::Add)))
                .child(button("Rename", "fields-variant-rename", if default { "Cannot rename the default variant." } else { "Rename the variant." }, default, Some(Action::Rename)))
                .child(button("Copy", "fields-variant-copy", if default { "Cannot copy the default variant." } else { "Copy the variant under a new name." }, default, Some(Action::Copy)))
                .child(button("Description", "fields-variant-description", if default { "Cannot edit the default variant description." } else { "Edit the description of the variant." }, default, Some(Action::Description)))
                .child(button("Delete", "fields-variant-delete", if default { "Cannot delete the default variant." } else { "Delete the variant and its values. Undo brings it back." }, default, None))
        }
        Some(entry) => {
            let input = TextInput::new(&entry.input)
                .width(None)
                .label(entry.action.label())
                .placeholder(entry.action.label())
                .text_style(ty::LABEL)
                .height(28.0)
                .invalid(entry.error.is_some())
                .on_edit(|s: &mut State| &mut table(s).variants.entry.as_mut().expect("a variant is being named").input)
                .on_change(|s: &mut State, _| {
                    if let Some(entry) = table(s).variants.entry.as_mut() {
                        entry.error = None;
                    }
                })
                .on_submit(|s: &mut State, _| s.fields_table_variant_commit())
                .on_key(|s: &mut State, ev: &rune::KeyEvent, _| {
                    let cancel = ev.key == Key::Escape;
                    if cancel {
                        s.fields_table_variant_cancel();
                    }
                    cancel
                })
                .build(k)
                .key("fields-variant-name")
                .autofocus();
            let empty = entry.input.text.trim().is_empty() && entry.action != Action::Description;
            let ok = Button::new("Save variant name").control_size(ControlSize::Regular).disabled(empty).on_press(|s: &mut State| s.fields_table_variant_commit()).build(k).key("fields-variant-ok");
            let cancel = Button::new("Cancel").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(|s: &mut State| s.fields_table_variant_cancel()).build(k).key("fields-variant-cancel");
            let error = entry.error.as_ref().map(|message| Cut::Tail.text(message).font(ty::LABEL).color(c.error).min_w(0.0).shrink());
            line.child(input.grow(1.0).min_w(0.0)).child(ok).child(cancel).children(error)
        }
    }
}

impl State {
    pub(super) fn fields_table_load_variants(&mut self) {
        let Some(result) = self.engine.as_ref().and_then(|engine| engine.query("variants", &json!({})).ok()) else { return };
        let list = &result["schematic"];
        let v = &mut table(self).variants;
        v.names = list["names"].as_array().into_iter().flatten().filter_map(|name| name.as_str().map(str::to_owned)).collect();
        v.descriptions = list["descriptions"].as_object().cloned().unwrap_or_default();
        v.current = list["current"].as_str().unwrap_or_default().to_owned();
    }

    pub fn fields_table_choose_variant(&mut self, label: &str) {
        let name = if label == DEFAULT { "" } else { label };
        let v = &mut table(self).variants;
        v.menu = false;
        if v.current == name {
            return;
        }
        match self.engine_apply(Call { command: "variant.set_current".into(), args: json!({ "editor": "schematic", "name": name }) }) {
            Ok(_) => {
                self.fields_table_load_variants();
                self.fields_table_load();
                if name.is_empty() {
                    self.close_versions();
                } else {
                    self.show_versions(name.to_owned());
                }
                table(self).say(format!("The table shows the variant {}.", if name.is_empty() { DEFAULT } else { name }), false);
            }
            Err(error) => table(self).refuse(error),
        }
    }

    pub fn fields_table_variant_begin(&mut self, action: Action) {
        let v = &mut table(self).variants;
        let text = match action {
            Action::Add => String::new(),
            Action::Rename => v.current.clone(),
            Action::Copy => format!("{}_copy", v.current),
            Action::Description => v.descriptions.get(&v.current).and_then(Value::as_str).unwrap_or_default().to_owned(),
        };
        let input = crate::cells::selected_edit(text);
        v.entry = Some(Entry { action, input, error: None });
    }

    pub fn fields_table_variant_cancel(&mut self) {
        table(self).variants.entry = None;
    }

    pub fn fields_table_variant_commit(&mut self) {
        let v = &table(self).variants;
        let Some(entry) = v.entry.as_ref() else { return };
        let typed = entry.input.text.trim().to_owned();
        let args = match entry.action {
            Action::Add => json!({ "editor": "schematic", "name": typed }),
            Action::Rename | Action::Copy => json!({ "editor": "schematic", "name": v.current, "new_name": typed }),
            Action::Description => json!({ "editor": "schematic", "name": v.current, "description": typed }),
        };
        let action = entry.action;
        match self.engine_apply(Call { command: action.command().into(), args }) {
            Ok(_) => {
                table(self).variants.entry = None;
                self.fields_table_load_variants();
                self.fields_table_load();
                let done = match action {
                    Action::Add => format!("Variant {typed} added."),
                    Action::Rename => format!("Variant renamed to {typed}."),
                    Action::Copy => format!("Variant copied to {typed}."),
                    Action::Description => "Description saved.".to_owned(),
                };
                table(self).say(done, true);
            }
            Err(error) => {
                if let Some(entry) = table(self).variants.entry.as_mut() {
                    entry.error = Some(error);
                }
            }
        }
    }

    pub fn fields_table_variant_delete(&mut self) {
        let name = table(self).variants.current.clone();
        if name.is_empty() {
            return;
        }
        match self.engine_apply(Call { command: "variant.delete".into(), args: json!({ "editor": "schematic", "name": name }) }) {
            Ok(_) => {
                self.fields_table_load_variants();
                self.fields_table_load();
                table(self).say(format!("Variant {name} deleted."), true);
            }
            Err(error) => table(self).refuse(error),
        }
    }
}
