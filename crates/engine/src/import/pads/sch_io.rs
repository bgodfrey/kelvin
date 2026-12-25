// Port of KiCad 10.0.8 eeschema/sch_io/pads/sch_io_pads.cpp: the plugin entry points and the symbol library.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::io_error::IoError;
use crate::sch::lib_symbol::LibSymbol;

use super::pcb_io_pads::from_utf8;
use super::sch_parser::PadsSchParser;
use super::sch_symbol_builder::PadsSchSymbolBuilder;

pub const FORMAT_NAME: &str = "PADS Logic";

pub fn check_file_header(path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else { return false };
    let first_line = bytes.split(|byte| *byte == b'\n').next().unwrap_or(&[]);
    let contains = |tag: &[u8]| first_line.windows(tag.len()).any(|window| window == tag);
    contains(b"*PADS-POWERLOGIC") || contains(b"*PADS-LOGIC")
}

fn has_file_extension(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("asc") || ext.eq_ignore_ascii_case("txt"))
}

pub fn can_read_schematic_file(path: &Path) -> bool {
    has_file_extension(path) && check_file_header(path)
}

pub fn can_read_library(path: &Path) -> bool {
    has_file_extension(path) && check_file_header(path)
}

pub fn enumerate_symbol_lib(library_path: &Path) -> Result<Vec<LibSymbol>, IoError> {
    Ok(ensure_loaded_library(library_path)?.into_values().collect())
}

pub fn ensure_loaded_library(library_path: &Path) -> Result<BTreeMap<String, LibSymbol>, IoError> {
    let shown = library_path.display();
    if !check_file_header(library_path) {
        return Err(IoError::new(format!("'{shown}' is not a PADS Logic ASCII file.")));
    }

    let mut parser = PadsSchParser::new();
    if !parser.parse(library_path) {
        return Err(IoError::new(format!("Failed to parse PADS Logic file '{shown}'.")));
    }

    let mut symbol_builder = PadsSchSymbolBuilder::new(&parser.parameters);
    let mut referenced_decals: BTreeSet<String> = BTreeSet::new();
    let mut library_symbols: BTreeMap<String, LibSymbol> = BTreeMap::new();

    for pt_def in parser.part_types.values() {
        if !pt_def.special_keyword.is_empty() && pt_def.special_keyword != "OFF" {
            continue;
        }

        let mut built: Option<LibSymbol> = None;
        let lib_name = from_utf8(&pt_def.name);

        if pt_def.gates.len() > 1 {
            built = Some(symbol_builder.build_multi_unit_symbol(pt_def, &parser.symbol_defs));
            for gate in &pt_def.gates {
                for decal_name in &gate.decal_names {
                    referenced_decals.insert(decal_name.clone());
                }
            }
        } else if let Some(gate) = pt_def.gates.first() {
            let decal_name = gate.decal_names.first().cloned().unwrap_or_default();
            if let Some(sym_def) = parser.get_symbol_def(&decal_name) {
                if pt_def.is_connector && !gate.pins.is_empty() {
                    let pin_numbers: Vec<String> = gate.pins.iter().map(|pin| pin.pin_id.clone()).collect();
                    built = Some(symbol_builder.build_multi_unit_connector_symbol(pt_def, sym_def, &pin_numbers));
                } else {
                    built = symbol_builder.get_or_create_part_type_symbol(pt_def, sym_def).cloned();
                }
                referenced_decals.insert(decal_name);
            }
        }

        let Some(mut built) = built else { continue };
        built.name = lib_name.clone();
        built.lib_id.item_name = lib_name.clone();

        if !pt_def.sigpins.is_empty() {
            symbol_builder.add_hidden_power_pins(&mut built, &pt_def.sigpins);
        }
        library_symbols.insert(lib_name, built);
    }

    for sym_def in &parser.symbol_defs {
        if referenced_decals.contains(&sym_def.name) {
            continue;
        }
        let lib_name = from_utf8(&sym_def.name);
        if lib_name.is_empty() || library_symbols.contains_key(&lib_name) {
            continue;
        }
        library_symbols.insert(lib_name, symbol_builder.build_symbol(sym_def));
    }

    Ok(library_symbols)
}
