// Port of KiCad 10.0.8 eeschema/dialogs/dialog_symbol_fields_table.cpp: the Edit tab of the symbol fields table, with its view controls (Show, Group by), the filter, the scope, Group symbols, the column sort, and the edit of a cell.

use crate::shell::feedback::Kind;

mod export;
mod export_view;
mod fields;
mod panel;
mod presets;
pub mod scenes;
mod variants;
mod view;

pub use variants::Action as VariantAction;
#[cfg(test)]
pub use variants::DEFAULT as DEFAULT_VARIANT;

use kelvin_engine::core::Call;
use kelvin_engine::kiid::Kiid;
use rune::{TextEdit, Tx};
use rune_kit::Kit;
use serde_json::{Map, Value, json};

pub use export::Tab;
pub use view::view;

use crate::cells;
use crate::shell::State;
use crate::shell::palette::form;
use crate::theme::kit;

pub const TITLE: &str = "Symbol Fields Table";
const INDETERMINATE: &str = "-- mixed values --";
const ATTRIBUTE_NAMES: [(&str, &str); 5] = [
    ("${DNP}", "dnp"),
    ("${EXCLUDE_FROM_BOARD}", "exclude_from_board"),
    ("${EXCLUDE_FROM_BOM}", "exclude_from_bom"),
    ("${EXCLUDE_FROM_POS_FILES}", "exclude_from_pos_files"),
    ("${EXCLUDE_FROM_SIM}", "exclude_from_sim"),
];

fn attribute_name(column: &str) -> Option<&'static str> {
    ATTRIBUTE_NAMES.iter().find(|(name, _)| *name == column).map(|(_, attribute)| *attribute)
}

const MANDATORY: [&str; 5] = ["Reference", "Value", "Footprint", "Datasheet", "Description"];
const PAGE: isize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    All,
    Sheet,
    SheetDown,
}

impl Scope {
    pub const ALL: [Scope; 3] = [Scope::All, Scope::Sheet, Scope::SheetDown];

    pub fn label(self) -> &'static str {
        match self {
            Scope::All => "Entire Project",
            Scope::Sheet => "Current Sheet Only",
            Scope::SheetDown => "Current Sheet and Down",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Scope::All => "all",
            Scope::Sheet => "sheet",
            Scope::SheetDown => "sheet_down",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub name: String,
    pub label: String,
    pub show: bool,
    pub group_by: bool,
}

impl Column {
    pub fn derived(&self) -> bool {
        self.name == "Reference" || self.name == "${QUANTITY}" || self.name == "${ITEM_NUMBER}"
    }

    pub fn attribute(&self) -> bool {
        attribute_name(&self.name).is_some()
    }

    pub fn mandatory(&self) -> bool {
        MANDATORY.contains(&self.name.as_str())
    }

    pub fn generated(&self) -> bool {
        self.name.starts_with("${")
    }

