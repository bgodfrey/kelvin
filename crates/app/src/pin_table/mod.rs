// Port of KiCad 10.0.8 eeschema/dialogs/dialog_lib_edit_pin_table.cpp (DIALOG_LIB_EDIT_PIN_TABLE: the grid of pins, the filters, the summary, Add and Delete, OK and Cancel) for the symbol editor.


pub mod rows;
pub mod scenes;
pub mod transfer;
mod view;

use std::collections::HashSet;

use kelvin_engine::core::Call;
use kelvin_engine::sch::pin_numbers::{PinNumbers, compare};
use rune::{TextEdit, Tx};
use rune_kit::Kit;
use serde_json::{Value, json};

pub use view::view;

use crate::cells;
use crate::shell::model::{Units, field_length};
use crate::shell::palette::form::length_nm;
use crate::shell::{State, View};
use crate::theme::kit;

pub const TITLE: &str = "Pin Table";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    Length,
    Choice(&'static [&'static str]),
    Flag,
    Unit,
    Body,
}

pub struct Column {
    pub label: &'static str,
    pub arg: &'static str,
    pub kind: Kind,
}

pub const TYPES: [&str; 12] = ["input", "output", "bidirectional", "tri_state", "passive", "free", "unspecified", "power_in", "power_out", "open_collector", "open_emitter", "no_connect"];
pub const SHAPES: [&str; 9] = ["line", "inverted", "clock", "inverted_clock", "input_low", "clock_low", "output_low", "edge_clock_high", "non_logic"];
pub const ORIENTATIONS: [&str; 4] = ["right", "left", "up", "down"];

pub const COLUMNS: [Column; 13] = [
    Column { label: "Number", arg: "number", kind: Kind::Text },
    Column { label: "Name", arg: "name", kind: Kind::Text },
    Column { label: "Electrical Type", arg: "type", kind: Kind::Choice(&TYPES) },
    Column { label: "Graphic Style", arg: "shape", kind: Kind::Choice(&SHAPES) },
    Column { label: "Orientation", arg: "orientation", kind: Kind::Choice(&ORIENTATIONS) },
    Column { label: "Number Size", arg: "number_size", kind: Kind::Length },
    Column { label: "Name Size", arg: "name_size", kind: Kind::Length },
    Column { label: "Length", arg: "length", kind: Kind::Length },
    Column { label: "X", arg: "x", kind: Kind::Length },
    Column { label: "Y", arg: "y", kind: Kind::Length },
    Column { label: "Visible", arg: "visible", kind: Kind::Flag },
    Column { label: "Unit", arg: "unit", kind: Kind::Unit },
    Column { label: "Body Style", arg: "body_style", kind: Kind::Body },
];

pub const NUMBER: usize = 0;
pub const NAME: usize = 1;
const X: usize = 8;
const Y: usize = 9;
const UNIT: usize = 11;
pub const BODY: usize = 12;

#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub id: Option<String>,
    pub cells: Vec<String>,
    pub original: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    Unit,
    Body,
    Selection,
}

pub struct PinTable {
    pub library: String,
    pub symbol: String,
    pub rows: Vec<Draft>,
    pub layout: Vec<Vec<usize>>,
    pub marked: HashSet<usize>,
    pub removed: Vec<String>,
    pub units: usize,
    pub body_styles: usize,
    pub unit_names: Vec<String>,
    pub current_unit: i32,
    pub selection: HashSet<String>,
    pub by_unit: bool,
    pub by_body: bool,
    pub by_selection: bool,
    pub by_name: bool,
    pub counted: bool,
    pub export_shown_only: bool,
    pub import_replace: bool,
    pub pending: Option<transfer::Pending>,
    pub pin_step: i64,
    pub active: (usize, usize),
    pub cell: Option<(usize, usize)>,
    pub invalid: Option<(usize, usize)>,
    pub edit: TextEdit,
    pub status: Option<(String, bool)>,
    pub display: Units,
    pub kit: Kit,
}

fn table(s: &mut State) -> &mut PinTable {
    s.pin_table.as_mut().expect("the pin table is open")
}

pub fn cell_key(row: usize, column: usize) -> String {
    format!("pins-cell-{row}-{column}")
}

pub fn row_key(t: &PinTable, at: usize) -> String {
    format!("pins-row-{}", t.layout.get(at).and_then(|row| row.first()).copied().unwrap_or(usize::MAX))
}

pub(crate) fn collect_numbers<'a>(cells: impl Iterator<Item = &'a String>) -> PinNumbers {
    let mut numbers = PinNumbers::default();
    for cell in cells {
        if !cell.is_empty() {
            numbers.insert(cell);
        }
    }
    numbers
}

