// Port of KiCad 10.0.8 pcbnew/dialogs/dialog_fp_edit_pad_table.cpp (DIALOG_FP_EDIT_PAD_TABLE: the grid of pads, the summary of pad numbers, OK and Cancel) for the footprint editor.


pub mod scenes;
pub(crate) mod view;

use kelvin_engine::core::Call;
use kelvin_engine::sch::pin_numbers::{PinNumbers, compare};
use rune::{TextEdit, Tx};
use rune_kit::Kit;
use serde_json::{Value, json};

pub use view::view;

use crate::cells;
use crate::shell::model::{Units, field_length};
use crate::shell::palette::form::{delay_ps, length_nm};
use crate::shell::{State, View};
use crate::theme::kit;

pub const TITLE: &str = "Pad Table";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Length,
    Delay,
    Choice(&'static [(&'static str, &'static str)]),
}

pub struct Column {
    pub label: &'static str,
    pub arg: &'static str,
    pub kind: Kind,
}

pub const TYPES: [(&str, &str); 5] =
    [("through_hole", "Through-hole"), ("smd", "SMD"), ("connector", "Connector"), ("npth", "NPTH"), ("aperture", "Aperture")];
pub const SHAPES: [(&str, &str); 7] = [
    ("circle", "Circle"),
    ("oval", "Oval"),
    ("rectangle", "Rectangle"),
    ("trapezoid", "Trapezoid"),
    ("roundrect", "Rounded rectangle"),
    ("chamfered", "Chamfered rectangle"),
    ("custom", "Custom shape"),
];

pub const COLUMNS: [Column; 11] = [
    Column { label: "Number", arg: "number", kind: Kind::Text },
    Column { label: "Type", arg: "type", kind: Kind::Choice(&TYPES) },
    Column { label: "Shape", arg: "shape", kind: Kind::Choice(&SHAPES) },
    Column { label: "X Position", arg: "x", kind: Kind::Length },
    Column { label: "Y Position", arg: "y", kind: Kind::Length },
    Column { label: "Size X", arg: "size_x", kind: Kind::Length },
    Column { label: "Size Y", arg: "size_y", kind: Kind::Length },
    Column { label: "Drill X", arg: "drill_x", kind: Kind::Length },
    Column { label: "Drill Y", arg: "drill_y", kind: Kind::Length },
    Column { label: "Pad->Die Length", arg: "pad_to_die_length", kind: Kind::Length },
    Column { label: "Pad->Die Delay", arg: "pad_to_die_delay", kind: Kind::Delay },
];

const NUMBER: usize = 0;
const TYPE: usize = 1;
const DRILL_X: usize = 7;
const DRILL_Y: usize = 8;

const INDETERMINATE: &str = "\u{2026}";

#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub id: String,
    pub cells: Vec<String>,
    pub original: Vec<String>,
}

pub struct PadTable {
    pub document: String,
    pub rows: Vec<Draft>,
    pub active: (usize, usize),
    pub cell: Option<(usize, usize)>,
    pub invalid: Option<(usize, usize)>,
    pub edit: TextEdit,
    pub status: Option<(String, bool)>,
    pub display: Units,
    pub kit: Kit,
}

fn table(s: &mut State) -> &mut PadTable {
    s.pad_table.as_mut().expect("the pad table is open")
}

pub fn cell_key(row: usize, column: usize) -> String {
    format!("pads-cell-{row}-{column}")
}

pub fn row_key(row: usize) -> String {
    format!("pads-row-{row}")
}

impl PadTable {
    pub fn numbers(&self) -> PinNumbers {
        crate::pin_table::collect_numbers(self.rows.iter().map(|draft| &draft.cells[NUMBER]))
    }

    pub fn is_duplicate(&self, at: usize) -> bool {
        let number = &self.rows[at].cells[NUMBER];
        !number.is_empty() && self.rows.iter().enumerate().any(|(other, draft)| other != at && compare(&draft.cells[NUMBER], number) == 0)
    }