    pub fn user_field(&self) -> bool {
        !self.mandatory() && !self.generated()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Member {
    pub id: String,
    pub reference: String,
    pub sheet: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub cells: Vec<String>,
    pub inherited: Vec<bool>,
    pub members: Vec<Member>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub text: String,
    pub error: bool,
    pub undo: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Down,
    Right,
    Left,
    Stay,
}

pub struct FieldsTable {
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
    grouped_rows: Vec<(usize, Option<String>)>,
    pub total: usize,
    pub settings: Map<String, Value>,
    pub scope: Scope,
    pub document: Option<String>,
    pub page: Option<String>,
    pub filter: TextEdit,
    pub active: (usize, usize),
    pub cell: Option<(usize, usize)>,
    pub invalid: Option<(usize, usize)>,
    pub edit: TextEdit,
    pub selected: Option<usize>,
    pub name_edit: TextEdit,
    pub label_edit: TextEdit,
    pub new_field: TextEdit,
    pub field_error: Option<String>,
    pub new_error: Option<String>,
    pub status: Option<Status>,
    pub menu: bool,
    pub presets: Vec<presets::Preset>,
    pub naming: Option<TextEdit>,
    pub preset_error: Option<String>,
    pub tab: export::Tab,
    pub probe: i32,
    pub variants: variants::Variants,
    pub export: export::Export,
    opened_with: Option<Value>,
    pub kit: Kit,
}

pub fn table(s: &mut State) -> &mut FieldsTable {
    s.fields_table.as_mut().expect("the fields table is open")
}

pub fn row_key(t: &FieldsTable, i: usize) -> String {
    match t.rows.get(i).and_then(|r| r.members.first()) {
        Some(first) => format!("row-{}-{i}", first.id),
        None => "missing".into(),
    }
}

pub fn cell_key(row: usize, column: usize) -> String {
    format!("fields-cell-{row}-{column}")
}

impl FieldsTable {
    fn sort_field(&self) -> &str {
        self.settings.get("sort_field").and_then(Value::as_str).filter(|name| !name.is_empty()).unwrap_or("Reference")
    }

    pub fn sorted_by(&self) -> Option<(usize, bool)> {
        let ascending = self.settings.get("sort_asc").and_then(Value::as_bool).unwrap_or(true);
        self.columns.iter().position(|c| c.name == self.sort_field()).map(|at| (at, ascending))
    }

    fn index_groups(&mut self) {
        self.grouped_rows.clear();
        if !self.grouping() {
            return;
        }
        let columns: Vec<_> = self.columns.iter().enumerate().filter_map(|(i, c)| c.group_by.then_some(i)).collect();
        if columns.is_empty() {
            return;
        }
        let mut previous: Option<&Row> = None;
        for (i, row) in self.rows.iter().enumerate() {
            let grouped = row.members.len() > 1;
            if grouped && previous.is_none_or(|prev| columns.iter().any(|&c| prev.cells.get(c) != row.cells.get(c))) {
                let value = columns.iter().filter_map(|&c| row.cells.get(c)).find(|cell| !cell.is_empty() && *cell != INDETERMINATE);
                let count = row.members.len();
                let label = match value {
                    Some(value) => format!("{value} \u{2014} {count} symbols"),
                    None => format!("{count} symbols"),
                };
                self.grouped_rows.push((i, Some(label)));
            }
            self.grouped_rows.push((i, None));
            previous = grouped.then_some(row);
        }
    }

    fn display_row(&self, i: usize) -> (usize, Option<&str>) {
        self.grouped_rows.get(i).map_or((i, None), |(row, header)| (*row, header.as_deref()))
    }

    pub fn grouping(&self) -> bool {
        self.settings.get("group_symbols").and_then(Value::as_bool).unwrap_or(false)
    }

    pub fn includes_dnp(&self) -> bool {
        !self.settings.get("exclude_dnp").and_then(Value::as_bool).unwrap_or(false)
    }

    pub fn includes_excluded_from_bom(&self) -> bool {
        self.settings.get("include_excluded_from_bom").and_then(Value::as_bool).unwrap_or(false)
    }

    fn query_args(&self) -> Value {
        let mut args = json!({ "scope": self.scope.name() });
        if self.scope != Scope::All
            && let Some(document) = &self.document
        {
            args["document"] = json!(document);
            if let Some(page) = &self.page {
                args["page"] = json!(page);
            }
        }
        args
    }

    fn preset(&self) -> Value {
        let mut preset = self.settings.clone();
        let fields: Vec<Value> = self.columns.iter().map(|c| json!({ "name": c.name, "label": c.label, "show": c.show, "group_by": c.group_by })).collect();
        preset.insert("fields_ordered".into(), Value::Array(fields));
        Value::Object(preset)
    }

    pub fn shown(&self) -> Vec<(usize, &Column)> {
        self.columns.iter().enumerate().filter(|(_, c)| c.show).collect()
    }

    pub fn row_of(&self, id: &str) -> Option<usize> {
        self.rows.iter().position(|r| r.members.iter().any(|m| m.id == id))
    }

    fn first_id(&self, row: usize) -> Option<String> {
        self.rows.get(row).and_then(|r| r.members.first()).map(|m| m.id.clone())
    }

    fn say(&mut self, text: impl Into<String>, undo: bool) {
        self.status = Some(Status { text: text.into(), error: false, undo });
    }

    fn refuse(&mut self, text: impl Into<String>) {
        self.status = Some(Status { text: text.into(), error: true, undo: false });
    }
}

impl State {
    pub fn open_fields_table(&mut self) {
        if self.engine.as_ref().is_none_or(|engine| engine.design().schematic.is_none()) {
            self.say(Kind::Refusal { near: None }, TITLE, "Open a project with a schematic first.");
            return;
        }
        let (document, page) = form::sheet_of(self);
        self.fields_table = Some(Box::new(FieldsTable {
            columns: Vec::new(),
            rows: Vec::new(),
            grouped_rows: Vec::new(),
            total: 0,
            settings: Map::new(),
            scope: Scope::All,
            document,
            page,
            filter: TextEdit::new(""),
            active: (0, 0),
            cell: None,
            invalid: None,
            edit: TextEdit::new(""),
            selected: None,
            name_edit: TextEdit::new(""),
            label_edit: TextEdit::new(""),
            new_field: TextEdit::new(""),
            field_error: None,
            new_error: None,
            status: None,
            menu: false,
            presets: Vec::new(),
            naming: None,
            preset_error: None,
            tab: export::Tab::Edit,
            probe: self.ui.eeschema.field_editor_selection_mode,
            variants: variants::Variants::default(),
            export: export::Export::blank(),
            opened_with: None,
            kit: kit(&self.theme.c),
        }));
        self.ui.palette_open = false;
        self.fields_table_load_presets();
        self.fields_table_load_formats();
        self.fields_table_load_variants();
        self.fields_table_load();
        let opened = table(self).view_json("");
        table(self).opened_with = Some(opened);
        let selected = self.selected.clone();
        let t = table(self);
        let row = t.rows.iter().position(|row| row.members.iter().any(|member| Kiid::parse(&member.id).is_some_and(|id| selected.contains(&id)))).unwrap_or(0);
        t.active = (row, t.shown().first().map_or(0, |(at, _)| *at));
    }

    pub fn fields_table_load(&mut self) {
        let Some(result) = self.fields_table_query(true, false) else { return };
        self.fields_table_fill(&result);
    }

    fn fields_table_query(&mut self, with_columns: bool, unfiltered: bool) -> Option<Value> {
        let t = self.fields_table.as_ref()?;
        let mut args = t.query_args();
        if unfiltered {
            let mut preset = t.preset();
            preset["filter_string"] = json!("");
            args["preset"] = preset;
        } else if with_columns && !t.columns.is_empty() {
            args["preset"] = t.preset();
        }
        match self.engine.as_ref().map(|engine| engine.query("symbol.fields_table", &args))? {
            Ok(result) => Some(result),
            Err(error) => {
                table(self).refuse(error.to_string());
                None
            }
        }
    }

    fn fields_table_fill(&mut self, result: &Value) {
        let Some(t) = self.fields_table.as_mut() else { return };
        let text = |v: &Value, key: &str| v[key].as_str().unwrap_or_default().to_owned();
        t.columns = result["columns"]
            .as_array()
            .map(|columns| {
                columns
                    .iter()
                    .map(|c| Column { name: text(c, "name"), label: text(c, "label"), show: c["show"].as_bool().unwrap_or(false), group_by: c["group_by"].as_bool().unwrap_or(false) })
                    .collect()
            })
            .unwrap_or_default();
        t.rows = result["rows"]
            .as_array()
            .map(|rows| {
                rows.iter()
                    .map(|row| Row {
                        cells: row["cells"].as_array().map(|cells| cells.iter().map(|c| c.as_str().unwrap_or_default().to_owned()).collect()).unwrap_or_default(),
                        inherited: row["inherited"].as_array().map(|flags| flags.iter().map(|flag| flag.as_bool().unwrap_or(false)).collect()).unwrap_or_default(),
                        members: row["symbols"]
                            .as_array()
                            .map(|symbols| symbols.iter().map(|m| Member { id: text(m, "id"), reference: text(m, "reference"), sheet: text(m, "sheet") }).collect())
                            .unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        if t.settings.is_empty() {
            let mut settings = result["preset"].as_object().cloned().unwrap_or_default();
            settings.remove("fields_ordered");
            t.filter = TextEdit::new(settings.get("filter_string").and_then(Value::as_str).unwrap_or_default());
            t.settings = settings;
        }
        t.index_groups();
        t.cell = None;
        t.selected = t.selected.filter(|at| *at < t.columns.len());
        let last_row = t.rows.len().saturating_sub(1);
        let last_column = t.columns.len().saturating_sub(1);
        t.active = (t.active.0.min(last_row), t.active.1.min(last_column));
        if t.filter.text.trim().is_empty() {
            t.total = t.rows.len();
        } else if let Some(result) = self.fields_table_query(false, true) {
            table(self).total = result["rows"].as_array().map_or(0, Vec::len);
        }
    }

    pub fn close_fields_table(&mut self) {
        self.fields_table_persist_view();
        self.fields_table_persist_export();
        self.fields_table = None;
    }

    pub fn fields_table_sort(&mut self, column: usize) {
        let t = table(self);
        let Some(name) = t.columns.get(column).map(|c| c.name.clone()).filter(|name| name != "${ITEM_NUMBER}") else { return };
        let ascending = match t.sorted_by() {
            Some((current, ascending)) if current == column => !ascending,
            _ => true,
        };
        t.settings.insert("sort_field".into(), json!(name));
        t.settings.insert("sort_asc".into(), json!(ascending));
        self.fields_table_load();
    }

    pub fn fields_table_toggle(&mut self, column: usize, group: bool) {
        let t = table(self);
        let Some(c) = t.columns.get_mut(column) else { return };
        if group {
            if c.group_by {
                c.group_by = false;
            } else if c.name == "${QUANTITY}" {
                t.refuse("The Quantity column cannot be grouped by.");
                return;
            } else if c.name == "${ITEM_NUMBER}" {
                t.refuse("The Item Number column cannot be grouped by.");
                return;
            } else {
                c.group_by = true;
            }
        } else {
            c.show = !c.show;
        }
        t.status = None;
        self.fields_table_load();
    }

    pub fn fields_table_group_symbols(&mut self) {
        let t = table(self);
        let on = !t.grouping();
        t.settings.insert("group_symbols".into(), json!(on));
        self.fields_table_load();
    }

    pub fn fields_table_include(&mut self, dnp: bool) {
        let t = table(self);
        if dnp {
            let exclude = t.includes_dnp();
            t.settings.insert("exclude_dnp".into(), json!(exclude));
        } else {
            let include = !t.includes_excluded_from_bom();
            t.settings.insert("include_excluded_from_bom".into(), json!(include));
        }
        self.fields_table_load();
    }

    pub fn fields_table_scope(&mut self, scope: Scope) {
        let t = table(self);
        t.scope = scope;
        t.menu = false;
        self.fields_table_load();
    }

    pub fn fields_table_filter(&mut self) {
        let t = table(self);
        let text = t.filter.text.clone();
        t.settings.insert("filter_string".into(), json!(text));
        self.fields_table_load();
    }

    pub fn fields_table_activate(&mut self, row: usize, column: usize, tx: &mut Tx) {
        let t = table(self);
        let moved = t.active.0 != row;
        t.active = (row, column);
        tx.focus_when_shown(cell_key(row, column), false);
        if moved {
            self.fields_table_probe();
        }
    }

    pub fn fields_table_probe(&mut self) {
        let t = table(self);
        let mode = t.probe;
        if t.tab != export::Tab::Edit || !(0..=1).contains(&mode) {
            return;
        }
        let Some(row) = t.rows.get(t.active.0) else { return };
        let Some(first) = row.members.first() else { return };
        let sheet = first.sheet.clone();
        let ids: Vec<Kiid> = row.members.iter().take(if mode == 0 { 1 } else { usize::MAX }).filter_map(|member| Kiid::parse(&member.id)).collect();
        let index = self.sheets.as_ref().and_then(|sheets| sheets.entries.iter().position(|entry| entry.path == sheet));
        if let Some(index) = index.filter(|&index| self.sheets.as_ref().is_some_and(|sheets| sheets.current != index)) {
            self.go_to_sheet(index);
        }
        self.set_selection(ids.into_iter().collect());
        self.focus_on_selection();
    }

    pub fn fields_table_cross_probe(&mut self, mode: i32) {
        let current = &mut self.ui.eeschema.field_editor_selection_mode;
        *current = if *current == mode { 2 } else { mode };
        let now = *current;
        table(self).probe = now;
        crate::dialogs::save_app_settings(kelvin_engine::settings::eeschema_settings::new_eeschema_settings, &self.ui.eeschema);
    }

    pub fn fields_table_step(&mut self, rows: isize, columns: isize, tx: &mut Tx) {
        let t = table(self);
        let shown: Vec<usize> = t.shown().into_iter().map(|(at, _)| at).collect();
        if shown.is_empty() || t.rows.is_empty() {
            return;
        }
        let at = shown.iter().position(|&c| c == t.active.1).unwrap_or(0) as isize;
        let column = shown[(at + columns).clamp(0, shown.len() as isize - 1) as usize];
        let row = (t.active.0 as isize + rows).clamp(0, t.rows.len() as isize - 1) as usize;
        let moved = t.active.0 != row;
        t.active = (row, column);
        tx.scroll_into_view(row_key(t, row));
        tx.scroll_into_view(cell_key(row, column));
        tx.focus_when_shown(cell_key(row, column), true);
        if moved {
            self.fields_table_probe();
        }
    }

    pub fn fields_table_jump(&mut self, to_end: bool, row_edge: bool, tx: &mut Tx) {
        let t = table(self);
        let (rows, columns) = (t.rows.len() as isize, t.shown().len() as isize);
        let (dr, dc) = match (to_end, row_edge) {
            (false, true) => (0, -columns),
            (true, true) => (0, columns),
            (false, false) => (-rows, 0),
            (true, false) => (rows, 0),
        };
        self.fields_table_step(dr, dc, tx);
    }

    pub fn fields_table_page(&mut self, forward: bool, tx: &mut Tx) {
        self.fields_table_step(if forward { PAGE } else { -PAGE }, 0, tx);
    }

    pub fn fields_table_enter(&mut self, tx: &mut Tx) {
        let (row, column) = table(self).active;
        self.fields_table_begin(row, column, None, tx);
    }

    pub fn fields_table_begin(&mut self, row: usize, column: usize, typed: Option<&str>, tx: &mut Tx) {
        let t = table(self);
        let (Some(c), Some(r)) = (t.columns.get(column).cloned(), t.rows.get(row)) else { return };
        let shown = r.cells.get(column).cloned().unwrap_or_default();
        t.active = (row, column);
        if c.derived() {
            let reason = match c.name.as_str() {
                "Reference" => "The reference comes from the symbols. Change it in the inspector or with Annotate.",
                "${QUANTITY}" => "The quantity counts the symbols of the row.",
                _ => "The item number follows the order of the rows.",
            };
            t.status = Some(Status { text: reason.into(), error: false, undo: false });
            return;
        }
        if c.attribute() {
            if r.inherited.get(column) == Some(&true) {
                t.status = Some(Status { text: "A sheet of the hierarchy sets this attribute for every symbol of the row. Change it on the sheet.".into(), error: false, undo: false });
                return;
            }
            let value = if shown == "1" { "0" } else { "1" };
            self.fields_table_set(row, column, value);
            return;
        }
        t.edit = cells::typed_edit(typed, if shown == INDETERMINATE { "" } else { &shown });
        t.cell = Some((row, column));
        t.invalid = None;
        t.status = None;
        tx.focus_when_shown("fields-cell-edit", true);
    }

    pub fn fields_table_clear(&mut self) {
        let t = table(self);
        let (row, column) = t.active;
        let Some(c) = t.columns.get(column) else { return };
        if c.derived() || c.attribute() {
            return;
        }
        self.fields_table_set(row, column, "");
    }

    pub fn fields_table_commit(&mut self, step: Step, tx: &mut Tx) {
        let t = table(self);
        let Some((row, column)) = t.cell.take() else { return };
        let value = t.edit.text.clone();
        let edited = t.first_id(row);
        let after = t.first_id(row + 1);
        let unchanged = t.rows.get(row).and_then(|r| r.cells.get(column)).is_some_and(|shown| *shown == value);
        t.invalid = None;
        let refused = !unchanged && value != INDETERMINATE && !self.fields_table_set(row, column, &value);
        let t = table(self);
        if refused {
            t.edit = cells::selected_edit(value);
            t.cell = Some((row, column));
            t.active = (row, column);
            t.invalid = Some((row, column));
            tx.scroll_into_view(row_key(t, row));
            tx.focus_when_shown("fields-cell-edit", true);
            return;
        }
        let follow = |id: Option<String>, t: &FieldsTable| id.and_then(|id| t.row_of(&id));
        let shown: Vec<usize> = t.shown().into_iter().map(|(at, _)| at).collect();
        if shown.is_empty() {
            return;
        }
        let place = shown.iter().position(|&c| c == column).unwrap_or(0);
        let (row, column) = match step {
            Step::Down => (follow(after, t).or_else(|| follow(edited.clone(), t)).unwrap_or(row), column),
            Step::Right => (follow(edited, t).unwrap_or(row), shown[(place + 1).min(shown.len() - 1)]),
            Step::Left => (follow(edited, t).unwrap_or(row), shown[place.saturating_sub(1)]),
            Step::Stay => (follow(edited, t).unwrap_or(row), column),
        };
        let row = row.min(t.rows.len().saturating_sub(1));
        t.active = (row, column);
        tx.scroll_into_view(row_key(t, row));
        tx.focus_when_shown(cell_key(row, column), true);
    }

    pub fn fields_table_cancel(&mut self, tx: &mut Tx) {
        let t = table(self);
        t.invalid = None;
        if let Some((row, column)) = t.cell.take() {
            tx.focus_when_shown(cell_key(row, column), true);
        }
    }

    fn fields_table_set(&mut self, row: usize, column: usize, value: &str) -> bool {
        let t = table(self);
        let (Some(c), Some(r)) = (t.columns.get(column), t.rows.get(row)) else { return true };
        let mut references: Vec<&str> = r.members.iter().map(|m| m.reference.as_str()).collect();
        references.dedup();
        let label = c.label.clone();
        let target = match references.as_slice() {
            [one] => (*one).to_owned(),
            many => format!("{} symbols", many.len()),
        };
        let calls = if t.variants.is_default() {
            let edits: Vec<Value> = references.iter().map(|reference| json!({ "reference": reference, "field": c.name, "value": value })).collect();
            vec![Call { command: "symbol.set_fields".into(), args: json!({ "edits": edits }) }]
        } else {
            let variant = &t.variants.current;
            r.members
                .iter()
                .map(|m| match attribute_name(&c.name) {
                    Some(attribute) => Call {
                        command: "variant.set_attribute".into(),
                        args: json!({ "id": m.id, "variant": variant, "sheet_path": m.sheet, "attribute": attribute, "value": value == "1" }),
                    },
                    None => Call { command: "variant.set_field".into(), args: json!({ "id": m.id, "variant": variant, "sheet_path": m.sheet, "field": c.name, "text": value }) },
                })
                .collect()
        };
        let result = self.engine_apply_all(&calls);
        let t = table(self);
        let accepted = result.is_ok();
        match result {
            Ok(Some(_)) => t.say(format!("{label} of {target} changed."), true),
            Ok(None) => t.status = None,
            Err(error) => t.refuse(format!("{label} of {target} not changed. {error}")),
        }
        self.fields_table_load();
        accepted
    }

    pub fn fields_table_history(&mut self, redo: bool) {
        let result = self.history_apply(redo);
        let t = table(self);
        match result {
            Ok(description) => {
                t.say(format!("{} {description}.", if redo { "Redone:" } else { "Undone:" }), false);
                let natural = self.fields_table_query(false, false);
                let t = table(self);
                if let Some(natural) = natural {
                    let names: Vec<&str> = natural["columns"].as_array().into_iter().flatten().filter_map(|c| c["name"].as_str()).collect();
                    t.columns.retain(|c| !c.user_field() || names.contains(&c.name.as_str()));
                }
                self.fields_table_load_presets();
                self.fields_table_load_format_presets();
                self.fields_table_load();
            }
            Err(reason) => t.refuse(format!("{} {reason}", if redo { "Nothing to redo." } else { "Nothing to undo." })),
        }
    }
}
