// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/multiboard/mb_eco.cpp.

use std::collections::HashMap;
use std::path::Path;

use serde_json::json;

use super::discovery::discover_child_module;
use super::erc::{dump, is_directional_pair};
use super::schematic::{BoardEntry, Module, Schematic};
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::same_file::same_file_on_disk;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Change {
    AddEntry,
    PinCount,
    AddPin,
    PinNet,
    Position,
    RemoveEntry,
    Snapshot,
    PushSwap,
    PushNet,
}

impl Change {
    fn category(self) -> &'static str {
        match self {
            Change::AddEntry => "Add Board Entry",
            Change::PinCount => "Update Pin Count",
            Change::AddPin => "Add Pin",
            Change::PinNet => "Update Pin Net",
            Change::Position => "Update Connector Position",
            Change::RemoveEntry => "Remove Board Entry",
            Change::Snapshot => "Refresh Board Snapshot",
            Change::PushSwap => "Push Pin-Swap Net",
            Change::PushNet => "Propagate System Net",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct EcoAction {
    pub id: String,
    change: Change,
    pub module_id: String,
    pub entry: String,
    pub pin: String,
    pub old_value: String,
    pub new_value: String,
    pub description: String,
}

impl EcoAction {
    pub fn category(&self) -> &'static str {
        self.change.category()
    }

    pub fn target(&self) -> String {
        match (self.entry.is_empty(), self.pin.is_empty()) {
            (true, _) => self.module_id.clone(),
            (false, true) => self.entry.clone(),
            (false, false) => format!("{}.{}", self.entry, self.pin),
        }
    }
}

fn or_unconnected(net: &str) -> String {
    if net.is_empty() { "(unconnected)" } else { net }.to_owned()
}

fn live_module(schematic: &Schematic, module: &Module) -> Option<Module> {
    let pcb = schematic.resolve_path(&module.pcb_path);
    pcb.exists().then(|| discover_child_module(&pcb, &schematic.base_dir, &module.id))
}

type Found = (Change, String, String, String, String, String);

fn entry_changes(module: &str, old: &BoardEntry, live: &BoardEntry) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    let reference = &live.reference;
    if old.pins.len() != live.pins.len() {
        let pins = |entry: &BoardEntry| format!("{} pins", entry.pins.len());
        found.push((Change::PinCount, reference.clone(), String::new(), pins(old), pins(live), format!("Update pin count of {module}:{reference}")));
    }
    for pin in &live.pins {
        match old.pin(&pin.number) {
            None => {
                let description = format!("Add pin {reference}.{} ({}) to {module}", pin.number, pin.net_name);
                found.push((Change::AddPin, reference.clone(), pin.number.clone(), "(none)".to_owned(), pin.net_name.clone(), description));
            }
            Some(known) if known.net_name != pin.net_name => {
                let description = format!("Sync net on {module}:{reference}.{} from child PCB", pin.number);
                found.push((Change::PinNet, reference.clone(), pin.number.clone(), or_unconnected(&known.net_name), or_unconnected(&pin.net_name), description));
            }
            Some(_) => {}
        }
    }
    let moved = (0..2).any(|axis| (old.at_mm[axis] - live.at_mm[axis]).abs() > 0.05);
    if moved || (old.rot_deg - live.rot_deg).abs() > 0.1 {
        let at = |entry: &BoardEntry| format!("({:.6}, {:.6})", entry.at_mm[0], entry.at_mm[1]);
        found.push((Change::Position, reference.clone(), String::new(), at(old), at(live), format!("Update connector 3D mating coordinates for {module}:{reference}")));
    }
    found
}

pub fn import_eco(schematic: &Schematic) -> Vec<EcoAction> {
    let mut actions = Vec::new();
    for module in &schematic.modules {
        let Some(live) = live_module(schematic, module) else { continue };
        let id = &module.id;
        let mut found = Vec::new();
        for entry in &live.entries {
            let reference = &entry.reference;
            match module.entry(reference) {
                Some(old) => found.extend(entry_changes(id, old, entry)),
                None => {
                    let shown = format!("{reference} ({} pins)", entry.pins.len());
                    found.push((Change::AddEntry, reference.clone(), String::new(), "(none)".to_owned(), shown, format!("Add newly discovered connector {reference} to {id}")));
                }
            }
        }
        for entry in module.entries.iter().filter(|entry| live.entry(&entry.reference).is_none()) {
            let reference = &entry.reference;
            found.push((Change::RemoveEntry, reference.clone(), String::new(), reference.clone(), "(removed)".to_owned(), format!("Remove deleted connector {reference} from {id}")));
        }
        if live.source_hash != module.source_hash {
            let short = |hash: &str| hash.get(..8).unwrap_or("(none)").to_owned();
            let description = format!("Update recorded child board fingerprint for {id}");
            found.push((Change::Snapshot, String::new(), String::new(), short(&module.source_hash), short(&live.source_hash), description));
        }
        for (change, entry, pin, old_value, new_value, description) in found {
            let number = format!("ECO_IMP_{}", actions.len() + 1);
            actions.push(EcoAction { id: number, change, module_id: id.clone(), entry, pin, old_value, new_value, description });
        }
    }
    actions
}

