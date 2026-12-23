// Port of KiCad 10.0.8 pcbnew/tools/vertex_editor_pane.cpp (VERTEX_EDITOR_PANE: the pane that follows the selection and lists the corners of the selected zone or polygon in a grid of X and Y cells; each edited cell applies on its own).

use std::borrow::Cow;

use kelvin_engine::core::Call;
use rune::{Cursor, El, GrowthSpec, Key, KeyEvent, TextEdit, Tx, col, el, row, spacer, text, text_input};
use rune_kit::{Button, ButtonVariant, ControlSize};
use serde_json::json;

use super::model::{field_length, typed_text};
use super::palette::form::length_nm;
use super::{State, View};
use crate::theme::{motion, radius, space, text as ty};

const ROW_H: f32 = 28.0;
const NUMBER_W: f32 = 44.0;
const EDIT: &str = "vertex-pane-edit";
const ROWS: &str = "vertex-pane-rows";

pub struct VertexPane {
    id: Option<String>,
    rows: Vec<[i64; 2]>,
    active: (usize, usize),
    cell: Option<(usize, usize)>,
    edit: TextEdit,
    status: Option<String>,
}

impl VertexPane {
    fn empty() -> Self {
        Self { id: None, rows: Vec::new(), active: (0, 0), cell: None, edit: TextEdit::new(""), status: None }
    }

    pub(super) fn active_point(&self) -> Option<(usize, kelvin_engine::geom::V2)> {
        let (row, _) = self.cell.unwrap_or(self.active);
        self.rows.get(row).map(|point| (row, kelvin_engine::geom::V2::new(point[0] as i32, point[1] as i32)))
    }

    #[cfg(test)]
    pub(super) fn corners(&self) -> &[[i64; 2]] {
        &self.rows
    }
}

fn open_pane(s: &mut State) -> &mut VertexPane {
    s.vertex_pane.as_mut().expect("the corner pane is open")
}

fn cell_key(row: usize, column: usize) -> String {
    format!("vertex-cell-{row}-{column}")
}

fn row_key(row: usize) -> String {
    format!("vertex-row-{row}")
}

impl State {
    pub(super) fn toggle_vertex_pane(&mut self) {
        if self.vertex_pane.take().is_some() {
            return;
        }
        self.vertex_pane = Some(Box::new(VertexPane::empty()));
        self.ui.inspector_open = true;
        self.sync_vertex_pane();
    }

    pub(super) fn sync_vertex_pane(&mut self) -> bool {
        if self.vertex_pane.is_none() {
            return false;
        }
        if !matches!(self.ui.view, View::Board | View::Footprint) {
            self.vertex_pane = None;
            return true;
        }
        let selected = self.shown_selection();
        let listed = (selected.len() == 1)
            .then(|| self.engine.as_ref().and_then(|engine| engine.query("board_item.vertices", &json!({ "id": selected[0].to_string() })).ok()))
            .flatten();
        let (id, rows) = match listed {
            Some(listed) => {
                let corners = listed["vertices"].as_array().into_iter().flatten().filter_map(|vertex| Some([vertex[0].as_i64()?, vertex[1].as_i64()?])).collect();
                (Some(selected[0].to_string()), corners)
            }
            None => (None, Vec::new()),
        };
        let pane = open_pane(self);
        if pane.id == id && (pane.cell.is_some() || pane.rows == rows) {
            return false;
        }
        pane.cell = None;
        pane.active = (pane.active.0.min(rows.len().saturating_sub(1)), pane.active.1);
        pane.id = id;
        pane.rows = rows;
        pane.status = None;
        true
    }

    fn vertex_step(&mut self, rows: isize, columns: isize, tx: &mut Tx) {
        let pane = open_pane(self);
        if pane.rows.is_empty() {
            return;
        }
        let column = (pane.active.1 as isize + columns).clamp(0, 1) as usize;
        let row = (pane.active.0 as isize + rows).clamp(0, pane.rows.len() as isize - 1) as usize;
        pane.active = (row, column);
        tx.scroll_into_view(row_key(row));
        tx.focus_when_shown(cell_key(row, column), true);
    }

    pub(super) fn vertex_begin(&mut self, row: usize, column: usize, typed: Option<&str>, tx: &mut Tx) {
        let units = self.doc.cursor.units;
        let pane = open_pane(self);
        if row >= pane.rows.len() {
            return;
        }
        pane.active = (row, column);
        let mut edit = TextEdit::new(typed.map_or_else(|| field_length(pane.rows[row][column], units), str::to_owned).as_str());
        if typed.is_none() {
            edit.set_selection(0, edit.text.len());
        }
        edit.focused = true;
        pane.edit = edit;
        pane.cell = Some((row, column));
        pane.status = None;
        tx.focus_when_shown(EDIT, true);
    }

