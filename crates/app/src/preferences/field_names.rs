// Port of KiCad 10.0.8 eeschema/dialogs/panel_template_fieldnames.cpp (the global field name templates: the grid of Name, Visible and URL, Add, Move up, Move down, Delete, and the question about white space at the ends of a name when OK is pressed).

use kelvin_engine::sch::field::{TemplateField, format_global_templates, parse_global_templates};
use rune::{Color, El, TextEdit, col, row, text};
use rune_kit::{Checkbox, TextInput};
use serde_json::Value;

use super::pages::File;
use super::{Preferences, panel};
use crate::shell::confirm::{self, Icon as Mark, Reply};
use crate::shell::{State, chrome};
use crate::theme::{Colors, radius, space, text as ty};

pub const PATH: &str = "drawing.field_names";
pub const TITLE: &str = "Global Field Name Templates";
const NAME_W: f32 = 320.0;
const FLAG_W: f32 = 72.0;
const ROW_H: f32 = 32.0;
const EXTENDED: &str = "This may result in what appears to be duplicate field names that are actually unique names differing only by white-space characters. Removing the white space characters will have no effect on existing symbol field names.";

pub struct Row {
    pub name: TextEdit,
    pub visible: bool,
    pub url: bool,
    pub kept: bool,
}

#[derive(Default)]
pub struct Draft {
    pub rows: Vec<Row>,
    pub selected: Option<usize>,
}

fn trimmed(name: &str) -> &str {
    name.trim_matches(|ch: char| ch.is_ascii_whitespace() || ch == '\x0b')
}

impl Preferences {
    pub fn field_names_of(&self) -> Draft {
        let text = self.json(File::Eeschema, PATH).and_then(Value::as_str).unwrap_or_default();
        let rows: Vec<Row> = parse_global_templates(text).into_iter().map(|field| Row { name: TextEdit::new(&field.name), visible: field.visible, url: field.url, kept: false }).collect();
        Draft { selected: (!rows.is_empty()).then_some(0), rows }
    }

    fn store_field_names(&mut self) {
        let fields: Vec<TemplateField> = self.field_names.rows.iter().map(|row| TemplateField { name: row.name.text.clone(), visible: row.visible, url: row.url }).collect();
        self.put(File::Eeschema, PATH, Value::String(format_global_templates(&fields)));
    }

    fn first_with_white_space(&self) -> Option<usize> {
        self.field_names.rows.iter().position(|row| !row.kept && !row.name.text.is_empty() && trimmed(&row.name.text) != row.name.text)
    }
}

pub fn name_of(s: &mut State, at: usize) -> &mut TextEdit {
    &mut panel(s).field_names.rows[at].name
}

impl State {
    pub fn preferences_field_name_edited(&mut self, at: usize) {
        let p = panel(self);
        p.field_names.selected = Some(at);
        p.store_field_names();
    }

    pub fn preferences_field_name_select(&mut self, at: usize) {
        panel(self).field_names.selected = Some(at);
    }

    pub fn preferences_field_name_flag(&mut self, at: usize, url: bool) {
        let p = panel(self);
        if let Some(row) = p.field_names.rows.get_mut(at) {
            if url {
                row.url = !row.url;
            } else {
                row.visible = !row.visible;
            }
        }
        p.field_names.selected = Some(at);
        p.store_field_names();
    }

    pub fn preferences_field_name_add(&mut self) {
        let p = panel(self);
        p.field_names.rows.push(Row { name: TextEdit::new("Untitled Field"), visible: false, url: false, kept: false });
        p.field_names.selected = Some(p.field_names.rows.len() - 1);
        p.store_field_names();
    }

    pub fn preferences_field_name_move(&mut self, up: bool) {
        let p = panel(self);
        let d = &mut p.field_names;
        if let Some(at) = d.selected.filter(|&at| at < d.rows.len() && if up { at > 0 } else { at + 1 < d.rows.len() }) {
            let to = if up { at - 1 } else { at + 1 };
            d.rows.swap(at, to);
            d.selected = Some(to);
            p.store_field_names();
        }
    }

