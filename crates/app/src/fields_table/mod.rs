// Port of KiCad 10.0.8 eeschema/dialogs/dialog_symbol_fields_table.cpp: the Edit tab of the symbol fields table, with its view controls (Show, Group by), the filter, the scope, Group symbols, the column sort, and the edit of a cell.

use crate::shell::feedback::Kind;

pub mod cell_menu;
mod columns;
mod export;
mod export_view;
mod fields;
mod groups;
pub mod keys;
pub mod panel;
mod presets;
mod range;
pub mod scenes;
pub mod supply;
mod variants;
mod view;

pub use variants::Action as VariantAction;
#[cfg(test)]
pub use variants::DEFAULT as DEFAULT_VARIANT;

use std::collections::HashSet;

pub use groups::{Member, Place, Row};
use kelvin_engine::core::Call;
use kelvin_engine::kiid::Kiid;
use rune::{TextEdit, Tx};
use rune_kit::Kit;
use serde_json::{Map, Value, json};

pub use export::Tab;
pub use view::page;

use crate::cells;
use crate::shell::State;
use crate::shell::palette::form;
use crate::theme::kit;

pub const TITLE: &str = "Bill of materials";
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
pub struct Status {
    pub text: String,
    pub error: bool,
    pub undo: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellTool {
    Footprint,
    Document,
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
    groups: Vec<groups::Group>,
    grouped: bool,
    pub loose: bool,
    pub parts: Vec<kelvin_engine::parts::jlc::Wanted>,
    pub open: HashSet<Member>,
    pub anchor: Option<(usize, usize)>,
    pub widths: columns::Widths,
    pub head_dragged: bool,
    pub lifted: Option<columns::Lifted>,
    pub cell_dragged: bool,
    pub settings: Map<String, Value>,
    pub scope: Scope,
    pub document: Option<String>,
    pub page: Option<String>,
    pub filter: TextEdit,
    pub find: TextEdit,
    focus_find: bool,
    pub reference_w: f32,
    contents: Vec<f32>,
    marked: bool,
    pub more: bool,
    pub active: (usize, usize),
    pub cell: Option<(usize, usize)>,
    pub invalid: Option<(usize, usize)>,
    pub edit: TextEdit,
    pub selected: Option<usize>,
    pub name_edit: TextEdit,
    pub label_edit: TextEdit,
    pub new_field: Option<TextEdit>,
    pub field_error: Option<String>,
    pub new_error: Option<String>,
    pub status: Option<Status>,
    pub presets: Vec<presets::Preset>,
    pub naming: Option<TextEdit>,
    pub preset_error: Option<String>,
    pub tab: export::Tab,
    pub probe: i32,
    pub variants: variants::Variants,
    pub export: export::Export,
    opened_with: Option<Value>,
    revision: u64,
    reveal: bool,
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
        let mut args = json!({ "scope": self.scope.name(), "detail": self.tab == export::Tab::Edit });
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

    fn member_at(&self, row: usize) -> Option<(Member, bool)> {
        let row = self.rows.get(row)?;
        Some((row.members.first()?.clone(), row.place == Place::Child))
    }

    pub fn tool_at(&self, row: usize, column: usize) -> Option<CellTool> {
        let (c, r) = (self.columns.get(column)?, self.rows.get(row)?);
        let shown = r.resolved.get(column)?;
        let address = c.name == "Datasheet" && !matches!(shown.as_str(), "" | "~" | INDETERMINATE);
        if c.name == "Footprint" {
            Some(CellTool::Footprint)
        } else if address || shown.starts_with("https://") || shown.starts_with("http://") {
            Some(CellTool::Document)
        } else {
            None
        }
    }

    fn say(&mut self, text: impl Into<String>, undo: bool) {
        self.status = Some(Status { text: text.into(), error: false, undo });
    }

    fn refuse(&mut self, text: impl Into<String>) {
        self.status = Some(Status { text: text.into(), error: true, undo: false });
    }
}

impl State {
    fn fields_table_say(&mut self, template: &str, words: &[&str], undo: bool) {
        let text = self.tr_with(template, words);
        table(self).say(text, undo);
    }

