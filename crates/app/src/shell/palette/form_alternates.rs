// Port of KiCad 10.0.8 eeschema/dialogs/dialog_pin_properties.cpp (the grid of alternate pin functions: Add, Delete, the name, the electrical type and the graphic style of each row).

use crate::shell::chrome::Cut;
use rune::{Color, Cursor, El, col, el, row, text};
use serde_json::{Value, json};

use super::super::{State, parts};
use super::form::{Form, changed, dialog_label_w, dialog_row};
use crate::dialogs::Dialog;
use crate::dialogs::sch::pin_properties::{shape_label, type_label};
use crate::theme::{Colors, motion, radius, text as ty};

pub const SECTION: &str = "Alternate pin functions";
const KIND_W: f32 = 120.0;

pub struct Alternate {
    pub name: String,
    pub kind: String,
    pub shape: String,
}

pub struct AlternatesDraft {
    pub enabled: bool,
    pub rows: Vec<Alternate>,
    pub selected: Option<usize>,
}

impl AlternatesDraft {
    pub fn json(&self) -> Value {
        Value::Array(self.rows.iter().map(|alternate| json!({ "name": alternate.name, "type": alternate.kind, "shape": alternate.shape })).collect())
    }
}

fn load_selection(form: &mut Form) {
    let Some(draft) = form.alternates.as_ref() else { return };
    let selected = draft.selected.and_then(|at| draft.rows.get(at)).map(|row| (row.name.clone(), row.kind.clone(), row.shape.clone()));
    form.toggle("alt_row", selected.is_some());
    if let Some((name, kind, shape)) = selected {
        form.fill("alt_name", &name);
        form.choose("alt_type", &kind);
        form.choose("alt_shape", &shape);
    }
}

pub fn sync_from_fields(form: &mut Form) {
    let values = form.values();
    let text = |name: &str| values.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
    let Some(draft) = form.alternates.as_mut() else { return };
    if let Some(row) = draft.selected.and_then(|at| draft.rows.get_mut(at)) {
        *row = Alternate { name: text("alt_name"), kind: text("alt_type"), shape: text("alt_shape") };
    }
}

pub fn select(s: &mut State, at: usize) {
    if let Some(form) = s.palette.form.as_mut() {
        if let Some(draft) = form.alternates.as_mut() {
            draft.selected = Some(at);
        }
        load_selection(form);
    }
    changed(s, "alt_row");
}

pub fn add(s: &mut State) {
    let Some(form) = s.palette.form.as_mut() else { return };
    let values = form.values();
    let text = |name: &str| values.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
    let Some(draft) = form.alternates.as_mut() else { return };
    draft.rows.push(Alternate { name: String::new(), kind: text("type"), shape: text("shape") });
    let at = draft.rows.len() - 1;
    select(s, at);
}

pub fn delete(s: &mut State) {
    let Some(form) = s.palette.form.as_mut() else { return };
    if let Some(draft) = form.alternates.as_mut()
        && let Some(at) = draft.selected.filter(|at| *at < draft.rows.len())
    {
        draft.rows.remove(at);
        draft.selected = draft.rows.len().checked_sub(1).map(|last| at.min(last));
    }
    load_selection(form);
    changed(s, "alt_row");
}

fn button(key: &'static str, label: &'static str, enabled: bool, k: &rune_kit::Kit) -> El {
    super::super::chrome::button_if(k, key, label, super::super::chrome::Weight::Secondary, enabled)
}

fn line(at: usize, alternate: &Alternate, selected: bool, c: &Colors) -> El {
    let name = if alternate.name.is_empty() { "(no name)" } else { alternate.name.as_str() };
    row().key(format!("alt-row-{at}"))
        .w_full()
        .h(28.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(radius::TIP)
        .fill(if selected { c.active } else { Color::TRANSPARENT })
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .focusable(true)
        .role("button")
        .label(format!("Alternate {name}"))
        .motion(motion::FAST)
        .on_press(move |s: &mut State| select(s, at))
        .child(Cut::Middle.text(name.to_owned()).font(ty::LABEL).color(if alternate.name.is_empty() { c.ink_muted } else { c.ink }).grow(1.0).min_w(0.0))
        .child(text(type_label(&alternate.kind)).font(ty::LABEL).color(c.ink_muted).w(KIND_W))
        .child(text(shape_label(&alternate.shape)).font(ty::LABEL).color(c.ink_muted).w(KIND_W))
}

pub fn section(form: &Form, dialog: &Dialog, t: &crate::theme::Theme) -> Option<El> {
    let c = &t.c;
    let draft = form.alternates.as_ref().filter(|draft| draft.enabled)?;
    let values = form.values();
    let head = row()
        .w_full()
        .px(8.0)
        .gap(8.0)
        .child(text("Alternate pin name").font(ty::LABEL).color(c.ink_muted).grow(1.0).min_w(0.0))
        .child(text("Electrical type").font(ty::LABEL).color(c.ink_muted).w(KIND_W))
        .child(text("Graphic style").font(ty::LABEL).color(c.ink_muted).w(KIND_W));
    let rows = draft.rows.iter().enumerate().map(|(at, alternate)| line(at, alternate, draft.selected == Some(at), c));
    let empty = draft.rows.is_empty().then(|| text("No alternate function: the pin has one name.").font(ty::LABEL).color(c.ink_muted).px(8.0));
    let buttons = row()
        .gap(8.0)
        .child(button("alt-add", "Add alternate", true, &t.kit).on_press(add))
        .child(if draft.selected.is_some() { button("alt-delete", "Delete alternate", true, &t.kit).on_press(delete) } else { button("alt-delete", "Delete alternate", false, &t.kit) });
    let label_w = dialog_label_w(dialog, form);
    let editors = dialog.controls.iter().enumerate().filter(|(_, control)| control.section == SECTION && (dialog.shown)(&values, control.def.name)).map(|(at, control)| dialog_row(form, at, control.help, control.beside, control.browse, t, label_w));
    Some(col().key("alternates").gap(crate::theme::step::S1H).w_full().child(parts::section_heading(c, SECTION).pt(crate::theme::step::S1H)).child(head).child(el().radius(radius::ROW).w_full().child(col().w_full().children(rows))).children(empty).child(buttons).children(editors))
}

pub mod scenes {
    use super::*;

    pub fn open(s: &mut State) {
        crate::shell::scene_table::open_symbol(s, "Device:R");
        let pin = s.symbol_view("Device", "R").ok().and_then(|view| view.items.iter().find_map(|item| match item {
            kelvin_engine::sch::lib_symbol::LibItem::Pin(pin) if pin.unit == 1 => Some(pin.uuid),
            _ => None,
        }));
        if let Some(pin) = pin {
            s.set_selection([pin].into_iter().collect());
            s.run(crate::shell::keymap::Action::Properties);
            for (name, kind) in [("SDA", "bidirectional"), ("MOSI", "output")] {
                add(s);
                if let Some(form) = s.palette.form.as_mut() {
                    form.fill("alt_name", name);
                    form.choose("alt_type", kind);
                }
                changed(s, "alt_name");
            }
            select(s, 0);
        }
    }
}
