// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_table_properties.cpp (the grid of cell contents: its cells in the order that
// the table is seen, the cells that another cell covers, and the size of the grid from the size of the table).

use kelvin_engine::pcb::table::Table;
use rune::{El, Key, TextEdit, col, edit_access, el, row, text, text_input};

use super::super::{State, parts};
use super::super::keymap::mod_name;
use super::form::{Form, check};
use crate::theme::{Colors, radius, space, text as ty};

const CELL_H: f32 = 34.0;
const CELL_MIN_W: f32 = 48.0;

pub struct TableDraft {
    pub columns: usize,
    pub widths: Vec<i32>,
    pub rows: usize,
    pub covered: Vec<bool>,
    pub cells: Vec<TextEdit>,
}

pub fn escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\n', "\\n")
}

pub fn unescape(shown: &str) -> String {
    let mut text = String::with_capacity(shown.len());
    let mut chars = shown.chars();
    while let Some(c) = chars.next() {
        match (c, chars.clone().next()) {
            ('\\', Some('n')) => {
                text.push('\n');
                chars.next();
            }
            ('\\', Some('\\')) => {
                text.push('\\');
                chars.next();
            }
            _ => text.push(c),
        }
    }
    text
}

impl TableDraft {
    pub fn new(table: &Table, back: bool, shown: impl Fn(&str) -> String) -> TableDraft {
        let columns = usize::try_from(table.col_count).unwrap_or(0);
        let rows = table.row_count();
        let at = |row: usize, column: usize| row * columns + if back { columns - 1 - column } else { column };
        let mut covered = Vec::with_capacity(rows * columns);
        let mut cells = Vec::with_capacity(rows * columns);
        for row in 0..rows {
            for column in 0..columns {
                let cell = &table.cells[at(row, column)];
                let hidden = cell.col_span == 0 || cell.row_span == 0;
                covered.push(hidden);
                cells.push(TextEdit::new(&if hidden { String::new() } else { escape(&shown(&cell.textbox.text.text)) }));
            }
        }
        let widths = (0..columns).map(|column| table.col_width(if back { columns - 1 - column } else { column })).collect();
        TableDraft { columns, widths, rows, covered, cells }
    }

    pub fn of_sch(table: &kelvin_engine::sch::items::Table, shown: impl Fn(&str) -> String) -> TableDraft {
        let columns = usize::try_from(table.column_count).unwrap_or(0);
        let rows = usize::try_from(table.row_count()).unwrap_or(0);
        let (covered, cells) = table
            .cells
            .iter()
            .map(|cell| {
                let hidden = cell.span.is_some_and(|(column_span, row_span)| column_span == 0 || row_span == 0);
                (hidden, TextEdit::new(&if hidden { String::new() } else { escape(&shown(&cell.text.text)) }))
            })
            .unzip();
        let widths = (0..columns).map(|column| table.column_width(column as i32)).collect();
        TableDraft { columns, widths, rows, covered, cells }
    }

    pub fn texts(&self) -> Vec<String> {
        self.cells.iter().zip(&self.covered).map(|(cell, covered)| if *covered { String::new() } else { unescape(&cell.text) }).collect()
    }
}

pub fn insert_line_break(s: &mut State, at: usize) {
    if let Some(draft) = s.palette.form.as_mut().and_then(|form| form.table.as_mut()) {
        draft.cells[at].insert("\\n");
    }
    check(s);
}

fn cell_box(draft: &TableDraft, at: usize, weight: f32, height: f32, c: &Colors) -> El {
    let frame = row().key(format!("table-cell-box-{at}")).grow(weight).min_w(CELL_MIN_W).h(height).items_center().border(0.5, c.edge);
    if draft.covered[at] {
        return frame.fill(c.rule).label(format!("Row {}, column {}, covered by a merged cell", at / draft.columns + 1, at % draft.columns + 1));
    }
    let input = text_input(&draft.cells[at], ty::BODY).color(c.ink)
        .key(format!("table-cell-{at}"))
        .label(format!("Row {}, column {}", at / draft.columns + 1, at % draft.columns + 1))
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .caret(c.accent, c.text_selection)
        .on_edit(edit_access(move |s: &mut State| match s.palette.form.as_mut().and_then(|form| form.table.as_mut()) {
            Some(draft) => &mut draft.cells[at],
            None => &mut s.palette.spare,
        }))
        .on_input_change(|s: &mut State, _| check(s))
        .on_input_key(move |s: &mut State, ev, tx| match ev.key {
            Key::Enter if ev.mods.ctrl || ev.mods.cmd => {
                tx.instant();
                insert_line_break(s, at);
                true
            }
            Key::Enter => {
                tx.instant();
                super::form::enter(s);
                true
            }
            Key::Escape => {
                tx.instant();
                super::dismiss(s);
                true
            }
            _ => false,
        });
    frame.px(8.0).focus_within_ring(1.0, -1.0, c.accent).fill(c.well).child(input)
}

pub fn grid(form: &Form, c: &Colors, window: [f32; 2]) -> Option<El> {
    let draft = form.table.as_ref()?;
    let width = crate::syntax_help::width(super::WIDTH, form.help.is_some());
    let (sheet, _) = crate::shell::dialog_shell::fit(window, &width, space::HEADER_H, space::DIALOG_FOOTER_H);
    let pane = if form.help.is_some() { crate::syntax_help::PANE_W } else { 0.0 };
    let available = sheet - pane - 2.0 * space::DIALOG_PAD;
    let rows = (0..draft.rows).map(|r| row().w_full().children((0..draft.columns).map(|column| cell_box(draft, r * draft.columns + column, draft.widths[column].max(1) as f32, CELL_H, c))));
    Some(
        col().key("table-grid")
            .gap(crate::theme::step::S1H)
            .w_full()
            .child(parts::section_heading(c, "Cell contents"))
            .child(el().w_full().scroll_x().scroll_edge_fade(24.0).radius(radius::ROW).child(col().w(available.max(CELL_MIN_W * draft.columns as f32)).children(rows)))
            .child(text(format!("{}+Enter breaks the line (shown as \\n). ${{REF:FIELD}} shows a field of the {} REF.", mod_name(), if form.name == "table.edit" { "symbol" } else { "footprint" })).font(ty::LABEL).color(c.ink_muted).wrap()),
    )
}