    fn fields_table_refuse(&mut self, template: &str, words: &[&str]) {
        let text = self.tr_with(template, words);
        table(self).refuse(text);
    }

    fn cell_name(&self, row: usize, column: usize) -> String {
        let t = self.fields_table.as_ref().expect("the fields table is open");
        let mut references: Vec<&str> = t.rows[row].members.iter().map(|m| m.reference.as_str()).collect();
        references.dedup();
        let heading = |template: &str| self.heading_in(template, &t.columns[column]);
        match references.as_slice() {
            [one] => self.tr_with("%s of %s", &[heading("%s of %s"), one]),
            many => self.tr_with("%s of %s symbols", &[heading("%s of %s symbols"), &many.len().to_string()]),
        }
    }

    pub fn open_fields_table(&mut self) {
        if self.engine.as_ref().is_none_or(|engine| engine.design().schematic.is_none()) {
            self.say(Kind::Refusal { near: None }, self.tr_as(TITLE, "Bill of Materials").to_owned(), self.tr("Open a project with a schematic first.").to_owned());
            return;
        }
        let (document, page) = form::sheet_of(self);
        self.fields_table = Some(Box::new(FieldsTable {
            columns: Vec::new(),
            rows: Vec::new(),
            groups: Vec::new(),
            grouped: false,
            loose: false,
            parts: Vec::new(),
            open: HashSet::new(),
            anchor: None,
            widths: self.ui.eeschema.field_editor_field_widths.clone(),
            head_dragged: false,
            lifted: None,
            cell_dragged: false,
            settings: Map::new(),
            scope: Scope::All,
            document,
            page,
            filter: TextEdit::new(""),
            find: TextEdit::new(""),
            focus_find: false,
            reference_w: 0.0,
            contents: Vec::new(),
            marked: false,
            more: false,
            active: (0, 0),
            cell: None,
            invalid: None,
            edit: TextEdit::new(""),
            selected: None,
            name_edit: TextEdit::new(""),
            label_edit: TextEdit::new(""),
            new_field: None,
            field_error: None,
            new_error: None,
            status: None,
            presets: Vec::new(),
            naming: None,
            preset_error: None,
            tab: export::Tab::Edit,
            probe: self.ui.eeschema.field_editor_selection_mode,
            variants: variants::Variants::default(),
            export: export::Export::blank(),
            opened_with: None,
            revision: 0,
            reveal: true,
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
        let last = self.workspace.supplies.last.clone();
        let t = table(self);
        let row = t.rows.iter().position(|row| row.members.iter().any(|member| Kiid::parse(&member.id).is_some_and(|id| selected.contains(&id))));
        let row = row.or_else(|| last.and_then(|member| t.row_of(&member, false))).unwrap_or(0);
        t.active = (row, t.shown().first().map_or(0, |(at, _)| *at));
        self.supplies_read();
    }

    pub fn bom_shown(&self) -> bool {
        self.fields_table.is_some() && !self.manager.shown && matches!(self.opening, crate::shell::open::Opening::Ready)
    }

    pub fn toggle_bom(&mut self) {
        if self.fields_table.is_some() {
            self.leave_fields_table();
        } else {
            self.open_fields_table();
        }
    }

    pub(super) fn fields_table_settle(&mut self) -> bool {
        self.fields_table_commit(Step::Stay, &mut Tx::default());
        table(self).cell.is_none()
    }

    pub fn leave_fields_table(&mut self) -> bool {
        if self.fields_table.is_none() {
            return true;
        }
        if !self.fields_table_settle() {
            return false;
        }
        self.close_fields_table();
        true
    }

    pub fn fields_table_view_changed(&self) -> bool {
        let of_project = self.engine.as_ref().is_some_and(|engine| engine.project.is_some());
        of_project && self.fields_table.as_ref().is_some_and(|t| t.cell.is_some() || t.opened_with.as_ref().is_some_and(|opened| *opened != t.view_json("")) || t.export.opened_with.as_ref().is_some_and(|opened| *opened != t.export_view()))
    }

    pub fn fields_table_follow(&mut self) -> bool {
        let Some(revision) = self.engine.as_ref().map(|engine| engine.revision()) else { return false };
        if self.fields_table.as_ref().is_none_or(|t| t.revision == revision || t.cell.is_some()) {
            return false;
        }
        self.fields_table_load_variants();
        self.fields_table_load();
        self.fields_table_preview();
        true
    }

    pub fn fields_table_reveal(&mut self, tx: &mut Tx) {
        if let Some(t) = self.fields_table.as_mut().filter(|t| t.focus_find) {
            t.focus_find = false;
            tx.focus_when_shown(view::FIND, true);
        }
        let Some(t) = self.fields_table.as_mut().filter(|t| t.reveal && !t.rows.is_empty()) else { return };
        t.reveal = false;
        if t.active.0 > 0 {
            tx.scroll_into_view(row_key(t, t.active.0));
        }
    }

    pub fn fields_table_locate(&mut self) {
        let members: Vec<Member> = {
            let t = table(self);
            t.range().0.filter_map(|row| t.rows.get(row)).flat_map(|row| row.members.iter().cloned()).collect()
        };
        if self.leave_fields_table() {
            self.point_at(&members);
        }
    }

    fn point_at(&mut self, members: &[Member]) {
        let Some(first) = members.first() else { return };
        let ids = members.iter().filter_map(|member| Kiid::parse(&member.id)).collect();
        if self.ui.view == crate::shell::View::Board {
            self.set_selection(ids);
            self.probe_other = true;
            self.cross_probe(true);
            return;
        }
        self.set_view(crate::shell::View::Schematic);
        let index = self.sheets.as_ref().and_then(|sheets| sheets.entries.iter().position(|entry| entry.path == first.sheet));
        if let Some(index) = index.filter(|&index| self.sheets.as_ref().is_some_and(|sheets| sheets.current != index)) {
            self.go_to_sheet(index);
        }
        self.set_selection(ids);
        self.probe_other = true;
        self.focus_on_selection();
    }

    pub fn fields_table_load(&mut self) {
        let Some(result) = self.fields_table_query(true) else { return };
        self.fields_table_fill(&result);
    }

    fn fields_table_query(&mut self, with_columns: bool) -> Option<Value> {
        let t = self.fields_table.as_ref()?;
        let mut args = t.query_args();
        if with_columns && !t.columns.is_empty() {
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
        let revision = self.engine.as_ref().map_or(0, |engine| engine.revision());
        let Some(t) = self.fields_table.as_mut() else { return };
        t.revision = revision;
        t.loose = false;
        let text = |v: &Value, key: &str| v[key].as_str().unwrap_or_default().to_owned();
        let place = |t: &FieldsTable, (row, column): (usize, usize)| Some((t.member_at(row)?, t.columns.get(column)?.name.clone()));
        let (active, anchor) = (place(t, t.active), t.anchor.and_then(|at| place(t, at)));
        t.columns = result["columns"]
            .as_array()
            .map(|columns| {
                columns
                    .iter()
                    .map(|c| Column { name: text(c, "name"), label: text(c, "label"), show: c["show"].as_bool().unwrap_or(false), group_by: c["group_by"].as_bool().unwrap_or(false) })
                    .collect()
            })
            .unwrap_or_default();
        t.groups = groups::read(result, &t.columns);
        t.parts = t.wanted();
        t.find_rows();
        t.measure_columns();
        if t.settings.is_empty() {
            let mut settings = result["preset"].as_object().cloned().unwrap_or_default();
            settings.remove("fields_ordered");
            t.filter = TextEdit::new(settings.get("filter_string").and_then(Value::as_str).unwrap_or_default());
            t.settings = settings;
        }
        t.cell = None;
        let found = |((member, child), name): ((Member, bool), String)| Some((t.row_of(&member, child)?, t.columns.iter().position(|column| column.name == name)?));
        let (active, anchor) = (active.and_then(found), anchor.and_then(found));
        t.anchor = anchor.filter(|_| active.is_some());
        t.active = active.unwrap_or(t.active);
        let gone = active.is_none();
        t.selected = t.selected.filter(|at| *at < t.columns.len());
        let last_row = t.rows.len().saturating_sub(1);
        let last_column = t.columns.len().saturating_sub(1);
        t.active = (t.active.0.min(last_row), t.active.1.min(last_column));
        if gone {
            self.chooser = None;
        }
    }

    pub fn close_fields_table(&mut self) {
        self.chooser = None;
        self.fields_table_persist_view();
        self.fields_table_persist_export();
        self.fields_table = None;
        self.refresh_waiting_sheet();
    }

    pub fn fields_table_sort(&mut self, column: usize) {
        if !self.fields_table_settle() {
            return;
        }
        let t = table(self);
        let Some(name) = t.columns.get(column).map(|c| c.name.clone()).filter(|name| name != "${ITEM_NUMBER}") else { return };
        let ascending = match t.sorted_by() {
            Some((current, ascending)) if current == column => !ascending,
            _ => true,
        };
        t.settings.insert("sort_field".into(), json!(name));
        t.settings.insert("sort_asc".into(), json!(ascending));
        t.reveal = true;
        self.fields_table_load();
    }

    pub fn fields_table_toggle(&mut self, column: usize, group: bool) {
        if !self.fields_table_settle() {
            return;
        }
        let t = table(self);
        let Some(c) = t.columns.get_mut(column) else { return };
        if group {
            if c.group_by {
                c.group_by = false;
            } else if c.name == "${QUANTITY}" {
                self.fields_table_refuse("The Quantity column cannot be grouped by.", &[]);
                return;
            } else if c.name == "${ITEM_NUMBER}" {
                self.fields_table_refuse("The Item Number column cannot be grouped by.", &[]);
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
        if !self.fields_table_settle() {
            return;
        }
        let t = table(self);
        let on = !t.grouping();
        t.settings.insert("group_symbols".into(), json!(on));
        self.fields_table_load();
    }

    pub fn fields_table_include(&mut self, dnp: bool) {
        if !self.fields_table_settle() {
            return;
        }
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
        if !self.fields_table_settle() {
            return;
        }
        let t = table(self);
        t.scope = scope;
        self.fields_table_load();
    }

    pub fn fields_table_find(&mut self) {
        if !self.fields_table_settle() {
            return;
        }
        let t = table(self);
        let member = t.member_at(t.active.0);
        t.find_rows();
        t.anchor = None;
        t.active.0 = member.and_then(|(member, child)| t.row_of(&member, child)).unwrap_or(0);
    }

    pub fn fields_table_stop_finding(&mut self) {
        table(self).find = TextEdit::new("");
        self.fields_table_find();
        table(self).reveal = true;
    }

    pub fn fields_table_focus_find(&mut self) {
        let t = table(self);
        if t.tab == export::Tab::Edit {
            t.focus_find = true;
        }
    }

    pub fn fields_table_filter(&mut self) {
        if !self.fields_table_settle() {
            return;
        }
        let t = table(self);
        let text = &t.filter.text;
        t.settings.insert("filter_string".into(), json!(text));
        self.fields_table_load();
    }

    pub fn fields_table_activate(&mut self, row: usize, column: usize, tx: &mut Tx) {
        let t = table(self);
        let moved = t.active.0 != row;
        t.active = (row, column);
        t.anchor = None;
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
        let members: Vec<Member> = t.range().0.filter_map(|row| t.rows.get(row)).flat_map(|row| row.members.iter().cloned()).collect();
        let chosen = if mode == 0 { &members[..members.len().min(1)] } else { &members[..] };
        self.workspace.supplies.last = chosen.first().cloned();
        let sheet = self.sheets.as_ref().map(|sheets| sheets.entries[sheets.current].path.clone());
        let board = self.ui.view == crate::shell::View::Board;
        let ids: std::collections::HashSet<Kiid> = chosen.iter().filter(|member| board || Some(&member.sheet) == sheet.as_ref()).filter_map(|member| Kiid::parse(&member.id)).collect();
        if !ids.is_empty() && (board || self.ui.view == crate::shell::View::Schematic) {
            self.set_selection(ids);
            self.probe_other = true;
        }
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
        t.anchor = None;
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
        t.anchor = None;
        if c.name == "Reference" && r.group() {
            let open = r.place == Place::Collapsed;
            self.fields_table_expand(row, open);
            return;
        }
        if c.derived() || c.generated() && !c.attribute() {
            let reason = match c.name.as_str() {
                "Reference" => "The reference comes from the symbols. Change it in the inspector or with Annotate.",
                "${QUANTITY}" => "The quantity counts the symbols of the row.",
                name if name != "${ITEM_NUMBER}" => "This column shows a value that the symbols give.",
                _ => "The item number follows the order of the rows.",
            };
            self.fields_table_say(reason, &[], false);
            return;
        }
        if c.attribute() {
            if r.inherited.get(column) == Some(&true) {
                self.fields_table_say("A sheet of the hierarchy sets this attribute for every symbol of the row. Change it on the sheet.", &[], false);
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

    pub fn fields_table_commit(&mut self, step: Step, tx: &mut Tx) {
        let t = table(self);
        let Some((row, column)) = t.cell.take() else { return };
        let value = t.edit.text.clone();
        let edited = t.member_at(row);
        let after = t.member_at(row + 1);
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
        let follow = |member: Option<(Member, bool)>, t: &FieldsTable| member.and_then(|(member, child)| t.row_of(&member, child));
        let shown: Vec<usize> = t.shown().into_iter().map(|(at, _)| at).collect();
        if shown.is_empty() {
            return;
        }
        let place = shown.iter().position(|&c| c == column).unwrap_or(0);
        let (row, column) = match step {
            Step::Down => (follow(after, t).or_else(|| follow(edited, t)).unwrap_or(row), column),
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
        let what = self.cell_name(row, column);
        self.fields_table_apply(&[(row, column, value.to_owned())], &what)
    }

    fn fields_table_apply(&mut self, edits: &[(usize, usize, String)], what: &str) -> bool {
        if let Some(reference) = self.fields_table_unnumbered(edits) {
            self.fields_table_refuse("%s not changed. More symbols are named %s: annotate the schematic first.", &[what, &reference]);
            return false;
        }
        let t = table(self);
        let calls: Vec<Call> = if t.variants.is_default() {
            let mut list = Vec::new();
            for (row, column, value) in edits {
                let mut references: Vec<&str> = t.rows[*row].members.iter().map(|m| m.reference.as_str()).collect();
                references.dedup();
                list.extend(references.iter().map(|reference| json!({ "reference": reference, "field": t.columns[*column].name, "value": value })));
            }
            vec![Call { command: "symbol.set_fields".into(), args: json!({ "edits": list }) }]
        } else {
            let variant = &t.variants.current;
            let one = |m: &Member, field: &str, value: &str| match attribute_name(field) {
                Some(attribute) => Call {
                    command: "variant.set_attribute".into(),
                    args: json!({ "id": m.id, "variant": variant, "sheet_path": m.sheet, "attribute": attribute, "value": value == "1" }),
                },
                None => Call { command: "variant.set_field".into(), args: json!({ "id": m.id, "variant": variant, "sheet_path": m.sheet, "field": field, "text": value }) },
            };
            edits.iter().flat_map(|(row, column, value)| t.rows[*row].members.iter().map(|m| one(m, &t.columns[*column].name, value))).collect()
        };
        self.defer_refresh = true;
        let result = self.engine_apply_all(&calls);
        self.defer_refresh = false;
        let t = table(self);
        let accepted = result.is_ok();
        let variant = t.variants.current.clone();
        match result {
            Ok(Some(_)) if variant.is_empty() => self.fields_table_say("%s changed.", &[what], true),
            Ok(Some(_)) => self.fields_table_say("%s changed in the variant %s.", &[what, &variant], true),
            Ok(None) => t.status = None,
            Err(error) => self.fields_table_refuse("%s not changed. %s", &[what, &error]),
        }
        if accepted {
            self.fields_table_put(edits);
        }
        accepted
    }

    fn fields_table_put(&mut self, edits: &[(usize, usize, String)]) {
        let revision = self.engine.as_ref().map_or(0, |engine| engine.revision());
        let t = table(self);
        let variables = edits.iter().any(|(row, _, value)| value.contains("${") || t.rows[*row].has_variables());
        if variables {
            self.fields_table_load();
            return;
        }
        let edited: Vec<(Vec<Member>, usize, &String)> = edits.iter().map(|(row, column, value)| (t.rows[*row].members.clone(), *column, value)).collect();
        let counts = edited.iter().any(|(_, column, _)| t.columns[*column].attribute());
        for (members, column, value) in edited {
            t.put(&members, column, value);
        }
        if counts && let Some(result) = self.fields_table_query(true) {
            let t = table(self);
            t.recount(&groups::read(&result, &t.columns));
        }
        let t = table(self);
        t.cell = None;
        t.revision = revision;
        t.loose = true;
    }

    pub fn fields_table_regroup(&mut self) {
        if !self.fields_table_settle() {
            return;
        }
        table(self).reveal = true;
        self.fields_table_load();
    }

    pub fn fields_table_footprint(&mut self, lib_id: &str) {
        let (row, _) = table(self).active;
        let Some(column) = table(self).columns.iter().position(|c| c.name == "Footprint") else { return };
        if row < table(self).rows.len() {
            self.fields_table_set(row, column, lib_id);
        }
    }

    pub fn fields_table_cell_tool(&mut self) {
        let t = table(self);
        let (row, column) = t.active;
        match t.tool_at(row, column) {
            Some(CellTool::Footprint) => crate::shell::chooser::open_for_field(self, "Footprint"),
            Some(CellTool::Document) => {
                let address = t.rows[row].resolved[column].clone();
                self.show_document(&address);
            }
            None => {}
        }
    }

    pub fn fields_table_ready_to_save(&mut self) -> bool {
        if !self.fields_table_settle() {
            return false;
        }
        self.fields_table_persist_view();
        self.fields_table_persist_export();
        true
    }

    pub fn fields_table_save(&mut self) {
        self.run(crate::shell::keymap::Action::Save);
    }

    pub fn generate_bom(&mut self) {
        if self.fields_table.is_none() {
            self.open_fields_table();
        }
        if self.fields_table.is_some() {
            self.fields_table_tab(export::Tab::Export);
        }
    }

    pub fn fields_table_history(&mut self, redo: bool) {
        self.defer_refresh = true;
        let result = self.history_apply(redo);
        self.defer_refresh = false;
        match result {
            Ok(description) => {
                self.fields_table_say(if redo { "Redone: %s." } else { "Undone: %s." }, &[&description], false);
                let natural = self.fields_table_query(false);
                let t = table(self);
                if let Some(natural) = natural {
                    let names: Vec<&str> = natural["columns"].as_array().into_iter().flatten().filter_map(|c| c["name"].as_str()).collect();
                    t.columns.retain(|c| !c.user_field() || names.contains(&c.name.as_str()));
                }
                self.fields_table_load_presets();
                self.fields_table_load_format_presets();
                self.fields_table_load();
            }
            Err(reason) => self.fields_table_refuse(if redo { "Nothing to redo. %s" } else { "Nothing to undo. %s" }, &[reason]),
        }
    }
}
