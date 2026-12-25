// Port of KiCad 10.0.8 eeschema/dialogs/panel_template_fieldnames.cpp for the project templates.

use rune::{Color, El, Icon, TextEdit, col, row, text};
use rune_kit::{Checkbox, IconButton, IconButtonVariant, Kit};
use serde_json::{Value, json};

use super::fields::input;
use super::{Body, Dialog, body_mut};
use crate::shell::State;
use crate::shell::dialog_shell::{Body as DialogBody, Footer, Primary, Spec, Width, dialog as shell_dialog};
use crate::shell::icons;
use crate::theme::{radius, text as ty};

const NAME_W: f32 = 260.0;
const FLAG_W: f32 = 64.0;
const ROW_W: f32 = NAME_W + 2.0 * FLAG_W + 2.0 * 8.0 + 4.0;
const PROMPT_W: f32 = 440.0;
const EXTENDED: &str = "This may result in what appears to be duplicate field names that are actually unique names differing only by white-space characters. Removing the white space characters will have no effect on existing symbol field names.";

pub struct Row {
    name: TextEdit,
    visible: bool,
    url: bool,
    kept: bool,
}

pub struct Draft {
    rows: Vec<Row>,
    selected: Option<usize>,
    asking: Option<usize>,
}

fn trimmed(name: &str) -> &str {
    name.trim_matches(|ch: char| ch.is_ascii_whitespace() || ch == '\x0b')
}

fn draft(s: &mut State) -> &mut Draft {
    match body_mut(s) {
        Body::FieldNames(d) => d,
        _ => unreachable!("the current page is Field Name Templates"),
    }
}

impl Draft {
    pub fn load(value: &Value) -> Draft {
        let rows: Vec<Row> = value["templates"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|entry| Row {
                name: TextEdit::new(entry["name"].as_str().unwrap_or_default()),
                visible: entry["visible"].as_bool().unwrap_or(false),
                url: entry["url"].as_bool().unwrap_or(false),
                kept: false,
            })
            .collect();
        let selected = (!rows.is_empty()).then_some(0);
        Draft { rows, selected, asking: None }
    }

    pub fn ask(&mut self) -> bool {
        self.asking = self.rows.iter().position(|r| !r.kept && !r.name.text.is_empty() && trimmed(&r.name.text) != r.name.text);
        self.asking.is_some()
    }

    pub fn args(&self) -> Value {
        let templates: Vec<Value> = self.rows.iter().map(|r| json!({ "name": r.name.text, "visible": r.visible, "url": r.url })).collect();
        json!({ "templates": templates })
    }

    pub fn view(&self, s: &State, k: &Kit) -> El {
        let c = &s.theme.c;
        if self.rows.is_empty() {
            return super::empty_page(s, "The project has no field name templates.", "setup-add-field", "Add field", |s, tx| {
                let d = draft(s);
                add(d);
                let name = &mut d.rows[0].name;
                name.set_selection(0, name.text.len());
                tx.focus_when_shown("templates[0].name", true);
            });
        }
        let head = |label: &'static str, w: f32| row().w(w).child(text(label).font(ty::MICRO).color(c.ink_muted));
        let header = row().gap(8.0).px(2.0).child(head("Name", NAME_W).pl(10.0)).child(head("Visible", FLAG_W)).child(head("URL", FLAG_W));
        let rows = self.rows.iter().enumerate().map(|(i, r)| {
            let flag = |on: bool, label: &'static str, pick: fn(&mut Row) -> &mut bool| {
                row().w(FLAG_W).child(Checkbox::new(on).label(label).hide_label().on_toggle(move |s: &mut State| {
                    let d = draft(s);
                    d.selected = Some(i);
                    let value = pick(&mut d.rows[i]);
                    *value = !*value;
                }).build(k))
            };
            row()
                .key(format!("fieldname-{i}"))
                .w(ROW_W)
                .gap(8.0)
                .padding(2.0)
                .items_center()
                .radius(radius::ROW)
                .fill(if self.selected == Some(i) { c.active } else { Color::TRANSPARENT })
                .on_press(move |s: &mut State| draft(s).selected = Some(i))
                .child(input(k, &r.name, format!("templates[{i}].name"), false, NAME_W, move |s: &mut State| {
                    let d = draft(s);
                    d.selected = Some(i);
                    &mut d.rows[i].name
                }))
                .child(flag(r.visible, "Visible", |r| &mut r.visible))
                .child(flag(r.url, "URL", |r| &mut r.url))
        });
        let at = self.selected.filter(|&i| i < self.rows.len());
        let button = |glyph: &'static Icon, label: &'static str, enabled: bool, press: fn(&mut Draft)| {
            IconButton::new(glyph).variant(IconButtonVariant::Ghost).label(label).disabled(!enabled).on_press(move |s: &mut State| press(draft(s))).build(k)
        };
        col()
            .gap(8.0)
            .child(text("Project Field Name Templates").font(ty::LABEL_STRONG).color(c.ink))
            .child(header)
            .children(rows)
            .child(
                row()
                    .pt(4.0)
                    .gap(4.0)
                    .child(button(&icons::ADD, "Add Field", true, add))
                    .child(button(&icons::MOVE_UP, "Move up", at.is_some_and(|i| i > 0), move_up))
                    .child(button(&icons::MOVE_DOWN, "Move down", at.is_some_and(|i| i + 1 < self.rows.len()), move_down))
                    .child(button(&icons::REMOVE, "Delete Field", at.is_some(), delete)),
            )
    }
}

