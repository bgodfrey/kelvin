// Port of KiCad 10.0.8 eeschema/tools/backannotate.cpp (PlanBackannotateUnitSwaps, the unit swap pass of BACK_ANNOTATE::applyChangelist,
// BACK_ANNOTATE::applyPinSwaps) and eeschema/tools/sch_tool_utils.cpp (SwapPinGeometry, SymbolHasSheetInstances, GetSheetNamesFromPaths).

use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use crate::font::strings::escape_html;
use crate::kiid::Kiid;
use crate::pcb::drc::engine::describe_ref;
use crate::sch::annotate::Reference;
use crate::sch::common::KiidPath;
use crate::sch::connectivity::design::Design as Resolver;
use crate::sch::hierarchy::Schematic;
use crate::sch::lib_symbol::{LibItem, LibSymbol, PinType, PowerKind};
use crate::sch::netlist::xml::unit_pin_info;
use crate::sch::screen::SchItem;
use crate::sch::symbol::Symbol;

use super::commit::Commit;
use super::design::{DocId, Item};
use super::sch_back_annotate::{PcbFootprint, Reporter, Severity};
use super::sch_back_annotate_nets::{Lookup, Nets};
use super::sch_change_symbols::append_lib_symbol;
use super::{CommandError, sch_wire};

pub(super) struct UnitCandidate {
    pub sch_nets_by_pin: BTreeMap<String, String>,
    pub unit_pin_numbers: Vec<String>,
}

#[derive(Default)]
pub(super) struct UnitSwapPlan {
    pub mapping_ok: bool,
    pub identity: bool,
    pub steps: Vec<(usize, usize)>,
    pub swapped: BTreeSet<usize>,
}

fn nets_in_unit_order(pins: &[String], net_by_pin: &BTreeMap<String, String>) -> Vec<String> {
    if pins.is_empty() {
        return net_by_pin.values().cloned().collect();
    }
    pins.iter().map(|pin| net_by_pin.get(pin).cloned().unwrap_or_default()).collect()
}

pub(super) fn plan_backannotate_unit_swaps(candidates: &[UnitCandidate], pcb_pin_map: &BTreeMap<String, String>) -> UnitSwapPlan {
    let mut plan = UnitSwapPlan::default();
    if candidates.len() < 2 {
        plan.mapping_ok = true;
        return plan;
    }
    let mut desired_target: BTreeMap<usize, usize> = BTreeMap::new();
    let mut used_targets: BTreeSet<usize> = BTreeSet::new();
    for (candidate_index, candidate) in candidates.iter().enumerate() {
        let pcb_nets_by_pin: BTreeMap<String, String> =
            candidate.unit_pin_numbers.iter().map(|pin| (pin.clone(), pcb_pin_map.get(pin).cloned().unwrap_or_default())).collect();
        let pcb_nets = nets_in_unit_order(&candidate.unit_pin_numbers, &pcb_nets_by_pin);
        let matched = (0..candidates.len()).filter(|index| !used_targets.contains(index)).find(|&index| {
            let potential = &candidates[index];
            nets_in_unit_order(&potential.unit_pin_numbers, &potential.sch_nets_by_pin) == pcb_nets
        });
        let Some(target) = matched else { return plan };
        desired_target.insert(candidate_index, target);
        used_targets.insert(target);
    }
    plan.mapping_ok = true;
    plan.identity = (0..candidates.len()).all(|index| desired_target.get(&index) == Some(&index));
    if plan.identity {
        return plan;
    }
    let mut visited: BTreeSet<usize> = BTreeSet::new();
    for start in 0..candidates.len() {
        if visited.contains(&start) {
            continue;
        }
        let mut cycle = Vec::new();
        let mut current = start;
        while !visited.contains(&current) {
            visited.insert(current);
            cycle.push(current);
            match desired_target.get(&current) {
                Some(&next) if next != current => current = next,
                _ => break,
            }
        }
        if cycle.len() < 2 {
            continue;
        }
        for at in (1..cycle.len()).rev() {
            plan.steps.push((cycle[at - 1], cycle[at]));
            plan.swapped.insert(cycle[at - 1]);
            plan.swapped.insert(cycle[at]);
        }
    }
    plan
}

pub(super) struct UnitSwap {
    pub screen: usize,
    pub id: Kiid,
    pub sheet_path: KiidPath,
    pub unit: i32,
}

#[derive(Default)]
pub(super) struct UnitSwaps {
    pub swaps: Vec<UnitSwap>,
    pub skipped: BTreeSet<(KiidPath, Kiid)>,
    pub count: usize,
}

