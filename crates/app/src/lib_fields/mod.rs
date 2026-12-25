// Port of KiCad 10.0.8 eeschema/dialogs/dialog_lib_fields_table.cpp: the fields of the library with Show, the filter, the scope, the sort, the edit of a cell, Add Field, Rename Field, Remove Field, OK and Apply.

use crate::shell::feedback::Kind;

pub mod scenes;
mod view;

use std::collections::{HashMap, HashSet};

use kelvin_engine::core::Call;
use kelvin_engine::libeval::units::wild_compare_string;
use rune::{TextEdit, Tx};
use rune_kit::Kit;
use serde_json::{Map, Value, json};

pub use view::view;

use crate::cells;
use crate::shell::State;
use crate::theme::kit;

pub const TITLE: &str = "Symbol Fields Table";
const SYMBOL_NAME: &str = "Symbol Name";
const KEYWORDS: &str = "Keywords";
const MANDATORY: [&str; 5] = ["Reference", "Value", "Footprint", "Datasheet", "Description"];
const PAGE: isize = 10;
pub const MIXED: &str = "-- mixed values --";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Whole,
    Related,
}

impl Scope {
    pub const ALL: [Scope; 2] = [Scope::Whole, Scope::Related];

    pub fn label(self) -> &'static str {
        match self {
            Scope::Whole => "Whole Library",
            Scope::Related => "Related Symbols Only",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Down,
    Right,
    Left,
    Stay,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub name: String,
    pub label: String,
    pub show: bool,
    pub group: bool,
    pub check: bool,
    pub origin: Option<String>,
}

impl Column {
    pub fn symbol_name(&self) -> bool {
        self.name == SYMBOL_NAME
    }

    pub fn read_only(&self) -> bool {
        self.symbol_name() || self.name == "Reference" || (!self.check && self.name.starts_with("${"))
    }

    pub fn user_field(&self) -> bool {
        !self.check && !self.read_only() && self.name != KEYWORDS && !MANDATORY.contains(&self.name.as_str())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub symbol: String,
    pub cells: Vec<String>,
    pub original: HashMap<String, String>,
}

struct Pending {
    edits: Vec<(String, String, String)>,
    added: Vec<(Column, Vec<(String, String)>)>,
    renames: Vec<(String, String, String)>,
}

pub struct LibFields {
    pub library: String,
    pub symbol: Option<String>,
    pub scope: Scope,
    pub grouping: bool,
    pub expanded: HashSet<String>,
    pub members: HashMap<usize, Vec<usize>>,
    pub child_row: Vec<bool>,
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
    pub shown_rows: Vec<usize>,
    pub filter: TextEdit,
    pub sort: Option<(usize, bool)>,
    pub active: (usize, usize),
    pub cell: Option<(usize, usize)>,
    pub edit: TextEdit,
    pub selected: Option<usize>,
    pub name_edit: TextEdit,
    pub new_field: TextEdit,
    pub field_error: Option<String>,
    pub new_error: Option<String>,
    pub status: Option<(String, bool)>,
    pub menu: bool,
    pub side_open: bool,
    pub kit: Kit,
}

pub fn table(s: &mut State) -> &mut LibFields {
    s.lib_fields.as_mut().expect("the library fields table is open")
}

pub fn row_key(t: &LibFields, shown_row: usize) -> String {
    match t.shown_rows.get(shown_row).and_then(|at| t.rows.get(*at)) {
        Some(row) => format!("libfields-row-{}", row.symbol),
        None => "missing".into(),
    }
}

pub fn cell_key(row: usize, column: usize) -> String {
    format!("libfields-cell-{row}-{column}")
}

impl LibFields {
    fn pending(&self) -> Pending {
        let mut pending = Pending { edits: Vec::new(), added: Vec::new(), renames: Vec::new() };
        for (at, column) in self.columns.iter().enumerate() {
            match &column.origin {
                Some(origin) => {
                    if *origin != column.name {
                        pending.renames.push((origin.clone(), column.name.clone(), column.label.clone()));
                    }
                    for row in &self.rows {
                        if row.original.get(origin).map(String::as_str) != Some(row.cells[at].as_str()) {
                            pending.edits.push((row.symbol.clone(), origin.clone(), row.cells[at].clone()));
                        }
                    }
                }
                None => pending.added.push((column.clone(), self.rows.iter().map(|row| (row.symbol.clone(), row.cells[at].clone())).collect())),
            }
        }
        pending
    }