    pub(super) fn vertex_commit(&mut self, rows: isize, columns: isize, tx: &mut Tx) {
        let units = self.doc.cursor.units;
        let pane = open_pane(self);
        let Some((row, column)) = pane.cell.take() else { return };
        match length_nm(pane.edit.text.trim(), units) {
            None => pane.status = Some("The text is not a length.".to_owned()),
            Some(nm) if nm != pane.rows[row][column] => {
                let mut corners = pane.rows.clone();
                corners[row][column] = nm;
                let Some(id) = pane.id.clone() else { return };
                self.set_corners(&id, corners);
            }
            Some(_) => {}
        }
        self.vertex_step(rows, columns, tx);
    }

    fn set_corners(&mut self, id: &str, corners: Vec<[i64; 2]>) -> bool {
        let call = Call { command: "board_item.set_vertices".into(), args: json!({ "id": id, "vertices": corners }) };
        match self.engine_apply(call) {
            Ok(_) => {
                let pane = open_pane(self);
                pane.rows = corners;
                pane.status = None;
                true
            }
            Err(reason) => {
                open_pane(self).status = Some(reason);
                false
            }
        }
    }

    pub(super) fn vertex_insert(&mut self) {
        let pane = open_pane(self);
        let Some(id) = pane.id.clone() else { return };
        if pane.rows.is_empty() {
            return;
        }
        let row = pane.active.0.min(pane.rows.len() - 1);
        let mut corners = pane.rows.clone();
        let (here, next) = (corners[row], corners[(row + 1) % corners.len()]);
        corners.insert(row + 1, [(here[0] + next[0]) / 2, (here[1] + next[1]) / 2]);
        if self.set_corners(&id, corners) {
            open_pane(self).active.0 = row + 1;
        }
    }

    pub(super) fn vertex_delete(&mut self) {
        let pane = open_pane(self);
        let Some(id) = pane.id.clone() else { return };
        if pane.rows.len() <= 3 {
            pane.status = Some("A shape needs at least three corners.".to_owned());
            return;
        }
        let row = pane.active.0.min(pane.rows.len() - 1);
        let mut corners = pane.rows.clone();
        corners.remove(row);
        let last = corners.len().saturating_sub(1);
        if self.set_corners(&id, corners) {
            open_pane(self).active.0 = row.min(last);
        }
    }

    fn vertex_cancel(&mut self, tx: &mut Tx) {
        let pane = open_pane(self);
        if let Some((row, column)) = pane.cell.take() {
            tx.focus_when_shown(cell_key(row, column), true);
        }
    }
}

fn cell_keys(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    match &ev.key {
        Key::Up => s.vertex_step(-1, 0, tx),
        Key::Down => s.vertex_step(1, 0, tx),
        Key::Left => s.vertex_step(0, -1, tx),
        Key::Right => s.vertex_step(0, 1, tx),
        Key::Enter | Key::Function(2) => {
            let (row, column) = open_pane(s).active;
            s.vertex_begin(row, column, None, tx);
        }
        _ => match typed_text(ev) {
            Some(" ") => {
                let (row, column) = open_pane(s).active;
                s.vertex_begin(row, column, None, tx);
            }
            Some(typed) => {
                let (row, column) = open_pane(s).active;
                s.vertex_begin(row, column, Some(typed), tx);
            }
            None => return false,
        },
    }
    true
}

fn sized(e: El, column: usize) -> El {
    if column == 0 { e.w(NUMBER_W).shrink() } else { e.grow(1.0).min_w(80.0) }
}

