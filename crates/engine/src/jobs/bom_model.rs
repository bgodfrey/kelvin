// Port of KiCad 10.0.8 eeschema/fields_data_model.cpp (FIELDS_EDITOR_GRID_DATA_MODEL) and eeschema/sch_reference_list.cpp
// (SCH_REFERENCE, SCH_REFERENCE_LIST::Shorthand and CheckAnnotation).

use std::cmp::Ordering;
use std::collections::{BTreeSet, HashMap};

use regex::Regex;

use crate::font::strings::{ExpandFlags, expand_text_vars, restore_escaped_markers};
use crate::geom::V2;
use crate::sch::connectivity::design::Design;
use crate::sch::field::{Field, FieldId, field_names_are_duplicates, is_generated_field};
use crate::sch::lib_symbol::str_num_cmp_ignore_case;
use crate::sch::netlist::Netlist;
use crate::sch::std_sort;
use crate::sch::symbol::{Symbol, Variant};
use crate::settings::bom_settings::{BomField, BomFmtPreset, BomPreset};

use super::bom_strings::{cmp_no_case, value_string_compare};

pub const QUANTITY_VARIABLE: &str = "${QUANTITY}";
pub const ITEM_NUMBER_VARIABLE: &str = "${ITEM_NUMBER}";
const INDETERMINATE_STATE: &str = "-- mixed values --";

#[derive(Clone)]
pub struct Reference<'a> {
    pub sheet: usize,
    pub screen: usize,
    pub symbol: &'a Symbol,
    pub unit: i32,
    pub unit_count: i32,
    pub reference: String,
    pub num_ref: i32,
    pub num_ref_str: String,
    pub is_new: bool,
    pub value: String,
    pub sheet_number: i32,
    pub position: V2,
}

fn is_digit_byte(byte: u8) -> bool {
    byte.is_ascii_digit()
}

fn atoi(text: &str) -> i32 {
    let digits: String = text.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().unwrap_or(0)
}

impl<'a> Reference<'a> {
    pub fn new(design: &Design<'a>, sheet: usize, screen: usize, symbol: &'a Symbol) -> Reference<'a> {
        let lib = design.lib_symbol(screen, symbol);
        let value = symbol.fields.iter().find(|f| f.id == FieldId::Value).map(|f| f.text.text.clone()).unwrap_or_default();
        let page_number = design.sheets[sheet].page_number.trim().parse::<i32>().unwrap_or(sheet as i32 + 1);
        Reference {
            sheet,
            screen,
            symbol,
            unit: design.unit_selection(symbol, sheet),
            unit_count: lib.map_or(0, |lib| lib.unit_count),
            reference: design.symbol_ref(screen, symbol, sheet, false),
            num_ref: -1,
            num_ref_str: String::new(),
            is_new: false,
            value: if value.is_empty() { "~".to_string() } else { value },
            sheet_number: page_number,
            position: symbol.position,
        }
    }

    pub fn split(&mut self) {
        self.num_ref = -1;
        self.num_ref_str.clear();
        let mut text = self.reference.clone().into_bytes();
        let Some(&last) = text.last() else { return };
        if last == b'?' {
            self.is_new = true;
            text.pop();
        } else if !is_digit_byte(last) {
            self.is_new = true;
        } else if let Some(prefix_end) = text.iter().rposition(|&byte| byte > b' ' && !is_digit_byte(byte)) {
            self.num_ref_str = String::from_utf8_lossy(&text.split_off(prefix_end + 1)).into_owned();
            if self.num_ref_str.starts_with(|c: char| c.is_ascii_digit()) {
                self.num_ref = atoi(&self.num_ref_str);
            }
        }
        self.reference = String::from_utf8_lossy(&text).into_owned();
    }

    pub fn ref_number(&self) -> String {
        if self.num_ref < 0 { "?".to_string() } else { self.num_ref_str.clone() }
    }

    fn ref_and_number(&self) -> String {
        format!("{}{}", self.reference, self.ref_number())
    }

    fn full_ref(&self, design: &Design) -> String {
        let number = if self.num_ref_str.is_empty() { self.num_ref.to_string() } else { self.num_ref_str.clone() };
        let unit = if self.unit_count > 1 { design.sub_reference(self.screen, self.symbol, self.unit, true) } else { String::new() };
        format!("{}{number}{unit}", self.reference)
    }
}