    fn restore(&mut self, pending: Pending) -> usize {
        for (origin, name, label) in pending.renames {
            if let Some(column) = self.columns.iter_mut().find(|column| column.origin.as_deref() == Some(origin.as_str())) {
                column.name = name;
                column.label = label;
            }
        }
        let mut lost = 0;
        for (symbol, origin, value) in pending.edits {
            let at = self.columns.iter().position(|column| column.origin.as_deref() == Some(origin.as_str()));
            match (at, self.rows.iter_mut().find(|row| row.symbol == symbol)) {
                (Some(at), Some(row)) => row.cells[at] = value,
                _ => lost += 1,
            }
        }
        for (column, values) in pending.added {
            self.columns.push(column);
            for row in &mut self.rows {
                row.cells.push(values.iter().find(|(symbol, _)| *symbol == row.symbol).map(|(_, value)| value.clone()).unwrap_or_default());
            }
        }
        self.refresh();
        lost
    }

    pub fn shown(&self) -> Vec<(usize, &Column)> {
        self.columns.iter().enumerate().filter(|(_, column)| column.show).collect()
    }

    pub fn dirty(&self) -> bool {
        self.rows.iter().any(|row| row.cells.iter().zip(&self.columns).any(|(cell, column)| column.origin.as_ref().is_none_or(|origin| row.original.get(origin) != Some(cell))))
            || self.columns.iter().any(|column| column.origin.as_ref().is_some_and(|origin| *origin != column.name))
            || self.removed().next().is_some()
    }

    fn removed(&self) -> impl Iterator<Item = &String> {
        self.rows.first().into_iter().flat_map(|row| row.original.keys()).filter(|origin| !self.columns.iter().any(|column| column.origin.as_ref() == Some(*origin)))
    }

    fn sorted(&self, rows: &mut [usize]) {
        if let Some((column, ascending)) = self.sort {
            rows.sort_by_cached_key(|at| self.rows[*at].cells.get(column).map(|cell| cell.to_lowercase()).unwrap_or_default());
            if !ascending {
                rows.reverse();
            }
        }
    }

    pub fn is_group(&self, shown_row: usize) -> bool {
        self.shown_rows.get(shown_row).is_some_and(|at| self.members.contains_key(at)) && !self.child_row[shown_row]
    }

    pub fn targets(&self, shown_row: usize) -> Vec<usize> {
        let at = self.shown_rows[shown_row];
        if self.is_group(shown_row) { self.members[&at].clone() } else { vec![at] }
    }

    pub fn shown_cell(&self, shown_row: usize, column_at: usize) -> String {
        let members = self.targets(shown_row);
        let values: Vec<&str> = members.iter().filter_map(|member| self.rows[*member].cells.get(column_at).map(String::as_str)).collect();
        if members.len() < 2 {
            return values.first().copied().unwrap_or_default().to_owned();
        }
        if self.columns.get(column_at).is_some_and(Column::symbol_name) {
            let mut names: Vec<&str> = values.into_iter().filter(|value| !value.is_empty()).collect();
            names.sort_unstable();
            names.dedup();
            return names.join(",");
        }
        match values.split_first() {
            Some((first, rest)) if rest.iter().all(|value| value == first) => (*first).to_owned(),
            _ => MIXED.to_owned(),
        }
    }