fn cell(s: &State, p: &VertexPane, at: usize, column: usize) -> El {
    let c = &s.theme.c;
    let axis = column - 1;
    let unit = s.doc.cursor.units.short_name();
    let suffix = text(unit).font(ty::LABEL).color(c.ink_muted);
    if p.cell == Some((at, axis)) {
        let input = text_input(&p.edit, ty::MONO).color(c.ink)
            .key(EDIT)
            .label(if axis == 0 { "X" } else { "Y" })
            .single_line()
            .grow(1.0)
            .min_w(0.0)
            .caret(c.accent, c.accent_wash)
            .on_edit(|s: &mut State| &mut open_pane(s).edit)
            .on_input_key(|s: &mut State, ev, tx| {
                match ev.key {
                    Key::Enter => s.vertex_commit(1, 0, tx),
                    Key::Tab => s.vertex_commit(0, if ev.mods.shift { -1 } else { 1 }, tx),
                    Key::Escape => s.vertex_cancel(tx),
                    _ => return false,
                }
                true
            });
        let well = row().items_center().gap(crate::theme::step::S1).px(space::ROW_PAD).py(3.0).radius(radius::TIP).fill(c.well).border(1.0, c.accent);
        return sized(well.child(input).child(suffix), column);
    }
    let shown = super::model::length(p.rows[at][axis], s.doc.cursor.units).0;
    let active = p.active == (at, axis);
    let body = text(shown.clone()).font(ty::MONO).color(c.ink).min_w(0.0).truncate().help_when_truncated(shown.clone());
    sized(row().key(cell_key(at, axis)).h(ROW_H - 2.0).px(space::ROW_PAD).items_center().justify_end().gap(crate::theme::step::S1).radius(radius::TIP).child(body).child(suffix), column)
        .fill(if active { c.active } else { rune::Color::TRANSPARENT })
        .hover(c.hover).press(c.pressed)
        .cursor(Cursor::Text)
        .motion(motion::FAST)
        .focusable(active)
        .role("button")
        .label(format!("{} of corner {}: {shown} {unit}", if axis == 0 { "X" } else { "Y" }, at + 1))
        .on_press_tx(move |s: &mut State, tx| {
            s.vertex_commit(0, 0, tx);
            if open_pane(s).active == (at, axis) {
                s.vertex_begin(at, axis, None, tx);
            } else {
                open_pane(s).active = (at, axis);
                tx.focus_when_shown(cell_key(at, axis), false);
            }
        })
        .on_key(cell_keys)
}

fn grid_row(s: &State, at: usize) -> El {
    let c = &s.theme.c;
    let Some(p) = s.vertex_pane.as_ref() else { return el() };
    if at >= p.rows.len() {
        return el();
    }
    let number = sized(row().h(ROW_H - 2.0).px(space::ROW_PAD).items_center().child(text(format!("{}", at + 1)).font(ty::FIGURE).color(c.ink_muted)), 0);
    row().h(ROW_H).items_center().px(8.0).border_sides([0.0, 0.0, 0.5, 0.0], c.rule).child(number).child(cell(s, p, at, 1)).child(cell(s, p, at, 2))
}

fn grid_key(_: &State, at: usize) -> Cow<'_, str> {
    Cow::Owned(row_key(at))
}

pub(super) fn section(s: &State) -> Option<El> {
    let p = s.vertex_pane.as_ref()?;
    let c = &s.theme.c;
    let k = crate::theme::kit(c);
    let head = |label: String, column: usize| sized(row().h(30.0).px(space::ROW_PAD).items_center().child(text(label).font(ty::LABEL_STRONG).color(c.ink)), column);
    let header = row().h(30.0).px(8.0).items_center().border_sides([0.0, 0.0, 0.5, 0.0], c.edge).child(head("#".into(), 0)).child(head("X".into(), 1)).child(head("Y".into(), 2));
    let body = if p.id.is_none() {
        row().px(space::ROW_PAD).py(8.0).child(text("Select a zone or a polygon to edit its corners.").font(ty::LABEL).color(c.ink_muted).wrap())
    } else {
        let rows = col().key(ROWS).growth(GrowthSpec::default()).virtual_rows(p.rows.len(), ROW_H, grid_key, grid_row);
        crate::shell::chrome::scrolled(col().key("vertex-pane-rows-scroll").px(4.0).pb(4.0).shrink().max_h(ROW_H * 8.0)).child(rows)
    };
    let status = p.status.as_ref().map(|message| row().px(12.0).py(6.0).border_sides([0.5, 0.0, 0.0, 0.0], c.rule).child(text(message.clone()).font(ty::LABEL).color(c.error).wrap()));
    let footer = row()
        .key("vertex-pane-actions")
        .px(12.0)
        .py(8.0)
        .gap(8.0)
        .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
        .child(Button::new("Insert").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(|s: &mut State| s.vertex_insert()).build(&k).key("vertex-pane-insert"))
        .child(Button::new("Delete").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(|s: &mut State| s.vertex_delete()).build(&k).key("vertex-pane-delete"))
        .child(spacer())
        .child(Button::new("Done").variant(ButtonVariant::Neutral).control_size(ControlSize::Regular).on_press(|s: &mut State| s.toggle_vertex_pane()).build(&k).key("vertex-pane-close"));
    Some(
        col()
            .key("vertex-pane-section")
            .w_full()
            .border_sides([0.5, 0.0, 0.0, 0.0], c.rule)
            .child(super::chrome::group_label(c, "Edit Corners"))
            .child(header)
            .child(body)
            .children(status)
            .child(footer),
    )
}
