// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/multiboard/mb_erc.cpp.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::discovery::{child_source_hash, pcb_geometry};
use super::schematic::{BoardEntry, Connection, ConnectionType, Module, PinMapping, Schematic};
use super::{PinType, classify_net, is_unconnected_net, normalize_net};

#[derive(Debug, Clone, PartialEq)]
pub struct Violation {
    pub severity: &'static str,
    pub code: &'static str,
    pub connection: String,
    pub from: [String; 3],
    pub to: [String; 3],
    pub message: String,
}

pub(super) fn is_directional_pair(a: &str, b: &str) -> bool {
    let crossed = |a: &str, b: &str| {
        let prefixes = (a.strip_suffix("_TX"), b.strip_suffix("_RX"));
        (a == "TX" && b == "RX") || matches!(prefixes, (Some(a), Some(b)) if a == b && !a.is_empty())
    };
    crossed(a, b) || crossed(b, a)
}

fn compatible(a: &str, b: &str) -> bool {
    let (a, b) = (normalize_net(a), normalize_net(b));
    a == b || is_directional_pair(&a, &b)
}

fn short(hash: &str) -> &str {
    hash.get(..8).unwrap_or(hash)
}

fn stale(schematic: &Schematic, module: &Module) -> Option<Violation> {
    let (pcb, sch) = (schematic.resolve_path(&module.pcb_path), schematic.resolve_path(&module.sch_path));
    if module.source_hash.is_empty() || !(pcb.exists() || sch.exists()) {
        return None;
    }
    let live = child_source_hash(&pcb, &sch);
    (live != module.source_hash).then(|| Violation {
        severity: "warning",
        code: "STALE_CHILD_BOARD",
        connection: String::new(),
        from: [module.id.clone(), String::new(), String::new()],
        to: Default::default(),
        message: format!(
            "Child board '{}' has changed on disk since last sync (recorded {}, current {}). Run Import Changes (ECO).",
            module.id,
            short(&module.source_hash),
            short(&live)
        ),
    })
}

struct Checked<'a> {
    connection: &'a Connection,
    from: &'a BoardEntry,
    to: &'a BoardEntry,
}

impl Checked<'_> {
    fn violation(&self, severity: &'static str, code: &'static str, pins: [&str; 2], message: String) -> Violation {
        let Connection { id, from_module, from_entry, to_module, to_entry, .. } = self.connection;
        Violation {
            severity,
            code,
            connection: id.clone(),
            from: [from_module, from_entry, pins[0]].map(str::to_owned),
            to: [to_module, to_entry, pins[1]].map(str::to_owned),
            message,
        }
    }

    fn pin_count(&self) -> Option<Violation> {
        let Connection { id, from_module, from_entry, to_module, to_entry, kind, .. } = self.connection;
        let (from, to) = (self.from.pins.len(), self.to.pins.len());
        (from != to && matches!(kind, ConnectionType::Direct | ConnectionType::Cable)).then(|| {
            let message = format!("Pin count mismatch on {id}: {from_module}:{from_entry} has {from} pins, but {to_module}:{to_entry} has {to} pins.");
            self.violation("error", "PIN_COUNT_MISMATCH", ["", ""], message)
        })
    }

    fn reversed(&self) -> Option<Violation> {
        let Connection { id, from_module, from_entry, to_module, to_entry, pin_mappings: maps, .. } = self.connection;
        let agree = |from: &PinMapping, to: &PinMapping| !normalize_net(&from.from_net).is_empty() && !normalize_net(&to.to_net).is_empty() && compatible(&from.from_net, &to.to_net);
        let forward = maps.iter().filter(|map| agree(map, map)).count();
        let reverse = maps.iter().zip(maps.iter().rev()).filter(|(from, to)| agree(from, to)).count();
        let n = maps.len();
        (n >= 2 && reverse > forward && reverse >= n.div_ceil(2)).then(|| {
            let message = format!(
                "Reversed connector pinout detected on {id} ({from_module}:{from_entry} <-> {to_module}:{to_entry}): reversing pin order improves net matches from {forward}/{n} to {reverse}/{n}."
            );
            self.violation("error", "REVERSED_PINOUT", ["", ""], message)
        })
    }

    fn pin(&self, map: &PinMapping) -> Option<Violation> {
        let Connection { id, from_module, from_entry, to_module, to_entry, .. } = self.connection;
        let PinMapping { from_pin, to_pin, from_net, to_net, .. } = map;
        let pins = [from_pin.as_str(), to_pin.as_str()];
        let (from_end, to_end) = (format!("{from_module}:{from_entry}.{from_pin}"), format!("{to_module}:{to_entry}.{to_pin}"));
        let open = [from_net, to_net].map(|net| is_unconnected_net(net));
        if open[0] != open[1] {
            let shown = |open: bool, net: &str| if open { "NC".to_owned() } else { net.to_owned() };
            let message = format!("Unconnected mating pin on {id}: {from_end} ({}) <-> {to_end} ({}).", shown(open[0], from_net), shown(open[1], to_net));
            return Some(self.violation("warning", "UNCONNECTED_MATING_PIN", pins, message));
        }
        if open[0] {
            return None;
        }
        let kinds = [from_net, to_net].map(|net| classify_net(net));
        let power = kinds.iter().any(|kind| kind.is_power());
        if power && kinds.contains(&PinType::Ground) {
            let message = format!("CRITICAL power-to-ground short across boards on {id}: {from_end} ({from_net}) shorted to {to_end} ({to_net}).");
            return Some(self.violation("error", "POWER_GROUND_SHORT", pins, message));
        }
        if compatible(from_net, to_net) || map.is_accepted() {
            return None;
        }
        let automatic = from_net.starts_with("Net-(") || to_net.starts_with("Net-(");
        let (severity, what) = match (automatic, power) {
            (true, _) => ("info", "Auto-generated net rename candidate"),
            (false, true) => ("error", "Net conflict"),
            (false, false) => ("warning", "Net conflict"),
        };
        Some(self.violation(severity, "NET_NAME_CONFLICT", pins, format!("{what} on {id}: {from_end} ({from_net}) <-> {to_end} ({to_net}).")))
    }

    fn unmapped(&self) -> Vec<Violation> {
        let Connection { id, from_module, from_entry, to_module, to_entry, pin_mappings: maps, .. } = self.connection;
        let mut found = Vec::new();
        for pin in self.from.pins.iter().filter(|pin| !is_unconnected_net(&pin.net_name) && !maps.iter().any(|map| map.from_pin == pin.number)) {
            let message = format!("Unmapped active pin on {from_module}:{from_entry}.{} ({}) in {id}.", pin.number, pin.net_name);
            found.push(Violation { to: Default::default(), ..self.violation("warning", "UNCONNECTED_MATING_PIN", [&pin.number, ""], message) });
        }
        for pin in self.to.pins.iter().filter(|pin| !is_unconnected_net(&pin.net_name) && !maps.iter().any(|map| map.to_pin == pin.number)) {
            let message = format!("Unmapped active pin on {to_module}:{to_entry}.{} ({}) in {id}.", pin.number, pin.net_name);
            found.push(Violation { from: Default::default(), ..self.violation("warning", "UNCONNECTED_MATING_PIN", ["", &pin.number], message) });
        }
        found
    }
}

