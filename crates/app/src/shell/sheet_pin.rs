// Port of KiCad 10.0.8 eeschema/tools/sch_drawing_tools.cpp (TwoClickPlace for Place Sheet Pins, importHierLabel,
// createNewSheetPinFromLabel): the pin takes the name and the shape of a hierarchical label of the sheet's schematic
// that the sheet has no pin for; the side and the offset come from the click.

use crate::shell::chrome::Cut;
use kelvin_engine::kiid::Kiid;
use rune::{Cursor, El, Key, TextEdit, col, edit_access, el, icon, row, text, text_input};
use rune_kit::glyphs;
use serde_json::json;

use super::State;
use super::dialog_shell::{Body, Footer, Primary, Spec, Width, dialog_with};
use crate::theme::{motion, radius, space, text as ty};

const FILTER: &str = "sheet-pin-filter";
const WIDTH: f32 = 520.0;
const SHAPES: [(&str, &str); 5] = [("input", "Input"), ("output", "Output"), ("bidirectional", "Bidirectional"), ("tri_state", "Tri-state"), ("passive", "Passive")];

pub struct Label {
    pub name: String,
    pub shape: String,
}

pub struct Prompt {
    pub sheet: Kiid,
    pub sheet_name: String,
    pub side: &'static str,
    pub offset: i64,
    pub labels: Vec<Label>,
    pub filter: TextEdit,
    pub cursor: usize,
    pub shape: usize,
    pub at: Option<[f32; 4]>,
}

enum Row<'a> {
    Label(&'a Label),
    New(String),
}

impl Prompt {
    fn rows(&self) -> Vec<Row<'_>> {
        let typed = self.filter.text.trim();
        let wanted = typed.to_lowercase();
        let mut rows: Vec<Row> = self.labels.iter().filter(|label| label.name.to_lowercase().contains(&wanted)).map(Row::Label).collect();
        if !typed.is_empty() && !self.labels.iter().any(|label| label.name == typed) {
            rows.push(Row::New(typed.to_owned()));
        }
        rows
    }
}

fn shape_word(token: &str) -> &str {
    SHAPES.iter().find(|(known, _)| *known == token).map_or(token, |(_, word)| word)
}

fn side_phrase(side: &str, offset: i64, units: super::model::Units) -> String {
    let (word, from) = match side {
        "left" => ("Left", "top"),
        "right" => ("Right", "top"),
        "top" => ("Top", "left"),
        _ => ("Bottom", "left"),
    };
    format!("{word} edge, {} from the {from}", super::model::length_text(offset, units))
}

pub fn open(s: &mut State, sheet: Kiid, name: String, side: &'static str, offset: i64) {
    let Some(engine) = s.engine.as_ref() else { return };
    let Ok(reply) = engine.query("sheet.pin_sync", &json!({ "id": sheet.to_string() })) else { return };
    let named = |entry: &serde_json::Value| entry["text"].as_str().unwrap_or_default().to_owned();
    let has_pin: Vec<String> = ["matched", "pins"].iter().flat_map(|key| reply[*key].as_array().into_iter().flatten()).map(named).collect();
    let labels = reply["labels"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|entry| Label { name: named(entry), shape: entry["shape"].as_str().unwrap_or("input").to_owned() })
        .filter(|label| !has_pin.contains(&label.name))
        .collect();
    let at = s.ui.pointer_window.map(|[px, py]| [px, py, px, py]);
    s.sheet_pin = Some(Box::new(Prompt { sheet, sheet_name: name, side, offset, labels, filter: TextEdit::new(""), cursor: 0, shape: 0, at }));
}

pub fn close(s: &mut State) {
    s.sheet_pin = None;
}

fn step(s: &mut State, by: i32) {
    if let Some(prompt) = s.sheet_pin.as_mut() {
        let last = prompt.rows().len().saturating_sub(1) as i32;
        prompt.cursor = (prompt.cursor as i32 + by).clamp(0, last) as usize;
    }
}

pub fn pick(s: &mut State, index: Option<usize>) {
    let Some(prompt) = s.sheet_pin.as_mut() else { return };
    if let Some(index) = index {
        prompt.cursor = index;
    }
    let chosen = prompt.rows().get(prompt.cursor).map(|row| match row {
        Row::Label(label) => (label.name.clone(), label.shape.clone()),
        Row::New(name) => (name.clone(), SHAPES[prompt.shape].0.to_owned()),
    });
    let Some((name, shape)) = chosen else { return };
    let args = json!({ "sheet": prompt.sheet.to_string(), "name": name, "side": prompt.side, "shape": shape, "offset": prompt.offset });
    s.sheet_pin = None;
    s.run_command("sheet_pin.add", args);
}

