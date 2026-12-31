// Port of KiCad 10.0.8 eeschema/fields_data_model.cpp (ExpandRow, CollapseRow, ExpandCollapseRow, IsExpanderColumn, CollapseForSort, ExpandAfterSort): the rows of the table with the symbols of each open group below it.

use std::collections::{HashMap, HashSet};

use serde_json::Value;
use kelvin_engine::libeval::units::wild_compare_string;
use kelvin_engine::parts::jlc::Wanted;
use kelvin_engine::sch::annotate::symbol_ref;
use kelvin_engine::sch::screen::SchItem;

use super::supply::Maker;
use super::{Column, FieldsTable, INDETERMINATE, table};
use crate::shell::State;

const CHAR_W: f32 = 7.0;
const MARK_CHARS: usize = 12;
const REFERENCE_PAD: f32 = 44.0;
const REFERENCE_MIN: f32 = 150.0;
const REFERENCE_MAX: f32 = 280.0;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Member {
    pub id: String,
    pub reference: String,
    pub sheet: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Single,
    Collapsed,
    Expanded,
    Child,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub cells: Vec<String>,
    pub resolved: Vec<String>,
    pub inherited: Vec<bool>,
    pub overridden: Vec<bool>,
    pub defaults: Vec<String>,
    pub populated: usize,
    pub dnp: usize,
    pub excluded: usize,
    pub members: Vec<Member>,
    pub place: Place,
    pub part: Option<Wanted>,
    pub mixed: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub row: Row,
    pub children: Vec<Row>,
    pub hidden: bool,
}

#[derive(Clone, Copy)]
enum Mark {
    Dnp,
    OutOfBom,
}

impl Group {
    fn add_up(&mut self) {
        let sum = |of: fn(&Row) -> usize| self.children.iter().map(of).sum();
        (self.row.populated, self.row.dnp, self.row.excluded) = (sum(|child| child.populated), sum(|child| child.dnp), sum(|child| child.excluded));
    }

    fn settle(&mut self, maker: &Maker) {
        match self.children.first() {
            Some(first) => {
                self.row.mixed = self.children.iter().any(|child| child.part != first.part);
                self.row.part = first.part.clone().filter(|_| !self.row.mixed);
            }
            None => self.row.part = maker.part(&self.row.resolved),
        }
    }
}

fn row_of(answer: &Value, place: Place) -> Row {
    let texts = |key: &str| answer[key].as_array().into_iter().flatten().map(|cell| cell.as_str().unwrap_or_default().to_owned()).collect();
    let flags = |key: &str| answer[key].as_array().into_iter().flatten().map(|flag| flag.as_bool().unwrap_or(false)).collect();
    let count = |key: &str| answer[key].as_u64().unwrap_or(0) as usize;
    let member = |symbol: &Value| {
        let text = |key: &str| symbol[key].as_str().unwrap_or_default().to_owned();
        Member { id: text("id"), reference: text("reference"), sheet: text("sheet") }
    };
    Row {
        cells: texts("cells"),
        resolved: texts("resolved"),
        inherited: flags("inherited"),
        overridden: flags("overridden"),
        defaults: texts("defaults"),
        populated: count("populated"),
        dnp: count("dnp"),
        excluded: count("excluded"),
        members: answer["symbols"].as_array().into_iter().flatten().map(member).collect(),
        place,
        part: None,
        mixed: false,
    }
}

pub fn read(answer: &Value, columns: &[Column]) -> Vec<Group> {
    let maker = Maker::of(columns);
    let known = |answer: &Value, place: Place| {
        let row = row_of(answer, place);
        Row { part: maker.part(&row.resolved), ..row }
    };
    let group = |row: &Value| {
        let children: Vec<Row> = row["children"].as_array().into_iter().flatten().map(|child| known(child, Place::Child)).collect();
        let row = known(row, if children.is_empty() { Place::Single } else { Place::Collapsed });
        let mut group = Group { row, children, hidden: false };
        group.settle(&maker);
        group
    };
    answer["rows"].as_array().into_iter().flatten().map(group).collect()
}

fn holds(text: &str, word: &str) -> bool {
    let text = text.to_lowercase();
    if word.contains(['*', '?']) { wild_compare_string(word, &text, true) } else { text.contains(word) }
}

impl Row {
    fn has(&self, word: &str, columns: &[usize]) -> bool {
        self.members.iter().any(|member| holds(&member.reference, word)) || columns.iter().filter_map(|&at| self.resolved.get(at)).any(|cell| holds(cell, word))
    }