fn missing_entry(connection: &Connection) -> Violation {
    let Connection { id, from_module, from_entry, to_module, to_entry, .. } = connection;
    Violation {
        severity: "error",
        code: "UNCONNECTED_MATING_PIN",
        connection: id.clone(),
        from: [from_module.clone(), from_entry.clone(), String::new()],
        to: [to_module.clone(), to_entry.clone(), String::new()],
        message: format!("Connection '{id}' references missing board entry ({from_module}:{from_entry} -> {to_module}:{to_entry})."),
    }
}

fn fill_mapped_nets(schematic: &mut Schematic) {
    let Schematic { modules, connections, .. } = schematic;
    for connection in connections {
        let entry = |module: &str, entry: &str| modules.iter().find(|known| known.id == module).and_then(|module| module.entry(entry));
        let ends = (entry(&connection.from_module, &connection.from_entry), entry(&connection.to_module, &connection.to_entry));
        let (Some(from), Some(to)) = ends else { continue };
        for map in &mut connection.pin_mappings {
            for (net, pin) in [(&mut map.from_net, from.pin(&map.from_pin)), (&mut map.to_net, to.pin(&map.to_pin))] {
                if let (true, Some(pin)) = (net.is_empty(), pin) {
                    net.clone_from(&pin.net_name);
                }
            }
        }
    }
}

pub fn violations(schematic: &mut Schematic) -> Vec<Violation> {
    fill_mapped_nets(schematic);
    let mut violations: Vec<Violation> = schematic.modules.iter().filter_map(|module| stale(schematic, module)).collect();
    for connection in &schematic.connections {
        let entry = |module: &str, entry: &str| schematic.module(module).and_then(|module| module.entry(entry));
        let ends = (entry(&connection.from_module, &connection.from_entry), entry(&connection.to_module, &connection.to_entry));
        let (Some(from), Some(to)) = ends else {
            violations.push(missing_entry(connection));
            continue;
        };
        let checked = Checked { connection, from, to };
        violations.extend(checked.pin_count());
        violations.extend(checked.reversed());
        violations.extend(connection.pin_mappings.iter().filter_map(|map| checked.pin(map)));
        violations.extend(checked.unmapped());
    }
    violations
}

pub fn cross_board_erc(schematic: &mut Schematic) -> String {
    let violations = violations(schematic);
    let count = |severity: &str| violations.iter().filter(|violation| violation.severity == severity).count();
    let list = violations.iter().map(|violation| {
        json!({
            "severity": violation.severity, "code": violation.code, "connection": violation.connection,
            "from_module": violation.from[0], "from_entry": violation.from[1], "from_pin": violation.from[2],
            "to_module": violation.to[0], "to_entry": violation.to[1], "to_pin": violation.to[2], "message": violation.message,
        })
    });
    let mut report = json!({
        "schema": "kicad_multiboard_erc_v1", "title": schematic.title, "modules": schematic.modules.len(), "connections": schematic.connections.len(),
        "error_count": count("error"), "warning_count": count("warning"), "violations": list.collect::<Vec<_>>(),
    });
    let accepted = schematic.connections.iter().flat_map(|connection| &connection.pin_mappings).filter(|map| map.is_accepted()).count();
    if accepted > 0 {
        report["accepted_name_pairs"] = json!(accepted);
    }
    dump(&report)
}