fn list(s: &State, prompt: &Prompt) -> El {
    let c = &s.theme.c;
    let rows = prompt.rows();
    let items = rows.iter().enumerate().map(|(i, entry)| {
        let lit = i == prompt.cursor;
        let (name, note) = match entry {
            Row::Label(label) => (label.name.clone(), shape_word(&label.shape).to_owned()),
            Row::New(name) => (format!("New pin \u{201c}{name}\u{201d}"), String::new()),
        };
        row()
            .key(format!("sheet-pin-row-{i}"))
            .h(space::ROW_H)
            .px(8.0)
            .gap(8.0)
            .items_center()
            .radius(radius::ROW)
            .motion(motion::FAST)
            .cursor(Cursor::Pointer)
            .fill(if lit { c.accent_wash } else { rune::Color::TRANSPARENT })
            .on_press(move |s: &mut State| pick(s, Some(i)))
            .child(el().grow(1.0).min_w(0.0).child(Cut::Middle.text(name).font(if lit { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink)))
            .child(text(note).font(ty::LABEL).color(c.ink_muted))
    });
    col().key("sheet-pin-rows").gap(2.0).children(items)
}

fn shapes(s: &State, prompt: &Prompt) -> Option<El> {
    let c = &s.theme.c;
    let rows = prompt.rows();
    if !matches!(rows.get(prompt.cursor), Some(Row::New(_))) {
        return None;
    }
    let chips = SHAPES.iter().enumerate().map(|(i, (_, word))| {
        let on = i == prompt.shape;
        el()
            .key(format!("sheet-pin-shape-{i}"))
            .h(24.0)
            .px(10.0)
            .items_center()
            .radius(radius::ROW)
            .cursor(Cursor::Pointer)
            .fill(if on { c.accent_wash } else { c.well })
            .on_press(move |s: &mut State| {
                if let Some(prompt) = s.sheet_pin.as_mut() {
                    prompt.shape = i;
                }
            })
            .child(text(*word).font(if on { ty::LABEL_STRONG } else { ty::LABEL }).color(c.ink))
    });
    Some(col().gap(4.0).px(8.0).pt(8.0).child(text("Shape of the new pin").font(ty::LABEL).color(c.ink_muted)).child(row().gap(6.0).children(chips)))
}

fn placed_h(prompt: &Prompt) -> f32 {
    let shapes = if matches!(prompt.rows().get(prompt.cursor), Some(Row::New(_))) { 58.0 } else { 0.0 };
    176.0 + prompt.rows().len() as f32 * 30.0 + shapes
}

fn note(s: &State, prompt: &Prompt) -> El {
    let c = &s.theme.c;
    let line = match (prompt.labels.is_empty(), prompt.filter.text.trim().is_empty()) {
        (true, true) => "The sheet's schematic has no hierarchical label without a pin. Type a name to make a new pin.",
        (false, true) => "These hierarchical labels of the sheet's schematic have no pin yet. Type to filter, or to name a new pin.",
        _ => "Enter places the pin on the edge that you clicked.",
    };
    col().key("sheet-pin-note").px(8.0).pt(8.0).child(text(line).font(ty::LABEL).color(c.ink_muted).wrap())
}

pub fn view(s: &State, window: [f32; 2]) -> Option<El> {
    let prompt = s.sheet_pin.as_ref()?;
    let c = &s.theme.c;
    let input = text_input(&prompt.filter, ty::BODY).color(c.ink)
        .key(FILTER)
        .label("Pin name")
        .single_line()
        .autofocus()
        .grow(1.0)
        .min_w(0.0)
        .placeholder("Filter labels, or type a new name", c.ink_muted)
        .caret(c.accent, c.text_selection)
        .on_edit(edit_access(|s: &mut State| &mut s.sheet_pin.as_mut().expect("the prompt is open while its input shows").filter))
        .on_input_change(|s: &mut State, _| {
            if let Some(prompt) = s.sheet_pin.as_mut() {
                prompt.cursor = 0;
            }
        })
        .on_input_key(|s: &mut State, ev, tx| match ev.key {
            Key::Down | Key::Up => {
                step(s, if ev.key == Key::Down { 1 } else { -1 });
                true
            }
            Key::Enter => {
                tx.instant();
                pick(s, None);
                true
            }
            Key::Escape => {
                tx.instant();
                close(s);
                true
            }
            _ => false,
        });
    let title = format!("Add a pin to \u{201c}{}\u{201d}", prompt.sheet_name);
    let field = row().h(space::CONTROL).px(8.0).gap(8.0).items_center().radius(radius::ROW).fill(c.well).child(icon(&glyphs::SEARCH, 14.0).color(c.ink_muted)).child(input);
    let content = col()
        .w_full()
        .padding(radius::SHEET_INSET)
        .gap(6.0)
        .child(field)
        .child(list(s, prompt))
        .children(shapes(s, prompt))
        .child(note(s, prompt));
    let spec = Spec {
        key: "sheet-pin",
        scrim: "sheet-pin-scrim",
        content: "sheet-pin-content",
        role: "dialog",
        title,
        subject: Some(side_phrase(prompt.side, prompt.offset, s.doc.cursor.units)),
        width: Width::Fixed(WIDTH),
        height_hint: None,
        top: Some((window[1] * 0.14).max(48.0)),
        click_outside: true,
        close: Some(close),
    };
    let footer = Footer::Actions { summary: None, error: false, extra: Vec::new(), cancel: Some(("Cancel", close)), primary: Primary::None };
    let at = prompt.at.zip(rune::memo::layout_size("shell")).map(|(anchor, window)| super::palette::menu::place_popup(anchor, [WIDTH, placed_h(prompt)], None, window));
    Some(dialog_with(s, window, spec, Body::Scroll(content), footer, true, at))
}
