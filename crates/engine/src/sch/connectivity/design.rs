// Port of KiCad 10.0.8 eeschema/sch_sheet_path.cpp (Path, PathAsString, PathHumanReadable, the exclusion flags) and
// the per-instance accessors of eeschema/sch_symbol.cpp (GetRef, SubReference, GetUnitSelection, GetValue).

use std::collections::BTreeMap;

use crate::kiid::Kiid;
use crate::sch::common::KiidPath;
use crate::sch::field::FieldId;
use crate::sch::hierarchy::Schematic;
use crate::sch::lib_symbol::{LibSymbol, PowerKind};
use crate::sch::screen::{SchItem, Screen};
use crate::sch::sheet::Sheet;
use crate::sch::symbol::Symbol;

use super::connection::escape_net_name;

#[derive(Debug, Clone)]
pub struct SheetInfo {
    pub path: KiidPath,
    pub screen: usize,
    pub top: usize,
    pub chain: Vec<(usize, usize)>,
    pub page_number: String,
}

pub struct Design<'a> {
    pub schematic: &'a Schematic,
    pub sheets: Vec<SheetInfo>,
    pub top_names: Vec<String>,
    pub text_vars: BTreeMap<String, String>,
    pub subpart_id_separator: u32,
    pub subpart_first_id: u32,
    pub pin_nets: std::sync::OnceLock<super::xref::PinNets>,
    lib_names: std::sync::OnceLock<std::collections::HashMap<(usize, usize), String>>,
}

impl<'a> Design<'a> {
    pub fn new(schematic: &'a Schematic, top_names: Vec<String>, text_vars: BTreeMap<String, String>) -> Design<'a> {
        let sheets = schematic
            .hierarchy
            .iter()
            .map(|entry| {
                let top = schematic.top_levels.iter().position(|t| Some(&t.uuid) == entry.path.0.first()).unwrap_or(0);
                let mut screen = schematic.top_levels[top].screen;
                let mut chain = Vec::new();
                for uuid in entry.path.0.iter().skip(1) {
                    let found = schematic.screens[screen]
                        .screen
                        .items
                        .iter()
                        .enumerate()
                        .filter(|(_, item)| matches!(item, SchItem::Sheet(_)))
                        .enumerate()
                        .find(|(_, (_, item))| item.uuid() == *uuid);
                    let Some((k, (index, _))) = found else { break };
                    chain.push((screen, index));
                    screen = schematic.sheet_screens[screen][k];
                }
                SheetInfo { path: entry.path.clone(), screen: entry.screen, top, chain, page_number: entry.page_number.clone() }
            })
            .collect();
        Design { schematic, sheets, top_names, text_vars, subpart_id_separator: 0, subpart_first_id: 'A' as u32, pin_nets: std::sync::OnceLock::new(), lib_names: std::sync::OnceLock::new() }
    }

    pub fn screen(&self, screen: usize) -> &'a Screen {
        &self.schematic.screens[screen].screen
    }

