// Port of KiCad 10.0.8 eeschema/dialogs/dialog_symbol_properties.cpp (the pin table: SetValue of the column Alternate, OnPinTableCellEdited, the update of the alternate assignments in TransferDataFromWindow) and SCH_SYMBOL::SyncOtherUnits (eeschema/sch_symbol.cpp, the update of the pins).

use crate::sch::screen::SchItem;
use crate::sch::symbol::Symbol;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::Item;
use super::sch_properties::{current_sheet, other_units};
use super::CommandError;
use crate::sch::lib_symbol::LibItem;

pub(super) const SYMBOL_PIN_ALT: CommandDef = CommandDef {
    name: "symbol.pin_alt",
    effects: &[],
    title: "Choose the alternate function of a pin",
    description: "Sets the alternate pin function of the pins of one placed symbol that have the given number, as the \
                  Alternate column of the pin table of KiCad's Symbol Properties dialog does. The base name of the \
                  library pin, or an empty text, clears the alternate. A name that the library pin does not list is \
                  refused. The pins with the same numbers on the other units of an annotated multi-unit symbol take \
                  the alternates of the symbol, as SyncOtherUnits does.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The symbol.").required(),
        ArgDef::new("number", ArgKind::Text, "The pin number.").required(),
        ArgDef::new("alt", ArgKind::Text, "The alternate name; the base name or an empty text for none.").required(),
    ],
    kicad_actions: &[],
    run: symbol_pin_alt,
};

fn symbol_pin_alt(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let doc = commit.find(id)?;
    let design = commit.design();
    let Some(mut symbol) = design.sch_symbol(doc, id).cloned() else {
        return Err(CommandError::argument("id", format!("{id} is not a schematic symbol")));
    };
    let Some(lib) = design.screen(doc).lib_symbols.get(&symbol.sch_symbol_library_name()).cloned() else {
        return Err(CommandError::argument("id", format!("{id} has no library symbol")));
    };
    let (number, alt) = (args.text("number"), args.text("alt"));
    if !symbol.pins.iter().any(|pin| pin.number == number) {
        return Err(CommandError::argument("number", format!("{id} has no pin {number:?}")));
    }
    for pin in symbol.pins.iter_mut().filter(|pin| pin.number == number) {
        let lib_pin = pin.lib_pin.and_then(|index| match lib.items.get(index) {
            Some(LibItem::Pin(lib_pin)) => Some(lib_pin),
            _ => None,
        });
        match lib_pin {
            Some(lib_pin) if alt == lib_pin.name => pin.alt.clear(),
            Some(lib_pin) if !alt.is_empty() && !lib_pin.alternates.contains_key(alt) => {
                return Err(CommandError::argument("alt", format!("pin {number} lists no alternate {alt:?}")));
            }
            _ => pin.alt = alt.to_string(),
        }
    }
    let sheet = current_sheet(design, doc).cloned();
    let synced = match &sheet {
        Some(sheet) if lib.unit_count > 1 => other_units(design, &symbol, sheet),
        _ => Vec::new(),
    };
    let model: Vec<(String, String)> = symbol.pins.iter().map(|pin| (pin.number.clone(), pin.alt.clone())).collect();
    commit.modify(doc, id, |slot| *slot = Item::Sch(SchItem::Symbol(symbol)))?;
    for (unit_doc, unit) in synced {
        let model = model.clone();
        commit.modify(unit_doc, unit, |slot| {
            if let Item::Sch(SchItem::Symbol(other)) = slot {
                sync_pins(other, &model);
            }
        })?;
    }
    Ok(())
}

fn sync_pins(other: &mut Symbol, model: &[(String, String)]) {
    for (number, alt) in model {
        for pin in other.pins.iter_mut().filter(|pin| pin.number == *number) {
            pin.alt = alt.clone();
        }
    }
}
