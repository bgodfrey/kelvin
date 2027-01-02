// Port of KiCad 10.0.8 pcbnew/widgets/pcb_properties_panel.cpp and eeschema/widgets/sch_properties_panel.cpp (valueChanging, valueChanged) and common/widgets/properties_panel.cpp (onCharHook).

use kelvin_engine::core::{Author, Call, CommandError, Transaction};
use kelvin_engine::font::strings::{EscapeContext, escape_string};
use kelvin_engine::kiid::Kiid;
use kelvin_engine::libeval::units::EdaUnits;
use kelvin_engine::sch::common::Color as Rgba;
use kelvin_engine::properties::{self, ItemRef, Property as Prop, Value};
use kelvin_engine::settings::color4d::Color4d;
use rune::{TextEdit, Tx};
use serde_json::{Value as Json, json};

use super::super::model::{PropValue, Property, Units};
use super::super::props::{self, ChoiceList, Edit, Picked};
use super::super::{State, View};
use super::choose::{self, Choice};
use super::color::{Host, Picker};
use super::held::Scope;
use super::value::{self, Doc};
use super::{cell_key, row_key};

pub const LABEL: &str = "Edit Properties";

const PIN_TEXT_SIZE: Prop = Prop { name: props::PIN_TEXT_SIZE, kind: properties::ValueKind::Int, display: properties::Display::Size, ..Prop::DEFAULT };

#[derive(Default)]
pub struct Draft {
    pub row: Option<String>,
    pub ids: Vec<Kiid>,
    pub field: TextEdit,
    pub display: Option<properties::Display>,
    pub error: Option<String>,
    pub popup: Option<Popup>,
    pub scope: Option<Scope>,
    pub original: String,
    pub stamp: Option<kelvin_engine::core::Stamp>,
    pub reveal: bool,
}

pub enum Popup {
    Choice { list: ChoiceList, mixed: bool, search: TextEdit, index: usize, options: Vec<Choice> },
    Color(Picker),
}

pub fn transaction(property: &str, ids: &[Kiid], value: &Json) -> Transaction {
    let calls = ids.iter().map(|id| Call { command: "item.set".into(), args: json!({ "id": id.to_string(), "property": property, "value": value }) }).collect();
    Transaction { label: LABEL.into(), author: Author::Human, calls }
}

fn refused(error: &CommandError) -> String {
    match error {
        CommandError::PropertyOutOfRange { name, reason } => format!("{name}: {reason}"),
        other => other.to_string(),
    }
}

