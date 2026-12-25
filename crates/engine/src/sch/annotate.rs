// Port of KiCad 10.0.8 eeschema/sch_reference_list.cpp, the symbol collection of eeschema/sch_sheet_path.cpp
// (AppendSymbol, AppendMultiUnitSymbol, GetPageNumberAsInt), REFDES_TRACKER::GetNextRefDesForUnits and
// areUnitsAvailable (eeschema/refdes_tracker.cpp) for a tracker that reuses designators, and SCH_SYMBOL::SetRef,
// SetUnitSelection, ClearAnnotation and SubReference (eeschema/sch_symbol.cpp).

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::common::KiidPath;
use crate::sch::connectivity::design::{ref_des_prefix, unit_sub_reference};
use crate::sch::field::FieldId;
use crate::sch::hierarchy::{Schematic, SheetPath, to_long};
use crate::sch::lib_symbol::{LibSymbol, PowerKind};
use crate::sch::screen::SchItem;
use crate::sch::refdes_tracker::RefDesTracker;
use crate::sch::std_sort;
use crate::sch::symbol::{Symbol, SymbolInstance};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnnotateScope {
    All,
    CurrentSheet,
    Selection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnnotateOrder {
    XPosition,
    YPosition,
    Unsorted,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnnotateAlgo {
    IncrementalByRef,
    SheetNumberX100,
    SheetNumberX1000,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SymbolFilter {
    NonPower,
    Power,
    All,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AnnotationSettings {
    pub subpart_id_separator: u32,
    pub subpart_first_id: u32,
    pub start_number: i32,
    pub sort_order: AnnotateOrder,
    pub method: AnnotateAlgo,
}

impl Default for AnnotationSettings {
    fn default() -> AnnotationSettings {
        AnnotationSettings {
            subpart_id_separator: 0,
            subpart_first_id: u32::from('A'),
            start_number: 0,
            sort_order: AnnotateOrder::XPosition,
            method: AnnotateAlgo::IncrementalByRef,
        }
    }
}

impl AnnotationSettings {
    pub fn from_project(get: impl Fn(&str) -> Option<i64>) -> AnnotationSettings {
        let ranged = |key: &str, default: i64, min: i64, max: i64| {
            get(key).filter(|value| (min..=max).contains(value)).unwrap_or(default)
        };
        let defaults = AnnotationSettings::default();
        AnnotationSettings {
            subpart_id_separator: ranged("schematic.subpart_id_separator", 0, 0, 126) as u32,
            subpart_first_id: ranged("schematic.subpart_first_id", i64::from(b'A'), i64::from(b'1'), i64::from(b'z')) as u32,
            start_number: get("schematic.annotate_start_num").and_then(|value| i32::try_from(value).ok()).unwrap_or(defaults.start_number),
            sort_order: match ranged("schematic.annotation.sort_order", 0, 0, 1) {
                1 => AnnotateOrder::YPosition,
                _ => AnnotateOrder::XPosition,
            },
            method: match ranged("schematic.annotation.method", 0, 0, 2) {
                1 => AnnotateAlgo::SheetNumberX100,
                2 => AnnotateAlgo::SheetNumberX1000,
                _ => AnnotateAlgo::IncrementalByRef,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LibPart {
    pub item_name: String,
    pub unit_count: i32,
    pub is_power: bool,
    pub unit_display_names: BTreeMap<i32, String>,
}

impl LibPart {
    pub fn new(symbol: &Symbol, lib: &LibSymbol) -> LibPart {
        LibPart {
            item_name: symbol.lib_id.item_name.clone(),
            unit_count: lib.unit_count,
            is_power: lib.power != PowerKind::Normal,
            unit_display_names: lib.unit_display_names.clone(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Reference {
    pub screen: usize,
    pub symbol: Kiid,
    pub sheet_path: KiidPath,
    pub reference: String,
    pub position: V2,
    pub unit: i32,
    pub value: String,
    pub is_new: bool,
    pub sheet_num: i32,
    pub num_ref: i32,
    pub num_ref_str: String,
    pub flag: bool,
    pub lib: Option<LibPart>,
}

pub fn symbol_ref(symbol: &Symbol, path: &KiidPath) -> String {
    let mut reference = symbol.instance(path).map(|instance| instance.reference.clone()).unwrap_or_default();
    if reference.is_empty() {
        reference = symbol.fields.iter().find(|field| field.id == FieldId::Reference).map(|field| field.text.text.clone()).unwrap_or_default();
    }
    if reference.is_empty() {
        reference = format!("{}?", symbol.prefix);
    }
    reference
}

pub fn ref_des_unannotated(source: &str) -> String {
    format!("{}?", ref_des_prefix(source))
}

pub fn set_ref(symbol: &mut Symbol, path: &KiidPath, reference: &str, current: bool) {
    match symbol.instances.iter_mut().find(|instance| &instance.path == path) {
        Some(instance) => instance.reference = reference.to_string(),
        None => add_hierarchical_reference(symbol, path, reference, symbol.unit),
    }
    if current {
        symbol.field_mut(FieldId::Reference).set_text(reference);
    }
    let prefix = ref_des_prefix(reference);
    symbol.prefix = if prefix.is_empty() { "U".to_string() } else { prefix.to_string() };
}

fn add_hierarchical_reference(symbol: &mut Symbol, path: &KiidPath, reference: &str, unit: i32) {
    let mut instance = SymbolInstance::new(path.clone());
    instance.reference = reference.to_string();
    instance.unit = unit;
    symbol.add_hierarchical_reference(instance);
}

pub fn set_unit_selection(symbol: &mut Symbol, path: &KiidPath, unit: i32) {
    match symbol.instances.iter_mut().find(|instance| &instance.path == path) {
        Some(instance) => instance.unit = unit,
        None => {
            let reference = ref_des_unannotated(&symbol.prefix);
            add_hierarchical_reference(symbol, path, &reference, unit);
        }
    }
}

pub fn clear_annotation(symbol: &mut Symbol, path: Option<&KiidPath>, reset_prefix: bool) {
    let prefix = symbol.prefix.clone();
    for instance in symbol.instances.iter_mut().filter(|instance| path.is_none_or(|path| &instance.path == path)) {
        instance.reference = if instance.reference.is_empty() || reset_prefix {
            ref_des_unannotated(&prefix)
        } else {
            ref_des_unannotated(&instance.reference)
        };
    }
    if path.is_none() {
        let field = symbol.field_mut(FieldId::Reference);
        let current = field.text.text.clone();
        let text = if current.is_empty() || reset_prefix { ref_des_unannotated(&prefix) } else { ref_des_unannotated(&current) };
        field.set_text(&text);
    }
}

pub fn sub_reference(lib: Option<&LibPart>, unit: i32, add_separator: bool, settings: &AnnotationSettings) -> String {
    let separator = if add_separator { settings.subpart_id_separator } else { 0 };
    unit_sub_reference(lib.map(|lib| &lib.unit_display_names), unit, separator, settings.subpart_first_id)
}

use crate::ctext::cmp_no_case;

fn sign(ordering: Ordering) -> i32 {
    match ordering {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }
}

impl Reference {
    pub fn new(screen: usize, symbol: &Symbol, lib: Option<&LibSymbol>, path: &KiidPath, sheet_num: i32) -> Reference {
        let value = symbol.fields.iter().find(|field| field.id == FieldId::Value).map(|field| field.text.text.clone()).unwrap_or_default();
        Reference {
            screen,
            symbol: symbol.uuid,
            sheet_path: path.clone(),
            reference: symbol_ref(symbol, path),
            position: symbol.position,
            unit: symbol.instance(path).map_or(symbol.unit, |instance| instance.unit),
            value: if value.is_empty() { "~".to_string() } else { value },
            is_new: false,
            sheet_num,
            num_ref: -1,
            num_ref_str: String::new(),
            flag: false,
            lib: lib.map(|lib| LibPart::new(symbol, lib)),
        }
    }

    pub fn unit_count(&self) -> i32 {
        self.lib.as_ref().map_or(0, |lib| lib.unit_count)
    }

    pub fn is_same_instance(&self, other: &Reference) -> bool {
        self.screen == other.screen && self.symbol == other.symbol && self.sheet_path == other.sheet_path
    }

    pub fn compare_ref(&self, other: &Reference) -> i32 {
        sign(cmp_no_case(&self.reference, &other.reference))
    }

    pub fn compare_value(&self, other: &Reference) -> i32 {
        sign(self.value.cmp(&other.value))
    }

    pub fn compare_lib_name(&self, other: &Reference) -> i32 {
        let name = |reference: &Reference| reference.lib.as_ref().map(|lib| lib.item_name.clone()).unwrap_or_default();
        sign(name(self).as_bytes().cmp(name(other).as_bytes()))
    }

    pub fn ref_number(&self) -> String {
        if self.num_ref < 0 { "?".to_string() } else { self.num_ref_str.clone() }
    }

    pub fn full_ref(&self, include_unit: bool, settings: &AnnotationSettings) -> String {
        let number = if self.num_ref_str.is_empty() { self.num_ref.to_string() } else { self.num_ref_str.clone() };
        if include_unit && self.unit_count() > 1 {
            format!("{}{number}{}", self.reference, sub_reference(self.lib.as_ref(), self.unit, true, settings))
        } else {
            format!("{}{number}", self.reference)
        }
    }

    fn format_ref_str(&self, number: i32) -> String {
        if self.lib.as_ref().is_some_and(|lib| lib.is_power) { format!("0{number}") } else { number.to_string() }
    }

    fn set_ref_num(&mut self, number: i32) {
        self.num_ref = number;
        self.num_ref_str = self.format_ref_str(number);
    }

    pub fn always_annotate(&self) -> bool {
        self.lib.as_ref().is_some_and(|lib| lib.is_power) || self.reference.starts_with('#')
    }

    pub fn split(&mut self) {
        let mut text: Vec<u8> = self.reference.as_bytes().to_vec();
        self.num_ref = -1;
        self.num_ref_str.clear();
        let Some(&last) = text.last() else {
            self.is_new = true;
            return;
        };
        if last == b'?' {
            self.is_new = true;
            text.pop();
            self.reference = String::from_utf8_lossy(&text).into_owned();
        } else if !last.is_ascii_digit() {
            self.is_new = true;
        } else {
            let mut ll = text.len() as isize - 1;
            while ll >= 0 {
                let c = text[ll as usize];
                if c <= b' ' || c.is_ascii_digit() {
                    ll -= 1;
                    continue;
                }
                let start = (ll + 1) as usize;
                if text[start].is_ascii_digit() {
                    self.num_ref = atoi(&text[start..]);
                }
                self.num_ref_str = String::from_utf8_lossy(&text[start..]).into_owned();
                text.truncate(start);
                break;
            }
            self.reference = String::from_utf8_lossy(&text).into_owned();
        }
    }

    pub fn is_split_needed(&self) -> bool {
        self.reference.as_bytes().last().is_some_and(|&last| last == b'?' || last.is_ascii_digit())
    }

    pub fn annotate(&mut self) {
        if self.num_ref < 0 {
            self.reference.push('?');
        } else {
            self.reference = format!("{}{}", self.reference, self.ref_number());
        }
    }

    pub fn apply(&self, symbol: &mut Symbol, current: bool) {
        set_ref(symbol, &self.sheet_path, &self.reference, current);
        symbol.unit = self.unit;
        set_unit_selection(symbol, &self.sheet_path, self.unit);
    }
}

pub(crate) fn atoi(digits: &[u8]) -> i32 {
    let mut value: i32 = 0;
    for &c in digits.iter().take_while(|c| c.is_ascii_digit()) {
        value = value.wrapping_mul(10).wrapping_add(i32::from(c - b'0'));
    }
    value
}

pub type MultiUnitMap = BTreeMap<String, Vec<Reference>>;

fn matches_filter(reference: &str, filter: SymbolFilter) -> bool {
    let power = reference.starts_with('#');
    match filter {
        SymbolFilter::Power => power,
        SymbolFilter::All => true,
        SymbolFilter::NonPower => !power,
    }
}

pub fn page_number_as_int(path: &SheetPath) -> i32 {
    to_long(&path.page_number).unwrap_or(path.virtual_page_number as i32)
}

pub fn append_symbol(list: &mut Vec<Reference>, schematic: &Schematic, sheet: &SheetPath, symbol: &Symbol, filter: SymbolFilter, force_orphans: bool) {
    if !matches_filter(&symbol_ref(symbol, &sheet.path), filter) {
        return;
    }
    let lib = schematic.screens[sheet.screen].screen.lib_symbols.get(&symbol.sch_symbol_library_name());
    if lib.is_some() || force_orphans {
        list.push(Reference::new(sheet.screen, symbol, lib, &sheet.path, page_number_as_int(sheet)));
    }
}

pub fn sheet_symbols(list: &mut Vec<Reference>, schematic: &Schematic, sheet: &SheetPath, filter: SymbolFilter, force_orphans: bool) {
    for item in &schematic.screens[sheet.screen].screen.items {
        if let SchItem::Symbol(symbol) = item {
            append_symbol(list, schematic, sheet, symbol, filter, force_orphans);
        }
    }
}

pub fn append_multi_unit_symbol(map: &mut MultiUnitMap, schematic: &Schematic, sheet: &SheetPath, symbol: &Symbol, filter: SymbolFilter) {
    if !matches_filter(&symbol_ref(symbol, &sheet.path), filter) {
        return;
    }
    let lib = schematic.screens[sheet.screen].screen.lib_symbols.get(&symbol.sch_symbol_library_name());
    let Some(lib) = lib.filter(|lib| lib.unit_count > 1) else { return };
    let reference = Reference::new(sheet.screen, symbol, Some(lib), &sheet.path, page_number_as_int(sheet));
    if reference.reference.ends_with('?') {
        return;
    }
    map.entry(reference.reference.clone()).or_default().push(reference);
}

pub fn sheet_multi_unit_symbols(map: &mut MultiUnitMap, schematic: &Schematic, sheet: &SheetPath, filter: SymbolFilter) {
    for item in &schematic.screens[sheet.screen].screen.items {
        if let SchItem::Symbol(symbol) = item {
            append_multi_unit_symbol(map, schematic, sheet, symbol, filter);
        }
    }
}

fn by_x_position(a: &Reference, b: &Reference) -> bool {
    let mut ii = a.compare_ref(b);
    if ii == 0 {
        ii = a.sheet_num.wrapping_sub(b.sheet_num);
    }
    if ii == 0 {
        ii = a.position.x.wrapping_sub(b.position.x);
    }
    if ii == 0 {
        ii = a.position.y.wrapping_sub(b.position.y);
    }
    if ii == 0 { a.symbol < b.symbol } else { ii < 0 }
}

fn by_y_position(a: &Reference, b: &Reference) -> bool {
    let mut ii = a.compare_ref(b);
    if ii == 0 {
        ii = a.sheet_num.wrapping_sub(b.sheet_num);
    }
    if ii == 0 {
        ii = a.position.y.wrapping_sub(b.position.y);
    }
    if ii == 0 {
        ii = a.position.x.wrapping_sub(b.position.x);
    }
    if ii == 0 { a.symbol < b.symbol } else { ii < 0 }
}

fn by_ref_and_value(a: &Reference, b: &Reference) -> bool {
    let mut ii = a.compare_ref(b);
    if ii == 0 {
        ii = a.compare_value(b);
    }
    if ii == 0 {
        ii = a.unit.wrapping_sub(b.unit);
    }
    if ii == 0 {
        ii = a.sheet_num.wrapping_sub(b.sheet_num);
    }
    if ii == 0 {
        ii = a.position.x.wrapping_sub(b.position.x);
    }
    if ii == 0 {
        ii = a.position.y.wrapping_sub(b.position.y);
    }
    if ii == 0 { a.symbol < b.symbol } else { ii < 0 }
}

pub fn sort_by_reference_only(list: &mut [Reference]) {
    std_sort::sort_by(list, |a, b| match crate::sch::lib_symbol::str_num_cmp(&a.reference, &b.reference).then(a.unit.cmp(&b.unit)) {
        Ordering::Equal => a.symbol < b.symbol,
        other => other.is_lt(),
    });
}

pub fn split_references(list: &mut [Reference]) {
    for reference in list {
        reference.split();
    }
}

pub fn remove_annotation(list: &mut [Reference]) {
    for reference in list {
        reference.is_new = true;
    }
}

pub fn update_annotation(list: &mut [Reference]) {
    for reference in list {
        reference.annotate();
    }
}

fn build_full_reference(item: &Reference, unit: Option<i32>) -> String {
    format!("{}{}..{}", item.reference, item.ref_number(), unit.unwrap_or(item.unit))
}

fn units_matching_ref(locked: &[Reference], target: &Reference) -> Vec<i32> {
    let mut units = vec![target.unit];
    for reference in locked {
        let mut reference = reference.clone();
        if reference.compare_value(target) != 0 || reference.compare_lib_name(target) != 0 {
            continue;
        }
        if reference.is_split_needed() {
            reference.split();
        }
        if reference.compare_ref(target) != 0 || reference.num_ref != target.num_ref {
            continue;
        }
        units.push(reference.unit);
    }
    units.sort_unstable();
    units.dedup();
    units
}

type PrefixIndex = HashMap<String, BTreeMap<i32, Vec<usize>>>;

fn prefix_key(reference: &Reference) -> String {
    reference.reference.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect()
}

fn index_references(list: &[Reference]) -> PrefixIndex {
    let mut index = PrefixIndex::new();
    for (at, reference) in list.iter().enumerate().filter(|(_, reference)| !reference.is_new) {
        index.entry(prefix_key(reference)).or_default().entry(reference.num_ref).or_default().push(at);
    }
    index
}

fn index_remove(index: &mut PrefixIndex, list: &[Reference], at: usize) {
    let Some(numbers) = index.get_mut(&prefix_key(&list[at])) else { return };
    if let Some(users) = numbers.get_mut(&list[at].num_ref) {
        users.retain(|&user| user != at);
        if users.is_empty() {
            numbers.remove(&list[at].num_ref);
        }
    }
}

fn index_insert(index: &mut PrefixIndex, list: &[Reference], at: usize) {
    index.entry(prefix_key(&list[at])).or_default().entry(list[at].num_ref).or_default().push(at);
}

fn find_first_unused_reference(index: &PrefixIndex, list: &[Reference], target: &Reference, min_value: i32, required_units: &[i32], tracker: &mut RefDesTracker) -> i32 {
    let empty = BTreeMap::new();
    let by_number = index.get(&prefix_key(target)).unwrap_or(&empty);
    let number = tracker.next_ref_des_for_units(target, by_number, list, required_units, min_value);
    #[cfg(debug_assertions)]
    {
        let mut scanned: BTreeMap<i32, Vec<usize>> = BTreeMap::new();
        for (at, reference) in list.iter().enumerate().filter(|(_, reference)| reference.compare_ref(target) == 0 && !reference.is_new) {
            scanned.entry(reference.num_ref).or_default().push(at);
        }
        let mut sorted = by_number.clone();
        sorted.values_mut().for_each(|users| users.sort_unstable());
        assert_eq!(sorted, scanned, "the maintained prefix index equals a scan of the list");
    }
    number
}

#[allow(clippy::too_many_arguments)]
pub fn annotate(
    list: &mut Vec<Reference>,
    use_sheet_num: bool,
    sheet_interval_id: i32,
    start_number: i32,
    locked_units: &MultiUnitMap,
    additional: &[Reference],
    start_at_current: bool,
    tracker: &mut RefDesTracker,
) -> bool {
    if list.is_empty() {
        return true;
    }
    let original_size = list.len();
    let mut in_use: BTreeSet<String> = BTreeSet::new();
    for additional_ref in additional {
        let mut additional_ref = additional_ref.clone();
        additional_ref.split();
        if !additional_ref.is_new {
            in_use.insert(build_full_reference(&additional_ref, None));
        }
        additional_ref.is_new = false;
        list.push(additional_ref);
    }
    let mut index = index_references(list);
    let mut first = 0;
    let mut min_ref_id = if use_sheet_num { list[first].sheet_num * sheet_interval_id + 1 } else { start_number.saturating_add(1) };
    for ii in 0..list.len() {
        if list[ii].flag {
            continue;
        }
        let locked_list: Option<&Vec<Reference>> =
            locked_units.values().find(|locked| locked.iter().any(|this_ref| this_ref.is_same_instance(&list[ii])));
        if list[first].compare_ref(&list[ii]) != 0 || (use_sheet_num && list[first].sheet_num != list[ii].sheet_num) {
            first = ii;
            min_ref_id = if use_sheet_num { list[ii].sheet_num * sheet_interval_id + 1 } else { start_number.saturating_add(1) };
        }
        if start_at_current && list[ii].num_ref > 0 {
            min_ref_id = list[ii].num_ref;
        }
        let Some(lib) = list[ii].lib.as_ref() else { return false };
        if lib.unit_count <= 1 {
            if list[ii].is_new {
                let number = find_first_unused_reference(&index, list, &list[ii], min_ref_id, &[], tracker);
                list[ii].set_ref_num(number);
                list[ii].is_new = false;
                index_insert(&mut index, list, ii);
            }
            list[ii].flag = true;
            continue;
        }
        if let Some(locked_list) = locked_list {
            let units = units_matching_ref(locked_list, &list[ii]);
            if list[ii].is_new {
                let number = find_first_unused_reference(&index, list, &list[ii], min_ref_id, &units, tracker);
                list[ii].set_ref_num(number);
                list[ii].is_new = false;
                list[ii].flag = true;
                index_insert(&mut index, list, ii);
            }
            for locked_ref in locked_list {
                if locked_ref.is_same_instance(&list[ii]) {
                    list[ii].unit = locked_ref.unit;
                    in_use.insert(build_full_reference(&list[ii], None));
                }
                if locked_ref.compare_value(&list[ii]) != 0 || locked_ref.compare_lib_name(&list[ii]) != 0 {
                    continue;
                }
                for jj in ii + 1..list.len() {
                    if !locked_ref.is_same_instance(&list[jj]) {
                        continue;
                    }
                    let candidate = build_full_reference(&list[ii], Some(locked_ref.unit));
                    if !in_use.contains(&candidate) {
                        let (num_ref, num_ref_str) = (list[ii].num_ref, list[ii].num_ref_str.clone());
                        if !list[jj].is_new {
                            index_remove(&mut index, list, jj);
                        }
                        let other = &mut list[jj];
                        other.num_ref = num_ref;
                        other.num_ref_str = num_ref_str;
                        other.is_new = false;
                        other.flag = true;
                        index_insert(&mut index, list, jj);
                        in_use.insert(candidate);
                        break;
                    }
                }
            }
        } else if list[ii].is_new {
            let units = [list[ii].unit];
            let number = find_first_unused_reference(&index, list, &list[ii], min_ref_id, &units, tracker);
            list[ii].set_ref_num(number);
            list[ii].is_new = false;
            list[ii].flag = true;
            index_insert(&mut index, list, ii);
        }
    }
    list.truncate(original_size);
    true
}

#[allow(clippy::too_many_arguments)]
pub fn annotate_by_options(
    list: &mut Vec<Reference>,
    order: AnnotateOrder,
    algo: AnnotateAlgo,
    start_number: i32,
    locked_units: &MultiUnitMap,
    additional: &[Reference],
    start_at_current: bool,
    tracker: &mut RefDesTracker,
) -> bool {
    match order {
        AnnotateOrder::YPosition => std_sort::sort_by(list, by_y_position),
        AnnotateOrder::XPosition | AnnotateOrder::Unsorted => std_sort::sort_by(list, by_x_position),
    }
    let (use_sheet_num, step, start_at_current) = match algo {
        AnnotateAlgo::IncrementalByRef => (false, 1, start_at_current),
        AnnotateAlgo::SheetNumberX100 => (true, 100, false),
        AnnotateAlgo::SheetNumberX1000 => (true, 1000, false),
    };
    annotate(list, use_sheet_num, step, start_number, locked_units, additional, start_at_current, tracker)
}

#[allow(clippy::too_many_arguments)]
pub fn reannotate_by_options(
    list: &mut Vec<Reference>,
    order: AnnotateOrder,
    algo: AnnotateAlgo,
    start_number: i32,
    additional: &[Reference],
    start_at_current: bool,
    symbol_refs: &dyn Fn(&Reference) -> String,
    sheet_numbers: Option<&dyn Fn(&KiidPath) -> Option<i32>>,
    tracker: &mut RefDesTracker,
) -> bool {
    split_references(list);
    let mut locked: MultiUnitMap = BTreeMap::new();
    for reference in list.iter_mut() {
        let full = symbol_refs(reference);
        if let Some(sheet_numbers) = sheet_numbers {
            match sheet_numbers(&reference.sheet_path) {
                Some(number) => reference.sheet_num = number,
                None => continue,
            }
        }
        if full.ends_with('?') {
            continue;
        }
        reference.is_new = true;
        locked.entry(full).or_default().push(reference.clone());
    }
    annotate_by_options(list, order, algo, start_number, &locked, additional, start_at_current, tracker)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnnotationErrorKind {
    Unannotated,
    ExtraUnits,
    DuplicateReference,
    DifferentUnitValue,
}

#[derive(Debug, Clone)]
pub struct AnnotationError {
    pub kind: AnnotationErrorKind,
    pub message: String,
    pub first: Reference,
    pub second: Option<Reference>,
}

pub fn check_annotation(list: &mut [Reference], settings: &AnnotationSettings) -> Vec<AnnotationError> {
    let mut errors = Vec::new();
    std_sort::sort_by(list, by_ref_and_value);
    split_references(list);
    let number_or_mark = |reference: &Reference| if reference.num_ref >= 0 { reference.num_ref_str.clone() } else { "?".to_string() };
    for reference in list.iter() {
        let unit_count = reference.unit_count();
        if reference.is_new {
            let tmp = number_or_mark(reference);
            let message = if reference.unit > 0 && reference.unit < 0x7FFF_FFFF && unit_count > 1 {
                format!("Item not annotated: {}{tmp} (unit {})", reference.reference, reference.unit)
            } else {
                format!("Item not annotated: {}{tmp}", reference.reference)
            };
            errors.push(AnnotationError { kind: AnnotationErrorKind::Unannotated, message, first: reference.clone(), second: None });
            break;
        }
        if unit_count.max(1) < reference.unit {
            let tmp = number_or_mark(reference);
            let message = format!(
                "Error: symbol {}{tmp}{} (unit {}) exceeds units defined ({unit_count})",
                reference.reference,
                sub_reference(reference.lib.as_ref(), reference.unit, true, settings),
                reference.unit
            );
            errors.push(AnnotationError { kind: AnnotationErrorKind::ExtraUnits, message, first: reference.clone(), second: None });
            break;
        }
    }
    for ii in 0..list.len().saturating_sub(1) {
        let (first, second) = (&list[ii], &list[ii + 1]);
        if first.compare_ref(second) != 0 || first.num_ref != second.num_ref {
            continue;
        }
        let sub = |reference: &Reference, unit: i32| sub_reference(reference.lib.as_ref(), unit, true, settings);
        let pair = |kind, message| AnnotationError { kind, message, first: first.clone(), second: Some(second.clone()) };
        if first.unit == second.unit {
            let suffix = if first.unit_count() > 1 { sub(first, first.unit) } else { String::new() };
            let message = format!("Duplicate items {}{}{suffix}\n", first.reference, number_or_mark(first));
            errors.push(pair(AnnotationErrorKind::DuplicateReference, message));
            continue;
        }
        if first.unit_count() != second.unit_count() {
            let message = format!(
                "Differing unit counts for item {}{}{} and {}{}{}\n",
                first.reference,
                number_or_mark(first),
                sub(first, first.unit),
                second.reference,
                number_or_mark(second),
                sub(first, second.unit)
            );
            errors.push(pair(AnnotationErrorKind::DuplicateReference, message));
            continue;
        }
        if first.compare_value(second) != 0 {
            let message = format!(
                "Different values for {}{}{} ({}) and {}{}{} ({})",
                first.reference,
                first.num_ref,
                sub(first, first.unit),
                first.value,
                second.reference,
                second.num_ref,
                sub(first, second.unit),
                second.value
            );
            errors.push(pair(AnnotationErrorKind::DifferentUnitValue, message));
        }
    }
    errors
}

#[cfg(test)]
mod tests;
