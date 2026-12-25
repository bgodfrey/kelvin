// Port of KiCad 10.0.8 eeschema/schematic.cpp (ResolveCrossReference), the pin functions of SCH_SYMBOL::ResolveTextVar
// in eeschema/sch_symbol.cpp, eeschema/sch_sheet_path.cpp (SCH_SHEET_LIST::ResolveItem, SCH_SHEET_PATH::ResolveItem,
// GetExcludedFromBOM, GetExcludedFromBoard, GetExcludedFromSim, GetDNP) and eeschema/sch_item.cpp
// (ResolveExcludedFromBOM, ResolveExcludedFromBoard, ResolveExcludedFromSim, ResolveDNP).

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::bbox::symbol_body_bbox;
use crate::sch::connectivity::xref::{PIN_FUNCTIONS, alt_list, instance_lib_pin, net_function, shown_pin_name};
use crate::sch::connectivity::rule_area::{RuleArea, screen_rule_areas};
use crate::sch::label::Label;
use crate::sch::lib_symbol::LibSymbol;
use crate::sch::netlist::xml::lib_pins;
use crate::sch::screen::SchItem;
use crate::sch::sheet::Sheet;
use crate::sch::symbol::{Symbol, SymbolPin, Variant};

use super::PlotContext;

#[derive(Clone, Copy)]
pub enum Attribute {
    ExcludedFromBom,
    ExcludedFromBoard,
    ExcludedFromSim,
    Dnp,
}

impl Attribute {
    pub fn of_token(token: &str) -> Option<Attribute> {
        match token {
            "EXCLUDE_FROM_BOM" => Some(Attribute::ExcludedFromBom),
            "EXCLUDE_FROM_BOARD" => Some(Attribute::ExcludedFromBoard),
            "EXCLUDE_FROM_SIM" => Some(Attribute::ExcludedFromSim),
            "DNP" => Some(Attribute::Dnp),
            _ => None,
        }
    }

    pub fn shown(self, set: bool) -> String {
        if !set {
            return String::new();
        }
        match self {
            Attribute::ExcludedFromBom => "Excluded from BOM",
            Attribute::ExcludedFromBoard => "Excluded from board",
            Attribute::ExcludedFromSim => "Excluded from simulation",
            Attribute::Dnp => "DNP",
        }
        .to_string()
    }

    fn pick(self, bom: bool, board: bool, sim: bool, dnp: bool) -> bool {
        match self {
            Attribute::ExcludedFromBom => bom,
            Attribute::ExcludedFromBoard => board,
            Attribute::ExcludedFromSim => sim,
            Attribute::Dnp => dnp,
        }
    }

    fn of_variant(self, variant: &Variant) -> bool {
        self.pick(variant.excluded_from_bom, variant.excluded_from_board, variant.excluded_from_sim, variant.dnp)
    }

    pub fn of_rule_area(self, area: &RuleArea) -> bool {
        let area = area.area;
        self.pick(area.excluded_from_bom, area.excluded_from_board, area.excluded_from_sim, area.dnp)
    }

    fn of_symbol(self, symbol: &Symbol, instance: &[Kiid], variant: &str) -> bool {
        let own = self.pick(symbol.excluded_from_bom, symbol.excluded_from_board, symbol.excluded_from_sim, symbol.dnp);
        if variant.is_empty() {
            return own;
        }
        let instance = symbol.instances.iter().find(|candidate| candidate.path.0 == instance);
        instance.and_then(|instance| instance.variants.get(variant)).map_or(own, |variant| self.of_variant(variant))
    }

    fn of_sheet(self, sheet: &Sheet, instance: &[Kiid], variant: &str) -> bool {
        let own = self.pick(sheet.excluded_from_bom, sheet.excluded_from_board, sheet.excluded_from_sim, sheet.dnp);
        if variant.is_empty() {
            return own;
        }
        let instance = sheet.instances.iter().find(|candidate| candidate.path.0 == instance);
        instance.and_then(|instance| instance.variants.get(variant)).map_or(own, |variant| self.of_variant(variant))
    }
}

pub fn directive_in_rule_area(items: &[SchItem], label: &Label, attribute: Attribute) -> bool {
    screen_rule_areas(items).iter().filter(|area| area.directives.iter().any(|directive| directive.uuid == label.uuid)).any(|area| attribute.of_rule_area(area))
}