pub fn push_eco(schematic: &Schematic) -> Vec<EcoAction> {
    let mut actions = Vec::new();
    let mut live: HashMap<&str, Option<Module>> = HashMap::new();
    for connection in &schematic.connections {
        let Some(module) = schematic.module(&connection.to_module) else { continue };
        let known = live.entry(module.id.as_str()).or_insert_with(|| live_module(schematic, module));
        let Some(entry) = known.as_ref().and_then(|live| live.entry(&connection.to_entry)) else { continue };
        for map in &connection.pin_mappings {
            let wanted = if map.system_net.is_empty() { &map.from_net } else { &map.system_net };
            let Some(pin) = entry.pin(&map.to_pin).filter(|pin| !wanted.is_empty() && pin.net_name != *wanted) else { continue };
            if map.is_accepted() || !map.swapped && is_directional_pair(&pin.net_name, wanted) {
                continue;
            }
            let (reference, to) = (&connection.to_entry, &connection.to_module);
            actions.push(EcoAction {
                id: format!("ECO_PUSH_{}", actions.len() + 1),
                change: if map.swapped { Change::PushSwap } else { Change::PushNet },
                module_id: to.clone(),
                entry: reference.clone(),
                pin: map.to_pin.clone(),
                old_value: or_unconnected(&pin.net_name),
                new_value: wanted.clone(),
                description: format!("Update pad {reference}.{} on {to} to net '{wanted}' (from {})", map.to_pin, connection.id),
            });
        }
    }
    actions
}

pub struct PadNets {
    pub nets: Vec<String>,
    pub pads: Vec<(Kiid, String, i32)>,
}

pub fn pad_nets(schematic: &Schematic, actions: &[EcoAction], path: &Path, board: &Board) -> Result<PadNets, String> {
    schematic.verify()?;
    let mut nets = board.nets.clone();
    let mut changed = Vec::new();
    for action in actions {
        let module = schematic.module(&action.module_id).filter(|module| same_file_on_disk(&schematic.resolve_path(&module.pcb_path), path));
        module.ok_or("Target the open child PCB for every selected action")?;
        let found = board.footprints.iter().find(|footprint| footprint.reference() == action.entry && !footprint.locked);
        let footprint = found.ok_or("Missing or locked connector")?;
        let known = nets.iter().position(|net| *net == action.new_value);
        let net = known.unwrap_or_else(|| {
            nets.push(action.new_value.clone());
            nets.len() - 1
        });
        let mut pads = footprint.pads.iter().filter(|pad| pad.number == action.pin).peekable();
        if pads.peek().is_none() {
            return Err(format!("Missing pad: {}", action.target()));
        }
        if pads.any(|pad| or_unconnected(board.net_name(pad.net)) != action.old_value) {
            return Err(format!("Locked or changed pad: {}", action.target()));
        }
        changed.push((footprint.uuid, action.pin.clone(), net as i32));
    }
    Ok(PadNets { nets, pads: changed })
}

fn sync_pin(schematic: &mut Schematic, action: &EcoAction, live: &Module) -> bool {
    let Some(found) = live.entry(&action.entry).and_then(|entry| entry.pin(&action.pin)) else { return false };
    let Some(entry) = schematic.module_mut(&action.module_id).and_then(|module| module.entry_mut(&action.entry)) else { return false };
    match entry.pin_mut(&action.pin) {
        Some(pin) => pin.clone_from(found),
        None => entry.pins.push(found.clone()),
    }
    for connection in &mut schematic.connections {
        let (from, to) = ([&connection.from_module, &connection.from_entry], [&connection.to_module, &connection.to_entry]);
        let changed = [&action.module_id, &action.entry];
        for map in &mut connection.pin_mappings {
            if from == changed && map.from_pin == action.pin {
                map.from_net.clone_from(&found.net_name);
            }
            if to == changed && map.to_pin == action.pin {
                map.to_net.clone_from(&found.net_name);
            }
        }
    }
    true
}

pub fn apply_import(schematic: &mut Schematic, actions: &[EcoAction]) -> Result<(), String> {
    let mut known: HashMap<String, Module> = HashMap::new();
    for action in actions {
        let id = &action.module_id;
        if !known.contains_key(id) {
            let module = schematic.module(id).ok_or_else(|| format!("Module not found: {id}"))?;
            known.insert(id.clone(), live_module(schematic, module).ok_or_else(|| format!("Child PCB missing for module: {id}"))?);
        }
        let live = &known[id];
        if matches!(action.change, Change::PinNet | Change::AddPin) {
            if !sync_pin(schematic, action, live) {
                return Err("Incomplete ECO import".to_owned());
            }
            continue;
        }
        let module = schematic.module_mut(id).ok_or_else(|| format!("Module not found: {id}"))?;
        let entry = live.entry(&action.entry);
        match (action.change, entry) {
            (Change::AddEntry, Some(entry)) => module.entries.push(entry.clone()),
            (Change::RemoveEntry, _) => module.entries.retain(|entry| entry.reference != action.entry),
            (Change::PinCount | Change::Position, Some(entry)) => module.entries.iter_mut().filter(|old| old.reference == action.entry).for_each(|old| old.clone_from(entry)),
            (Change::Snapshot, _) => {
                module.source_hash.clone_from(&live.source_hash);
                module.board_mm = live.board_mm;
            }
            _ => return Err("Incomplete ECO import".to_owned()),
        }
    }
    Ok(())
}

pub fn actions_json(actions: &[EcoAction]) -> String {
    let list = actions.iter().map(|action| {
        let push = matches!(action.change, Change::PushSwap | Change::PushNet);
        json!({
            "id": action.id, "enabled": true, "direction": if push { "update_child_board" } else { "import_from_child" }, "category": action.category(),
            "module": action.module_id, "target": action.target(), "old_value": action.old_value, "new_value": action.new_value, "description": action.description,
        })
    });
    dump(&json!({ "schema": "kicad_multiboard_eco_v1", "action_count": actions.len(), "actions": list.collect::<Vec<_>>() }))
}