    fn refresh(&mut self) {
        let pattern = self.filter.text.clone();
        let filtered: Vec<usize> = (0..self.rows.len()).filter(|at| pattern.is_empty() || self.rows[*at].cells.iter().any(|cell| wild_compare_string(&pattern, cell, false))).collect();
        let by: Vec<usize> = if self.grouping { self.columns.iter().enumerate().filter(|(_, column)| column.group).map(|(at, _)| at).collect() } else { Vec::new() };
        let mut leaders: Vec<usize> = Vec::new();
        let mut members: HashMap<usize, Vec<usize>> = HashMap::new();
        if by.is_empty() {
            leaders = filtered;
        } else {
            let mut seen: HashMap<Vec<&str>, usize> = HashMap::new();
            for at in filtered {
                let key: Vec<&str> = by.iter().map(|column| self.rows[at].cells[*column].as_str()).collect();
                match seen.get(&key) {
                    Some(leader) => members.entry(*leader).or_insert_with(|| vec![*leader]).push(at),
                    None => {
                        seen.insert(key, at);
                        leaders.push(at);
                    }
                }
            }
        }
        self.members = members;
        self.sorted(&mut leaders);
        let mut shown = Vec::with_capacity(leaders.len());
        let mut child_row = Vec::with_capacity(leaders.len());
        for leader in leaders {
            shown.push(leader);
            child_row.push(false);
            if self.expanded.contains(&self.rows[leader].symbol)
                && let Some(group) = self.members.get(&leader)
            {
                let mut rest: Vec<usize> = group.clone();
                self.sorted(&mut rest);
                child_row.extend(rest.iter().map(|_| true));
                shown.extend(rest);
            }
        }
        self.shown_rows = shown;
        self.child_row = child_row;
        self.cell = None;
        let (last_row, last_column) = (self.shown_rows.len().saturating_sub(1), self.columns.len().saturating_sub(1));
        self.active = (self.active.0.min(last_row), self.active.1.min(last_column));
    }

    fn name_taken(&self, name: &str, except: Option<usize>) -> bool {
        self.columns.iter().enumerate().any(|(at, column)| Some(at) != except && (column.name.eq_ignore_ascii_case(name) || column.label.eq_ignore_ascii_case(name)))
    }

    fn say(&mut self, text: impl Into<String>) {
        self.status = Some((text.into(), false));
    }

    fn refuse(&mut self, text: impl Into<String>) {
        self.status = Some((text.into(), true));
    }

    fn arguments(&self) -> Value {
        let mut args = Map::new();
        let remove: Vec<&String> = self.removed().collect();
        let renamed: Vec<Value> = self.columns.iter().filter_map(|column| column.origin.as_ref().filter(|origin| **origin != column.name).map(|origin| json!({ "from": origin, "to": column.name }))).collect();
        let added: Vec<&String> = self.columns.iter().filter(|column| column.origin.is_none()).map(|column| &column.name).collect();
        let mut values = Map::new();
        for row in &self.rows {
            let mut cells = Map::new();
            for (column, cell) in self.columns.iter().zip(&row.cells) {
                if column.read_only() {
                    continue;
                }
                let changed = match &column.origin {
                    Some(origin) => row.original.get(origin) != Some(cell),
                    None => !cell.is_empty(),
                };
                if changed {
                    cells.insert(column.name.clone(), json!(cell));
                }
            }
            if !cells.is_empty() {
                values.insert(row.symbol.clone(), Value::Object(cells));
            }
        }
        if !remove.is_empty() {
            args.insert("remove_fields".into(), json!(remove));
        }
        if !renamed.is_empty() {
            args.insert("rename_fields".into(), Value::Array(renamed));
        }
        if !added.is_empty() {
            args.insert("add_fields".into(), json!(added));
        }
        args.insert("values".into(), Value::Object(values));
        Value::Object(args)
    }
}

impl State {
    pub fn open_lib_fields(&mut self, related: bool) {
        let Some((library, symbol)) = self.symbol_library_target() else {
            self.say(Kind::Refusal { near: None }, TITLE, "Select a library first.");
            return;
        };
        let scope = if related && symbol.is_some() { Scope::Related } else { Scope::Whole };
        self.lib_fields = Some(Box::new(LibFields {
            library,
            symbol,
            scope,
            grouping: false,
            expanded: HashSet::new(),
            members: HashMap::new(),
            child_row: Vec::new(),
            columns: Vec::new(),
            rows: Vec::new(),
            shown_rows: Vec::new(),
            filter: TextEdit::new(""),
            sort: None,
            active: (0, 0),
            cell: None,
            edit: TextEdit::new(""),
            selected: None,
            name_edit: TextEdit::new(""),
            new_field: TextEdit::new(""),
            field_error: None,
            new_error: None,
            status: None,
            menu: false,
            side_open: true,
            kit: kit(&self.theme.c),
        }));
        self.ui.palette_open = false;
        self.lib_fields_load();
    }

