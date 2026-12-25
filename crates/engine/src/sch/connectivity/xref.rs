// Port of KiCad 10.0.8 eeschema/schematic.cpp (ResolveCrossReference) and the pin functions of SCH_SYMBOL::ResolveTextVar in eeschema/sch_symbol.cpp.

use std::collections::HashMap;

use crate::kiid::Kiid;
use crate::sch::lib_symbol::{LibItem, LibSymbol, Pin};
use crate::sch::netlist::xml::lib_pins;
use crate::sch::screen::SchItem;
use crate::sch::symbol::{Symbol, SymbolPin};

use super::design::Design;
use super::graph::ConnectionGraph;
use super::items::ItemType;
use super::netclass::NetClasses;

pub(in crate::sch) const PIN_FUNCTIONS: [&str; 9] = [
    "SHORT_NET_NAME(",
    "NET_NAME(",
    "NET_CLASS(",
    "PIN_NAME(",
    "PIN_BASE_NAME(",
    "PIN_ALT_LIST(",
    "REFERENCE(",
    "SHORT_REFERENCE(",
    "UNIT(",
];

#[derive(Debug, Clone)]
pub struct PinNet {
    pub net: String,
    pub local_name: String,
    pub net_class_name: String,
}

pub type PinNets = HashMap<(usize, Kiid), PinNet>;

pub fn pin_nets(design: &Design, graph: &ConnectionGraph, net_classes: &NetClasses) -> PinNets {
    let mut class_names: HashMap<String, String> = HashMap::new();
    let mut pins = PinNets::new();
    for (sheet, info) in design.sheets.iter().enumerate() {
        let screen = design.screen(info.screen);
        for (id, item) in graph.table.items.iter().enumerate() {
            if item.screen != info.screen || item.ty != ItemType::Pin {
                continue;
            }
            let SchItem::Symbol(symbol) = &screen.items[item.index] else { continue };
            let Some(connection) = graph.connection(id, sheet) else { continue };
            let net = graph.conns.name(connection, false).to_string();
            let net_class_name = class_names.entry(net.clone()).or_insert_with(|| net_classes.effective_constituents(&net).join(",")).clone();
            let local_name = graph.conns.get(connection).local_name.to_string();
            pins.insert((sheet, symbol.pins[item.sub].uuid), PinNet { net, local_name, net_class_name });
        }
    }
    pins
}

pub(in crate::sch) fn alt_list(pin: &Pin) -> String {
    pin.alternates.keys().cloned().collect::<Vec<_>>().join(", ")
}

pub(in crate::sch) fn instance_lib_pin<'l>(pin: &SymbolPin, lib: Option<&'l LibSymbol>) -> Option<&'l Pin> {
    match pin.lib_pin.and_then(|index| lib?.items.get(index)) {
        Some(LibItem::Pin(lib_pin)) => Some(lib_pin),
        _ => None,
    }
}

pub(in crate::sch) fn shown_pin_name(pin: &SymbolPin) -> String {
    if pin.alt.is_empty() { pin.base_name.clone() } else { pin.alt.clone() }
}

pub(in crate::sch) fn net_function(function: &str, net: &str, local_name: &str, net_class_name: &str) -> String {
    if function.starts_with("SHORT_NET_NAME") {
        if local_name.to_lowercase().starts_with("unconnected") { "NC" } else { local_name }
    } else if function.starts_with("NET_NAME") {
        net
    } else {
        net_class_name
    }
    .to_string()
}