    pub fn length_unit(&self) -> &'static str {
        self.display.short_name()
    }

    pub fn changed(&self) -> bool {
        self.rows.iter().any(|draft| draft.original != draft.cells)
    }

    pub fn drill_editable(&self, at: usize) -> bool {
        matches!(self.rows[at].cells[TYPE].as_str(), "through_hole" | "npth")
    }

    pub fn shown_text(&self, column: usize, raw: &str) -> String {
        if raw.is_empty() && matches!(COLUMNS[column].kind, Kind::Choice(_)) {
            return INDETERMINATE.to_owned();
        }
        match COLUMNS[column].kind {
            Kind::Text => raw.to_owned(),
            Kind::Length => raw.parse::<i64>().map_or_else(|_| if raw.is_empty() { String::new() } else { INDETERMINATE.to_owned() }, |nm| field_length(nm, self.display)),
            Kind::Delay if raw.is_empty() => String::new(),
            Kind::Delay => raw.parse::<i64>().map_or_else(|_| INDETERMINATE.to_owned(), |ps| format!("{ps} ps")),
            Kind::Choice(labels) => labels.iter().find(|(token, _)| *token == raw).map_or_else(|| raw.to_owned(), |(_, label)| (*label).to_owned()),
        }
    }
}

fn load(s: &State, document: &str) -> Result<Vec<Draft>, String> {
    let engine = s.engine.as_ref().ok_or_else(|| "No project is open.".to_owned())?;
    let answer = engine.query("footprint.pad_table", &json!({ "document": document })).map_err(|error| error.to_string())?;
    let text = |pad: &Value, key: &str| pad[key].as_str().unwrap_or_default().to_owned();
    let number = |pad: &Value, key: &str| pad[key].as_i64().map(|value| value.to_string()).unwrap_or_default();
    Ok(answer["pads"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|pad| {
            let cells = vec![
                text(pad, "number"),
                text(pad, "type"),
                text(pad, "shape"),
                number(pad, "x"),
                number(pad, "y"),
                number(pad, "size_x"),
                number(pad, "size_y"),
                number(pad, "drill_x"),
                number(pad, "drill_y"),
                number(pad, "pad_to_die_length"),
                number(pad, "pad_to_die_delay"),
            ];
            Draft { id: text(pad, "id"), original: cells.clone(), cells }
        })
        .collect())
}

impl State {
    pub fn open_pad_table(&mut self) {
        if self.ui.view != View::Footprint {
            return;
        }
        let Some(document) = self.footprint_editor.open.clone() else {
            self.say(crate::shell::feedback::Kind::Refusal { near: None }, TITLE, "Open a footprint first.");
            return;
        };
        let rows = match load(self, &document) {
            Ok(rows) => rows,
            Err(reason) => {
                self.say(crate::shell::feedback::Kind::Refusal { near: None }, TITLE, reason);
                return;
            }
        };
        self.pad_table = Some(Box::new(PadTable {
            document,
            rows,
            active: (0, 0),
            cell: None,
            invalid: None,
            edit: TextEdit::new(""),
            status: None,
            display: self.doc.cursor.units,
            kit: kit(&self.theme.c),
        }));
        self.ui.palette_open = false;
        self.emphasize();
    }

    pub fn close_pad_table(&mut self) {
        self.pad_table = None;
        self.emphasize();
    }

    pub fn pad_table_activate(&mut self, row: usize, column: usize, tx: &mut Tx) {
        let t = table(self);
        t.active = (row, column);
        tx.focus_when_shown(cell_key(row, column), false);
        self.emphasize();
    }

    pub fn pad_table_step(&mut self, rows: isize, columns: isize, tx: &mut Tx) {
        let t = table(self);
        let count = t.rows.len();
        if count == 0 {
            return;
        }
        let (row, column) = cells::step(t.active, rows, columns, (count, COLUMNS.len()));
        t.active = (row, column);
        tx.scroll_into_view(row_key(row));
        tx.scroll_into_view(cell_key(row, column));
        tx.focus_when_shown(cell_key(row, column), true);
        self.emphasize();
    }

