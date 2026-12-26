// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) kicad/multiboard/mb_asm_frame.cpp (the transform and mate fields of the
// side panel) and dialog_mb_connection_manager.cpp (the cells that can be edited): the text fields of what is selected.

use rune::{El, TextEdit, Tx, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, TextInput};

use super::Page;
use super::document::Document;
use crate::shell::State;
use crate::theme::{space, text as ty};

pub(super) const FIELD: &str = "mb-field";

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub(super) enum Owner {
    #[default]
    Nothing,
    Connection(String, Option<usize>),
    Board(String),
    Mate(String),
}

#[derive(Default)]
pub(super) struct Form {
    owner: Owner,
    revision: u64,
    filled: Vec<String>,
    edits: Vec<TextEdit>,
    pub problem: Option<String>,
}

impl Form {
    pub fn text(&self, index: usize) -> &str {
        self.edits.get(index).map_or("", |edit| edit.text.as_str())
    }

    pub fn number(&self, index: usize, name: &str) -> Result<f64, String> {
        let typed = self.text(index).trim();
        typed.parse::<f64>().ok().filter(|value| value.is_finite()).ok_or_else(|| format!("{name}: \u{201c}{typed}\u{201d} is not a number."))
    }

    pub fn edited(&self, range: std::ops::Range<usize>) -> bool {
        range.into_iter().any(|index| self.filled.get(index).is_some_and(|filled| filled != self.text(index)))
    }
}

pub(super) fn shown(value: f64) -> String {
    let text = format!("{:.4}", if value.abs() < 5e-5 { 0.0 } else { value });
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn wanted(s: &State) -> (Owner, u64, Vec<String>) {
    let nothing = (Owner::Nothing, 0, Vec::new());
    let Some(open) = &s.multiboard else { return nothing };
    if open.page == Page::Assembly {
        return open.assembly.fields().unwrap_or(nothing);
    }
    let Some(connection) = open.system.picked_connection() else { return nothing };
    let row = match open.system.rows.as_slice() {
        [(id, row)] if *id == connection.id => Some(*row),
        _ => None,
    };
    let pin = row.and_then(|row| connection.pin_mappings.get(row));
    let texts = vec![
        connection.label.clone(),
        shown(connection.cable_length_mm),
        connection.wire_gauge.clone(),
        pin.map(|map| map.to_pin.clone()).unwrap_or_default(),
        pin.map(|map| map.system_net.clone()).unwrap_or_default(),
    ];
    (Owner::Connection(connection.id.clone(), row), open.system.doc.as_ref().map_or(0, |doc: &Document<_>| doc.revision), texts)
}

pub(super) fn follow_selection(s: &mut State) -> bool {
    let (owner, revision, texts) = wanted(s);
    let Some(open) = s.multiboard.as_mut() else { return false };
    if open.form.owner == owner && open.form.revision == revision {
        return false;
    }
    open.form = Form { owner, revision, edits: texts.iter().map(TextEdit::new).collect(), filled: texts, problem: None };
    true
}

pub(super) type Commit = fn(&mut State);

pub(super) fn field(s: &State, index: usize, label: &str, width: Option<f32>, commit: Commit) -> El {
    let blank = TextEdit::new("");
    let form = s.multiboard.as_ref().map(|open| &open.form);
    let edit = form.and_then(|form| form.edits.get(index));
    let input = TextInput::new(edit.unwrap_or(&blank)).width(width).label(label).text_style(ty::FIGURE).height(space::ROW_H).disabled(edit.is_none());
    let input = match edit {
        Some(_) => input.on_edit(move |s: &mut State| &mut s.multiboard.as_mut().expect("the window is open").form.edits[index]).on_submit(move |s: &mut State, _: &mut Tx| commit(s)),
        None => input,
    };
    input.build(&s.theme.kit).key(format!("{FIELD}-{index}"))
}

pub(super) fn labelled(s: &State, index: usize, label: &str, unit: &str, commit: Commit) -> El {
    let c = &s.theme.c;
    row().h(space::CONTROL)
        .px(space::ROW_PAD)
        .gap(space::ROW_PAD)
        .items_center()
        .child(text(label).font(ty::LABEL).color(c.ink_muted).w(112.0))
        .child(field(s, index, label, None, commit).grow(1.0).min_w(0.0))
        .child(text(unit).font(ty::LABEL).color(c.ink_muted).w(28.0))
}

pub(super) fn apply(s: &State, range: std::ops::Range<usize>, commit: Commit) -> El {
    let c = &s.theme.c;
    let form = s.multiboard.as_ref().map(|open| &open.form);
    let edited = form.is_some_and(|form| form.edited(range));
    row().min_h(space::CONTROL)
        .px(space::ROW_PAD)
        .gap(space::ROW_PAD)
        .items_center()
        .child(text(form.and_then(|form| form.problem.clone()).unwrap_or_default()).font(ty::LABEL).color(c.error).wrap().grow(1.0).min_w(0.0))
        .child(Button::new("Apply").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).disabled(!edited).on_press(commit).build(&s.theme.kit).key("mb-apply"))
}
