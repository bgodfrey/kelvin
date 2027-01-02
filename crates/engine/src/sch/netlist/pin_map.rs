// Port of KiCad 11.0.0-rc1 eeschema/sch_pin.cpp (GetEffectivePadNumber).

use std::collections::{HashMap, HashSet};

use crate::library::manager::LibraryManager;
use crate::sch::connectivity::items::expand_stacked_pin_notation;

use crate::sch::hierarchy::Schematic;
use crate::sch::lib_symbol::LibItem;
use crate::sch::screen::SchItem;
use crate::sexpr::{self, List};

type PadsByPin = HashMap<String, String>;

#[derive(Default)]
pub struct PinMaps {
    libs: HashMap<(usize, String), HashMap<String, PadsByPin>>,
}

fn text(list: &List, index: usize) -> String {
    list.atom(index).map(|atom| atom.text().into_owned()).unwrap_or_default()
}

fn read_lib(symbol: &List) -> HashMap<String, PadsByPin> {
    let mut maps: HashMap<String, PadsByPin> = HashMap::new();
    for map in symbol.child("pin_maps").into_iter().flat_map(List::children) {
        let entries = map.children().filter(|entry| entry.name() == "entry").map(|entry| (text(entry, 0), text(entry, 1)));
        maps.insert(text(map, 0), entries.collect());
    }
    let associated = symbol.child("associated_footprints").into_iter().flat_map(List::children);
    associated.filter_map(|footprint| Some((text(footprint, 0), maps.get(&text(footprint.child("map")?, 0))?.clone()))).collect()
}

impl PinMaps {
    pub fn read(schematic: &Schematic) -> PinMaps {
        let mut libs = HashMap::new();
        for (screen, loaded) in schematic.screens.iter().enumerate() {
            let Some(origin) = &loaded.screen.kicad11 else { continue };
            let Ok(root) = sexpr::parse(origin.original()) else { continue };
            for symbol in root.child("lib_symbols").into_iter().flat_map(List::children) {
                let maps = read_lib(symbol);
                if !maps.is_empty() {
                    libs.insert((screen, text(symbol, 0)), maps);
                }
            }
        }
        PinMaps { libs }
    }

    pub fn is_empty(&self) -> bool {
        self.libs.is_empty()
    }

    pub fn get(&self, screen: usize, lib_name: &str, footprint: &str) -> Option<&PadsByPin> {
        self.libs.get(&(screen, lib_name.to_owned()))?.get(footprint)
    }

    pub fn partial(&self, schematic: &Schematic) -> Option<String> {
        for (screen, loaded) in schematic.screens.iter().enumerate() {
            for item in &loaded.screen.items {
                let SchItem::Symbol(symbol) = item else { continue };
                let name = symbol.sch_symbol_library_name();
                let Some(maps) = self.libs.get(&(screen, name.clone())) else { continue };
                let Some(lib) = loaded.screen.lib_symbols.get(&name) else { continue };
                let complete = |map: &PadsByPin| lib.items.iter().all(|item| !matches!(item, LibItem::Pin(pin) if !map.contains_key(&pin.number)));
                if !maps.values().all(complete) {
                    return Some(format!("Kelvin cannot make this netlist: the pin-to-pad map of symbol {name} does not name every pin. Nothing was written. Make this netlist in KiCad 11."));
                }
            }
        }
        None
    }
}

pub(super) struct FootprintPads {
    libraries: LibraryManager,
    cache: HashMap<String, HashSet<String>>,
}

impl FootprintPads {
    pub(super) fn new(folder: &std::path::Path) -> Self {
        Self { libraries: LibraryManager::for_directory(Some(folder)), cache: HashMap::new() }
    }

    pub(super) fn resolve(&mut self, footprint: String, pin: &str, mapped: Option<&String>) -> Vec<String> {
        if let Some(pad) = mapped {
            return expand_stacked_pin_notation(pad).0;
        }
        let (numbers, valid) = expand_stacked_pin_notation(pin);
        if !footprint.contains(':') {
            return numbers;
        }
        let pads = self.cache.entry(footprint).or_insert_with_key(|id| {
            self.libraries.footprint(id).map(|part| {
                part.pads.into_iter().map(|pad| pad.number).filter(|number| !number.is_empty()).collect()
            }).unwrap_or_default()
        });
        if pads.is_empty() || pads.contains(pin) || valid && numbers.iter().any(|number| pads.contains(number)) {
            numbers
        } else {
            Vec::new()
        }
    }
}