impl PinTable {
    pub fn numbers(&self) -> PinNumbers {
        collect_numbers(self.rows.iter().map(|draft| &draft.cells[NUMBER]))
    }

    pub fn is_duplicate(&self, at: usize) -> bool {
        let number = &self.rows[at].cells[NUMBER];
        !number.is_empty() && self.rows.iter().enumerate().any(|(other, draft)| other != at && compare(&draft.cells[NUMBER], number) == 0)
    }

    pub fn length_unit(&self) -> &'static str {
        self.display.short_name()
    }

    pub fn changed(&self) -> bool {
        !self.removed.is_empty() || self.rows.iter().any(|draft| draft.original != draft.cells)
    }

    pub fn shown_text(&self, column: usize, raw: &str) -> String {
        match COLUMNS[column].kind {
            Kind::Text => raw.to_owned(),
            Kind::Length => raw.parse::<i64>().map_or_else(|_| raw.to_owned(), |nm| field_length(nm, self.display)),
            Kind::Choice(_) => choice_label(column, raw),
            Kind::Flag => (if raw == "true" { "Yes" } else { "No" }).to_owned(),
            Kind::Unit => match raw.parse::<usize>() {
                Ok(0) | Err(_) => "ALL".to_owned(),
                Ok(unit) => self.unit_names.get(unit - 1).cloned().unwrap_or_else(|| unit.to_string()),
            },
            Kind::Body => match raw {
                "0" => "ALL".to_owned(),
                "1" => "Standard".to_owned(),
                _ => "Alternate".to_owned(),
            },
        }
    }
}

pub fn choice_label(column: usize, token: &str) -> String {
    let named = match (column, token) {
        (2, "tri_state") => Some("Tri-state"),
        (2, "power_in") => Some("Power input"),
        (2, "power_out") => Some("Power output"),
        (2, "open_collector") => Some("Open collector"),
        (2, "open_emitter") => Some("Open emitter"),
        (2, "no_connect") => Some("Unconnected"),
        (3, "edge_clock_high") => Some("Falling edge clock"),
        (3, "non_logic") => Some("Non logic"),
        _ => None,
    };
    named.map(str::to_owned).unwrap_or_else(|| {
        let mut words = token.replace('_', " ");
        if let Some(first) = words.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        words
    })
}

pub(super) fn draft_of(pin: &Value, keep_original: bool) -> Draft {
    let text = |key: &str| pin[key].as_str().unwrap_or_default().to_owned();
    let number = |key: &str| pin[key].as_i64().unwrap_or_default().to_string();
    let cells = vec![
        text("number"),
        text("name"),
        text("type"),
        text("shape"),
        text("orientation"),
        number("number_size"),
        number("name_size"),
        number("length"),
        pin["at"][0].as_i64().unwrap_or_default().to_string(),
        pin["at"][1].as_i64().unwrap_or_default().to_string(),
        pin["visible"].as_bool().unwrap_or(true).to_string(),
        number("unit"),
        number("body_style"),
    ];
    let id = pin["id"].as_str().map(str::to_owned);
    Draft { original: if keep_original { cells.clone() } else { Vec::new() }, id, cells }
}

fn load(s: &State, library: &str, symbol: &str) -> Result<Vec<Draft>, String> {
    let engine = s.engine.as_ref().ok_or_else(|| "No project is open.".to_owned())?;
    let answer = engine.query("lib_symbol.pin_table", &json!({ "library": library, "symbol": symbol })).map_err(|error| error.to_string())?;
    Ok(answer["pins"].as_array().into_iter().flatten().map(|pin| draft_of(pin, true)).collect())
}

impl State {
    pub fn open_pin_table(&mut self) {
        let Some((library, symbol)) = self.symbol_editor.open.as_deref().and_then(|lib_id| lib_id.split_once(':')).map(|(a, b)| (a.to_owned(), b.to_owned())) else {
            self.say(crate::shell::feedback::Kind::Refusal { near: None }, TITLE, "Open a symbol first.");
            return;
        };
        if self.ui.view != View::Symbol {
            return;
        }
        let rows = match load(self, &library, &symbol) {
            Ok(rows) => rows,
            Err(reason) => {
                self.say(crate::shell::feedback::Kind::Refusal { near: None }, TITLE, reason);
                return;
            }
        };
        let editor = &self.symbol_editor;
        let selection = self.selected.iter().map(ToString::to_string).collect();
        let view = &editor.view;
        let unit_names = (1..=editor.units).map(|unit| view.unit_display_names.get(&unit).cloned().unwrap_or_else(|| format!("Unit {}", view.unit_display_name(unit)))).collect();
        let pin_step = i64::from(self.ui.symbol_editor.repeat_pin_step);
        let mut table = PinTable {
            library,
            symbol,
            rows,
            layout: Vec::new(),
            marked: HashSet::new(),
            removed: Vec::new(),
            units: editor.units as usize,
            body_styles: editor.body_styles as usize,
            unit_names,
            current_unit: editor.unit,
            selection,
            by_unit: false,
            by_body: false,
            by_selection: false,
            by_name: false,
            counted: false,
            export_shown_only: false,
            import_replace: true,
            pending: None,
            pin_step,
            active: (0, 0),
            cell: None,
            invalid: None,
            edit: TextEdit::new(""),
            status: None,
            display: self.doc.cursor.units,
            kit: kit(&self.theme.c),
        };
        table.rebuild(false, None);
        self.pin_table = Some(Box::new(table));
        self.ui.palette_open = false;
    }

