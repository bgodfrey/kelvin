use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_route::RouterInputs;
use super::pcb_route_guard::Guard;
use super::sch_back_annotate_swaps::{apply_pin_swaps, symbol_has_sheet_instances};
use super::sync::schematic_netlist;
use super::CommandError;
use crate::pcb::board_connected_item::ItemRef;
use crate::sch::{common::KiidPath, lib_symbol::LibItem, screen::SchItem};
use serde_json::json;

pub(super) const SWAP: CommandDef = CommandDef {
    name: "pin.swap_functions",
    effects: &[],
    title: "Swap chip pin functions",
    description: "Swap two unrouted pins on the schematic and board. Both pins must list the incoming function. Reports both firmware assignments.",
    args: &[
        ArgDef::new("reference", ArgKind::Text, "Chip reference, such as U1.").required(),
        ArgDef::new("first", ArgKind::Text, "First pin number.").required(),
        ArgDef::new("second", ArgKind::Text, "Second pin number.").required(),
    ],
    kicad_actions: &[],
    run: swap,
};

fn refuse(message: &str) -> CommandError {
    CommandError::Refused(message.to_owned())
}

fn swap(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let reference = args.text("reference");
    let numbers = [args.text("first"), args.text("second")];
    let design = commit.design();
    let sch = design.loaded_schematic()?;
    let board = design.loaded_board()?;
    let before = schematic_netlist(design, commit.project())?;
    let mut chips = before.components.iter().filter(|c| c.reference == reference);
    let chip = chips.next().filter(|c| chips.next().is_none() && c.kiids.len() == 1)
        .ok_or_else(|| refuse("Choose one annotated, single-unit chip."))?;
    let id = chip.kiids[0];
    let (screen, symbol) = sch.screens.iter().enumerate().find_map(|(i, _)| design.sch_symbol(DocId::Screen(i), id).map(|symbol| (i, symbol)))
        .ok_or_else(|| refuse("Cannot locate the placed chip."))?;
    let doc = DocId::Screen(screen);
    let lib = design.lib_symbol(doc, &symbol.sch_symbol_library_name()).ok_or_else(|| refuse("Missing library symbol."))?;
    if lib.unit_count > 1 || symbol_has_sheet_instances(symbol, &sch.project_name).shared {
        return Err(refuse("Choose a single-unit chip on an unshared sheet."));
    }
    let mut footprints = board.footprints.iter().enumerate().filter(|(_, fp)| fp.reference() == reference);
    let (index, fp) = footprints.next().filter(|(_, fp)| footprints.next().is_none() && KiidPath::parse(&fp.path) == chip.footprint_path())
        .ok_or_else(|| refuse("Update the board from the schematic to link the chip."))?;
    if fp.locked || board.group_locked_items().contains(&fp.uuid) {
        return Err(refuse("The chip is locked."));
    }
    let fp_id = fp.uuid;
    let data = design.open_connectivity()?;
    let mut pads = [0; 2];
    let mut nets = [0; 2];
    let mut functions = [String::new(), String::new()];
    let mut alternatives = [String::new(), String::new()];
    for (i, number) in numbers.iter().copied().enumerate() {
        let mut pins = symbol.pins.iter().filter(|p| p.number == number);
        let pin = pins.next().filter(|_| pins.next().is_none()).ok_or_else(|| refuse("Each number must identify exactly one pin."))?;
        let Some(LibItem::Pin(base)) = pin.lib_pin.and_then(|k| lib.items.get(k)) else { return Err(refuse("Missing library pin.")) };
        let source = chip.net(number).ok_or_else(|| refuse("Both pins need assigned nets."))?;
        let other = numbers[1 - i];
        let incoming = chip.net(other).ok_or_else(|| refuse("Both pins need assigned nets."))?;
        functions[i] = if pin.alt.is_empty() { base.name.clone() } else { pin.alt.clone() };
        if functions[i].is_empty() || functions[i] == "~" || source.pin_function != format!("{}_{number}", functions[i]) || (!pin.alt.is_empty() && !base.alternates.contains_key(&pin.alt)) {
            return Err(refuse("The active pin function is missing or ambiguous."));
        }
        let incoming = incoming.pin_function.strip_suffix(&format!("_{other}")).ok_or_else(|| refuse("Cannot identify the incoming function."))?;
        if incoming != base.name {
            if !base.alternates.contains_key(incoming) {
                return Err(refuse(&format!("{reference} pin {number} does not list {incoming}.")));
            }
            alternatives[i] = incoming.to_owned();
        }
        let mut matches = fp.pads.iter().enumerate().filter(|(_, p)| p.number == number);
        let (k, pad) = matches.next().filter(|_| matches.next().is_none()).ok_or_else(|| refuse("Each pin needs exactly one board pad."))?;
        if pad.net <= 0 || board.net_name(pad.net) != source.net_name || pad.pin_function != source.pin_function || pad.pin_type != source.pin_type {
            return Err(refuse("Update the board first. Its pad assignments differ from the schematic."));
        }
        let item = ItemRef::Pad { footprint: index as u32, pad: k as u32 };
        let entries = data.algo.item_entry(item);
        if data.algo.list.is_dirty() || entries.is_empty() || entries.iter().any(|&j| {
            let entry = &data.algo.list.items[j];
            !entry.valid() || entry.connected_items().iter().any(|&n| data.algo.list.items[n].parent != item)
        }) {
            return Err(refuse(&format!("Choose an unrouted pad. {reference} pad {number} may already touch copper.")));
        }
        pads[i] = k;
        nets[i] = pad.net;
    }
    if nets[0] == nets[1] || functions[0] == functions[1] {
        return Err(refuse("Choose two distinct nets and functions."));
    }
    let job = commit.run_job_arc();
    let inputs = RouterInputs::of(design, commit.project(), None, None);
    let guard = Guard::new(inputs.board_file(), &inputs, board, &job).ok_or_else(|| refuse("Could not check the original board."))?;
    let [a, b] = numbers;
    let firmware = format!("In {reference} firmware, move {} from pin {a} to {b} and {} from {b} to {a}.", functions[0], functions[1]);
    apply_pin_swaps(commit, screen, id, &[(numbers[0].to_owned(), numbers[1].to_owned())])?;
    commit.modify(doc, id, |slot| {
        if let Item::Sch(SchItem::Symbol(s)) = slot {
            for p in &mut s.pins {
                if let Some(i) = numbers.iter().position(|&n| n == p.number) {
                    p.alt.clone_from(&alternatives[i]);
                }
            }
        }
    })?;
    let after = schematic_netlist(commit.design(), commit.project())?;
    let updated = after.component_by_reference(reference).ok_or_else(|| refuse("Cannot verify swapped chip."))?;
    for c in &before.components {
        let next = after.component_by_reference(&c.reference).ok_or_else(|| refuse("Swap changed the component list."))?;
        for net in &c.nets {
            let mut expected = net.clone();
            if c.reference == reference && let Some(i) = numbers.iter().position(|&n| n == net.pin_name) {
                expected.pin_name = numbers[1 - i].to_owned();
                expected.pin_function = format!("{}_{}", functions[i], expected.pin_name);
            }
            if next.net(&expected.pin_name) != Some(&expected) {
                return Err(refuse("Swap would change other connections, generated net names or pin types."));
            }
        }
    }
    super::pcb_delete::modify_footprint(commit, fp_id, |fp| {
        for i in 0..2 {
            let pad = &mut fp.pads[pads[i]];
            pad.net = nets[1 - i];
            if let Some(net) = updated.net(numbers[i]) {
                pad.pin_function.clone_from(&net.pin_function);
                pad.pin_type.clone_from(&net.pin_type);
            }
        }
    })?;
    if !guard.harms(commit.design().pcb(), &job).is_some_and(|harms| harms.is_empty()) {
        return Err(refuse("The swap could break a connection or violate a board rule after the copper areas refill."));
    }
    commit.output(json!({ "firmware": firmware, "reference": reference, "before": numbers, "after": [b, a], "functions": functions }));
    Ok(())
}
