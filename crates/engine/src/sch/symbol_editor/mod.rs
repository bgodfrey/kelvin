// Port of KiCad 10.0.8 eeschema/symbol_editor/lib_symbol_library_manager.cpp (CreateSymbol) and the symbol name
// rules of eeschema/symbol_library_manager.cpp and eeschema/symbol_editor/symbol_editor.cpp.

pub mod checker;
pub mod pin_table;
pub mod pins;

use crate::font::strings::{EscapeContext, escape_string};
use crate::kiid::Kiid;

use super::common::unescape_string;
use super::field::{FieldId, MANDATORY_FIELDS};
use super::format::mils_to_iu;
use super::lib_symbol::{LibSymbol, PowerKind, SymbolLib};

#[derive(Debug, Clone, PartialEq)]
pub struct NewSymbolProperties {
    pub name: String,
    pub parent_symbol_name: String,
    pub reference: String,
    pub unit_count: i32,
    pub pin_name_inside: bool,
    pub pin_text_position: i32,
    pub power_symbol: bool,
    pub show_pin_number: bool,
    pub show_pin_name: bool,
    pub units_interchangeable: bool,
    pub include_in_bom: bool,
    pub include_on_board: bool,
    pub alternate_body_style: bool,
    pub keep_footprint: bool,
    pub keep_datasheet: bool,
    pub transfer_user_fields: bool,
    pub keep_content_user_fields: bool,
}

impl NewSymbolProperties {
    pub fn new(name: &str) -> NewSymbolProperties {
        NewSymbolProperties {
            name: name.to_string(),
            parent_symbol_name: String::new(),
            reference: "U".to_string(),
            unit_count: 1,
            pin_name_inside: true,
            pin_text_position: mils_to_iu(super::common::DEFAULT_PIN_NAME_OFFSET_MILS),
            power_symbol: false,
            show_pin_number: true,
            show_pin_name: true,
            units_interchangeable: false,
            include_in_bom: true,
            include_on_board: true,
            alternate_body_style: false,
            keep_footprint: false,
            keep_datasheet: false,
            transfer_user_fields: false,
            keep_content_user_fields: false,
        }
    }
}

pub fn dialog_symbol_name(text: &str) -> String {
    escape_string(text, EscapeContext::LibId).replace(' ', "_")
}

pub fn create_symbol(props: &NewSymbolProperties, parent: Option<&LibSymbol>) -> LibSymbol {
    let mut symbol = LibSymbol::new(&props.name);
    match parent {
        None => {
            symbol.field_mut(FieldId::Reference).expect("a new symbol has every mandatory field").set_text(&props.reference);
            symbol.set_unit_count(props.unit_count, true);
            if props.pin_name_inside {
                symbol.pin_name_offset = props.pin_text_position;
                if symbol.pin_name_offset == 0 {
                    symbol.pin_name_offset = 1;
                }
            } else {
                symbol.pin_name_offset = 0;
            }
            symbol.power = if props.power_symbol { PowerKind::Global } else { PowerKind::Normal };
            symbol.show_pin_numbers = props.show_pin_number;
            symbol.show_pin_names = props.show_pin_name;
            symbol.units_locked = !props.units_interchangeable;
            symbol.excluded_from_bom = !props.include_in_bom;
            symbol.excluded_from_board = !props.include_on_board;
            if props.unit_count < 2 {
                symbol.units_locked = false;
            }
            if props.alternate_body_style {
                symbol.set_body_style_count(2, false, true);
                symbol.demorgan = true;
            }
        }
        Some(parent) => {
            symbol.is_derived = true;
            symbol.parent_name = parent.name.clone();
            for id in MANDATORY_FIELDS {
                let mut field = parent.field(id).cloned().unwrap_or_else(|| super::field::Field::new(id, "", 0));
                match id {
                    FieldId::Value if parent.power != PowerKind::Normal => field.set_text(&props.name),
                    FieldId::Footprint if !props.keep_footprint => field.set_text(""),
                    FieldId::Datasheet if !props.keep_datasheet => field.set_text(""),
                    _ => {}
                }
                *symbol.field_mut(id).expect("a new symbol has every mandatory field") = field;
            }
            if props.transfer_user_fields {
                for field in parent.ordered_fields().into_iter().filter(|field| field.id == FieldId::User) {
                    let mut copy = field.clone();
                    if !props.keep_content_user_fields {
                        copy.set_text("");
                    }
                    symbol.fields.push(copy);
                }
            }
        }
    }
    symbol
}

pub fn symbol_name_in_use(lib: &SymbolLib, name: &str) -> bool {
    let wanted = unescape_string(name).to_lowercase();
    lib.symbols.iter().any(|symbol| unescape_string(&symbol.name).to_lowercase() == wanted)
}

pub fn unique_name(lib: &SymbolLib, name: &str) -> String {
    let mut candidate = name.to_string();
    let mut i = 1;
    while symbol_name_in_use(lib, &candidate) {
        candidate = format!("{name}_{i}");
        i += 1;
    }
    candidate
}

pub fn derived_symbol_names(lib: &SymbolLib, name: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut visited = vec![name.to_string()];
    walk(lib, name, &mut visited, &mut found);
    return found;

    fn walk(lib: &SymbolLib, parent: &str, visited: &mut Vec<String>, found: &mut Vec<String>) {
        for child in lib.symbols.iter().filter(|symbol| symbol.is_derived && symbol.parent_name == parent) {
            if visited.contains(&child.name) {
                continue;
            }
            visited.push(child.name.clone());
            found.push(child.name.clone());
            walk(lib, &child.name, visited, found);
        }
    }
}

pub fn renew_ids(symbol: &mut LibSymbol) {
    for item in &mut symbol.items {
        item.set_uuid(Kiid::random());
    }
}

#[cfg(test)]
mod tests;