fn lib_pin_unit(lib: &LibSymbol, index: Option<usize>) -> Option<i32> {
    match lib.items.get(index?) {
        Some(LibItem::Pin(pin)) => Some(pin.unit),
        _ => None,
    }
}

fn pin_numbers_of_unit(symbol: &Symbol, lib: Option<&LibSymbol>, unit: i32) -> Vec<String> {
    symbol
        .pins
        .iter()
        .filter(|pin| lib.and_then(|lib| lib_pin_unit(lib, pin.lib_pin)).is_none_or(|pin_unit| unit == 0 || pin_unit == 0 || pin_unit == unit))
        .map(|pin| pin.number.clone())
        .collect()
}

struct SymUnit<'a> {
    reference: &'a Reference,
    shown: String,
    current_unit: i32,
    sch_nets_by_pin: BTreeMap<String, String>,
    unit_pin_numbers: Vec<String>,
}

pub(super) fn plan_unit_swaps(nets: &Nets, changes: &[(Reference, Rc<PcbFootprint>)], dry_run: bool, reporter: &mut Reporter) -> UnitSwaps {
    let mut result = UnitSwaps::default();
    let mut groups: Vec<(&Rc<PcbFootprint>, Vec<&Reference>)> = Vec::new();
    for (reference, data) in changes {
        match groups.iter_mut().find(|(known, _)| Rc::ptr_eq(known, data)) {
            Some((_, items)) => items.push(reference),
            None => groups.push((data, vec![reference])),
        }
    }
    groups.sort_by_key(|(data, _)| data.order);
    for (data, items) in groups {
        let mut units: Vec<SymUnit> = Vec::new();
        for reference in items {
            let Some(symbol) = super::sch_back_annotate::symbol_of(nets.schematic, reference) else { continue };
            let Some(sheet) = nets.schematic.hierarchy.iter().position(|path| path.path == reference.sheet_path) else { continue };
            let selected_unit = nets.resolver.unit_selection(symbol, sheet);
            let current_unit = [reference.unit, selected_unit, symbol.unit].into_iter().find(|&unit| unit > 0).unwrap_or(0);
            let lib = nets.resolver.lib_symbol(reference.screen, symbol);
            let unit_pin_numbers = match (lib, current_unit) {
                (Some(lib), unit) if unit > 0 => unit_pin_info(lib).into_iter().nth(unit as usize - 1).map(|(_, numbers)| numbers).unwrap_or_default(),
                _ => Vec::new(),
            };
            let sch_nets_by_pin = pin_numbers_of_unit(symbol, lib, selected_unit)
                .into_iter()
                .map(|number| {
                    let net = match nets.pin_net(symbol, reference, &number) {
                        Lookup::Net(net) => net.name,
                        Lookup::Missing | Lookup::Unconnected => String::new(),
                    };
                    (number, net)
                })
                .collect();
            let shown = nets.resolver.symbol_ref(reference.screen, symbol, sheet, true);
            units.push(SymUnit { reference, shown, current_unit, sch_nets_by_pin, unit_pin_numbers });
        }
        units.sort_by(|a, b| a.shown.cmp(&b.shown));
        if units.len() < 2 {
            continue;
        }
        let candidates: Vec<UnitCandidate> = units
            .iter()
            .map(|unit| UnitCandidate { sch_nets_by_pin: unit.sch_nets_by_pin.clone(), unit_pin_numbers: unit.unit_pin_numbers.clone() })
            .collect();
        let plan = plan_backannotate_unit_swaps(&candidates, &data.pin_map);
        if !plan.mapping_ok || plan.identity {
            continue;
        }
        for (first, second) in plan.steps {
            let (first_unit, second_unit) = (units[first].current_unit, units[second].current_unit);
            units[first].current_unit = second_unit;
            units[second].current_unit = first_unit;
            for index in [first, second] {
                let reference = units[index].reference;
                result.skipped.insert((reference.sheet_path.clone(), reference.symbol));
            }
            let name = |index: usize, unit: i32| {
                let reference = units[index].reference;
                let symbol = super::sch_back_annotate::symbol_of(nets.schematic, reference).expect("a unit of the plan has its symbol");
                let text = nets.resolver.sub_reference(reference.screen, symbol, unit, false);
                if text.is_empty() { unit.to_string() } else { text }
            };
            let reference = units[first].reference;
            let symbol = super::sch_back_annotate::symbol_of(nets.schematic, reference).expect("a unit of the plan has its symbol");
            let sheet = nets.schematic.hierarchy.iter().position(|path| path.path == reference.sheet_path).expect("a unit of the plan has its sheet");
            let base = nets.resolver.symbol_ref(reference.screen, symbol, sheet, false);
            reporter.head.push((Severity::Action, format!("Swap {} unit {} with unit {}.", describe_ref(&base), name(first, first_unit), name(second, second_unit))));
            result.count += 1;
        }
        if !dry_run {
            for index in plan.swapped {
                let reference = units[index].reference;
                result.swaps.push(UnitSwap { screen: reference.screen, id: reference.symbol, sheet_path: reference.sheet_path.clone(), unit: units[index].current_unit });
            }
        }
    }
    result
}