    pub fn sheet_screen(&self, sheet: usize) -> &'a Screen {
        self.screen(self.sheets[sheet].screen)
    }

    pub fn symbol(&self, screen: usize, index: usize) -> &'a Symbol {
        match &self.screen(screen).items[index] {
            SchItem::Symbol(symbol) => symbol,
            _ => panic!("item {index} of screen {screen} is a symbol"),
        }
    }

    pub fn sheet_item(&self, screen: usize, index: usize) -> &'a Sheet {
        match &self.screen(screen).items[index] {
            SchItem::Sheet(sheet) => sheet,
            _ => panic!("item {index} of screen {screen} is a sheet"),
        }
    }

    pub fn last_sheet(&self, sheet: usize) -> Option<&'a Sheet> {
        self.sheets[sheet].chain.last().map(|&(screen, index)| self.sheet_item(screen, index))
    }

    pub fn last_uuid(&self, sheet: usize) -> Kiid {
        *self.sheets[sheet].path.0.last().expect("a sheet path is never empty")
    }

    pub fn child_sheet(&self, sheet: usize, sheet_item: (usize, usize)) -> Option<usize> {
        let uuid = self.sheet_item(sheet_item.0, sheet_item.1).uuid;
        let parent = &self.sheets[sheet].path.0;
        self.sheets.iter().position(|s| s.path.0.len() == parent.len() + 1 && s.path.0.starts_with(parent) && s.path.0.last() == Some(&uuid))
    }

    pub fn parent_sheet(&self, sheet: usize) -> Option<usize> {
        let path = &self.sheets[sheet].path.0;
        let parent = &path[..path.len().checked_sub(1)?];
        self.sheets.iter().position(|s| s.path.0 == parent)
    }

    pub fn lib_symbol(&self, screen: usize, symbol: &Symbol) -> Option<&'a LibSymbol> {
        let names = self.lib_names.get_or_init(|| {
            let symbols = self.schematic.screens.iter().enumerate().flat_map(|(index, loaded)| loaded.screen.items.iter().map(move |item| (index, item)));
            symbols
                .filter_map(|(index, item)| match item {
                    SchItem::Symbol(symbol) => Some(((index, std::ptr::from_ref::<Symbol>(symbol).addr()), symbol.sch_symbol_library_name())),
                    _ => None,
                })
                .collect()
        });
        let libs = &self.screen(screen).lib_symbols;
        match names.get(&(screen, std::ptr::from_ref(symbol).addr())) {
            Some(name) => libs.get(name),
            None => libs.get(&symbol.sch_symbol_library_name()),
        }
    }

    pub fn sheet_name(&self, sheet: usize, level: usize) -> String {
        if level == 0 {
            return self.top_names.get(self.sheets[sheet].top).cloned().unwrap_or_default();
        }
        let (screen, index) = self.sheets[sheet].chain[level - 1];
        self.field_shown_text(self.sheet_item(screen, index).name(), sheet)
    }

    pub fn path_human_readable(&self, sheet: usize, strip_trailing_separator: bool, escape_sheet_names: bool) -> String {
        let mut s = String::from("/");
        let levels = self.sheets[sheet].path.0.len();
        let start = if self.schematic.top_levels.len() > 1 { 0 } else { 1 };
        for level in start..levels {
            let name = self.sheet_name(sheet, level);
            s.push_str(&if escape_sheet_names { escape_net_name(&name) } else { name });
            s.push('/');
        }
        if strip_trailing_separator && s.ends_with('/') {
            s.pop();
        }
        s
    }

    pub fn path_human_readable_with_file_name(&self, sheet: usize) -> String {
        let file = &self.schematic.screens[self.schematic.top_levels[self.sheets[sheet].top].screen].file;
        let mut s = file.file_stem().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        s.push('/');
        for level in 1..self.sheets[sheet].path.0.len() {
            s.push_str(&self.sheet_name(sheet, level));
            s.push('/');
        }
        s
    }

    pub fn path_as_string(&self, sheet: usize) -> String {
        let mut s = String::from("/");
        for uuid in self.sheets[sheet].path.0.iter().skip(1) {
            s.push_str(&uuid.to_string());
            s.push('/');
        }
        s
    }

    fn sheets_on_path(&self, sheet: usize) -> impl Iterator<Item = &'a Sheet> + '_ {
        self.sheets[sheet].chain.iter().map(|&(screen, index)| self.sheet_item(screen, index))
    }

    pub fn excluded_from_board(&self, sheet: usize) -> bool {
        self.sheets_on_path(sheet).any(|s| s.excluded_from_board)
    }

    pub fn excluded_from_bom(&self, sheet: usize) -> bool {
        self.sheets_on_path(sheet).any(|s| s.excluded_from_bom)
    }

    pub fn excluded_from_sim(&self, sheet: usize) -> bool {
        self.sheets_on_path(sheet).any(|s| s.excluded_from_sim)
    }

    pub fn excluded_from_sim_below(&self, sheet: usize, depth: usize) -> bool {
        self.sheets_on_path(sheet).skip(depth.saturating_sub(1)).any(|s| s.excluded_from_sim)
    }

    pub fn dnp(&self, sheet: usize) -> bool {
        self.sheets_on_path(sheet).any(|s| s.dnp)
    }

    pub fn unit_selection(&self, symbol: &Symbol, sheet: usize) -> i32 {
        symbol.instance(&self.sheets[sheet].path).map_or(symbol.unit, |instance| instance.unit)
    }

    pub fn symbol_ref(&self, screen: usize, symbol: &Symbol, sheet: usize, include_unit: bool) -> String {
        let mut sub_ref = String::new();
        let mut reference = String::new();
        if let Some(instance) = symbol.instance(&self.sheets[sheet].path) {
            reference = instance.reference.clone();
            sub_ref = self.sub_reference(screen, symbol, instance.unit, true);
        }
        if reference.is_empty() {
            reference = symbol.fields.iter().find(|f| f.id == FieldId::Reference).map(|f| f.text.text.clone()).unwrap_or_default();
        }
        if reference.is_empty() {
            reference = format!("{}?", ref_des_prefix(&symbol.prefix));
        }
        if include_unit && self.lib_symbol(screen, symbol).is_some_and(|lib| lib.unit_count > 1) {
            reference.push_str(&sub_ref);
        }
        reference
    }

    pub fn sub_reference(&self, screen: usize, symbol: &Symbol, unit: i32, add_separator: bool) -> String {
        let separator = if add_separator { self.subpart_id_separator } else { 0 };
        unit_sub_reference(self.lib_symbol(screen, symbol).map(|lib| &lib.unit_display_names), unit, separator, self.subpart_first_id)
    }

    pub fn symbol_value(&self, screen: usize, symbol: &Symbol, sheet: usize) -> String {
        let value = symbol.fields.iter().find(|f| f.id == FieldId::Value).map(|f| f.text.text.as_str()).unwrap_or("");
        self.symbol_text(screen, symbol, value, sheet, 0)
    }

    pub fn is_global_power(lib: Option<&LibSymbol>) -> bool {
        lib.is_some_and(|lib| lib.power == PowerKind::Global)
    }

    pub fn is_local_power(lib: Option<&LibSymbol>) -> bool {
        lib.is_some_and(|lib| lib.power == PowerKind::Local)
    }
}

pub fn unit_sub_reference(display_names: Option<&BTreeMap<i32, String>>, unit: i32, separator: u32, first_id: u32) -> String {
    let display_name = display_names.and_then(|names| names.get(&unit)).filter(|name| !name.is_empty());
    if display_name.is_none() && unit < 1 {
        return String::new();
    }
    let mut sub = String::new();
    if separator != 0 {
        sub.extend(char::from_u32(separator));
    }
    match display_name {
        Some(name) => sub.push_str(name),
        None if (u32::from('0')..=u32::from('9')).contains(&first_id) => sub.push_str(&unit.to_string()),
        None => sub.push_str(&letter_sub_reference(unit, first_id)),
    }
    sub
}

pub fn letter_sub_reference(unit: i32, initial: u32) -> String {
    let mut unit = unit;
    let mut suffix = String::new();
    loop {
        let u = (unit - 1).rem_euclid(26);
        suffix.insert(0, char::from_u32(initial + u as u32).unwrap_or('?'));
        unit = (unit - u) / 26;
        if unit <= 0 {
            break;
        }
    }
    suffix
}

pub fn ref_des_prefix(reference: &str) -> &str {
    reference.trim_end_matches(|c: char| c == '?' || c.is_ascii_digit())
}
