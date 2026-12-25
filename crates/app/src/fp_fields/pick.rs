// Port of KiCad 10.0.8 pcbnew/pcb_fields_grid_table.cpp (the orientation cell is a GRID_CELL_COMBOBOX over 0, 90, -90 and 180
// degrees) and pcbnew/grid_layer_box_helpers.cpp (the layer cell is a read-only GRID_CELL_LAYER_SELECTOR over all layers).

use crate::shell::chrome::Cut;
use kelvin_engine::pcb::layer::Lset;
use std::borrow::Cow;

use rune::{Color, Cursor, El, GrowthSpec, Key, KeyEvent, Tx, col, el, row, text};

use super::{FpFields, LAYER, ORIENTATION, cell_key, table};
use crate::shell::{LayerId, State};
use crate::theme::{radius, space, text as ty};

const WIDTH: f32 = 220.0;
pub const LIST: &str = "fpf-pick-list";
const VISIBLE_ROWS: f32 = 10.0;
const ORIENTATIONS: [&str; 4] = ["0", "90", "-90", "180"];

#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub label: String,
    pub value: String,
    pub layer: Option<i32>,
}

pub struct Pick {
    pub row: usize,
    pub column: usize,
    pub index: Option<usize>,
    pub choices: Vec<Choice>,
}

pub fn layer_choices(s: &State, on_board: bool) -> Vec<Choice> {
    let board = if on_board {
        s.engine.as_ref().and_then(|e| e.design().board.as_ref()).map(|(_, b)| &**b)
    } else {
        s.footprint_editor.board.as_ref()
    };
    match board {
        Some(board) => board.enabled_layers.ui_order().into_iter().map(|id| Choice { label: board.layer_name(id), value: id.name(), layer: Some(id.0) }).collect(),
        None => Lset(u128::MAX).ui_order().into_iter().map(|id| Choice { label: id.standard_name(), value: id.name(), layer: Some(id.0) }).collect(),
    }
}

fn orientation_choices() -> Vec<Choice> {
    ORIENTATIONS.iter().map(|angle| Choice { label: format!("{angle}°"), value: (*angle).to_owned(), layer: None }).collect()
}

pub fn open(t: &FpFields, row: usize, column: usize, layers: Vec<Choice>) -> Option<Pick> {
    let mut choices = match column {
        LAYER => layers,
        ORIENTATION => orientation_choices(),
        _ => return None,
    };
    let current = &t.rows[row].cells[column];
    let index = choices.iter().position(|choice| choice.value == *current);
    if column == LAYER {
        match index {
            Some(0) => {}
            Some(at) => {
                let choice = choices.remove(at);
                choices.insert(0, choice);
            }
            None => choices.insert(0, Choice { label: current.clone(), value: current.clone(), layer: None }),
        }
        return Some(Pick { row, column, index: Some(0), choices });
    }
    Some(Pick { row, column, index, choices })
}

pub fn anchor(pick: &Pick) -> String {
    if pick.column == LAYER { cell_key(pick.row, pick.column) } else { super::view::EDIT.to_owned() }
}

pub fn step(s: &mut State, delta: isize, tx: &mut Tx) {
    let t = table(s);
    let Some(pick) = t.pick.as_mut() else { return };
    let last = pick.choices.len() as isize - 1;
    let at = pick.index.map_or(if delta > 0 { -1 } else { last + 1 }, |index| index as isize);
    let index = (at + delta).clamp(0, last) as usize;
    pick.index = Some(index);
    if pick.column == ORIENTATION {
        t.edit = crate::cells::selected_edit(&pick.choices[index].value);
    }
    tx.scroll_into_view_in(LIST, option_key(index));
}

pub fn accept(s: &mut State, tx: &mut Tx) {
    let Some(pick) = table(s).pick.as_ref() else { return };
    if let Some(index) = pick.index {
        s.fp_fields_choose(index, tx);
    }
}

pub fn keys(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match ev.key {
        Key::Up => step(s, -1, tx),
        Key::Down => step(s, 1, tx),
        Key::Home => step(s, isize::MIN / 2, tx),
        Key::End => step(s, isize::MAX / 2, tx),
        Key::Enter => accept(s, tx),
        Key::Escape => s.fp_fields_cancel(tx),
        _ => return false,
    }
    true
}

pub fn option_key(index: usize) -> String {
    format!("fpf-pick-{index}")
}

fn option_row(s: &State, at: usize) -> El {
    let c = &s.theme.c;
    let Some(pick) = s.fp_fields.as_ref().and_then(|t| t.pick.as_ref()) else { return el() };
    let choice = &pick.choices[at];
    let checked = pick.column == LAYER && at == 0;
    let mark = el().w(14.0).children(checked.then(|| text("\u{2713}").font(ty::LABEL_STRONG).color(c.ink)));
    let swatch = choice.layer.map(|layer| el().size(12.0, 12.0).radius(radius::KEYCAP).fill(s.layer_color(LayerId(layer as u8))).border(0.5, c.edge));
    row().key(option_key(at))
        .h(space::ROW_H)
        .px(space::ROW_PAD)
        .gap(8.0)
        .items_center()
        .radius(radius::ROW)
        .fill(if pick.index == Some(at) { c.active } else { Color::TRANSPARENT })
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Pointer)
        .role("option")
        .on_press_tx(move |s: &mut State, tx| s.fp_fields_choose(at, tx))
        .child(mark)
        .children(swatch)
        .child(Cut::Middle.text(choice.label.clone()).font(ty::LABEL).color(c.ink))
}

pub fn view(s: &State, t: &FpFields) -> Option<El> {
    let pick = t.pick.as_ref()?;
    let c = &s.theme.c;
    let rows = col().key(LIST).growth(GrowthSpec::default()).virtual_rows(pick.choices.len(), space::ROW_H, |_: &State, at| Cow::Owned(option_key(at)), option_row);
    let body = crate::shell::chrome::scrolled(col().max_h(space::ROW_H * VISIBLE_ROWS).shrink().min_h(0.0)).child(rows);
    let popup = col()
        .key("fpf-pick")
        .w(WIDTH)
        .padding(radius::INSET)
        .fill(c.raised)
        .radius(radius::PANEL)
        .border(0.5, c.edge)
        .shadow(12.0, 32.0, c.shadow)
        .role("listbox")
        .min_h(0.0)
        .child(body)
        .anchored_fit(anchor(pick), rune::Side::Bottom, rune::Align::Start, 4.0);
    Some(if pick.column == LAYER {
        popup.focusable(true).autofocus().on_key(keys).modal_tx(true, |s: &mut State, tx| s.fp_fields_cancel(tx))
    } else {
        popup
    })
}