#[derive(Default)]
pub(super) struct PinSwaps {
    pub pairs: Vec<(String, String)>,
    pub swapped: BTreeSet<String>,
    pub count: usize,
}

struct PinChange {
    number: String,
    current_net: String,
    target_net: String,
}

fn is_power_pin(lib: &LibSymbol, index: usize) -> bool {
    let Some(LibItem::Pin(pin)) = lib.items.get(index) else { return false };
    pin.kind == PinType::PowerIn && (lib.power != PowerKind::Normal || !pin.visible)
}

pub(super) struct Sharing {
    pub shared: bool,
    pub sheet_paths: BTreeSet<String>,
    pub other_projects: BTreeSet<String>,
}

pub(super) fn symbol_has_sheet_instances(symbol: &Symbol, current_project: &str) -> Sharing {
    let unique_paths: BTreeSet<&KiidPath> = symbol.instances.iter().map(|instance| &instance.path).collect();
    let sheet_paths: BTreeSet<String> = symbol.instances.iter().filter(|instance| !instance.path.0.is_empty()).map(|instance| instance.path.as_string()).collect();
    let other_projects: BTreeSet<String> = symbol
        .instances
        .iter()
        .filter(|instance| !instance.project_name.is_empty() && (current_project.is_empty() || instance.project_name != current_project))
        .map(|instance| instance.project_name.clone())
        .collect();
    let shared_within_project = unique_paths.len() > 1;
    Sharing {
        shared: shared_within_project || !other_projects.is_empty(),
        sheet_paths: if shared_within_project { sheet_paths } else { BTreeSet::new() },
        other_projects,
    }
}

pub(super) fn sheet_names_from_paths(schematic: &Schematic, resolver: &Resolver, paths: &BTreeSet<String>) -> BTreeSet<String> {
    paths
        .iter()
        .map(|text| {
            let path = KiidPath::parse(text);
            let Some(sheet) = schematic.hierarchy.iter().position(|sheet| sheet.path == path) else { return text.clone() };
            let names: Vec<String> = (1..path.0.len()).map(|level| resolver.sheet_name(sheet, level)).filter(|name| !name.is_empty()).collect();
            if names.is_empty() { resolver.path_human_readable(sheet, false, true) } else { names.join("/") }
        })
        .collect()
}

pub(super) fn accumulate(items: impl IntoIterator<Item = String>) -> String {
    items.into_iter().collect::<Vec<_>>().join(", ")
}