    pub fn close_pin_table(&mut self) {
        self.pin_table = None;
    }

    pub fn pin_table_filter(&mut self, filter: Filter) {
        let t = table(self);
        match filter {
            Filter::Unit => t.by_unit = !t.by_unit,
            Filter::Body => t.by_body = !t.by_body,
            Filter::Selection => t.by_selection = !t.by_selection,
        }
        t.rebuild(t.by_name, None);
        t.counted |= t.by_name;
        t.active = (0, t.active.1);
    }

    pub fn pin_table_group_by_name(&mut self) {
        let t = table(self);
        t.by_name = !t.by_name;
        t.rebuild(t.by_name, None);
        t.counted |= t.by_name;
        t.active = (0, t.active.1);
    }

    pub fn pin_table_mark(&mut self, row: usize) {
        let t = table(self);
        if !t.marked.remove(&row) {
            t.marked.insert(row);
        }
    }

    pub fn pin_table_group_selected(&mut self) {
        let t = table(self);
        let mut rows: Vec<usize> = t.marked.iter().copied().filter(|&row| row < t.layout.len()).collect();
        if rows.len() < 2 {
            return;
        }
        rows.sort_unstable();
        t.by_name = false;
        t.rebuild(false, Some(&rows));
        t.counted = true;
        t.active = (0, t.active.1);
    }

    pub fn pin_table_activate(&mut self, row: usize, column: usize, tx: &mut Tx) {
        let t = table(self);
        t.active = (row, column);
        tx.focus_when_shown(cell_key(row, column), false);
    }

    pub fn pin_table_step(&mut self, rows: isize, columns: isize, tx: &mut Tx) {
        let t = table(self);
        let count = t.layout.len();
        if count == 0 {
            return;
        }
        let (row, column) = cells::step(t.active, rows, columns, (count, COLUMNS.len()));
        t.active = (row, column);
        tx.scroll_into_view(row_key(t, row));
        tx.scroll_into_view(cell_key(row, column));
        tx.focus_when_shown(cell_key(row, column), true);
    }

    pub fn pin_table_extend(&mut self, rows: isize, tx: &mut Tx) {
        let before = table(self).active.0;
        self.pin_table_step(rows, 0, tx);
        let t = table(self);
        t.marked.insert(before);
        t.marked.insert(t.active.0);
    }

    pub fn pin_table_begin(&mut self, row: usize, column: usize, typed: Option<&str>, tx: &mut Tx) {
        let t = table(self);
        if row >= t.layout.len() {
            return;
        }
        t.active = (row, column);
        let raw = t.row_value(row, column).0;
        match COLUMNS[column].kind {
            Kind::Choice(tokens) => {
                let next = tokens.iter().position(|token| *token == raw).map_or(0, |i| (i + 1) % tokens.len());
                self.pin_table_set(row, column, tokens[next]);
            }
            Kind::Flag => {
                let value = if raw == "true" { "false" } else { "true" };
                self.pin_table_set(row, column, value);
            }
            Kind::Unit | Kind::Body => {
                let limit = if COLUMNS[column].kind == Kind::Unit { t.units } else { t.body_styles };
                let next = (raw.parse::<usize>().unwrap_or(0) + 1) % (limit + 1);
                self.pin_table_set(row, column, &next.to_string());
            }
            Kind::Text | Kind::Length => {
                let shown = t.row_text(row, column);
                t.edit = cells::typed_edit(typed, &shown);
                t.cell = Some((row, column));
                t.invalid = None;
                t.status = None;
                tx.scroll_into_view(cell_key(row, column));
                tx.focus_when_shown(view::EDIT, true);
            }
        }
    }