    pub fn pad_table_begin(&mut self, row: usize, column: usize, typed: Option<&str>, tx: &mut Tx) {
        let t = table(self);
        if row >= t.rows.len() {
            return;
        }
        t.active = (row, column);
        self.emphasize();
        let t = table(self);
        if matches!(column, DRILL_X | DRILL_Y) && !t.drill_editable(row) {
            return;
        }
        match COLUMNS[column].kind {
            Kind::Choice(choices) => {
                let next = choices.iter().position(|(token, _)| *token == t.rows[row].cells[column]).map_or(0, |i| (i + 1) % choices.len());
                self.pad_table_set(row, column, choices[next].0);
            }
            Kind::Text | Kind::Length | Kind::Delay => {
                let shown = t.shown_text(column, &t.rows[row].cells[column]);
                let shown = if shown == INDETERMINATE { String::new() } else { shown };
                t.edit = cells::typed_edit(typed, &shown);
                t.cell = Some((row, column));
                t.invalid = None;
                t.status = None;
                tx.scroll_into_view(cell_key(row, column));
                tx.focus_when_shown(view::EDIT, true);
            }
        }
    }

    fn pad_table_parse(&mut self, column: usize, value: &str, current: &str) -> Result<Option<String>, ()> {
        let t = table(self);
        let raw = match COLUMNS[column].kind {
            Kind::Length if value.is_empty() => Some(String::new()),
            Kind::Length => match length_nm(value, t.display) {
                Some(nm) => Some(nm.to_string()),
                None => {
                    t.status = Some(("The text is not a length.".to_owned(), true));
                    None
                }
            },
            Kind::Delay if value.is_empty() => Some(String::new()),
            Kind::Delay => match delay_ps(value).and_then(|delay| i32::try_from(delay).ok()) {
                Some(delay) => Some(delay.to_string()),
                None => {
                    t.status = Some((format!("{} is not a delay. Type a whole number of ps.", COLUMNS[column].label), true));
                    None
                }
            },
            Kind::Choice(choices) => match choices.iter().find(|(token, label)| value == *token || value.eq_ignore_ascii_case(label)) {
                Some((token, _)) => Some((*token).to_owned()),
                None => {
                    let names: Vec<&str> = choices.iter().map(|(_, label)| *label).collect();
                    t.status = Some((format!("{} is not one of {}.", COLUMNS[column].label, names.join(", ")), true));
                    None
                }
            },
            Kind::Text => Some(value.to_owned()),
        };
        match raw {
            Some(raw) if raw != current => Ok(Some(raw)),
            Some(_) => Ok(None),
            None => Err(()),
        }
    }

    pub fn pad_table_commit(&mut self, rows: isize, columns: isize, tx: &mut Tx) {
        let t = table(self);
        let Some((row, column)) = t.cell.take() else { return };
        t.invalid = None;
        let value = t.edit.text.trim().to_owned();
        let current = t.rows[row].cells[column].clone();
        match self.pad_table_parse(column, &value, &current) {
            Ok(Some(raw)) => self.pad_table_set(row, column, &raw),
            Ok(None) => {}
            Err(()) => {
                let t = table(self);
                t.cell = Some((row, column));
                t.active = (row, column);
                t.invalid = Some((row, column));
                tx.scroll_into_view(cell_key(row, column));
                tx.focus_when_shown(view::EDIT, true);
                return;
            }
        }
        self.pad_table_step(rows, columns, tx);
    }