pub(super) fn scene(s: &mut State) {
    let d = draft(s);
    for (name, visible, url) in [("Manufacturer", true, false), ("MPN", false, false), ("Supplier Link", false, true)] {
        d.rows.push(Row { name: TextEdit::new(name), visible, url, kept: false });
    }
    d.selected = Some(1);
}

pub(super) fn scene_space(s: &mut State) {
    scene(s);
    draft(s).rows[2].name = TextEdit::new("Supplier Link ");
}

fn add(d: &mut Draft) {
    d.rows.push(Row { name: TextEdit::new("Untitled Field"), visible: false, url: false, kept: false });
    d.selected = Some(d.rows.len() - 1);
}

fn move_up(d: &mut Draft) {
    if let Some(i) = d.selected.filter(|&i| i > 0 && i < d.rows.len()) {
        d.rows.swap(i, i - 1);
        d.selected = Some(i - 1);
    }
}

fn move_down(d: &mut Draft) {
    if let Some(i) = d.selected.filter(|&i| i + 1 < d.rows.len()) {
        d.rows.swap(i, i + 1);
        d.selected = Some(i + 1);
    }
}

fn delete(d: &mut Draft) {
    if let Some(i) = d.selected.filter(|&i| i < d.rows.len()) {
        d.rows.remove(i);
        d.selected = if d.rows.is_empty() { None } else { Some(i.min(d.rows.len() - 1)) };
    }
}

fn answer(s: &mut State, remove: bool) {
    let d = draft(s);
    if let Some(at) = d.asking.take() {
        let row = &mut d.rows[at];
        if remove {
            row.name = TextEdit::new(trimmed(&row.name.text));
        } else {
            row.kept = true;
        }
    }
    s.apply_setup();
}

fn keep_space(s: &mut State) {
    answer(s, false);
}

fn remove_space(s: &mut State) {
    answer(s, true);
}

pub fn prompt(s: &State, d: &Dialog, window: [f32; 2]) -> Option<El> {
    let Body::FieldNames(draft) = &d.pages[d.current].body else { return None };
    let at = draft.asking?;
    let c = &s.theme.c;
    let message = format!("The field name '{}' contains trailing and/or leading white space.", draft.rows[at].name.text);
    let content = col()
        .w_full()
        .padding(20.0)
        .gap(12.0)
        .child(text(message).font(ty::BODY).color(c.ink).wrap())
        .child(text(EXTENDED).font(ty::LABEL).color(c.ink_muted).wrap());
    let spec = Spec {
        key: "fieldname-space",
        scrim: "fieldname-space-scrim",
        content: "fieldname-space-content",
        role: "alertdialog",
        title: "Warning".to_owned(),
        subject: None,
        width: Width::Fixed(PROMPT_W),
        height_hint: None,
        top: None,
        click_outside: false,
        close: Some(keep_space),
    };
    let footer = Footer::Actions {
        summary: None,
        error: false,
        extra: Vec::new(),
        cancel: Some(("Keep White Space", keep_space)),
        primary: Primary::Ready { key: "fieldname-remove-space".to_owned(), label: "Remove White Space".to_owned(), press: remove_space },
    };
    Some(shell_dialog(s, window, spec, DialogBody::Scroll(content), footer))
}