    fn lib_fields_args(&self) -> Option<Value> {
        let t = self.lib_fields.as_ref()?;
        let mut args = json!({ "library": t.library });
        if t.scope == Scope::Related
            && let Some(symbol) = &t.symbol
        {
            args["related_to"] = json!(symbol);
        }
        Some(args)
    }

    pub fn lib_fields_load(&mut self) {
        let Some(args) = self.lib_fields_args() else { return };
        let answer = match self.engine.as_ref().map(|engine| engine.query("symbol_library.fields_table", &args)) {
            Some(Ok(answer)) => answer,
            Some(Err(error)) => {
                table(self).refuse(error.to_string());
                return;
            }
            None => return,
        };
        let text = |value: &Value, key: &str| value[key].as_str().unwrap_or_default().to_owned();
        let t = table(self);
        let shown_before: HashMap<String, bool> = t.columns.iter().map(|column| (column.name.clone(), column.show)).collect();
        let grouped_before: HashSet<String> = t.columns.iter().filter(|column| column.group).map(|column| column.name.clone()).collect();
        t.columns = answer["columns"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|column| {
                let name = text(column, "name");
                Column {
                    show: shown_before.get(&name).copied().unwrap_or_else(|| column["show"].as_bool().unwrap_or(true)),
                    group: grouped_before.contains(&name),
                    label: text(column, "label"),
                    check: column["check"].as_bool().unwrap_or(false),
                    origin: Some(name.clone()),
                    name,
                }
            })
            .collect();
        let names: Vec<String> = t.columns.iter().map(|column| column.name.clone()).collect();
        t.rows = answer["rows"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|row| {
                let original: HashMap<String, String> = names.iter().map(|name| (name.clone(), text(&row["values"], name))).collect();
                Row { symbol: text(row, "symbol"), cells: names.iter().map(|name| original[name].clone()).collect(), original }
            })
            .collect();
        t.selected = None;
        t.refresh();
    }

    pub fn close_lib_fields(&mut self) {
        self.lib_fields = None;
    }

    pub fn lib_fields_filter(&mut self) {
        table(self).refresh();
    }

    pub fn lib_fields_scope(&mut self, scope: Scope) {
        let t = table(self);
        t.menu = false;
        if t.scope == scope || (scope == Scope::Related && t.symbol.is_none()) {
            return;
        }
        t.scope = scope;
        let pending = t.pending();
        self.lib_fields_load();
        let t = table(self);
        let lost = t.restore(pending);
        if lost > 0 {
            t.say(format!("{lost} edited {} outside the new scope {} dropped.", if lost == 1 { "cell" } else { "cells" }, if lost == 1 { "was" } else { "were" }));
        }
    }

    pub fn lib_fields_sort(&mut self, column: usize) {
        let t = table(self);
        t.sort = match t.sort {
            Some((current, ascending)) if current == column => Some((column, !ascending)),
            _ => Some((column, true)),
        };
        t.refresh();
    }

    pub fn lib_fields_show(&mut self, column: usize) {
        let t = table(self);
        if let Some(column) = t.columns.get_mut(column) {
            column.show = !column.show;
        }
    }

    pub fn lib_fields_group_by(&mut self, column: usize) {
        let t = table(self);
        if let Some(column) = t.columns.get_mut(column) {
            column.group = !column.group;
        }
        t.refresh();
    }

    pub fn lib_fields_grouping(&mut self) {
        let t = table(self);
        t.grouping = !t.grouping;
        t.refresh();
    }

    pub fn lib_fields_sidebar(&mut self) {
        let t = table(self);
        t.side_open = !t.side_open;
    }

    pub fn lib_fields_regroup(&mut self) {
        table(self).refresh();
    }