impl<'a> PlotContext<'a> {
    fn sheet_symbols(&self, index: usize) -> impl Iterator<Item = &'a Symbol> + use<'a> {
        let schematic = self.schematic;
        let screen = &schematic.screens[schematic.hierarchy[index].screen].screen;
        screen.items.iter().filter_map(|item| if let SchItem::Symbol(symbol) = item { Some(symbol) } else { None })
    }

    fn resolve_item(&self, uuid: Kiid) -> Option<(usize, Option<&SchItem>)> {
        for (index, entry) in self.schematic.hierarchy.iter().enumerate() {
            for item in &self.schematic.screens[entry.screen].screen.items {
                if item.uuid() == uuid {
                    return Some((index, Some(item)));
                }
                if item.has_child(uuid) {
                    return Some((index, None));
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
            if let Some(index) = parent.and_then(|parent| self.schematic.hierarchy.iter().position(|entry| entry.path.0 == parent)) {
                sheet = Some(index);
            }
        }
        let (field_name, variant_name) = remainder.split_once(':').unwrap_or((remainder.as_str(), ""));
        match found {
            Some((_, Some(SchItem::Symbol(symbol)))) => {
                let ctx = self.with_sheet(sheet.expect("a resolved item has a sheet"));
                *token = ctx.symbol_field(symbol, field_name, variant_name, depth);
                true
            }
            Some((_, Some(SchItem::Sheet(child)))) => {
                let has_vars = remainder.contains("${") || remainder.contains("@{");
                let parent = self.with_sheet(sheet.expect("a resolved item has a sheet"));
                let Some(child) = parent.child_sheet_index(child.uuid) else { return false };
                let mut remainder = remainder.clone();
                if self.with_sheet(child).resolve_sheet_token(&mut remainder, depth + 1) {
                    *token = remainder;
                }
                !has_vars
            }
            Some(_) => {
                *token = format!("<Unknown reference: {reference}>");
                true
            }
            None => {
                *token = self.resolve_reference_designator(&reference, field_name, variant_name, depth);
                true
            }
        }
    }

    fn symbol_field(&self, symbol: &Symbol, field_name: &str, variant_name: &str, depth: i32) -> String {
        let mut field = field_name.to_string();
        if self.resolve_symbol_token_in_variant(symbol, &mut field, variant_name, depth + 1) {
            field
        } else {
            format!("<Unresolved: {}:{field}>", self.symbol_ref(symbol, false))
        }
    }

    fn resolve_reference_designator(&self, reference: &str, field_name: &str, variant_name: &str, depth: i32) -> String {
        let mut found = None;
        'sheets: for index in 0..self.schematic.hierarchy.len() {
            let ctx = self.with_sheet(index);
            for symbol in self.sheet_symbols(index).filter(|symbol| ctx.lib_symbol(symbol).is_some()) {
                let symbol_ref = ctx.symbol_ref(symbol, false);
                if symbol_ref == reference {
                    found = Some((index, symbol));
                    break 'sheets;
                }
                let mut rest = symbol_ref.strip_prefix(reference).unwrap_or("").chars();
                if rest.next().is_some_and(|last| last.is_ascii_uppercase()) && rest.next().is_none() {
                    found = Some((index, symbol));
                }
            }
        }
        match found {
            Some((index, symbol)) => self.with_sheet(index).symbol_field(symbol, field_name, variant_name, depth),
            None => format!("<Unresolved: {reference}>"),
        }
    }

    fn instance_pin_unit(symbol: &Symbol, lib: Option<&LibSymbol>, pin: &SymbolPin) -> i32 {
        instance_lib_pin(pin, lib).map_or(symbol.unit, |lib_pin| lib_pin.unit)
    }

    fn sheet_pins<'s>(&self, symbol: &'s Symbol) -> impl Iterator<Item = &'s SymbolPin> {
        let lib = self.lib_symbol(symbol);
        let unit = self.symbol_unit(symbol);
        symbol.pins.iter().filter(move |pin| {
            let pin_unit = Self::instance_pin_unit(symbol, lib, pin);
            !(unit != 0 && pin_unit != 0 && pin_unit != unit)
        })
    }

    fn pin_net_function(&self, function: &str, pin: &SymbolPin) -> String {
        let Some(info) = self.net(pin.uuid).filter(|info| info.net.is_some()) else { return String::new() };
        net_function(function, info.net.as_deref().unwrap_or_default(), &info.local_name, &info.net_class_name)
    }

    pub(super) fn pin_function(&self, symbol: &Symbol, token: &str) -> Option<String> {
        if !PIN_FUNCTIONS.iter().any(|function| token.starts_with(function)) {
            return None;
        }
        let after = token.split_once('(').map_or("", |(_, after)| after);
        let number = after.rfind(')').map_or("", |end| &after[..end]);
        let lib = self.lib_symbol(symbol);
        let all_lib_pins = lib.map(|lib| lib_pins(lib, 0)).unwrap_or_default();
        if ["REFERENCE(", "SHORT_REFERENCE(", "UNIT("].iter().any(|function| token.starts_with(function)) {
            let Some(pin) = all_lib_pins.iter().find(|pin| pin.number == number) else {
                return Some(format!("<Unresolved: pin {number}>"));
            };
            let sub_reference = || if pin.unit > 0 { self.sub_reference(symbol, pin.unit, false) } else { String::new() };
            return Some(if token.starts_with("REFERENCE(") {
                self.symbol_ref(symbol, false) + &sub_reference()
            } else if token.starts_with("SHORT_REFERENCE(") {
                self.symbol_ref(symbol, false)
            } else {
                sub_reference()
            });
        }
        if let Some(pin) = self.sheet_pins(symbol).find(|pin| pin.number == number) {
            let lib_pin = instance_lib_pin(pin, lib);
            return Some(if token.starts_with("PIN_NAME") {
                shown_pin_name(pin)
            } else if token.starts_with("PIN_BASE_NAME") {
                pin.base_name.clone()
            } else if token.starts_with("PIN_ALT_LIST") {
                lib_pin.map(alt_list).unwrap_or_default()
            } else {
                self.pin_net_function(token, pin)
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
        let reference = self.symbol_ref(symbol, false);
        let target = (0..self.schematic.hierarchy.len()).find_map(|index| {
            let ctx = self.with_sheet(index);
            let target = self.sheet_symbols(index).find(|other| ctx.symbol_ref(other, false) == reference && ctx.symbol_unit(other) == lib_pin.unit);
            target.map(|target| (index, target))
        });
        let Some((index, target)) = target else {
            return Some(format!("<Unit {} not placed>", self.sub_reference(symbol, lib_pin.unit, false)));
        };
        let ctx = self.with_sheet(index);
        let Some(pin) = ctx.sheet_pins(target).find(|pin| pin.number == number) else { return Some(String::new()) };
        Some(if token.starts_with("PIN_NAME") {
            shown_pin_name(pin)
        } else {
            ctx.pin_net_function(token, pin)
        })
    }

    fn rule_areas_holding(&self, min: V2, max: V2) -> Vec<RuleArea<'_>> {
        screen_rule_areas(&self.screen().items).into_iter().filter(|area| area.collides_box(min, max)).collect()
    }

    pub(super) fn path_attribute(&self, attribute: Attribute, len: usize, variant: &str) -> bool {
        let path = &self.sheet().path.0;
        (2..=len).any(|prefix| self.prefix_sheet(prefix).is_some_and(|sheet| attribute.of_sheet(sheet, &path[..prefix - 1], variant)))
    }

    pub(super) fn sheet_attribute(&self, attribute: Attribute, len: usize) -> bool {
        let variant = self.variant();
        if self.path_attribute(attribute, len, variant) {
            return true;
        }
        let Some(sheet) = self.prefix_sheet(len) else { return false };
        if attribute.of_sheet(sheet, &self.sheet().path.0[..len], variant) {
            return true;
        }
        let Some(parent) = self.prefix_entry(len - 1).and_then(|entry| self.schematic.hierarchy.iter().position(|other| other.path == entry.path)) else {
            return false;
        };
        let max = V2 { x: sheet.position.x + sheet.size.x, y: sheet.position.y + sheet.size.y };
        self.with_sheet(parent).rule_areas_holding(sheet.position, max).iter().any(|area| attribute.of_rule_area(area))
    }

    pub(super) fn symbol_attribute(&self, symbol: &Symbol, attribute: Attribute, variant: &str) -> bool {
        let path = &self.sheet().path.0;
        if self.path_attribute(attribute, path.len(), variant) || attribute.of_symbol(symbol, path, variant) {
            return true;
        }
        let bbox = symbol_body_bbox(symbol, self.lib_symbol(symbol), self.symbol_unit(symbol), true, self);
        let (min, max) = (V2 { x: bbox.left(), y: bbox.top() }, V2 { x: bbox.right(), y: bbox.bottom() });
        self.rule_areas_holding(min, max).iter().any(|area| attribute.of_rule_area(area))
    }

    pub(super) fn directive_attribute(&self, label: &Label, attribute: Attribute) -> bool {
        directive_in_rule_area(&self.screen().items, label, attribute)
    }
}
