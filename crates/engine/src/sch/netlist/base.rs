// Port of KiCad 10.0.8 eeschema/netlist_exporters/netlist_exporter_base.cpp.

use std::collections::HashSet;

use crate::sch::connectivity::graph::wx_less;
use crate::sch::connectivity::items::{ItemType, expand_stacked_pin_notation, symbol_pins};
use crate::sch::field::{Field, FieldId};
use crate::sch::lib_symbol::{LibSymbol, PowerKind, str_num_cmp_ignore_case};
use crate::sch::screen::SchItem;
use crate::sch::std_sort;
use crate::sch::symbol::Symbol;

use super::Netlist;

pub type SymbolRef<'a> = (usize, usize, &'a Symbol);

pub struct PinInfo {
    pub num: String,
    pub net_name: String,
}

pub fn field_text(symbol: &Symbol, id: FieldId) -> &str {
    symbol.fields.iter().find(|f| f.id == id).map_or("", |f| f.text.text.as_str())
}

impl<'a> Netlist<'a> {
    pub fn sheet_symbols(&self, sheet: usize) -> Vec<SymbolRef<'a>> {
        let d = self.design;
        let screen = d.sheets[sheet].screen;
        let items = &d.screen(screen).items;
        self.graph.item_orders[screen]
            .iter()
            .filter_map(|&index| match &items[index] {
                SchItem::Symbol(symbol) => Some((screen, index, symbol)),
                _ => None,
            })
            .collect()
    }

    pub fn sheet_symbols_by_uuid(&self, sheet: usize) -> Vec<SymbolRef<'a>> {
        let mut symbols = self.sheet_symbols(sheet);
        std_sort::sort_by(&mut symbols, |a, b| a.2.uuid < b.2.uuid);
        symbols
    }

    pub fn reference(&self, (screen, _, symbol): SymbolRef<'a>, sheet: usize) -> String {
        self.design.symbol_ref(screen, symbol, sheet, false)
    }

    pub fn text_in_variant(&self, symbol: &'a Symbol, field: &'a Field, sheet: usize) -> &'a str {
        let schematic = self.design.schematic;
        let current = schematic.variants.get_current_variant();
        let kicad11 = schematic.screens.iter().any(|loaded| loaded.screen.kicad11.is_some());
        let variant = (kicad11 && !current.is_empty()).then(|| symbol.instance(&self.design.sheets[sheet].path)?.variants.get(current)).flatten();
        variant.and_then(|variant| variant.field(&field.display_name())).unwrap_or(&field.text.text)
    }

    pub fn field_in_variant(&self, symbol: &'a Symbol, id: FieldId, sheet: usize) -> &'a str {
        symbol.fields.iter().find(|field| field.id == id).map_or("", |field| self.text_in_variant(symbol, field, sheet))
    }

    pub fn footprint(&self, (screen, _, symbol): SymbolRef<'a>, sheet: usize) -> String {
        self.design.symbol_text(screen, symbol, self.field_in_variant(symbol, FieldId::Footprint, sheet), sheet, 0)
    }

    pub fn value(&self, (screen, _, symbol): SymbolRef<'a>, sheet: usize) -> String {
        self.design.symbol_text(screen, symbol, self.field_in_variant(symbol, FieldId::Value, sheet), sheet, 0)
    }

    pub fn pad_numbers(&self, s: SymbolRef<'a>, sheet: usize, pin_number: &str, board: bool) -> Vec<String> {
        match &self.footprint_pads {
            Some(pads) => pads.resolve(&self.footprint(s, sheet), pin_number),
            None => expand_stacked_pin_notation(&self.pad_name(s.0, s.2, sheet, pin_number.to_owned(), board)).0,
        }
    }

    pub fn find_next_symbol(&self, references_found: &mut HashSet<String>, s: SymbolRef<'a>, sheet: usize) -> Option<&'a LibSymbol> {
        let reference = self.reference(s, sheet);
        if reference.starts_with('#') {
            return None;
        }
        let (screen, _, symbol) = s;
        let lib = self.design.screen(screen).lib_symbols.get(&symbol.sch_symbol_library_name())?;
        if lib.unit_count > 1 && !references_found.insert(reference) {
            return None;
        }
        Some(lib)
    }

    pub fn create_pin_list(&self, s: SymbolRef<'a>, sheet: usize) -> Vec<PinInfo> {
        let reference = self.reference(s, sheet);
        let Some(lib) = self.design.lib_symbol(s.0, s.2) else { return Vec::new() };
        if reference.starts_with('#') || lib.power != PowerKind::Normal {
            return Vec::new();
        }
        let mut pins = Vec::new();
        if lib.unit_count > 1 {
            for other_sheet in self.hierarchy() {
                for s2 in self.sheet_symbols(other_sheet) {
                    if self.reference(s2, other_sheet).eq_ignore_ascii_case(&reference) {
                        self.push_pins(&mut pins, s2, other_sheet);
                    }
                }
            }
        } else {
            self.push_pins(&mut pins, s, sheet);
        }
        std_sort::sort_by(&mut pins, |a, b| str_num_cmp_ignore_case(&a.num, &b.num).is_lt());
        erase_duplicate_pins(&mut pins);
        pins
    }

    pub fn sorted_net_pins(&self, net_name: impl Fn(&str) -> String, keep: impl Fn(&Symbol) -> bool, pads: bool) -> Vec<(String, Vec<(String, String)>)> {
        let graph = &self.graph;
        let d = self.design;
        let mut all_nets = Vec::new();
        for ((name, _), subgraphs) in graph.net_map.iter() {
            let mut sorted_items: Vec<(String, String)> = Vec::new();
            for &sg in subgraphs {
                let sheet = graph.subgraphs[sg].sheet;
                for &item in &graph.subgraphs[sg].items {
                    let g = graph.item(item);
                    if g.ty != ItemType::Pin {
                        continue;
                    }
                    let symbol = d.symbol(g.screen, g.index);
                    if keep(symbol) {
                        let number = g.pin.as_ref().expect("a pin item has pin data").number.clone();
                        let number = if pads { self.pad_name(g.screen, symbol, sheet, number, false) } else { number };
                        sorted_items.push((d.symbol_ref(g.screen, symbol, sheet, false), number));
                    }
                }
            }
            std_sort::sort_by(&mut sorted_items, |a, b| if a.0 == b.0 { wx_less(&a.1, &b.1) } else { wx_less(&a.0, &b.0) });
            sorted_items.dedup();
            all_nets.push((net_name(name), sorted_items));
        }
        std_sort::sort_by(&mut all_nets, |a, b| wx_less(&a.0, &b.0));
        all_nets
    }

    pub fn pad_name(&self, screen: usize, symbol: &'a Symbol, sheet: usize, number: String, board: bool) -> String {
        if self.pin_maps.is_empty() {
            return number;
        }
        let field = if board { field_text(symbol, FieldId::Footprint) } else { self.field_in_variant(symbol, FieldId::Footprint, sheet) };
        let footprint = self.design.symbol_text(screen, symbol, field, sheet, 0);
        self.pin_maps.get(screen, &symbol.sch_symbol_library_name(), &footprint).and_then(|map| map.get(&number)).cloned().unwrap_or(number)
    }

    fn push_pins(&self, pins: &mut Vec<PinInfo>, (screen, index, symbol): SymbolRef<'a>, sheet: usize) {
        let graph = &self.graph;
        for id in symbol_pins(&graph.table, self.design, screen, index, symbol, sheet) {
            let Some(conn) = graph.connection(id, sheet) else { continue };
            let net_name = graph.conns.name(conn, false);
            for num in self.pad_numbers((screen, index, symbol), sheet, &graph.item(id).pin.as_ref().expect("a pin item has pin data").number, false) {
                pins.push(PinInfo { num, net_name: net_name.to_string() });
            }
        }
    }
}

fn erase_duplicate_pins(pins: &mut [PinInfo]) {
    let is_auto_generated = |name: &str| name.starts_with("unconnected-(") || name.starts_with("Net-(");
    for ii in 0..pins.len() {
        if pins[ii].num.is_empty() {
            continue;
        }
        let mut best = ii;
        for jj in ii + 1..pins.len() {
            if pins[jj].num.is_empty() {
                continue;
            }
            if pins[best].num != pins[jj].num {
                break;
            }
            if is_auto_generated(&pins[best].net_name) && !is_auto_generated(&pins[jj].net_name) {
                pins[best].num.clear();
                best = jj;
            } else {
                pins[jj].num.clear();
            }
        }
    }
}