    pub fn lib_fields_expand(&mut self, shown_row: usize) {
        let t = table(self);
        if !t.is_group(shown_row) {
            return;
        }
        let symbol = t.rows[t.shown_rows[shown_row]].symbol.clone();
        if !t.expanded.remove(&symbol) {
            t.expanded.insert(symbol);
        }
        t.refresh();
    }

    pub fn lib_fields_select(&mut self, column: usize) {
        let t = table(self);
        t.field_error = None;
        if t.selected == Some(column) {
            t.selected = None;
            return;
        }
        t.selected = Some(column);
        t.name_edit = TextEdit::new(t.columns.get(column).map(|column| column.name.clone()).unwrap_or_default());
    }

    pub fn lib_fields_rename(&mut self) {
        let t = table(self);
        let Some(at) = t.selected else { return };
        let name = t.name_edit.text.trim().to_owned();
        if name.is_empty() {
            t.field_error = Some("Field must have a name.".into());
            return;
        }
        if t.columns[at].name == name {
            t.field_error = None;
            return;
        }
        if t.name_taken(&name, Some(at)) {
            t.field_error = Some(format!("Field name '{name}' already in use."));
            return;
        }
        t.columns[at].name = name.clone();
        t.columns[at].label = name;
        t.field_error = None;
    }

    pub fn lib_fields_remove(&mut self) {
        let t = table(self);
        let Some(at) = t.selected.filter(|at| t.columns.get(*at).is_some_and(Column::user_field)) else { return };
        t.columns.remove(at);
        for row in &mut t.rows {
            row.cells.remove(at);
        }
        t.selected = None;
        t.sort = match t.sort {
            Some((column, _)) if column == at => None,
            Some((column, ascending)) if column > at => Some((column - 1, ascending)),
            other => other,
        };
        t.refresh();
    }

    pub fn lib_fields_add(&mut self, tx: &mut Tx) {
        let t = table(self);
        let name = t.new_field.text.trim().to_owned();
        if name.is_empty() {
            t.new_error = Some("Field must have a name.".into());
            return;
        }
        if t.name_taken(&name, None) {
            t.new_error = Some(format!("Field name '{name}' already in use."));
            return;
        }
        t.columns.push(Column { name: name.clone(), label: name, show: true, group: false, check: false, origin: None });
        for row in &mut t.rows {
            row.cells.push(String::new());
        }
        t.new_field = TextEdit::new("");
        t.new_error = None;
        let at = t.columns.len() - 1;
        t.selected = Some(at);
        t.name_edit = TextEdit::new(t.columns[at].name.clone());
        t.refresh();
        tx.focus_when_shown("libfields-new", false);
    }

    pub fn lib_fields_activate(&mut self, row: usize, column: usize, tx: &mut Tx) {
        let t = table(self);
        t.active = (row, column);
        tx.focus_when_shown(cell_key(row, column), false);
    }

    pub fn lib_fields_step(&mut self, rows: isize, columns: isize, tx: &mut Tx) {
        let t = table(self);
        let shown: Vec<usize> = t.shown().into_iter().map(|(at, _)| at).collect();
        if shown.is_empty() || t.shown_rows.is_empty() {
            return;
        }
        let at = shown.iter().position(|&c| c == t.active.1).unwrap_or(0) as isize;
        let column = shown[(at + columns).clamp(0, shown.len() as isize - 1) as usize];
        let row = (t.active.0 as isize + rows).clamp(0, t.shown_rows.len() as isize - 1) as usize;
        t.active = (row, column);
        tx.scroll_into_view(row_key(t, row));
        tx.scroll_into_view(cell_key(row, column));
        tx.focus_when_shown(cell_key(row, column), true);
    }

    pub fn lib_fields_page(&mut self, forward: bool, tx: &mut Tx) {
        self.lib_fields_step(if forward { PAGE } else { -PAGE }, 0, tx);
    }

    pub fn lib_fields_enter(&mut self, tx: &mut Tx) {
        let (row, column) = table(self).active;
        self.lib_fields_begin(row, column, None, tx);
    }