    fn references(&self) -> usize {
        self.members.iter().map(|member| member.reference.as_str()).collect::<HashSet<_>>().len()
    }

    pub fn out_of_bom(&self) -> bool {
        self.excluded > 0 && self.excluded == self.references()
    }

    fn mark(&mut self, mark: Mark, on: bool) {
        let all = self.references();
        *match mark {
            Mark::Dnp => &mut self.dnp,
            Mark::OutOfBom => &mut self.excluded,
        } = if on { all } else { 0 };
        self.populated = if self.dnp + self.excluded > 0 { 0 } else { all };
    }

    fn put(&mut self, column: usize, value: &str, mark: Option<Mark>, of_variant: bool) {
        self.cells[column] = value.to_owned();
        self.resolved[column] = value.to_owned();
        self.overridden[column] = of_variant && self.defaults.get(column).is_some_and(|default| default != value);
        if let Some(mark) = mark {
            self.mark(mark, value == "1");
        }
    }

    fn move_column(&mut self, from: usize, to: usize) {
        fn step<T>(list: &mut Vec<T>, from: usize, to: usize) {
            if from.max(to) < list.len() {
                let moved = list.remove(from);
                list.insert(to, moved);
            }
        }
        for texts in [&mut self.cells, &mut self.resolved, &mut self.defaults] {
            step(texts, from, to);
        }
        for flags in [&mut self.inherited, &mut self.overridden] {
            step(flags, from, to);
        }
    }

    pub fn has_variables(&self) -> bool {
        self.cells.iter().any(|cell| cell.contains("${"))
    }

    pub fn group(&self) -> bool {
        matches!(self.place, Place::Collapsed | Place::Expanded)
    }
}

impl FieldsTable {
    pub fn move_column(&mut self, from: usize, to: usize) {
        let column = self.columns.remove(from);
        self.columns.insert(to, column);
        self.cell = None;
        for group in &mut self.groups {
            group.row.move_column(from, to);
            for child in &mut group.children {
                child.move_column(from, to);
            }
        }
        self.lay_out_rows();
        self.measure_columns();
    }

    pub fn put(&mut self, members: &[Member], column: usize, value: &str) {
        let shared = self.variants.is_default();
        let edited: HashSet<(&str, &str)> = members.iter().map(|member| (member.id.as_str(), if shared { "" } else { member.sheet.as_str() })).collect();
        let hit = |row: &Row| row.members.iter().filter(|member| edited.contains(&(member.id.as_str(), if shared { "" } else { member.sheet.as_str() }))).count();
        let mark = match self.columns[column].name.as_str() {
            "${DNP}" => Some(Mark::Dnp),
            "${EXCLUDE_FROM_BOM}" => Some(Mark::OutOfBom),
            _ => None,
        };
        let maker = Maker::of(&self.columns);
        for group in &mut self.groups {
            let count = hit(&group.row);
            if count == 0 {
                continue;
            }
            for child in group.children.iter_mut().filter(|child| hit(child) > 0 && child.inherited.get(column) != Some(&true)) {
                child.put(column, value, mark, !shared);
                child.part = maker.part(&child.resolved);
            }
            let same = group.children.iter().all(|child| child.cells[column] == value);
            group.row.put(column, if same { value } else { INDETERMINATE }, mark.filter(|_| group.children.is_empty()), !shared);
            if !group.children.is_empty() {
                group.row.overridden[column] = group.children.iter().any(|child| child.overridden[column]);
            }
            if mark.is_some() && !group.children.is_empty() {
                group.add_up();
            }
            group.settle(&maker);
        }
        self.parts = self.wanted();
        self.lay_out_rows();
        self.measure_columns();
    }

    pub fn recount(&mut self, fresh: &[Group]) {
        let leaves = |group: &Group| if group.children.is_empty() { vec![group.row.clone()] } else { group.children.clone() };
        let counts: HashMap<Member, [usize; 3]> = fresh.iter().flat_map(leaves).filter_map(|row| Some((row.members.first()?.clone(), [row.populated, row.dnp, row.excluded]))).collect();
        let take = |row: &mut Row| {
            if let Some(&[populated, dnp, excluded]) = row.members.first().and_then(|member| counts.get(member)) {
                (row.populated, row.dnp, row.excluded) = (populated, dnp, excluded);
            }
        };
        for group in &mut self.groups {
            if group.children.is_empty() {
                take(&mut group.row);
                continue;
            }
            group.children.iter_mut().for_each(take);
            group.add_up();
        }
        self.lay_out_rows();
        self.measure_columns();
    }