pub(super) fn plan_pin_swaps(nets: &Nets, reference: &Reference, symbol: &Symbol, data: &PcbFootprint, allow: bool, reporter: &mut Reporter) -> PinSwaps {
    let mut swaps = PinSwaps::default();
    let Some(lib) = nets.resolver.lib_symbol(reference.screen, symbol) else { return swaps };
    let mut mismatches: Vec<PinChange> = Vec::new();
    for (number, desired) in &data.pin_map {
        let Some(pin) = symbol.pins.iter().find(|pin| &pin.number == number) else { continue };
        let Some(lib_pin) = pin.lib_pin else { continue };
        if is_power_pin(lib, lib_pin) {
            continue;
        }
        let current = match nets.pin_net(symbol, reference, number) {
            Lookup::Net(net) => net.name,
            Lookup::Missing | Lookup::Unconnected => String::new(),
        };
        if desired.is_empty() || current.is_empty() || *desired == current {
            continue;
        }
        mismatches.push(PinChange { number: number.clone(), current_net: current, target_net: desired.clone() });
    }
    if mismatches.len() < 2 {
        return swaps;
    }
    let described = describe_ref(&reference.reference);
    let current_project = &nets.schematic.project_name;
    let sharing = symbol_has_sheet_instances(symbol, current_project);
    let friendly = if sharing.shared && !sharing.sheet_paths.is_empty() { sheet_names_from_paths(nets.schematic, nets.resolver, &sharing.sheet_paths) } else { BTreeSet::new() };
    let mut handled = vec![false; mismatches.len()];
    for i in 0..mismatches.len() {
        if handled[i] {
            continue;
        }
        let partner = (0..mismatches.len()).find(|&candidate| {
            candidate != i && !handled[candidate] && mismatches[candidate].current_net == mismatches[i].target_net && mismatches[candidate].target_net == mismatches[i].current_net
        });
        let Some(partner) = partner else { continue };
        let (a, b) = (escape_html(&mismatches[i].number), escape_html(&mismatches[partner].number));
        if !allow || sharing.shared {
            let message = if !sharing.other_projects.is_empty() {
                let others: Vec<String> = sharing.other_projects.iter().filter(|name| current_project.is_empty() || *name != current_project).cloned().collect();
                if others.is_empty() {
                    format!("Would swap {described} pins {a} and {b} to match PCB, but the symbol is shared across other projects.")
                } else {
                    format!("Would swap {} pins {a} and {b} to match PCB, but the symbol is shared across other projects ({}).", reference.reference, accumulate(others))
                }
            } else if !friendly.is_empty() {
                format!("Would swap {described} pins {a} and {b} to match PCB, but the symbol is used by multiple sheet instances ({}).", accumulate(friendly.iter().cloned()))
            } else if sharing.shared {
                format!("Would swap {described} pins {a} and {b} to match PCB, but the symbol is shared.")
            } else {
                format!("Would swap {described} pins {a} and {b} to match PCB, but unconstrained pin swaps are disabled in the schematic preferences.")
            };
            reporter.head.push((Severity::Info, message));
            handled[i] = true;
            handled[partner] = true;
            continue;
        }
        handled[i] = true;
        handled[partner] = true;
        swaps.pairs.push((mismatches[i].number.clone(), mismatches[partner].number.clone()));
        swaps.swapped.insert(mismatches[i].number.clone());
        swaps.swapped.insert(mismatches[partner].number.clone());
        swaps.count += 1;
        reporter.head.push((Severity::Action, format!("Swap {described} pins {a} and {b} to match PCB.")));
    }
    swaps
}

fn swap_pin_geometry(lib: &mut LibSymbol, first: usize, second: usize) {
    let geometry = |lib: &LibSymbol, index: usize| match &lib.items[index] {
        LibItem::Pin(pin) => Some((pin.position, pin.orientation, pin.length)),
        _ => None,
    };
    let (Some(a), Some(b)) = (geometry(lib, first), geometry(lib, second)) else { return };
    for (index, (position, orientation, length)) in [(first, b), (second, a)] {
        if let LibItem::Pin(pin) = &mut lib.items[index] {
            pin.position = position;
            pin.orientation = orientation;
            pin.length = length;
        }
    }
}

pub(super) fn apply_pin_swaps(commit: &mut Commit, screen: usize, id: Kiid, pairs: &[(String, String)]) -> Result<(), CommandError> {
    let doc = DocId::Screen(screen);
    let Some(mut symbol) = commit.design().sch_symbol(doc, id).cloned() else {
        return Ok(());
    };
    let name = symbol.sch_symbol_library_name();
    let Some(mut lib) = commit.design().lib_symbol(doc, &name).cloned() else { return Ok(()) };
    let index_of = |number: &String| symbol.pins.iter().find(|pin| &pin.number == number).and_then(|pin| pin.lib_pin);
    for (first, second) in pairs {
        if let (Some(first), Some(second)) = (index_of(first), index_of(second)) {
            swap_pin_geometry(&mut lib, first, second);
        }
    }
    let shared = commit.design().screen(doc).items.iter().any(|item| matches!(item, SchItem::Symbol(other) if other.uuid != id && other.sch_symbol_library_name() == name));
    let entry = if shared {
        lib.name = symbol.lib_id.format();
        lib.lib_id = symbol.lib_id.clone();
        symbol.lib_name.clear();
        append_lib_symbol(commit, doc, &mut symbol, lib)?
    } else {
        commit.replace_lib_symbol(doc, &name, lib.clone());
        lib
    };
    symbol.update_pins(Some(&entry));
    commit.modify(doc, id, |item| *item = Item::Sch(SchItem::Symbol(symbol)))?;
    sch_wire::clean_up(commit, doc)
}
