// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) include/multiboard/mb_types.h and common/multiboard/mb_types.cpp.

pub mod assembly;
pub mod discovery;
pub mod eco;
pub mod erc;
pub mod schematic;
pub mod solids;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::sexpr::List;

const VERSION: i32 = 20261208;
const GENERATOR: &str = "backplane_kicad";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinType {
    Passive,
    PowerIn,
    PowerOut,
    Ground,
    SignalIn,
    SignalOut,
    Bidirectional,
    Unconnected,
}

impl PinType {
    pub fn name(self) -> &'static str {
        match self {
            PinType::Passive => "passive",
            PinType::PowerIn => "power_in",
            PinType::PowerOut => "power_out",
            PinType::Ground => "ground",
            PinType::SignalIn => "input",
            PinType::SignalOut => "output",
            PinType::Bidirectional => "bidirectional",
            PinType::Unconnected => "unconnected",
        }
    }

    fn from_name(name: &str) -> PinType {
        match name.to_ascii_uppercase().as_str() {
            "POWER_IN" | "PWR_IN" => PinType::PowerIn,
            "POWER_OUT" | "PWR_OUT" => PinType::PowerOut,
            "GROUND" | "GND" => PinType::Ground,
            "INPUT" | "SIGNAL_IN" => PinType::SignalIn,
            "OUTPUT" | "SIGNAL_OUT" => PinType::SignalOut,
            "BIDIRECTIONAL" | "BIDI" => PinType::Bidirectional,
            "UNCONNECTED" | "NC" => PinType::Unconnected,
            _ => PinType::Passive,
        }
    }

    pub fn is_power(self) -> bool {
        matches!(self, PinType::PowerIn | PinType::PowerOut)
    }
}

const GROUNDS: [&str; 12] = ["GND", "AGND", "DGND", "PGND", "VSS", "AVSS", "DVSS", "GNDREF", "GNDA", "GNDD", "EARTH", "CHASSIS"];
const SUPPLIES: [&str; 10] = ["VCC", "VDD", "VDDA", "VDDD", "VBUS", "VBAT", "VIN", "VOUT", "VSYS", "VREF"];
const SUPPLY_STARTS: [&str; 9] = ["+", "VCC_", "VDD_", "3V3", "5V", "12V", "1V8", "24V", "PWR_"];

fn normalize_net(net: &str) -> String {
    net.trim_start_matches('/').to_ascii_uppercase()
}

fn is_unconnected_net(net: &str) -> bool {
    let name = normalize_net(net);
    net.is_empty() || name.starts_with("UNCONNECTED-") || ["NC", "N/C", "NO_CONNECT"].contains(&name.as_str())
}

pub fn classify_net(net: &str) -> PinType {
    let name = normalize_net(net);
    if is_unconnected_net(net) {
        PinType::Unconnected
    } else if GROUNDS.contains(&name.as_str()) || name.starts_with("GND_") || name.contains("_GND") {
        PinType::Ground
    } else if SUPPLIES.contains(&name.as_str()) || SUPPLY_STARTS.iter().any(|start| name.starts_with(start)) {
        PinType::PowerIn
    } else {
        PinType::Bidirectional
    }
}

fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '\\' | '"' => out.extend(['\\', c]),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

fn number(value: f64) -> String {
    let value = if value.abs() < 1e-9 { 0.0 } else { value };
    let text = format!("{value:.4}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

fn unique_keys<'a>(mut keys: impl Iterator<Item = &'a String>) -> Result<(), String> {
    let mut seen = HashSet::new();
    let repeated = keys.find(|key| key.is_empty() || !seen.insert(*key));
    repeated.map_or(Ok(()), |key| Err(format!("Missing or duplicate key: {key}")))
}

fn string_at(list: &List<'_>, index: usize) -> String {
    list.atom(index).map(|atom| atom.text().into_owned()).unwrap_or_default()
}

fn number_at(list: &List<'_>, index: usize, default: f64) -> f64 {
    list.atom(index).and_then(|atom| atom.f64()).unwrap_or(default)
}

fn child_string(list: &List<'_>, name: &str) -> String {
    list.child(name).map(|child| string_at(child, 0)).unwrap_or_default()
}

fn child_number(list: &List<'_>, name: &str, index: usize, default: f64) -> f64 {
    list.child(name).map_or(default, |child| number_at(child, index, default))
}

fn child_flag(list: &List<'_>, name: &str, default: bool) -> bool {
    match child_string(list, name).as_str() {
        "yes" | "true" | "1" => true,
        "no" | "false" | "0" => false,
        _ => default,
    }
}

fn weakly_canonical(path: &Path) -> PathBuf {
    match (path.canonicalize(), path.parent(), path.file_name()) {
        (Ok(found), _, _) => found,
        (Err(_), Some(folder), Some(name)) => weakly_canonical(folder).join(name),
        _ => path.to_path_buf(),
    }
}

fn resolve_path(base: &Path, path: &str) -> PathBuf {
    if path.is_empty() || Path::new(path).is_absolute() || base.as_os_str().is_empty() {
        return PathBuf::from(path);
    }
    weakly_canonical(&base.join(path))
}