pub(super) fn dump(value: &Value) -> String {
    format!("{value:#}\n")
}

pub fn swap_connection_pins(connection: &mut Connection, a: usize, b: usize) -> bool {
    let maps = &mut connection.pin_mappings;
    if a >= maps.len() || b >= maps.len() || a == b {
        return false;
    }
    swap_ends(maps, a, b);
    maps[a].swapped = !maps[a].swapped;
    maps[b].swapped = !maps[b].swapped;
    true
}

pub fn accept_net_names(connection: &mut Connection, from_pins: &[&str]) -> bool {
    let known = |pin: &&str| connection.pin_mappings.iter().any(|map| map.from_pin == *pin);
    if !from_pins.iter().all(known) {
        return false;
    }
    let differs = |map: &&mut PinMapping| !is_unconnected_net(&map.from_net) && !is_unconnected_net(&map.to_net) && !compatible(&map.from_net, &map.to_net);
    let picked = |map: &&mut PinMapping| from_pins.is_empty() || from_pins.contains(&map.from_pin.as_str());
    connection.pin_mappings.iter_mut().filter(picked).filter(differs).for_each(PinMapping::accept);
    true
}

fn swap_ends(maps: &mut [PinMapping], a: usize, b: usize) {
    let (pin, net) = (maps[a].to_pin.clone(), maps[a].to_net.clone());
    maps[a].to_pin = std::mem::replace(&mut maps[b].to_pin, pin);
    maps[a].to_net = std::mem::replace(&mut maps[b].to_net, net);
}

pub fn reverse_connection_pinout(connection: &mut Connection) -> bool {
    let maps = &mut connection.pin_mappings;
    let n = maps.len();
    for index in 0..n / 2 {
        swap_ends(maps, index, n - 1 - index);
        maps[index].swapped = true;
        maps[n - 1 - index].swapped = true;
    }
    n >= 2
}

pub fn system_netlist(schematic: &Schematic) -> String {
    let mut nets: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for connection in &schematic.connections {
        for map in &connection.pin_mappings {
            let named = [&map.system_net, &map.from_net, &map.to_net].into_iter().find(|name| !name.is_empty()).cloned();
            let endpoints = nets.entry(named.unwrap_or_else(|| format!("{}_PIN_{}", connection.id, map.from_pin))).or_default();
            endpoints.push(json!({ "module": connection.from_module, "entry": connection.from_entry, "pin": map.from_pin, "local_net": map.from_net }));
            endpoints.push(json!({ "module": connection.to_module, "entry": connection.to_entry, "pin": map.to_pin, "local_net": map.to_net }));
        }
    }
    let list: Vec<Value> = nets.iter().map(|(name, endpoints)| json!({ "name": name, "type": classify_net(name).name(), "endpoints": endpoints })).collect();
    dump(&json!({ "schema": "kicad_multiboard_netlist_v1", "title": schematic.title, "net_count": list.len(), "nets": list }))
}

fn bom_row(module: &str, reference: &str, value: &str, footprint: &str, category: &str) -> Value {
    json!({ "module": module, "reference": reference, "value": value, "footprint": footprint, "category": category, "quantity": 1 })
}

pub fn system_bom(schematic: &Schematic) -> String {
    let mut rows = Vec::new();
    for module in &schematic.modules {
        let title = if module.title.is_empty() { &module.id } else { &module.title };
        rows.push(bom_row(&module.id, &module.id, title, &module.pcb_path, "Board Module"));
        let pcb = schematic.resolve_path(&module.pcb_path);
        if pcb.exists() {
            for part in pcb_geometry(&pcb).into_iter().flat_map(|geometry| geometry.components) {
                rows.push(bom_row(&module.id, &part.reference, &part.value, &part.footprint, if part.is_connector { "Connector" } else { "Component" }));
            }
        } else {
            rows.extend(module.entries.iter().map(|entry| bom_row(&module.id, &entry.reference, &entry.value, &entry.footprint, "Connector")));
        }
    }
    for connection in schematic.connections.iter().filter(|connection| connection.kind != ConnectionType::Direct) {
        let mut description = connection.kind.name().to_owned();
        if connection.cable_length_mm > 0.0 {
            description += &format!(" {}mm", connection.cable_length_mm as i64);
        }
        if !connection.wire_gauge.is_empty() {
            description += &format!(" {}", connection.wire_gauge);
        }
        let label = if connection.label.is_empty() { &connection.id } else { &connection.label };
        rows.push(bom_row("SYSTEM", &connection.id, label, &description, "Cable/Harness"));
    }
    dump(&json!({ "schema": "kicad_multiboard_bom_v1", "items": rows }))
}