    pub fn lib_fields_begin(&mut self, shown_row: usize, column: usize, typed: Option<&str>, tx: &mut Tx) {
        let t = table(self);
        if shown_row >= t.shown_rows.len() {
            return;
        }
        let Some(spec) = t.columns.get(column).cloned() else { return };
        t.active = (shown_row, column);
        if spec.read_only() {
            let reason = match spec.name.as_str() {
                SYMBOL_NAME => "The name of a symbol is changed in the symbol editor.",
                "Reference" => "The reference of a library symbol stays as it is.",
                _ => "A generated column has no text to edit.",
            };
            t.say(reason);
            return;
        }
        if spec.check {
            let flipped = if t.shown_cell(shown_row, column) == "1" { "0" } else { "1" };
            for member in t.targets(shown_row) {
                t.rows[member].cells[column] = flipped.to_owned();
            }
            t.status = None;
            t.refresh();
            return;
        }
        let shown = t.shown_cell(shown_row, column);
        t.edit = cells::typed_edit(typed, &shown);
        t.cell = Some((shown_row, column));
        t.status = None;
        tx.focus_when_shown("libfields-cell-edit", true);
    }

    pub fn lib_fields_clear(&mut self) {
        let t = table(self);
        let (shown_row, column) = t.active;
        if shown_row >= t.shown_rows.len() {
            return;
        }
        if t.columns.get(column).is_some_and(|spec| !spec.read_only() && !spec.check) {
            for member in t.targets(shown_row) {
                t.rows[member].cells[column].clear();
            }
            t.refresh();
        }
    }

    pub fn lib_fields_commit(&mut self, step: Step, tx: &mut Tx) {
        let t = table(self);
        let Some((shown_row, column)) = t.cell.take() else { return };
        if shown_row < t.shown_rows.len() && t.shown_cell(shown_row, column) != t.edit.text {
            for member in t.targets(shown_row) {
                t.rows[member].cells[column] = t.edit.text.clone();
            }
            t.refresh();
        }
        let shown: Vec<usize> = t.shown().into_iter().map(|(at, _)| at).collect();
        if shown.is_empty() {
            return;
        }
        let place = shown.iter().position(|&c| c == column).unwrap_or(0);
        let last = t.shown_rows.len().saturating_sub(1);
        let (row, column) = match step {
            Step::Down => ((shown_row + 1).min(last), column),
            Step::Right => (shown_row, shown[(place + 1).min(shown.len() - 1)]),
            Step::Left => (shown_row, shown[place.saturating_sub(1)]),
            Step::Stay => (shown_row, column),
        };
        t.active = (row, column);
        tx.scroll_into_view(row_key(t, row));
        tx.scroll_into_view(cell_key(row, column));
        tx.focus_when_shown(cell_key(row, column), true);
    }

    pub fn lib_fields_cancel(&mut self, tx: &mut Tx) {
        let t = table(self);
        if let Some((row, column)) = t.cell.take() {
            tx.focus_when_shown(cell_key(row, column), true);
        }
    }

    pub fn lib_fields_apply(&mut self) -> bool {
        self.lib_fields_commit(Step::Stay, &mut Tx::default());
        let Some(mut args) = self.lib_fields_args() else { return false };
        let t = table(self);
        if !t.dirty() {
            return true;
        }
        let changes = t.arguments();
        if let (Some(args), Some(changes)) = (args.as_object_mut(), changes.as_object()) {
            args.extend(changes.iter().map(|(key, value)| (key.clone(), value.clone())));
        }
        match self.apply_symbol_batch(vec![Call { command: "symbol_library.apply_fields_table".into(), args }]) {
            Ok(()) => true,
            Err(reason) => {
                table(self).refuse(reason);
                false
            }
        }
    }

    pub fn lib_fields_ok(&mut self) {
        if self.lib_fields_apply() {
            self.close_lib_fields();
        }
    }

    pub fn lib_fields_apply_and_stay(&mut self) {
        if self.lib_fields_apply() {
            self.lib_fields_load();
            table(self).say("The changes are in the library.");
        }
    }
}