    pub fn preferences_field_name_delete(&mut self) {
        let p = panel(self);
        let d = &mut p.field_names;
        if let Some(at) = d.selected.filter(|&at| at < d.rows.len()) {
            d.rows.remove(at);
            d.selected = if d.rows.is_empty() { None } else { Some(at.min(d.rows.len() - 1)) };
            p.store_field_names();
        }
    }

    pub fn preferences_ask_white_space(&mut self) -> bool {
        let Some(at) = self.preferences.as_ref().and_then(|p| p.first_with_white_space()) else { return false };
        let name = &panel(self).field_names.rows[at].name.text;
        let message = format!("The field name '{name}' contains trailing and/or leading white space.");
        let dialog = confirm::Dialog::of_kind(Mark::Warning, &message, "Spaces in field name", move |s, answer| {
            if let Some(p) = s.preferences.as_mut()
                && let Some(row) = p.field_names.rows.get_mut(at)
            {
                if answer.reply == Reply::Ok {
                    row.name = TextEdit::new(trimmed(&row.name.text));
                } else {
                    row.kept = true;
                }
                p.store_field_names();
            }
            s.preferences_ok();
        })
        .extra(EXTENDED)
        .buttons(&[(Reply::Ok, "Remove White Space"), (Reply::Cancel, "Keep White Space")], Some(Reply::Ok))
        .destructive(Reply::Ok);
        confirm::show(self, dialog);
        true
    }
}

pub fn view(p: &Preferences, c: &Colors) -> El {
    let k = &p.kit;
    let d = &p.field_names;
    let head = |label: &'static str, w: f32| row().w(w).child(text(label).font(ty::MICRO).color(c.ink_muted));
    let header = row().gap(8.0).px(space::ROW_PAD).child(head("Name", NAME_W).pl(10.0)).child(head("Visible", FLAG_W)).child(head("URL", FLAG_W));
    let rows = d.rows.iter().enumerate().map(|(at, r)| {
        let flag = |on: bool, label: &'static str, url: bool| row().w(FLAG_W).child(Checkbox::new(on).label(label).hide_label().on_toggle(move |s: &mut State| s.preferences_field_name_flag(at, url)).build(k));
        let input = TextInput::new(&r.name)
            .width(Some(NAME_W))
            .label("Name")
            .text_style(ty::LABEL)
            .height(ROW_H - 4.0)
            .on_edit(move |s: &mut State| name_of(s, at))
            .on_change(move |s: &mut State, _| s.preferences_field_name_edited(at))
            .build(k)
            .key(format!("preferences-field-name-{at}"));
        row().key(format!("preferences-field-row-{at}"))
            .h(ROW_H)
            .gap(8.0)
            .px(space::ROW_PAD)
            .items_center()
            .radius(radius::ROW)
            .fill(if d.selected == Some(at) { c.active } else { Color::TRANSPARENT })
            .on_press(move |s: &mut State| s.preferences_field_name_select(at))
            .child(input)
            .child(flag(r.visible, "Visible", false))
            .child(flag(r.url, "URL", true))
    });
    let empty = d.rows.is_empty().then(|| text("There is no global field name template.").font(ty::BODY).color(c.ink_muted).px(space::ROW_PAD));
    let at = d.selected.filter(|&at| at < d.rows.len());
    let button = |label: &'static str, enabled: bool, press: fn(&mut State)| {
        let button = chrome::button_if(k, format!("preferences-field-{label}"), label, chrome::Weight::Secondary, enabled).min_h(space::ROW_H);
        if enabled { button.on_press(press) } else { button }
    };
    col().gap(8.0)
        .child(text(TITLE).font(ty::LABEL_STRONG).color(c.ink).px(space::ROW_PAD))
        .children((!d.rows.is_empty()).then_some(header))
        .children(rows)
        .children(empty)
        .child(
            row().px(space::ROW_PAD)
                .pt(4.0)
                .gap(4.0)
                .child(button("Add", true, |s| s.preferences_field_name_add()))
                .child(button("Move up", at.is_some_and(|at| at > 0), |s| s.preferences_field_name_move(true)))
                .child(button("Move down", at.is_some_and(|at| at + 1 < d.rows.len()), |s| s.preferences_field_name_move(false)))
                .child(button("Delete", at.is_some(), |s| s.preferences_field_name_delete())),
        )
}
