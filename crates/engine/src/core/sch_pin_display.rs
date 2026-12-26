// Port of KiCad 10.0.8 eeschema/dialogs/dialog_symbol_properties.cpp (TransferDataFromWindow: SetShowPinNames and SetShowPinNumbers of the placed symbol) and eeschema/sch_symbol.cpp (SCH_SYMBOL::SetShowPinNumbers and SetShowPinNames write the library symbol that the placed symbol holds).

use crate::kiid::Kiid;
use crate::sch::screen::SchItem;

use super::args::{ArgDef, ArgKind, Args, set_if_given};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::Item;
use super::sch_change_symbols::append_lib_symbol;
use super::CommandError;

pub(super) const SYMBOL_PIN_DISPLAY: CommandDef = CommandDef {
    name: "symbol.pin_display",
    effects: &[],
    title: "Show or hide the pin numbers and the pin names of a symbol",
    description: "Sets whether the pin numbers and the pin names of one placed symbol show, as the two check boxes Show \
                  pin numbers and Show pin names of KiCad's Symbol Properties dialog do. The setting is part of the \
                  library symbol that the placed symbol holds: the symbol keeps the cache entry that it has when no \
                  other symbol uses it, and takes a numbered entry of its own otherwise.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The symbol.").required(),
        ArgDef::new("numbers", ArgKind::Bool, "Whether the pin numbers show."),
        ArgDef::new("names", ArgKind::Bool, "Whether the pin names show."),
    ],
    kicad_actions: &[],
    run: symbol_pin_display,
};

fn symbol_pin_display(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    set_pin_display(commit, args.id("id"), args.opt_bool("numbers"), args.opt_bool("names"))
}

pub(super) fn set_pin_display(commit: &mut Commit, id: Kiid, numbers: Option<bool>, names: Option<bool>) -> Result<(), CommandError> {
    let doc = commit.find(id)?;
    let design = commit.design();
    let Some(mut symbol) = design.sch_symbol(doc, id).cloned() else {
        return Err(CommandError::argument("id", format!("{id} is not a schematic symbol")));
    };
    let name = symbol.sch_symbol_library_name();
    let Some(mut lib) = design.screen(doc).lib_symbols.get(&name).cloned() else {
        return Err(CommandError::argument("id", format!("{id} has no library symbol")));
    };
    set_if_given(&mut lib.show_pin_numbers, numbers);
    set_if_given(&mut lib.show_pin_names, names);
    let shared = design.screen(doc).items.iter().any(|item| matches!(item, SchItem::Symbol(other) if other.uuid != id && other.sch_symbol_library_name() == name));
    if shared {
        append_lib_symbol(commit, doc, &mut symbol, lib)?;
    } else {
        commit.set_lib_symbol(doc, &name, Some(lib))?;
    }
    commit.modify(doc, id, |slot| *slot = Item::Sch(SchItem::Symbol(symbol)))?;
    Ok(())
}