fn sorts_before_by_ref_and_value(a: &Reference, b: &Reference) -> bool {
    let mut order = match cmp_no_case(&a.reference, &b.reference) {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    };
    if order == 0 {
        order = match a.value.cmp(&b.value) {
            Ordering::Less => -1,
            Ordering::Equal => 0,
            Ordering::Greater => 1,
        };
    }
    if order == 0 {
        order = a.unit - b.unit;
    }
    if order == 0 {
        order = a.sheet_number - b.sheet_number;
    }
    if order == 0 {
        order = a.position.x.wrapping_sub(b.position.x);
    }
    if order == 0 {
        order = a.position.y.wrapping_sub(b.position.y);
    }
    if order == 0 { a.symbol.uuid < b.symbol.uuid } else { order < 0 }
}

pub fn check_annotation(references: &[Reference]) -> i32 {
    let mut list: Vec<Reference> = references.to_vec();
    std_sort::sort_by(&mut list, sorts_before_by_ref_and_value);
    list.iter_mut().for_each(Reference::split);
    let mut error = 0;
    for item in &list {
        if item.is_new {
            error += 1;
            break;
        }
        if item.unit_count.max(1) < item.unit {
            error += 1;
            break;
        }
    }
    for [first, second] in list.array_windows() {
                if cmp_no_case(&first.reference, &second.reference) != Ordering::Equal || first.num_ref != second.num_ref {
            continue;
        }
        if first.unit == second.unit {
            error += 1;
            continue;
        }
        if first.unit_count != second.unit_count {
            error += 1;
            continue;
        }
        if first.value != second.value {
            error += 1;
        }
    }
    error
}

fn shorthand(list: &[&Reference], ref_delimiter: &str, ref_range_delimiter: &str) -> String {
    let mut result = String::new();
    let longest = if ref_range_delimiter.is_empty() { 2 } else { usize::MAX };
    let mut rest = list;
    while let [first, following @ ..] = rest {
        let range = 1 + following.iter().zip(1..).take(longest - 1).take_while(|(next, step)| next.reference == first.reference && next.num_ref == first.num_ref + step).count();
        if !result.is_empty() {
            result.push_str(ref_delimiter);
        }
        result.push_str(&first.reference);
        result.push_str(&first.ref_number());
        let (run, after) = rest.split_at(range);
        if let [_, .., last] = run {
            result.push_str(if range == 2 { ref_delimiter } else { ref_range_delimiter });
            result.push_str(&first.reference);
            result.push_str(&last.ref_number());
        }
        rest = after;
    }
    result
}

pub fn is_attribute(name: &str) -> bool {
    matches!(name, "${DNP}" | "${EXCLUDE_FROM_BOARD}" | "${EXCLUDE_FROM_BOM}" | "${EXCLUDE_FROM_POS_FILES}" | "${EXCLUDE_FROM_SIM}")
}

pub fn generated_field_display_name(source: &str) -> String {
    let name_of = |_: &mut String| true;
    expand_text_vars(source, Some(&name_of), ExpandFlags::default(), 0)
}

fn convert_kiids_to_refs(netlist: &Netlist, source: &str) -> String {
    let mut buffer = String::new();
    let mut rest = source;
    while let Some(first) = rest.chars().next() {
        if let Some(body) = rest.strip_prefix("\\${").or_else(|| rest.strip_prefix("\\@{")) {
            let mut depth = 1;
            let closing = body.char_indices().find(|&(_, c)| {
                match c {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    _ => {}
                }
                depth == 0
            });
            let after = closing.map_or("", |(at, _)| &body[at + 1..]);
            buffer.push_str(&rest[..rest.len() - after.len()]);
            rest = after;
        } else if let Some(body) = rest.strip_prefix("${") {
            let (token, after) = body.split_once('}').unwrap_or((body, ""));
            let converted = cross_reference_text(netlist, token);
            buffer.push_str("${");
            buffer.push_str(converted.as_deref().unwrap_or(token));
            buffer.push('}');
            rest = after;
        } else {
            buffer.push(first);
            rest = &rest[first.len_utf8()..];
        }
    }
    buffer
}

fn cross_reference_text(netlist: &Netlist, token: &str) -> Option<String> {
    let (reference, remainder) = token.split_once(':')?;
    let path: Vec<&str> = reference.split('/').filter(|part| !part.is_empty()).collect();
    let [parents @ .., uuid] = path.as_slice() else { return None };
    let uuid = uuid.to_lowercase();
    let design = netlist.design;
    let found = netlist.hierarchy().find_map(|sheet| {
        netlist.sheet_symbols(sheet).into_iter().find(|(_, _, symbol)| symbol.uuid.to_string() == uuid).map(|symbol| (sheet, symbol))
    })?;
    let (mut sheet, (screen, _, symbol)) = found;
    if !parents.is_empty() {
        let parent = parents.join("/");
        let wanted = |sheet: usize| design.sheets[sheet].path.0.iter().map(|uuid| uuid.to_string()).collect::<Vec<_>>().join("/");
        if let Some(parent_sheet) = netlist.hierarchy().find(|&candidate| wanted(candidate).trim_start_matches('/') == parent.trim_start_matches('/')) {
            sheet = parent_sheet;
        }
    }
    Some(format!("{}:{remainder}", design.symbol_ref(screen, symbol, sheet, true)))
}

