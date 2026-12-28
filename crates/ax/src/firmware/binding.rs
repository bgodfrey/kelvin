use super::Pin;
use kelvin_engine::core::{Engine, sync};
use kelvin_engine::pcb::board_connected_item::ItemRef;
use kelvin_engine::sch::common::KiidPath;
use std::collections::BTreeMap;

const SENSOR: &str = "Adafruit BME280 2652 0x77";

pub fn checked_pins(engine: &Engine) -> Result<Vec<Pin>, String> {
    let design = engine.design();
    let board = design.loaded_board().map_err(|e| e.to_string())?;
    let loaded = sync::schematic_for_netlist(engine).map_err(|e| e.to_string())?;
    let list = sync::netlist_of_loaded(&loaded).map_err(|e| e.to_string())?;
    if list.components.len() != 2 || board.footprints.len() != 2 {
        return Err(format!("Expected only an Arduino_UNO_R3 and a {SENSOR} on both schematic and PCB"));
    }

    let calculated;
    let copper = if let Some(current) = design.connectivity() {
        current
    } else {
        calculated = kelvin_engine::pcb::connectivity::ConnectivityData::build_keeping_nets(&mut board.clone());
        &calculated
    };
    let mut nets = BTreeMap::new();
    let mut used = BTreeMap::new();
    for (library, symbol, value, footprint, count) in [
        ("MCU_Module", "Arduino_UNO_R3", "Arduino_UNO_R3", "Module:Arduino_UNO_R3", 32),
        (
            "Connector_Generic",
            "Conn_01x07",
            SENSOR,
            "Connector_PinSocket_2.54mm:PinSocket_1x07_P2.54mm_Vertical",
            7,
        ),
    ] {
        let part = list
            .components
            .iter()
            .find(|p| p.is_lib_source(library, symbol) && p.value == value)
            .ok_or_else(|| format!("Expected {library}:{symbol} with value {value}"))?;
        let (index, fp) = board
            .footprints
            .iter()
            .enumerate()
            .find(|(_, f)| f.reference() == part.reference)
            .ok_or_else(|| format!("Missing PCB footprint for {}", part.reference))?;
        if fp.value() != value
            || fp.fpid.format() != footprint
            || part.fpid.format() != footprint
            || part.kiids.len() != 1
            || KiidPath::parse(&fp.path) != part.footprint_path()
            || fp.is_dnp()
            || part.properties.contains_key("dnp")
            || !part.variants.is_empty()
            || !fp.variants.is_empty()
        {
            return Err(format!(
                "{} must be a fitted {value} linked to {footprint} without variants",
                part.reference
            ));
        }
        if fp.pads.len() != count || part.nets.len() != count {
            return Err(format!("Expected {count} numbered pins and pads on {}", part.reference));
        }
        for number in 1..=count {
            let id = number.to_string();
            let pin = part
                .nets
                .iter()
                .find(|n| n.pin_name == id)
                .ok_or_else(|| format!("Missing {value} pin {id}"))?;
            let (pad_index, pad) = fp
                .pads
                .iter()
                .enumerate()
                .find(|(_, p)| p.number == id)
                .ok_or_else(|| format!("Missing {value} pad {id}"))?;
            let item = ItemRef::Pad {
                footprint: index as u32,
                pad: pad_index as u32,
            };
            let role = match (value, number) {
                (SENSOR, 1) | ("Arduino_UNO_R3", 5) => "5V/VIN",
                (SENSOR, 3) | ("Arduino_UNO_R3", 6 | 7 | 29) => "GND",
                (SENSOR, 6) | ("Arduino_UNO_R3", 13 | 31) => "A4/SDA",
                (SENSOR, 4) | ("Arduino_UNO_R3", 14 | 32) => "A5/SCL",
                _ => "",
            };
            let free = pin.net_name.is_empty() || pin.net_name.starts_with("unconnected-(");
            let label = match (value, number) {
                (SENSOR, 5) => "SDO/ADDR",
                (SENSOR, 7) => "CS",
                ("Arduino_UNO_R3", 28) => "D13 LED",
                _ => role,
            };
            if pad.net < 0 || (board.net_name(pad.net) != pin.net_name && !(free && pad.net == 0)) {
                let name = if label.is_empty() { format!("pad {id}") } else { label.to_owned() };
                return Err(format!("{} has a different connection for {name} on the board. Check pad {id} against the schematic.", part.reference));
            }
            if free {
                if (!pin.net_name.is_empty()
                    && list
                        .components
                        .iter()
                        .flat_map(|p| &p.nets)
                        .filter(|n| n.net_name == pin.net_name)
                        .count()
                        != 1)
                    || copper
                        .connected_items_clean(board, item, true, false)
                        .iter()
                        .any(|&other| other != item)
                {
                    return Err(format!("{value} pin {id} {label} must be isolated"));
                }
                continue;
            }
            if role.is_empty() || pad.net == 0 {
                return Err(format!("Leave {value} pin {id} {label} free for this startup test"));
            }
            if *used.entry(pad.net).or_insert(role) != role {
                return Err(format!("{role} shares a net with another signal"));
            }
            let (net, first, sensor, uno) = nets.entry(role).or_insert((pad.net, item, false, false));
            if *net != pad.net || (*first != item && !copper.connected_items_clean(board, item, false, false).contains(first)) {
                return Err(format!("Check the {role} net and route to {value} pin {id}"));
            }
            if copper
                .connected_items_clean(board, item, true, false)
                .iter()
                .any(|&other| board.item_net(other) != pad.net)
            {
                return Err(format!("Unexpected copper connection on {role}"));
            }
            if value == SENSOR {
                *sensor = true;
            } else {
                *uno = true;
            }
        }
    }
    for role in ["5V/VIN", "GND", "A4/SDA", "A5/SCL"] {
        if !matches!(nets.get(role), Some((_, _, true, true))) {
            return Err(format!("Connect and route {role} between Uno and {SENSOR}"));
        }
    }
    Ok([("LED", 13), ("SDA", 18), ("SCL", 19)]
        .into_iter()
        .map(|(name, digital)| Pin {
            name: name.into(),
            digital,
        })
        .collect())
}