    pub fn pin_table_commit(&mut self, rows: isize, columns: isize, tx: &mut Tx) {
        let t = table(self);
        let Some((row, column)) = t.cell.take() else { return };
        t.invalid = None;
        let value = t.edit.text.trim().to_owned();
        if row < t.layout.len() && value != rows::MIXED {
            let raw = match COLUMNS[column].kind {
                Kind::Length => match length_nm(&value, t.display) {
                    Some(nm) => Some(nm.to_string()),
                    None => {
                        t.status = Some(("The text is not a length.".to_owned(), true));
                        None
                    }
                },
                _ => Some(value),
            };
            let Some(raw) = raw else {
                let t = table(self);
                t.cell = Some((row, column));
                t.active = (row, column);
                t.invalid = Some((row, column));
                tx.scroll_into_view(cell_key(row, column));
                tx.focus_when_shown(view::EDIT, true);
                return;
            };
            let (current, mixed) = t.row_value(row, column);
            if mixed || (raw != current && t.shown_text(column, &raw) != t.shown_text(column, &current)) {
                self.pin_table_set(row, column, &raw);
            }
        }
        self.pin_table_step(rows, columns, tx);
    }

    pub fn pin_table_cancel(&mut self, tx: &mut Tx) {
        let t = table(self);
        crate::dialogs::cancel_cell(tx, &mut t.cell, &mut t.invalid, &mut t.status, crate::pin_table::cell_key);
    }

    fn pin_table_set(&mut self, row: usize, column: usize, value: &str) {
        let t = table(self);
        if column == NUMBER && t.by_name {
            t.renumber_row(row, value);
        } else {
            t.set_row(row, column, value);
        }
        t.status = None;
    }

    pub fn pin_table_add(&mut self) {
        let t = table(self);
        let draft = t.new_draft();
        t.rows.push(draft);
        t.layout.push(vec![t.rows.len() - 1]);
        t.marked.clear();
        t.active = (t.layout.len() - 1, 0);
    }

    pub fn pin_table_delete(&mut self) {
        let t = table(self);
        let mut rows: Vec<usize> = t.marked.iter().copied().filter(|&row| row < t.layout.len()).collect();
        if rows.is_empty() {
            rows.push(t.active.0);
        }
        if rows.iter().any(|&row| row >= t.layout.len()) {
            return;
        }
        t.remove_rows(&rows);
    }

    fn pin_table_calls(&self) -> Vec<(&'static str, Value)> {
        let Some(t) = self.pin_table.as_ref() else { return Vec::new() };
        let value = |draft: &Draft, at: usize| -> Value {
            let raw = &draft.cells[at];
            match COLUMNS[at].kind {
                Kind::Length | Kind::Unit | Kind::Body => json!(raw.parse::<i64>().unwrap_or_default()),
                Kind::Flag => json!(raw == "true"),
                _ => json!(raw),
            }
        };
        let mut calls = Vec::new();
        if !t.removed.is_empty() {
            calls.push(("lib_item.delete", json!({ "ids": t.removed, "synchronized": false })));
        }
        for draft in &t.rows {
            let mut args = serde_json::Map::new();
            match &draft.id {
                None => {
                    for (at, column) in COLUMNS.iter().enumerate().filter(|(at, _)| *at != X && *at != Y) {
                        args.insert(column.arg.to_owned(), value(draft, at));
                    }
                    args.insert("at".to_owned(), json!([value(draft, X), value(draft, Y)]));
                    args.insert("synchronized".to_owned(), json!(false));
                    calls.push(("lib_pin.add", Value::Object(args)));
                }
                Some(id) if draft.original != draft.cells => {
                    args.insert("id".to_owned(), json!(id));
                    for (at, column) in COLUMNS.iter().enumerate().filter(|(at, _)| *at != X && *at != Y) {
                        if draft.cells[at] != draft.original[at] {
                            args.insert(column.arg.to_owned(), value(draft, at));
                        }
                    }
                    if draft.cells[X] != draft.original[X] || draft.cells[Y] != draft.original[Y] {
                        args.insert("at".to_owned(), json!([value(draft, X), value(draft, Y)]));
                    }
                    args.insert("synchronized".to_owned(), json!(false));
                    calls.push(("lib_pin.set", Value::Object(args)));
                }
                Some(_) => {}
            }
        }
        calls
    }

    pub fn pin_table_apply(&mut self) -> bool {
        let calls = self.pin_table_calls();
        if calls.is_empty() {
            return true;
        }
        let Some((library, symbol)) = self.pin_table.as_ref().map(|t| (t.library.clone(), t.symbol.clone())) else { return false };
        let calls = calls
            .into_iter()
            .map(|(command, mut args)| {
                args["library"] = json!(library);
                args["symbol"] = json!(symbol);
                Call { command: command.to_owned(), args }
            })
            .collect();
        match self.apply_symbol_batch(calls) {
            Ok(()) => true,
            Err(reason) => {
                table(self).status = Some((reason, true));
                false
            }
        }
    }

    pub fn pin_table_ok(&mut self) {
        if self.pin_table_apply() {
            self.close_pin_table();
        }
    }
}