impl Design<'_> {
    pub fn set_pin_nets(&self, pins: PinNets) {
        let _ = self.pin_nets.set(pins);
    }

    fn resolve_item(&self, uuid: Kiid) -> Option<(usize, Option<(usize, usize)>)> {
        for (sheet, info) in self.sheets.iter().enumerate() {
            for (index, item) in self.screen(info.screen).items.iter().enumerate() {
                if item.uuid() == uuid {
                    return Some((sheet, Some((info.screen, index))));
                }
                if item.has_child(uuid) {
                    return Some((sheet, None));
                }
            }
        }
        None
    }

    pub(super) fn resolve_cross_reference(&self, token: &mut String, depth: i32) -> bool {
        let Some((reference, remainder)) = token.split_once(':').map(|(a, b)| (a.to_string(), b.to_string())) else { return false };
        let path: Vec<Option<Kiid>> = reference.split('/').filter(|step| !step.is_empty()).map(Kiid::parse).collect();
        let found = path.last().copied().flatten().and_then(|uuid| self.resolve_item(uuid));
        let mut sheet = found.map(|(sheet, _)| sheet);
        if path.len() > 1 {
            let parent: Option<Vec<Kiid>> = path[..path.len() - 1].iter().copied().collect();
            if let Some(index) = parent.and_then(|parent| self.sheets.iter().position(|info| info.path.0 == parent)) {
                sheet = Some(index);
            }
        }
        let (field_name, variant_name) = remainder.split_once(':').unwrap_or((remainder.as_str(), ""));
        let Some((_, located)) = found else {
            *token = self.resolve_reference_designator(&reference, field_name, variant_name, depth);
            return true;
        };
        let Some((screen, index)) = located else {
            *token = format!("<Unknown reference: {reference}>");
            return true;
        };
        let sheet = sheet.expect("a resolved item has a sheet");
        match &self.screen(screen).items[index] {
            SchItem::Symbol(symbol) => {
                *token = self.cross_referenced_field(screen, symbol, sheet, field_name, variant_name, depth);
                true
            }
            SchItem::Sheet(_) => {
                let has_vars = remainder.contains("${") || remainder.contains("@{");
                let Some(child) = self.child_sheet(sheet, (screen, index)) else { return false };
                let mut remainder = remainder.clone();
                if self.resolve_path_var(child, &mut remainder, depth + 1) {
                    *token = remainder;
                }
                !has_vars
            }
            _ => {
                *token = format!("<Unknown reference: {reference}>");
                true
            }
        }
    }

    fn cross_referenced_field(&self, screen: usize, symbol: &Symbol, sheet: usize, field_name: &str, variant_name: &str, depth: i32) -> String {
        let mut field = field_name.to_string();
        if self.resolve_symbol_var_in_variant(screen, symbol, sheet, &mut field, variant_name, depth + 1) {
            field
        } else {
            format!("<Unresolved: {}:{field}>", self.symbol_ref(screen, symbol, sheet, false))
        }
    }

    fn resolve_reference_designator(&self, reference: &str, field_name: &str, variant_name: &str, depth: i32) -> String {
        let mut found = None;
        'sheets: for (sheet, info) in self.sheets.iter().enumerate() {
            for item in &self.screen(info.screen).items {
                let SchItem::Symbol(symbol) = item else { continue };
                if self.lib_symbol(info.screen, symbol).is_none() {
                    continue;
                }
                let symbol_ref = self.symbol_ref(info.screen, symbol, sheet, false);
                if symbol_ref == reference {
                    found = Some((sheet, symbol));
                    break 'sheets;
                }
                let mut rest = symbol_ref.strip_prefix(reference).unwrap_or("").chars();
                if rest.next().is_some_and(|last| last.is_ascii_uppercase()) && rest.next().is_none() {
                    found = Some((sheet, symbol));
                }
            }
        }
        match found {
            Some((sheet, symbol)) => self.cross_referenced_field(self.sheets[sheet].screen, symbol, sheet, field_name, variant_name, depth),
            None => format!("<Unresolved: {reference}>"),
        }
    }

    fn sheet_pins<'s>(&self, screen: usize, symbol: &'s Symbol, sheet: usize) -> Vec<&'s SymbolPin> {
        let lib = self.lib_symbol(screen, symbol);
        let unit = self.unit_selection(symbol, sheet);
        symbol
            .pins
            .iter()
            .filter(|pin| {
                let pin_unit = instance_lib_pin(pin, lib).map_or(symbol.unit, |lib_pin| lib_pin.unit);
                !(unit != 0 && pin_unit != 0 && pin_unit != unit)
            })
            .collect()
    }

    fn pin_net_function(&self, function: &str, pin: &SymbolPin, sheet: usize) -> String {
        let Some(info) = self.pin_nets.get().and_then(|pins| pins.get(&(sheet, pin.uuid))) else { return String::new() };
        net_function(function, &info.net, &info.local_name, &info.net_class_name)
    }

    pub(super) fn pin_function(&self, screen: usize, symbol: &Symbol, sheet: usize, token: &str) -> Option<String> {
        if !PIN_FUNCTIONS.iter().any(|function| token.starts_with(function)) {
            return None;
        }
        let after = token.split_once('(').map_or("", |(_, after)| after);
        let number = after.rfind(')').map_or("", |end| &after[..end]);
        let lib = self.lib_symbol(screen, symbol);
        let all_lib_pins = lib.map(|lib| lib_pins(lib, 0)).unwrap_or_default();
        if ["REFERENCE(", "SHORT_REFERENCE(", "UNIT("].iter().any(|function| token.starts_with(function)) {
            let Some(pin) = all_lib_pins.iter().find(|pin| pin.number == number) else {
                return Some(format!("<Unresolved: pin {number}>"));
            };
            let sub_reference = || if pin.unit > 0 { self.sub_reference(screen, symbol, pin.unit, false) } else { String::new() };
            return Some(if token.starts_with("REFERENCE(") {
                self.symbol_ref(screen, symbol, sheet, false) + &sub_reference()
            } else if token.starts_with("SHORT_REFERENCE(") {
                self.symbol_ref(screen, symbol, sheet, false)
            } else {
                sub_reference()
            });
        }
        if let Some(pin) = self.sheet_pins(screen, symbol, sheet).into_iter().find(|pin| pin.number == number) {
            let lib_pin = instance_lib_pin(pin, lib);
            return Some(if token.starts_with("PIN_NAME") {
                shown_pin_name(pin)
            } else if token.starts_with("PIN_BASE_NAME") {
                pin.base_name.clone()
            } else if token.starts_with("PIN_ALT_LIST") {
                lib_pin.map(alt_list).unwrap_or_default()
            } else {
                self.pin_net_function(token, pin, sheet)
            });
        }
        let Some(lib_pin) = all_lib_pins.iter().find(|pin| pin.number == number) else {
            return Some(format!("<Unresolved: pin {number}>"));
        };
        if token.starts_with("PIN_BASE_NAME") {
            return Some(lib_pin.name.clone());
        }
        if token.starts_with("PIN_ALT_LIST") {
            return Some(alt_list(lib_pin));
        }
        let reference = self.symbol_ref(screen, symbol, sheet, false);
        let target = self.sheets.iter().enumerate().find_map(|(index, info)| {
            self.screen(info.screen).items.iter().find_map(|item| match item {
                SchItem::Symbol(other) if self.symbol_ref(info.screen, other, index, false) == reference && self.unit_selection(other, index) == lib_pin.unit => Some((index, info.screen, other)),
                _ => None,
            })
        });
        let Some((index, other_screen, other)) = target else {
            return Some(format!("<Unit {} not placed>", self.sub_reference(screen, symbol, lib_pin.unit, false)));
        };
        let Some(pin) = self.sheet_pins(other_screen, other, index).into_iter().find(|pin| pin.number == number) else { return Some(String::new()) };
        Some(if token.starts_with("PIN_NAME") { shown_pin_name(pin) } else { self.pin_net_function(token, pin, index) })
    }
}