struct SearchMatcher {
    regex: Option<Regex>,
    wildcard: Option<Regex>,
    substring: String,
}

impl SearchMatcher {
    fn new(pattern: &str) -> SearchMatcher {
        let explicit = if pattern.starts_with('^') && pattern.ends_with('$') {
            Some(pattern.to_string())
        } else {
            pattern.strip_prefix('/').map(|rest| rest.strip_suffix('/').unwrap_or(rest).to_string())
        };
        let mut wildcard = String::new();
        for c in pattern.chars() {
            match c {
                '?' => wildcard.push('.'),
                '*' => wildcard.push_str(".*"),
                '.' | '+' | '^' | '$' | '{' | '}' | '(' | ')' | '|' | '[' | ']' | '/' | '\\' => {
                    wildcard.push('\\');
                    wildcard.push(c);
                }
                _ => wildcard.push(c),
            }
        }
        SearchMatcher { regex: explicit.and_then(|p| Regex::new(&p).ok()), wildcard: Regex::new(&wildcard).ok(), substring: pattern.to_string() }
    }

    fn find(&self, candidate: &str) -> bool {
        self.regex.as_ref().is_some_and(|r| r.is_match(candidate)) || self.wildcard.as_ref().is_some_and(|r| r.is_match(candidate)) || candidate.contains(&self.substring)
    }
}

#[derive(Clone)]
struct Column {
    field_name: String,
    label: String,
    show: bool,
    group: bool,
}

struct Row {
    refs: Vec<usize>,
    item_number: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    All,
    Sheet,
    SheetRecursive,
}

pub struct GridRow {
    pub cells: Vec<String>,
    pub inherited: Vec<bool>,
    pub symbols: Vec<GridSymbol>,
    pub children: Vec<GridRow>,
    pub resolved: Vec<String>,
    pub overridden: Vec<bool>,
    pub defaults: Vec<String>,
    pub populated: usize,
    pub dnp: usize,
    pub excluded: usize,
}

pub struct GridSymbol {
    pub id: crate::kiid::Kiid,
    pub reference: String,
    pub unit: i32,
    pub sheet: usize,
}

pub struct DataModel<'n, 'a> {
    netlist: &'n Netlist<'a>,
    references: Vec<Reference<'a>>,
    columns: Vec<Column>,
    rows: Vec<Row>,
    store: Vec<HashMap<String, String>>,
    current_variant: String,
    variant_names: Vec<String>,
    sort_column: usize,
    sort_ascending: bool,
    filter: String,
    grouping_enabled: bool,
    exclude_dnp: bool,
    include_excluded: bool,
    scope: Scope,
    path: usize,
}

impl<'n, 'a> DataModel<'n, 'a> {
    pub fn new(netlist: &'n Netlist<'a>, mut references: Vec<Reference<'a>>) -> DataModel<'n, 'a> {
        references.iter_mut().for_each(Reference::split);
        let store = vec![HashMap::new(); references.len()];
        DataModel {
            netlist,
            references,
            columns: Vec::new(),
            rows: Vec::new(),
            store,
            current_variant: String::new(),
            variant_names: Vec::new(),
            sort_column: 0,
            sort_ascending: false,
            filter: String::new(),
            grouping_enabled: false,
            exclude_dnp: false,
            include_excluded: false,
            scope: Scope::All,
            path: 0,
        }
    }

    pub fn set_scope(&mut self, scope: Scope, path: usize) {
        self.scope = scope;
        self.path = path;
    }

    pub fn set_current_variant(&mut self, variant: &str) {
        self.current_variant = variant.to_string();
    }

    pub fn set_variant_names(&mut self, names: Vec<String>) {
        self.variant_names = names;
    }

    pub fn symbols(&self) -> impl Iterator<Item = &'a Symbol> + '_ {
        self.references.iter().map(|reference| reference.symbol)
    }

    pub fn get_field_name_col(&self, name: &str) -> Option<usize> {
        self.columns.iter().position(|column| field_names_are_duplicates(&column.field_name, name))
    }

    pub fn fields_ordered(&self) -> Vec<BomField> {
        self.columns.iter().map(|c| BomField { name: c.field_name.clone(), label: c.label.clone(), show: c.show, group_by: c.group }).collect()
    }

    pub fn add_column(&mut self, name: &str, label: &str) {
        if self.get_field_name_col(name).is_some() {
            return;
        }
        self.columns.push(Column { field_name: name.to_string(), label: label.to_string(), show: false, group: false });
        for reference in 0..self.references.len() {
            self.update_data_store_symbol_field(reference, name);
        }
    }