    pub fn find_rows(&mut self) {
        let words: Vec<String> = self.find.text.to_lowercase().split_whitespace().map(str::to_owned).collect();
        let columns: Vec<usize> = self.columns.iter().enumerate().filter(|(_, column)| !column.derived() && !column.attribute()).map(|(at, _)| at).collect();
        for group in &mut self.groups {
            let found = |row: &Row| words.iter().all(|word| row.has(word, &columns));
            group.hidden = !(found(&group.row) || group.children.iter().any(found));
        }
        self.lay_out_rows();
    }

    pub fn lay_out_rows(&mut self) {
        let mut rows = Vec::new();
        for group in self.groups.iter().filter(|group| !group.hidden) {
            let open = !group.children.is_empty() && group.row.members.iter().any(|member| self.open.contains(member));
            rows.push(Row { place: if open { Place::Expanded } else { group.row.place }, ..group.row.clone() });
            if open {
                rows.extend(group.children.iter().cloned());
            }
        }
        let widest = rows.iter().map(|row: &Row| {
            let shown = row.cells.get(self.columns.iter().position(|column| column.name == "Reference").unwrap_or(0)).map_or(0, |cell| cell.chars().count());
            shown + if row.excluded > 0 { MARK_CHARS } else { 0 }
        });
        self.reference_w = (widest.max().unwrap_or(0) as f32 * CHAR_W + REFERENCE_PAD).clamp(REFERENCE_MIN, REFERENCE_MAX);
        self.rows = rows;
        self.grouped = self.groups.iter().any(|group| !group.children.is_empty());
    }

    pub fn all_expanded(&self) -> bool {
        self.rows.iter().all(|row| row.place != Place::Collapsed)
    }

    pub fn row_of(&self, member: &Member, child: bool) -> Option<usize> {
        let held = |row: &Row| row.members.contains(member);
        let exact = self.rows.iter().position(|row| (row.place == Place::Child) == child && held(row));
        exact.or_else(|| self.rows.iter().position(held))
    }
}

impl State {
    pub(super) fn fields_table_unnumbered(&self, edits: &[(usize, usize, String)]) -> Option<String> {
        let t = self.fields_table.as_ref().filter(|t| t.variants.is_default())?;
        let edited: Vec<&Member> = edits.iter().flat_map(|(row, _, _)| &t.rows[*row].members).collect();
        let named: HashSet<&str> = edited.iter().map(|member| member.reference.as_str()).filter(|reference| reference.ends_with('?')).collect();
        if named.is_empty() {
            return None;
        }
        let ids: HashSet<&str> = edited.iter().map(|member| member.id.as_str()).collect();
        let schematic = self.engine.as_ref()?.design().schematic.as_ref()?;
        let others = schematic.hierarchy.iter().flat_map(|sheet| {
            let symbols = schematic.screens[sheet.screen].screen.items.iter().filter_map(|item| if let SchItem::Symbol(symbol) = item { Some(symbol) } else { None });
            symbols.map(|symbol| (symbol.uuid.to_string(), symbol_ref(symbol, &sheet.path)))
        });
        others.filter(|(id, reference)| named.contains(reference.as_str()) && !ids.contains(id.as_str())).map(|(_, reference)| reference).next()
    }

    pub fn fields_table_expand(&mut self, row: usize, open: bool) {
        if !self.fields_table_settle() {
            return;
        }
        let t = table(self);
        let Some(found) = t.rows.get(row).filter(|found| found.place == if open { Place::Collapsed } else { Place::Expanded }) else { return };
        let members = found.members.clone();
        if open {
            t.open.extend(members);
        } else {
            t.open.retain(|member| !members.contains(member));
        }
        t.anchor = None;
        t.active.0 = row;
        t.lay_out_rows();
    }

    pub fn fields_table_expand_all(&mut self) {
        if !self.fields_table_settle() {
            return;
        }
        let t = table(self);
        let member = t.rows.get(t.active.0).and_then(|row| row.members.first()).cloned();
        if t.all_expanded() {
            t.open.clear();
        } else {
            t.open.extend(t.groups.iter().filter(|group| !group.children.is_empty()).flat_map(|group| group.row.members.iter().cloned()));
        }
        t.anchor = None;
        t.lay_out_rows();
        t.active.0 = member.and_then(|member| t.row_of(&member, false)).unwrap_or(0);
    }
}
