// Port of KiCad 10.0.8 eeschema/tools/sch_edit_tool.cpp (SCH_EDIT_TOOL::SwapPins).

use crate::kiid::Kiid;
use crate::sch::connectivity::design::Design as Resolver;
use crate::sch::screen::SchItem;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::sch_back_annotate_swaps::{accumulate, apply_pin_swaps, sheet_names_from_paths, symbol_has_sheet_instances};
use super::CommandError;

pub(super) const PIN_SWAP_PINS: CommandDef = CommandDef {
    name: "pin.swap_pins",
    effects: &[],
    title: "Swap pins",
    description: "Swaps the positions of symbol pins as KiCad's Swap Pins command does: in the given order, each pin takes the position, \
                  orientation and length of the next pin, and the last pin takes the first one's (the pairs swap one after the other). \
                  The pins belong to one symbol. The symbol gets a library symbol of its own where other symbols use its entry. \
                  The wires of the pins are trimmed and the junctions follow. KiCad does this only when the schematic preference \
                  Allow unconstrained pin swaps is on: without allow_unconstrained_pin_swaps the command refuses. A symbol that has \
                  more than one sheet instance, or an instance of another project, is refused.",
    args: &[
        ArgDef::new("pins", ArgKind::Ids, "The pins of one symbol, at least two, in selection order.").required(),
        ArgDef::new(
            "allow_unconstrained_pin_swaps",
            ArgKind::Bool,
            "The schematic preference of that name: without it the command refuses.",
        )
        .default("false"),
    ],
    kicad_actions: &["eeschema.InteractiveEdit.swapPins"],
    run: pin_swap_pins,
};

fn pin_swap_pins(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    if !args.bool("allow_unconstrained_pin_swaps") {
        return Err(CommandError::Refused("Unconstrained pin swaps are disabled in the schematic preferences.".to_string()));
    }
    let design = commit.design();
    let mut symbol: Option<(usize, Kiid)> = None;
    let mut numbers = Vec::new();
    for &id in args.ids("pins") {
        let found = design.schematic().screens.iter().enumerate().find_map(|(screen, loaded)| {
            loaded.screen.items.iter().find_map(|item| match item {
                SchItem::Symbol(symbol) => symbol.pins.iter().find(|pin| pin.uuid == id).map(|pin| (screen, symbol.uuid, pin.number.clone())),
                _ => None,
            })
        });
        let (screen, symbol_id, number) = found.ok_or(CommandError::UnknownItem(id))?;
        if symbol.is_some_and(|known| known != (screen, symbol_id)) {
            return Err(CommandError::bad_argument("pins", "all pins must be on the same symbol"));
        }
        symbol = Some((screen, symbol_id));
        numbers.push(number);
    }
    let Some((screen, symbol_id)) = symbol.filter(|_| numbers.len() >= 2) else {
        return Err(CommandError::bad_argument("pins", "at least two pins are needed"));
    };
    let schematic = design.schematic();
    let SchItem::Symbol(parent) = schematic.screens[screen].screen.items.iter().find(|item| item.uuid() == symbol_id).expect("the symbol of a pin exists") else {
        unreachable!("the item of the pin is a symbol")
    };
    let sharing = symbol_has_sheet_instances(parent, &schematic.project_name);
    if sharing.shared {
        let resolver = Resolver::new(schematic, Vec::new(), design.text_vars.clone());
        let friendly = if sharing.sheet_paths.is_empty() { Default::default() } else { sheet_names_from_paths(schematic, &resolver, &sharing.sheet_paths) };
        let because = if !sharing.other_projects.is_empty() {
            let projects = accumulate(sharing.other_projects.iter().cloned());
            if projects.is_empty() { "symbols shared across other projects".to_string() } else { format!("symbols shared across other projects ({projects})") }
        } else if !friendly.is_empty() {
            format!("symbols used by multiple sheet instances ({})", accumulate(friendly))
        } else {
            "shared symbols".to_string()
        };
        return Err(CommandError::Refused(format!("Pin swaps are disabled for {because}. Duplicate the sheet to edit pins independently.")));
    }
    let pairs: Vec<(String, String)> = numbers.windows(2).map(|pair| (pair[0].clone(), pair[1].clone())).collect();
    apply_pin_swaps(commit, screen, symbol_id, &pairs)
}