pub fn prepare(items: &[Picked], ids: &[Kiid], name: &str, doc: Doc, make: impl FnOnce(&'static Prop) -> Result<Value, String>) -> Result<Option<Transaction>, String> {
    let Some(front) = items.first() else { return Ok(None) };
    let cx = front.cx();
    let Some(listed) = properties::find_for(&cx, &front.item, name) else { return Ok(None) };
    let prop = listed.prop;
    let value = make(prop)?;
    if let Some(validator) = prop.validator {
        validator.check(&cx, &front.item, &value).map_err(|error| value::refusal(prop, &value, &error, doc))?;
    }
    if items.iter().all(|p| properties::get(&p.cx(), &p.item, name).is_ok_and(|v| v == value)) {
        return Ok(None);
    }
    Ok(Some(transaction(prop.name, ids, &value::to_json(prop, &value, doc))))
}

impl State {
    pub fn doc_kind(&self) -> Doc {
        let units = match self.doc.cursor.units {
            Units::Mm => EdaUnits::Mm,
            Units::Mil => EdaUnits::Mils,
            Units::Inch => EdaUnits::Inch,
        };
        Doc { schematic: self.ui.view == View::Schematic, units, origin: Some(self.display_origin_transforms()) }
    }

    pub(super) fn edits_free_text(&self) -> bool {
        use kelvin_engine::properties::ItemRef;
        if self.ui.inspect.row.as_deref() != Some("Text") {
            return false;
        }
        let picked = self.picked(&self.ui.inspect.ids);
        !picked.is_empty() && picked.iter().all(|picked| matches!(picked.item, ItemRef::PcbText(_) | ItemRef::PcbTextBox(_) | ItemRef::PcbTableCell(_) | ItemRef::SchText(_) | ItemRef::SchTextBox(_)))
    }

    pub(super) fn picked(&self, ids: &[Kiid]) -> Vec<Picked<'_>> {
        let Some(engine) = &self.engine else { return Vec::new() };
        let design = engine.design();
        match (self.ui.view, &self.sheets, &design.schematic, &design.board) {
            (View::Schematic, Some(sheets), Some(schematic), _) => {
                props::screen_items(sheets.screen(schematic), ids, &schematic.hierarchy[sheets.current].path)
            }
            (View::Board, _, _, Some((_, board))) => props::board_items(board, &ids.iter().copied().collect()),
            (View::Footprint, ..) => self.footprint_editor.board.as_ref().map(|board| props::board_items(board, &ids.iter().copied().collect())).unwrap_or_default(),
            _ => Vec::new(),
        }
    }

    pub fn inspected(&self, name: &str) -> Option<&Property> {
        self.doc.selection.as_ref()?.groups.iter().flat_map(|g| &g.props).find(|p| p.name == name)
    }

    pub fn front_value(&self, name: &str) -> Option<Value> {
        let picked = self.picked(&self.ui.inspect.ids);
        let front = picked.first()?;
        properties::get(&front.cx(), &front.item, name).ok()
    }

    fn write(&mut self, name: &str, ids: &[Kiid], make: impl FnOnce(&'static Prop) -> Result<Value, String>) -> Result<(), String> {
        let doc = self.doc_kind();
        let carriers: Vec<Kiid> = ids
            .iter()
            .copied()
            .filter(|id| self.picked(&[*id]).first().is_some_and(|picked| properties::find_for(&picked.cx(), &picked.item, name).is_some()))
            .collect();
        let Some(tx) = prepare(&self.picked(&carriers), &carriers, name, doc, make)? else { return Ok(()) };
        self.send(tx)
    }

    pub(in crate::shell) fn write_field(&mut self, name: &str, ids: &[Kiid], text: &str) -> Result<(), String> {
        if self.inspected(name).is_some_and(|p| p.value == PropValue::Text(text.to_owned())) {
            return Ok(());
        }
        let escaped = if self.ui.view == View::Board { text.to_owned() } else { escape_string(text, EscapeContext::QuotedStr) };
        let calls = ids.iter().map(|id| Call { command: "field.set".into(), args: json!({ "id": id.to_string(), "field": name, "text": escaped }) }).collect();
        self.send(Transaction { label: LABEL.into(), author: Author::Human, calls })?;
        if name == "Footprint" {
            for &id in ids {
                super::super::footprint_offer::offer_for_symbol(self, id, text);
            }
        }
        Ok(())
    }

    fn is_pin_row(&self, ids: &[Kiid]) -> bool {
        self.picked(ids).first().is_some_and(|p| matches!(p.item, ItemRef::SchSheetPin(_)))
    }

    fn write_pin(&mut self, name: &str, ids: &[Kiid], text: &str, shape: Option<i32>) -> Result<(), String> {
        let doc = self.doc_kind();
        let args = match name {
            props::PIN_NAME => json!({ "name": escape_string(text, EscapeContext::QuotedStr) }),
            props::PIN_SHAPE => json!({ "shape": shape.and_then(|shape| props::PIN_SHAPES.get(shape as usize)) }),
            props::PIN_FONT => json!({ "font": text }),
            _ => {
                let size = value::parse(&PIN_TEXT_SIZE, text, doc)?;
                json!({ "size": value::to_json(&PIN_TEXT_SIZE, &size, doc) })
            }
        };
        let calls = ids
            .iter()
            .map(|id| {
                let mut args = args.clone();
                args["id"] = json!(id.to_string());
                Call { command: "sheet_pin.set".into(), args }
            })
            .collect();
        self.send(Transaction { label: LABEL.into(), author: Author::Human, calls })
    }

    fn write_text_exclusion(&mut self, ids: &[Kiid], on: bool) -> Result<(), String> {
        let call = Call { command: "item.set_attribute".into(), args: json!({ "ids": ids.iter().map(Kiid::to_string).collect::<Vec<_>>(), "attribute": "exclude_from_sim", "value": on }) };
        self.send(Transaction { label: LABEL.into(), author: Author::Human, calls: vec![call] })
    }

    fn write_pin_style(&mut self, ids: &[Kiid], style: Json) -> Result<(), String> {
        let calls = ids
            .iter()
            .map(|id| {
                let mut args = style.clone();
                args["id"] = json!(id.to_string());
                Call { command: "sheet_pin.set".into(), args }
            })
            .collect();
        self.send(Transaction { label: LABEL.into(), author: Author::Human, calls })
    }

    fn is_field_row(&self, name: &str, ids: &[Kiid]) -> bool {
        let picked = self.picked(ids);
        !picked.is_empty() && picked.iter().all(|p| properties::find_for(&p.cx(), &p.item, name).is_none())
    }

    fn send(&mut self, tx: Transaction) -> Result<(), String> {
        if self.footprint_3d_shown() {
            return Err("Switch to 2D to edit the footprint.".to_owned());
        }
        let Some(engine) = self.engine.as_mut() else { return Ok(()) };
        engine.set_free_pads(self.ui.pcbnew.editing_allow_free_pads);
        engine.set_autoplace_options(self.ui.eeschema.autoplace_fields_allow_rejustify, self.ui.eeschema.autoplace_fields_align_to_grid);
        let started = std::time::Instant::now();
        let applied = engine.apply(tx).map_err(|error| refused(&error.error));
        eprintln!("kelvin: engine command {:.1} ms on the frame (inspector)", started.elapsed().as_secs_f64() * 1000.0);
        let applied = applied?;
        if !applied.diff.is_empty() {
            self.refresh_after(&applied.diff);
        }
        Ok(())
    }

    fn settle(&mut self, name: &str, result: Result<(), String>, tx: &mut Tx) -> bool {
        match result {
            Ok(()) => {
                *self.ui.inspect = Draft::default();
                true
            }
            Err(message) => {
                self.ui.inspect.row = Some(name.to_owned());
                self.ui.inspect.error = Some(message);
                self.ui.inspect.reveal = true;
                self.ui.inspect.field.focused = self.ui.inspect.popup.is_none() && self.inspected(name).is_some_and(|p| p.edit == Edit::Field);
                tx.scroll_into_view(row_key(name));
                false
            }
        }
    }

    pub fn editing_object(&self) -> Option<&'static str> {
        let form = self.palette.form.as_ref()?;
        let dialog = form.dialog?;
        if !dialog.selection || form.ids.len() != 1 {
            return None;
        }
        if form.table.is_none() && !Kiid::parse(&form.ids[0]).is_some_and(|id| self.selected.contains(&id)) {
            return None;
        }
        Some(dialog.title)
    }

    fn field_start(&self, p: &Property, ids: &[Kiid]) -> (Option<properties::Display>, String) {
        if self.is_pin_row(ids) {
            return match &p.value {
                PropValue::Text(text) => (None, text.clone()),
                PropValue::Distance { iu, .. } => (Some(PIN_TEXT_SIZE.display), value::field_text(&PIN_TEXT_SIZE, &Value::Int(*iu as i32), self.doc_kind())),
                _ => (None, String::new()),
            };
        }
        let picked = self.picked(ids);
        let prop = picked.first().and_then(|front| properties::find_for(&front.cx(), &front.item, &p.name)).map(|listed| listed.prop);
        let current = picked.first().and_then(|front| properties::get(&front.cx(), &front.item, &p.name).ok());
        let text = match (prop, current) {
            (Some(prop), Some(v)) if p.value != PropValue::Mixed => value::field_text(prop, &v, self.doc_kind()),
            (None, _) => match &p.value {
                PropValue::Text(text) => text.clone(),
                _ => String::new(),
            },
            _ => String::new(),
        };
        (prop.map(|p| p.display), text)
    }

    fn open_field(&mut self, text: String, from: usize) {
        let mut field = TextEdit::new(text);
        field.set_selection(from, field.text.len());
        field.focused = true;
        self.ui.inspect.field = field;
    }

    pub fn resume_held(&mut self, name: &str, tx: &mut Tx) {
        if self.editing_object().is_some() || self.refused_view_only("Editing is off") || !self.commit_edit(tx) {
            return;
        }
        let Some(p) = self.inspected(name).filter(|p| p.edit == Edit::Field).cloned() else { return };
        let ids = self.inspected_selection();
        let scope = self.draft_scope(&ids);
        let (_, current) = self.field_start(&p, &ids);
        let Some(engine) = self.engine.as_ref() else { return };
        if self.ui.inspect_held.moved_on(&scope, name, &current, engine.stamp()) {
            return;
        }
        let Some(kept) = self.ui.inspect_held.take(&scope, name) else { return };
        self.begin_edit(name, tx);
        let from = kept.text.len();
        self.open_field(kept.text, from);
        self.ui.inspect.error = kept.error;
    }

    pub fn begin_edit(&mut self, name: &str, tx: &mut Tx) {
        if self.editing_object().is_some() || self.refused_view_only("Editing is off") {
            return;
        }
        if self.ui.inspect.row.as_deref() == Some(name) && self.ui.inspect.popup.is_none() && self.ui.inspect.field.focused {
            return;
        }
        if !self.commit_edit(tx) {
            return;
        }
        let Some(p) = self.inspected(name).cloned() else { return };
        let ids = self.inspected_selection();
        tx.scroll_into_view(row_key(name));
        let scope = self.draft_scope(&ids);
        let draft = Draft { row: Some(p.name.clone()), ids: ids.clone(), scope: Some(scope.clone()), ..Draft::default() };
        match p.edit {
            Edit::ReadOnly(_) => {}
            Edit::Toggle => {
                let on = p.value != PropValue::Flag(true);
                let result = if props::is_text_exclusion_row(&p.name, &self.picked(&ids)) {
                    self.write_text_exclusion(&ids, on)
                } else if self.is_pin_row(&ids) {
                    self.write_pin_style(&ids, if p.name == props::PIN_BOLD { json!({ "bold": on }) } else { json!({ "italic": on }) })
                } else {
                    self.write(&p.name, &ids, |_| Ok(Value::Bool(on)))
                };
                self.settle(&p.name, result, tx);
                tx.focus(cell_key(&p.name), tx.by_keys());
            }
            Edit::Field => {
                *self.ui.inspect = draft;
                let (display, text) = self.field_start(&p, &ids);
                self.ui.inspect.display = display;
                self.ui.inspect.original = text.clone();
                self.ui.inspect.stamp = self.engine.as_ref().map(|engine| engine.stamp());
                self.open_field(text, 0);
            }
            Edit::Choice { list, current } => {
                *self.ui.inspect = draft;
                let mixed = p.value == PropValue::Mixed;
                let options = choose::options(self, list, "", mixed);
                let index = options.iter().position(|o| Some(o.value) == current).unwrap_or(0);
                let mut search = TextEdit::new("");
                search.focused = choose::filtered(list);
                self.ui.inspect.popup = Some(Popup::Choice { list, mixed, search, index, options });
                tx.scroll_into_view(choose::option_key(index));
            }
            Edit::Color => {
                *self.ui.inspect = draft;
                let color = match self.front_value(&p.name) {
                    Some(Value::Color(c)) if p.value != PropValue::Mixed => c,
                    _ => Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.0 },
                };
                let previous = Color4d::new(color.r, color.g, color.b, color.a);
                self.ui.inspect.popup = Some(Popup::Color(Picker::new(previous, Color4d::UNSPECIFIED, Host::Inspector)));
            }
        }
    }

    pub fn commit_edit(&mut self, tx: &mut Tx) -> bool {
        if self.editing_object().is_some() {
            *self.ui.inspect = Draft::default();
            return true;
        }
        if self.park_stale_draft() {
            return true;
        }
        let d = &self.ui.inspect;
        let Some(name) = d.row.clone() else { return true };
        let field_open = d.popup.is_none() && self.inspected(&name).is_none_or(|p| p.edit == Edit::Field);
        let abandoned = d.error.is_some() && !d.field.focused;
        if !field_open || abandoned {
            *self.ui.inspect = Draft::default();
            return true;
        }
        let text = d.field.text.clone();
        let ids = d.ids.clone();
        if self.inspected(&name).is_some_and(|p| p.value == PropValue::Mixed) && text.trim().is_empty() {
            *self.ui.inspect = Draft::default();
            return true;
        }
        let scope = self.ui.inspect.scope.take();
        let doc = self.doc_kind();
        let result = if self.is_pin_row(&ids) {
            self.write_pin(&name, &ids, &text, None)
        } else if self.is_field_row(&name, &ids) {
            self.write_field(&name, &ids, &text)
        } else {
            self.write(&name, &ids, |prop| value::parse(prop, &text, doc))
        };
        let done = self.settle(&name, result, tx);
        if !done {
            self.ui.inspect.scope = scope;
        } else if let Some(scope) = scope {
            self.ui.inspect_held.committed(&scope, &name, &text);
        }
        done
    }

    pub fn cancel_edit(&mut self, tx: &mut Tx) {
        if let Some(name) = self.ui.inspect.row.take() {
            tx.focus(cell_key(&name), true);
        }
        *self.ui.inspect = Draft::default();
    }

    pub fn choose(&mut self, value: i32, tx: &mut Tx) {
        if value == choose::KEEP {
            return self.cancel_edit(tx);
        }
        let Some(name) = self.ui.inspect.row.clone() else { return };
        let ids = self.ui.inspect.ids.clone();
        self.ui.inspect.popup = None;
        let font = (name == props::PIN_FONT).then(|| kelvin_engine::font::font_choices(true).get(value as usize).cloned().unwrap_or_default());
        let result = if self.is_pin_row(&ids) { self.write_pin(&name, &ids, font.as_deref().unwrap_or(""), Some(value)) } else { self.write(&name, &ids, |_| Ok(Value::Enum(value))) };
        self.settle(&name, result, tx);
        tx.focus(cell_key(&name), tx.by_keys());
    }

    pub fn apply_color(&mut self, tx: &mut Tx) {
        let (Some(name), Some(Popup::Color(picker))) = (self.ui.inspect.row.clone(), &self.ui.inspect.popup) else { return };
        let color = picker.rgba();
        let ids = self.ui.inspect.ids.clone();
        self.ui.inspect.popup = None;
        let result = if self.is_pin_row(&ids) {
            self.write_pin_style(&ids, json!({ "color": format!("#{:02x}{:02x}{:02x}{:02x}", (color.r * 255.0).round() as u8, (color.g * 255.0).round() as u8, (color.b * 255.0).round() as u8, (color.a * 255.0).round() as u8) }))
        } else {
            self.write(&name, &ids, |_| Ok(Value::Color(color)))
        };
        self.settle(&name, result, tx);
        tx.focus(cell_key(&name), tx.by_keys());
    }

    pub fn editable(&self) -> Vec<String> {
        if self.editing_object().is_some() {
            return Vec::new();
        }
        let Some(sel) = &self.doc.selection else { return Vec::new() };
        super::entries(self, sel).filter_map(|entry| match entry {
            super::Entry::Prop(p) if !matches!(p.edit, Edit::ReadOnly(_)) => Some(p.name.clone()),
            _ => None,
        }).collect()
    }

    pub fn travel(&mut self, from: &str, forward: bool, tx: &mut Tx) -> bool {
        if !self.commit_edit(tx) {
            return true;
        }
        let rows = self.editable();
        let next = match (rows.iter().position(|r| r == from), forward) {
            (Some(i), true) => (i + 1 < rows.len()).then_some(i + 1),
            (Some(i), false) => i.checked_sub(1),
            (None, true) => (!rows.is_empty()).then_some(0),
            (None, false) => rows.len().checked_sub(1),
        };
        let Some(next) = next else { return false };
        let name = &rows[next];
        tx.scroll_into_view(row_key(&name));
        if self.inspected(&name).is_some_and(|p| p.edit == Edit::Field) {
            self.begin_edit(&name, tx);
        } else {
            tx.focus_when_shown(cell_key(&name), true);
        }
        true
    }

    pub fn draft_live(&self) -> bool {
        self.ui.inspect.ids.iter().all(|id| self.selected.contains(id))
    }

    fn commit_behind_checks(&mut self, tx: &mut Tx) -> bool {
        if self.park_stale_draft() {
            return true;
        }
        let followed = self.follow_inspector_drafts();
        let d = &self.ui.inspect;
        let Some(name) = d.row.as_deref() else { return followed };
        if !self.draft_live() || d.popup.is_some() || self.inspected(name).is_some_and(|p| p.edit != Edit::Field) {
            return followed;
        }
        let unsent = d.error.is_none();
        if unsent {
            self.commit_edit(tx);
        }
        if self.ui.inspect.row.is_some() {
            self.ui.inspect.field.focused = true;
            self.ui.inspect.reveal = true;
        }
        unsent || followed
    }

    pub fn commit_blurred(&mut self, tx: &mut Tx) -> bool {
        if super::super::dock::properties::behind_checks(self) {
            return self.commit_behind_checks(tx);
        }
        if let Some(name) = self.ui.inspect.row.clone().filter(|_| std::mem::take(&mut self.ui.inspect.reveal)) {
            tx.scroll_into_view(row_key(&name));
        }
        if self.park_stale_draft() {
            return true;
        }
        let followed = self.follow_inspector_drafts();
        let d = &self.ui.inspect;
        let Some(name) = d.row.as_deref() else { return followed };
        if !self.draft_live() {
            *self.ui.inspect = Draft::default();
            return true;
        }
        if d.popup.is_some() || d.field.focused || self.inspected(name).is_some_and(|p| p.edit != Edit::Field) {
            return followed;
        }
        self.commit_edit(tx);
        true
    }
}