    pub fn update_references(&mut self) {
        let names: Vec<String> = self.columns.iter().map(|c| c.field_name.clone()).collect();
        for reference in 0..self.references.len() {
            for name in &names {
                self.update_data_store_symbol_field(reference, name);
            }
        }
    }

    fn symbol_flag(&self, reference: &Reference, variant: &str, of_variant: impl Fn(&Variant) -> bool, plain: bool) -> bool {
        if variant.is_empty() {
            return plain;
        }
        let path = &self.netlist.design.sheets[reference.sheet].path;
        match reference.symbol.instance(path).and_then(|instance| instance.variants.get(variant)) {
            Some(found) => of_variant(found),
            None => plain,
        }
    }

    fn dnp(&self, reference: &Reference, variant: &str) -> bool {
        self.symbol_flag(reference, variant, |v| v.dnp, reference.symbol.dnp)
    }

    fn excluded_from_bom(&self, reference: &Reference, variant: &str) -> bool {
        self.symbol_flag(reference, variant, |v| v.excluded_from_bom, reference.symbol.excluded_from_bom)
    }

    fn excluded_from_board(&self, reference: &Reference, variant: &str) -> bool {
        self.symbol_flag(reference, variant, |v| v.excluded_from_board, reference.symbol.excluded_from_board)
    }

    fn excluded_from_sim(&self, reference: &Reference, variant: &str) -> bool {
        self.symbol_flag(reference, variant, |v| v.excluded_from_sim, reference.symbol.excluded_from_sim)
    }

    fn excluded_from_pos_files(&self, reference: &Reference, variant: &str) -> bool {
        self.symbol_flag(reference, variant, |v| v.excluded_from_pos_files, reference.symbol.excluded_from_pos_files)
    }

    fn rule_area_flag(&self, reference: &Reference<'a>, of_area: impl Fn(&crate::sch::items::RuleArea) -> bool) -> bool {
        let items = &self.netlist.design.screen(reference.screen).items;
        let Some(index) = items.iter().position(|item| matches!(item, crate::sch::screen::SchItem::Symbol(symbol) if std::ptr::eq(symbol, reference.symbol))) else {
            return false;
        };
        self.netlist.rule_area_flag((reference.screen, index, reference.symbol), reference.sheet, of_area)
    }

    fn sheet_dnp(&self, reference: &Reference, variant: &str) -> bool {
        self.netlist.sheet_flag(reference.sheet, variant, |v| v.dnp, |s| s.dnp)
    }

    fn sheet_excluded_from_bom(&self, reference: &Reference, variant: &str) -> bool {
        self.netlist.sheet_flag(reference.sheet, variant, |v| v.excluded_from_bom, |s| s.excluded_from_bom)
    }

    fn attribute_inherited_from_sheet(&self, reference: &Reference, name: &str, variant: &str) -> bool {
        match name {
            "${DNP}" => self.sheet_dnp(reference, variant),
            "${EXCLUDE_FROM_BOARD}" => self.netlist.sheet_flag(reference.sheet, variant, |v| v.excluded_from_board, |s| s.excluded_from_board),
            "${EXCLUDE_FROM_BOM}" => self.sheet_excluded_from_bom(reference, variant),
            "${EXCLUDE_FROM_SIM}" => self.netlist.sheet_flag(reference.sheet, variant, |v| v.excluded_from_sim, |s| s.excluded_from_sim),
            _ => false,
        }
    }

    fn row_attribute_inherited_from_sheet(&self, group: &Row, column: usize) -> bool {
        let name = &self.columns[column].field_name;
        is_attribute(name) && !group.refs.is_empty() && group.refs.iter().all(|&index| self.attribute_inherited_from_sheet(&self.references[index], name, &self.current_variant))
    }

