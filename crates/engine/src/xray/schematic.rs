use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use crate::io_error::IoError;
use crate::pcb::netlist_reader::read_netlist;
use crate::sch::netlist::xml::{GNL_ALL, GNL_OPT_KICAD, XmlExporter};
use crate::sch::netlist::xnode::Syntax;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Schematic {
    pub pin_types: BTreeMap<(String, String), String>,
    pub pin_names: BTreeMap<(String, String), String>,
    pub fields: BTreeMap<String, Vec<(String, String)>>,
    pub power_nets: BTreeSet<String>,
    pub flagged: BTreeSet<String>,
}

impl Schematic {
    pub fn read(path: &Path) -> Result<Schematic, IoError> {
        crate::sch::netlist::with_netlist(path, |netlist| {
            let mut found = Schematic::default();
            for (name, pins) in netlist.sorted_net_pins(str::to_string, |_| true, true) {
                if pins.iter().any(|(reference, _)| reference.starts_with("#FLG")) {
                    found.flagged.insert(name.clone());
                }
                if pins.iter().any(|(reference, _)| reference.starts_with("#PWR")) {
                    found.power_nets.insert(name);
                }
            }
            let list = read_netlist(XmlExporter::new(netlist).make_root(GNL_ALL | GNL_OPT_KICAD, Syntax::Sexpr)).map_err(|error| IoError::new(error.0))?;
            for component in list.components {
                for net in &component.nets {
                    let pin = (component.reference.clone(), net.pin_name.clone());
                    if !net.pin_type.is_empty() {
                        found.pin_types.insert(pin.clone(), net.pin_type.clone());
                    }
                    if !net.pin_function.is_empty() {
                        found.pin_names.insert(pin, net.pin_function.clone());
                    }
                }
                found.fields.insert(component.reference, component.fields);
            }
            Ok(found)
        })
    }

    pub fn beside(board: &Path) -> (Schematic, Option<String>) {
        let path = board.with_extension("kicad_sch");
        if !path.is_file() {
            return (Schematic::default(), Some("There is no schematic beside the board, so only what the board file says is used.".to_string()));
        }
        match Schematic::read(&path) {
            Ok(found) => (found, None),
            Err(error) => (Schematic::default(), Some(format!("The schematic beside the board could not be read ({error}), so only what the board file says is used."))),
        }
    }
}