    pub fn pad_table_copy(&mut self, tx: &mut Tx, cut: bool) {
        let t = table(self);
        let (row, column) = t.active;
        let Some(draft) = t.rows.get(row) else { return };
        let shown = t.shown_text(column, &draft.cells[column]);
        tx.copy(if shown == INDETERMINATE { String::new() } else { shown });
        let editable = !matches!(COLUMNS[column].kind, Kind::Choice(_)) && (!matches!(column, DRILL_X | DRILL_Y) || t.drill_editable(row));
        if cut && editable {
            self.pad_table_set(row, column, "");
        }
    }

    pub fn pad_table_paste(&mut self, tx: &mut Tx) {
        tx.read_clipboard(|s: &mut State, content, _| s.pad_table_paste_text(content.text()));
    }

    pub fn pad_table_paste_text(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n");
        let (start_row, start_column) = table(self).active;
        let mut skipped = 0;
        let lines: Vec<&str> = if text.is_empty() { Vec::new() } else { text.strip_suffix('\n').unwrap_or(&text).split('\n').collect() };
        for (offset, line) in lines.iter().enumerate() {
            let row = start_row + offset;
            if row >= table(self).rows.len() {
                break;
            }
            let cells: Vec<&str> = if line.is_empty() { Vec::new() } else { line.strip_suffix('\t').unwrap_or(line).split('\t').collect() };
            for (shift, cell) in cells.iter().enumerate() {
                let column = start_column + shift;
                if column >= COLUMNS.len() {
                    break;
                }
                if matches!(column, DRILL_X | DRILL_Y) && !table(self).drill_editable(row) {
                    continue;
                }
                let value = cell.trim().to_owned();
                let current = table(self).rows[row].cells[column].clone();
                match self.pad_table_parse(column, &value, &current) {
                    Ok(Some(raw)) => self.pad_table_set(row, column, &raw),
                    Ok(None) => {}
                    Err(()) => skipped += 1,
                }
            }
        }
        if skipped > 0 {
            let noun = if skipped == 1 { "cell" } else { "cells" };
            table(self).status = Some((format!("{skipped} pasted {noun} did not fit their column and kept the old value."), true));
        }
    }

    pub fn pad_table_cancel(&mut self, tx: &mut Tx) {
        let t = table(self);
        crate::dialogs::cancel_cell(tx, &mut t.cell, &mut t.invalid, &mut t.status, crate::pad_table::cell_key);
    }

    fn pad_table_set(&mut self, row: usize, column: usize, value: &str) {
        let t = table(self);
        t.rows[row].cells[column] = value.to_owned();
        t.status = None;
    }

    fn pad_table_rows(&self) -> Vec<Value> {
        let Some(t) = self.pad_table.as_ref() else { return Vec::new() };
        t.rows
            .iter()
            .filter(|draft| draft.original != draft.cells)
            .map(|draft| {
                let mut row = serde_json::Map::new();
                row.insert("id".to_owned(), json!(draft.id));
                for (at, column) in COLUMNS.iter().enumerate() {
                    let raw = &draft.cells[at];
                    let value = match column.kind {
                        Kind::Text => json!(raw),
                        Kind::Choice(_) if raw.is_empty() => Value::Null,
                        Kind::Choice(_) => json!(raw),
                        Kind::Length | Kind::Delay => raw.parse::<i64>().map_or(Value::Null, |number| json!(number)),
                    };
                    row.insert(column.arg.to_owned(), value);
                }
                Value::Object(row)
            })
            .collect()
    }

    pub fn pad_table_apply(&mut self) -> bool {
        let rows = self.pad_table_rows();
        if rows.is_empty() {
            return true;
        }
        let Some(document) = self.pad_table.as_ref().map(|t| t.document.clone()) else { return false };
        match self.engine_apply(Call { command: "footprint.edit_pads".to_owned(), args: json!({ "document": document, "rows": rows }) }) {
            Ok(_) => true,
            Err(reason) => {
                table(self).status = Some((reason, true));
                false
            }
        }
    }

    pub fn pad_table_ok(&mut self) {
        if self.pad_table_apply() {
            self.close_pad_table();
        }
    }
}