    fn attribute_value(&self, reference: &Reference, name: &str, variant: &str) -> &'static str {
        let set = match name {
            "${DNP}" => self.dnp(reference, variant),
            "${EXCLUDE_FROM_BOARD}" => reference.symbol.excluded_from_board,
            "${EXCLUDE_FROM_BOM}" => self.excluded_from_bom(reference, variant),
            "${EXCLUDE_FROM_SIM}" => self.excluded_from_sim(reference, variant),
            "${EXCLUDE_FROM_POS_FILES}" => self.excluded_from_pos_files(reference, variant),
            _ => false,
        };
        if set { "1" } else { "0" }
    }

    fn find_field(symbol: &'a Symbol, name: &str) -> Option<&'a Field> {
        symbol.fields.iter().find(|field| field.display_name() == name)
    }

    fn field_text(&self, reference: &Reference, field: &Field, variant: &str) -> String {
        match field.id {
            FieldId::Reference => self.netlist.design.symbol_ref(reference.screen, reference.symbol, reference.sheet, false),
            _ => {
                if !variant.is_empty() {
                    let path = &self.netlist.design.sheets[reference.sheet].path;
                    let overridden = reference
                        .symbol
                        .instance(path)
                        .and_then(|instance| instance.variants.get(variant))
                        .and_then(|found| found.field(field.display_name().as_ref()));
                    if let Some(text) = overridden {
                        return text.clone();
                    }
                }
                field.text.text.clone()
            }
        }
    }

    fn update_data_store_symbol_field(&mut self, index: usize, name: &str) {
        let value = self.field_value(index, name, &self.current_variant);
        self.store[index].insert(name.to_string(), value);
    }

    fn field_value(&self, index: usize, name: &str, variant: &str) -> String {
        let reference = &self.references[index];
        if is_attribute(name) {
            self.attribute_value(reference, name, variant).to_string()
        } else if let Some(field) = Self::find_field(reference.symbol, name) {
            if field.private { String::new() } else { convert_kiids_to_refs(self.netlist, &self.field_text(reference, field, variant)) }
        } else if is_generated_field(name) {
            name.to_string()
        } else {
            String::new()
        }
    }

    fn resolve_symbol_token(&self, reference: &Reference, token: &mut String) -> bool {
        let variant = &self.current_variant;
        let flag = |set: bool, message: &str| if set { message.to_string() } else { String::new() };
        let has_field = |name: &str| reference.symbol.fields.iter().any(|field| field.display_name().to_lowercase() == name.to_lowercase());
        let value = match token.as_str() {
            "DNP" if !has_field("DNP") => flag(self.sheet_dnp(reference, variant) || self.dnp(reference, variant) || self.rule_area_flag(reference, |area| area.dnp), "DNP"),
            "EXCLUDE_FROM_BOM" if !has_field("EXCLUDE_FROM_BOM") => {
                flag(self.sheet_excluded_from_bom(reference, variant) || self.excluded_from_bom(reference, variant) || self.rule_area_flag(reference, |area| area.excluded_from_bom), "Excluded from BOM")
            }
            "EXCLUDE_FROM_BOARD" if !has_field("EXCLUDE_FROM_BOARD") => {
                let sheet = self.netlist.sheet_flag(reference.sheet, variant, |v| v.excluded_from_board, |s| s.excluded_from_board);
                flag(sheet || self.excluded_from_board(reference, variant) || self.rule_area_flag(reference, |area| area.excluded_from_board), "Excluded from board")
            }
            "EXCLUDE_FROM_SIM" if !has_field("EXCLUDE_FROM_SIM") => {
                let sheet = self.netlist.sheet_flag(reference.sheet, variant, |v| v.excluded_from_sim, |s| s.excluded_from_sim);
                flag(sheet || self.excluded_from_sim(reference, variant) || self.rule_area_flag(reference, |area| area.excluded_from_sim), "Excluded from simulation")
            }
            _ => return self.netlist.design.resolve_symbol_var(reference.screen, reference.symbol, reference.sheet, token, 1),
        };
        *token = value;
        true
    }

    fn field_shown_text(&self, index: usize, name: &str) -> String {
        let reference = &self.references[index];
        if let Some(field) = Self::find_field(reference.symbol, name) {
            if field.private {
                return String::new();
            }
            let design = self.netlist.design;
            if field.id == FieldId::Reference {
                return design.symbol_field_text(reference.screen, reference.symbol, field, reference.sheet);
            }
            let text = self.field_text(reference, field, &self.current_variant);
            return restore_escaped_markers(&design.symbol_text(reference.screen, reference.symbol, &text, reference.sheet, 0));
        }
        if is_generated_field(name) {
            let resolver = |token: &mut String| self.resolve_symbol_token(reference, token);
            return expand_text_vars(name, Some(&resolver), ExpandFlags::default(), 0);
        }
        String::new()
    }

    fn column_is(&self, column: usize, name: &str) -> bool {
        self.columns[column].field_name == name
    }

    fn is_reference_column(&self, column: usize) -> bool {
        self.column_is(column, FieldId::Reference.canonical_name())
    }

    fn sorted_unique_references(&self, group: &Row) -> Vec<&Reference<'a>> {
        let mut references: Vec<&Reference> = group.refs.iter().map(|&i| &self.references[i]).collect();
        std_sort::sort_by(&mut references, |l, r| str_num_cmp_ignore_case(&l.ref_and_number(), &r.ref_and_number()).is_lt());
        let mut unique: Vec<&Reference> = Vec::new();
        for reference in references {
            let duplicate = unique.last().is_some_and(|last| last.ref_number() != "?" && last.ref_and_number() == reference.ref_and_number());
            if !duplicate {
                unique.push(reference);
            }
        }
        unique
    }

    fn value(&self, group: &Row, column: usize, ref_delimiter: &str, ref_range_delimiter: &str, resolve_vars: bool, list_mixed_values: bool) -> String {
        let name = &self.columns[column].field_name;
        let derived = self.is_reference_column(column) || self.column_is(column, QUANTITY_VARIABLE) || self.column_is(column, ITEM_NUMBER_VARIABLE);
        let mut mixed_values: BTreeSet<String> = BTreeSet::new();
        let mut field_value = String::new();
        if !derived {
            for (position, &index) in group.refs.iter().enumerate() {
                let Some(stored) = self.store[index].get(name) else { return INDETERMINATE_STATE.to_string() };
                let mut value = stored.clone();
                if is_attribute(name) && self.attribute_inherited_from_sheet(&self.references[index], name, &self.current_variant) {
                    value = "1".to_string();
                }
                if resolve_vars {
                    if is_generated_field(name) {
                        value = self.field_shown_text(index, name);
                    } else if value.contains("${") {
                        let reference = &self.references[index];
                        let resolver = |token: &mut String| self.resolve_symbol_token(reference, token);
                        value = expand_text_vars(&value, Some(&resolver), ExpandFlags::default(), 0);
                    }
                }
                if list_mixed_values {
                    mixed_values.insert(value);
                } else if position == 0 {
                    field_value = value;
                } else if field_value != value {
                    return INDETERMINATE_STATE.to_string();
                }
            }
        }
        if list_mixed_values {
            field_value.clear();
            for value in &mixed_values {
                if value.is_empty() {
                    continue;
                }
                if field_value.is_empty() {
                    field_value = value.clone();
                } else {
                    field_value.push(',');
                    field_value.push_str(value);
                }
            }
        }
        if derived {
            let references = self.sorted_unique_references(group);
            if self.is_reference_column(column) {
                field_value = shorthand(&references, ref_delimiter, ref_range_delimiter);
            } else if self.column_is(column, QUANTITY_VARIABLE) {
                field_value = references.len().to_string();
            } else {
                field_value = group.item_number.map(|number| number.to_string()).unwrap_or_default();
            }
        }
        field_value
    }

    fn unit_match(lhs: &Reference, rhs: &Reference) -> bool {
        if lhs.ref_number() == "?" {
            return false;
        }
        lhs.reference == rhs.reference && lhs.ref_number() == rhs.ref_number()
    }

    fn group_match(&self, lhs: usize, rhs: usize) -> bool {
        let Some(reference_column) = self.get_field_name_col(FieldId::Reference.canonical_name()) else { return false };
        let mut match_found = false;
        if self.columns[reference_column].group {
            if self.references[lhs].reference != self.references[rhs].reference {
                return false;
            }
            match_found = true;
        }
        for (i, column) in self.columns.iter().enumerate() {
            if i == reference_column || !column.group {
                continue;
            }
            let side = |index: usize| {
                let stored = self.store[index].get(&column.field_name).cloned().unwrap_or_default();
                if is_generated_field(&column.field_name) || is_generated_field(&stored) { self.field_shown_text(index, &column.field_name) } else { stored }
            };
            if side(lhs) != side(rhs) {
                return false;
            }
            match_found = true;
        }
        match_found
    }

    fn in_any_variant(&self, test: impl Fn(&str) -> bool) -> bool {
        if self.variant_names.is_empty() { test(&self.current_variant) } else { self.variant_names.iter().any(|name| test(name)) }
    }

    pub fn rebuild_rows(&mut self) {
        let matcher = (!self.filter.is_empty()).then(|| SearchMatcher::new(&self.filter.to_lowercase()));
        let mut rows: Vec<Row> = Vec::new();
        for index in 0..self.references.len() {
            let reference = &self.references[index];
            if let Some(matcher) = &matcher
                && !matcher.find(&reference.full_ref(self.netlist.design).to_lowercase())
            {
                continue;
            }
            if self.exclude_dnp && self.in_any_variant(|variant| self.is_dnp(reference, variant)) {
                continue;
            }
            if !self.include_excluded && self.in_any_variant(|variant| self.is_out_of_bom(reference, variant)) {
                continue;
            }
            let sheets = &self.netlist.design.sheets;
            let outside = match self.scope {
                Scope::All => false,
                Scope::Sheet => reference.sheet != self.path,
                Scope::SheetRecursive => !sheets[reference.sheet].path.0.starts_with(&sheets[self.path].path.0),
            };
            if outside {
                continue;
            }
            if !self.grouping_enabled && reference.unit_count <= 1 {
                rows.push(Row { refs: vec![index], item_number: None });
                continue;
            }
            let mut matched = false;
            for row in &mut rows {
                let row_reference = row.refs[0];
                if Self::unit_match(reference, &self.references[row_reference]) || (self.grouping_enabled && self.group_match(index, row_reference)) {
                    matched = true;
                    row.refs.push(index);
                    break;
                }
            }
            if !matched {
                rows.push(Row { refs: vec![index], item_number: None });
            }
        }
        self.rows = rows;
        self.sort();
    }

    fn sort(&mut self) {
        let mut rows = std::mem::take(&mut self.rows);
        for row in &mut rows {
            let references = &self.references;
            std_sort::sort_by(&mut row.refs, |&l, &r| str_num_cmp_ignore_case(&references[l].ref_and_number(), &references[r].ref_and_number()).is_lt());
        }
        self.rows = self.ordered(rows);
        for (number, row) in self.rows.iter_mut().enumerate() {
            row.item_number = Some(number as i32 + 1);
        }
    }

    fn expanded(&self, group: &Row) -> Vec<Row> {
        let mut children: Vec<Row> = Vec::new();
        for &index in &group.refs {
            match children.iter_mut().find(|child| Self::unit_match(&self.references[index], &self.references[child.refs[0]])) {
                Some(child) => child.refs.push(index),
                None => children.push(Row { refs: vec![index], item_number: None }),
            }
        }
        if children.len() < 2 { Vec::new() } else { self.ordered(children) }
    }

    fn ordered(&self, rows: Vec<Row>) -> Vec<Row> {
        let sort_column = if self.sort_column < self.columns.len() { self.sort_column } else { 0 };
        let by_reference = self.is_reference_column(sort_column);
        let trim = |text: String| text.trim_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']).to_string();
        let mut keyed: Vec<(Row, String)> = rows
            .into_iter()
            .map(|row| {
                let key = trim(self.value(&row, sort_column, ", ", "-", true, false));
                (row, key)
            })
            .collect();
        let ascending = self.sort_ascending;
        let references = &self.references;
        std_sort::sort_by(&mut keyed, |(lhs, lhs_key), (rhs, rhs_key)| {
            let local = |order: i32| if ascending { order < 0 } else { order > 0 };
            if lhs_key == rhs_key || by_reference {
                let l = references[lhs.refs[0]].ref_and_number();
                let r = references[rhs.refs[0]].ref_and_number();
                local(str_num_cmp_ignore_case(&l, &r) as i32)
            } else {
                local(value_string_compare(lhs_key, rhs_key))
            }
        });
        keyed.into_iter().map(|(row, _)| row).collect()
    }

    pub fn apply_bom_preset(&mut self, preset: &BomPreset) {
        for column in &mut self.columns {
            column.show = false;
            column.group = false;
        }
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut order: Vec<String> = Vec::new();
        for field in &preset.fields_ordered {
            if field.name.is_empty() || !seen.insert(field.name.clone()) {
                continue;
            }
            order.push(field.name.clone());
            let column = match self.get_field_name_col(&field.name) {
                Some(column) => {
                    self.columns[column].label = field.label.clone();
                    column
                }
                None => {
                    self.add_column(&field.name, &field.label);
                    self.get_field_name_col(&field.name).expect("the column was just added")
                }
            };
            self.columns[column].group = field.group_by;
            self.columns[column].show = field.show;
        }
        self.grouping_enabled = preset.group_symbols;
        self.set_fields_order(&order);
        let sort_column = self
            .get_field_name_col(&preset.sort_field)
            .or_else(|| self.get_field_name_col(FieldId::Reference.canonical_name()))
            .expect("the reference column exists");
        self.sort_column = sort_column;
        self.sort_ascending = preset.sort_asc;
        self.filter = preset.filter_string.clone();
        self.exclude_dnp = preset.exclude_dnp;
        self.include_excluded = preset.include_excluded_from_bom;
        self.rebuild_rows();
    }

    fn set_fields_order(&mut self, order: &[String]) {
        let mut found = 0;
        for name in order {
            if found >= self.columns.len() {
                break;
            }
            if let Some(at) = self.columns.iter().position(|column| column.field_name == *name) {
                self.columns.swap(found, at);
                found += 1;
            }
        }
    }

    pub fn grid(&self, resolve_vars: bool) -> Vec<GridRow> {
        self.rows.iter().map(|row| self.grid_row(row, resolve_vars)).collect()
    }

    pub fn grid_detailed(&self, resolve_vars: bool) -> Vec<GridRow> {
        self.rows
            .iter()
            .map(|row| GridRow { children: self.expanded(row).iter().map(|child| self.detailed_row(child, resolve_vars)).collect(), ..self.detailed_row(row, resolve_vars) })
            .collect()
    }

    fn detailed_row(&self, row: &Row, resolve_vars: bool) -> GridRow {
        let variant = self.current_variant.as_str();
        let plain = self.grid_row(row, resolve_vars);
        let resolved = plain.cells.iter().enumerate().map(|(column, cell)| if cell.contains("${") { self.value(row, column, ", ", "-", true, false) } else { cell.clone() }).collect();
        let overridden = (0..self.columns.len()).map(|column| self.row_overridden_by_variant(row, column)).collect();
        let defaults = if self.current_variant.is_empty() { Vec::new() } else { (0..self.columns.len()).map(|column| self.default_of_row(row, column)).collect() };
        GridRow { resolved, overridden, defaults, populated: self.count(row, |reference| !self.is_dnp(reference, variant) && !self.is_out_of_bom(reference, variant)), dnp: self.count(row, |reference| self.is_dnp(reference, variant)), excluded: self.count(row, |reference| self.is_out_of_bom(reference, variant)), ..plain }
    }

    fn is_dnp(&self, reference: &Reference<'a>, variant: &str) -> bool {
        self.dnp(reference, variant) || self.rule_area_flag(reference, |area| area.dnp) || self.sheet_dnp(reference, variant)
    }

    fn is_out_of_bom(&self, reference: &Reference<'a>, variant: &str) -> bool {
        self.excluded_from_bom(reference, variant) || self.rule_area_flag(reference, |area| area.excluded_from_bom) || self.sheet_excluded_from_bom(reference, variant)
    }

    fn count(&self, group: &Row, counts: impl Fn(&Reference<'a>) -> bool) -> usize {
        let refs = group.refs.iter().copied().filter(|&index| counts(&self.references[index])).collect();
        self.sorted_unique_references(&Row { refs, item_number: None }).len()
    }

    fn default_of_row(&self, group: &Row, column: usize) -> String {
        let name = &self.columns[column].field_name;
        let mut values = group.refs.iter().map(|&index| self.field_value(index, name, ""));
        let first = values.next().unwrap_or_default();
        if values.all(|value| value == first) { first } else { INDETERMINATE_STATE.to_string() }
    }

    fn row_overridden_by_variant(&self, group: &Row, column: usize) -> bool {
        let name = &self.columns[column].field_name;
        let derived = self.is_reference_column(column) || self.column_is(column, QUANTITY_VARIABLE) || self.column_is(column, ITEM_NUMBER_VARIABLE);
        !self.current_variant.is_empty() && !derived && group.refs.iter().any(|&index| self.store[index].get(name).is_some_and(|current| *current != self.field_value(index, name, "")))
    }

    fn grid_row(&self, row: &Row, resolve_vars: bool) -> GridRow {
        GridRow {
            cells: (0..self.columns.len()).map(|column| self.value(row, column, ", ", "-", resolve_vars, false)).collect(),
            inherited: (0..self.columns.len()).map(|column| self.row_attribute_inherited_from_sheet(row, column)).collect(),
            symbols: row
                .refs
                .iter()
                .map(|&index| {
                    let reference = &self.references[index];
                    GridSymbol {
                        id: reference.symbol.uuid,
                        reference: reference.ref_and_number(),
                        unit: reference.unit,
                        sheet: reference.sheet,
                    }
                })
                .collect(),
            children: Vec::new(),
            resolved: Vec::new(),
            overridden: Vec::new(),
            defaults: Vec::new(),
            populated: 0,
            dnp: 0,
            excluded: 0,
        }
    }

    pub fn export(&self, settings: &BomFmtPreset) -> String {
        let mut out = String::new();
        if self.columns.is_empty() {
            return out;
        }
        let Some(last_column) = self.columns.iter().rposition(|column| column.show) else { return out };
        let format_field = |field: &str, last: bool| {
            let mut field = field.to_string();
            if !settings.keep_line_breaks {
                field = field.replace(['\r', '\n'], "");
            }
            if !settings.keep_tabs {
                field = field.replace('\t', "");
            }
            if !settings.string_delimiter.is_empty() {
                field = field.replace(&settings.string_delimiter, &format!("{0}{0}", settings.string_delimiter));
            }
            format!("{0}{field}{0}{1}", settings.string_delimiter, if last { "\n" } else { settings.field_delimiter.as_str() })
        };
        for (i, column) in self.columns.iter().enumerate() {
            if column.show {
                out.push_str(&format_field(&column.label, i == last_column));
            }
        }
        for row in &self.rows {
            for (i, column) in self.columns.iter().enumerate() {
                if column.show {
                    let value = self.value(row, i, &settings.ref_delimiter, &settings.ref_range_delimiter, true, true);
                    out.push_str(&format_field(&value, i == last_column));
                }
            }
        }
        out
    }
}
