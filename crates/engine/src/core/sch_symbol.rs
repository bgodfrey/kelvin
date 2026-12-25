// Port of KiCad 10.0.8 eeschema/picksymbol.cpp (SCH_EDIT_FRAME::SelectUnit, SelectBodyStyle), with
// SCH_EDIT_TOOL::CycleBodyStyle (eeschema/tools/sch_edit_tool.cpp), FindSymbolByRefAndUnit and
// GetUnplacedUnitsForSymbol (eeschema/tools/sch_tool_utils.cpp), and SCH_DRAWING_TOOLS::PlaceNextSymbolUnit with
// the placement of a given symbol by SCH_DRAWING_TOOLS::PlaceSymbol (eeschema/tools/sch_drawing_tools.cpp).

use crate::core::Effect;
use std::collections::BTreeSet;

use crate::kiid::Kiid;
use crate::sch::annotate::{Reference, SymbolFilter, set_unit_selection, sheet_symbols, symbol_ref};
use crate::sch::common::KiidPath;
use crate::sch::connectivity::design::Design as Resolver;
use crate::sch::screen::SchItem;
use crate::sch::symbol::Symbol;
use crate::sch::wires;

use super::sch_item::placed_symbol;
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::sch_properties::current_sheet;
use super::{CommandError, sch_create, sch_edit, sch_item};

pub(super) const SYMBOL_SET_UNIT: CommandDef = CommandDef {
    name: "symbol.set_unit",
    effects: &[Effect::ContactsLibraryServer],
    title: "Change a symbol's unit",
    description: "Changes the unit of a multi-unit symbol on the sheet path that the document is edited on, as KiCad's \
                  unit menu does. The unit count comes from the symbol library. A unit above the count becomes the \
                  last unit. When a symbol with the same reference already has the new unit, swap gives that symbol \
                  the old unit; without swap, both symbols have the new unit. Autoplaced fields are placed again.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The symbol.").required(),
        ArgDef::new("unit", ArgKind::Integer, "The new unit, from 1.").required(),
        ArgDef::new("swap", ArgKind::Bool, "Whether a symbol that already has the new unit takes the old unit.").default("false"),
        ArgDef::new("autoplace_fields", ArgKind::Bool, "Re-place this symbol's fields if they are autoplaced; false leaves them in place.").default("true"),
    ],
    kicad_actions: &[],
    run: symbol_set_unit,
};

pub(super) const SYMBOL_SET_BODY_STYLE: CommandDef = CommandDef {
    name: "symbol.set_body_style",
    effects: &[],
    title: "Change a symbol's body style",
    description: "Changes the body style of a symbol, such as its De Morgan alternate, as KiCad's body style command \
                  does. Without a body style, the next one is taken, and the last one wraps to the first. A body style \
                  above the count becomes the last one. The symbol's pins follow the new body style.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The symbol.").required(),
        ArgDef::new("body_style", ArgKind::Integer, "The new body style, from 1; without it, the next one."),
    ],
    kicad_actions: &["eeschema.InteractiveEdit.toggleDeMorgan"],
    run: symbol_set_body_style,
};

pub(super) const SYMBOL_PLACE_UNIT: CommandDef = CommandDef {
    name: "symbol.place_unit",
    effects: &[],
    title: "Place next unit",
    description: "Places a unit of a multi-unit symbol that the schematic lacks, as KiCad's place next unit does: a copy \
                  of the symbol with the new unit on every sheet path, the symbol's reference on the edited sheet \
                  path, and its fields, moved to the new anchor. Without a unit, the lowest unit that no symbol with \
                  the reference has (an unannotated reference counts only symbols of the same library symbol). \
                  Autoplaced fields are placed again, wires that the unit shorts are trimmed, and junctions are added \
                  where its pins land on wires.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "A placed unit of the symbol.").required(),
        ArgDef::new("at", ArgKind::Point, "The new unit's anchor in nanometres, a multiple of 100.").required(),
        ArgDef::new("unit", ArgKind::Integer, "The unit to place, from 1; without it, the lowest missing unit."),
        ArgDef::new("new_id", ArgKind::Id, "The uuid of the new unit; a new one is made when it is left out."),
    ],
    kicad_actions: &["eeschema.InteractiveDrawing.placeNextSymbolUnit"],
    run: symbol_place_unit,
};

fn symbol_of(commit: &Commit, id: Kiid) -> Result<(DocId, Symbol), CommandError> {
    let doc = commit.find(id)?;
    let found = commit.design().sch_item(doc, id);
    match found {
        Some(SchItem::Symbol(symbol)) => Ok((doc, symbol.clone())),
        _ => Err(CommandError::argument("id", format!("{id} is not a schematic symbol"))),
    }
}

fn positive(name: &str, value: i64) -> Result<i32, CommandError> {
    i32::try_from(value).ok().filter(|value| *value >= 1).ok_or_else(|| CommandError::argument(name, format!("{value} is not 1 or more")))
}

fn find_symbol_by_ref_and_unit(design: &Design, reference: &str, unit: i32) -> Option<Reference> {
    let schematic = design.schematic();
    for path in &schematic.hierarchy {
        let mut symbols: Vec<Reference> = Vec::new();
        sheet_symbols(&mut symbols, schematic, path, SymbolFilter::All, false);
        if let Some(found) = symbols.into_iter().find(|other| other.reference == reference && other.unit == unit) {
            return Some(found);
        }
    }
    None
}

fn symbol_set_unit(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let mut unit = positive("unit", args.int("unit"))?;
    let (doc, symbol) = symbol_of(commit, id)?;
    let unit_count = sch_create::cached_lib_symbol(commit, &symbol.lib_id)?.unit_count;
    if unit_count <= 1 {
        return Err(CommandError::Refused(format!("the library symbol {} has one unit", symbol.lib_id.format())));
    }
    let design = commit.design();
    let sheet = current_sheet(design, doc).cloned().ok_or_else(|| CommandError::Refused("the document is on no sheet path".to_string()))?;
    let current_unit = symbol.instance(&sheet.path).map_or(symbol.unit, |instance| instance.unit);
    if current_unit == unit {
        return Ok(());
    }
    unit = unit.min(unit_count);
    let other = find_symbol_by_ref_and_unit(design, &symbol_ref(&symbol, &sheet.path), unit);
    if let Some(other) = other.filter(|_| args.bool("swap")) {
        commit.modify(DocId::Screen(other.screen), other.symbol, |item| {
            if let Item::Sch(SchItem::Symbol(symbol)) = item {
                set_unit_selection(symbol, &other.sheet_path, current_unit);
                symbol.unit = current_unit;
            }
        })?;
    }
    let (_, mut symbol) = symbol_of(commit, id)?;
    symbol.unit = unit;
    set_unit_selection(&mut symbol, &sheet.path, unit);
    if symbol.fields_autoplaced && args.bool("autoplace_fields") {
        sch_edit::autoplace_placed_symbol(commit.design(), doc, &mut symbol);
    }
    commit.modify(doc, id, |slot| *slot = Item::Sch(SchItem::Symbol(symbol)))
}

fn symbol_set_body_style(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let (doc, symbol) = symbol_of(commit, id)?;
    let name = symbol.sch_symbol_library_name();
    let count = commit
        .design()
        .lib_symbol(doc, &name)
        .ok_or_else(|| CommandError::Refused(format!("the schematic has no library symbol {name}")))?
        .body_style_count();
    let mut body_style = match args.opt_int("body_style") {
        Some(value) => positive("body_style", value)?,
        None if symbol.body_style + 1 > count => 1,
        None => symbol.body_style + 1,
    };
    if count <= 1 {
        return Err(CommandError::Refused(format!("the library symbol {name} has one body style")));
    }
    if body_style == symbol.body_style {
        return Ok(());
    }
    body_style = body_style.min(count);
    commit.modify(doc, id, |item| {
        if let Item::Sch(SchItem::Symbol(symbol)) = item {
            symbol.body_style = body_style;
        }
    })
}

fn unplaced_units(design: &Design, symbol: &Symbol, path: &KiidPath, unit_count: i32) -> BTreeSet<i32> {
    let reference = symbol_ref(symbol, path);
    let unannotated = reference.ends_with('?');
    let schematic = design.schematic();
    let mut missing: BTreeSet<i32> = (1..=unit_count).collect();
    for sheet in &schematic.hierarchy {
        let mut found: Vec<Reference> = Vec::new();
        sheet_symbols(&mut found, schematic, sheet, SymbolFilter::All, false);
        for other in found {
            if other.reference != reference {
                continue;
            }
            let lib_id = placed_symbol(&schematic.screens[other.screen].screen, other.symbol).map(|placed| &placed.lib_id);
            if unannotated && lib_id != Some(&symbol.lib_id) {
                continue;
            }
            missing.remove(&other.unit);
        }
    }
    missing
}

pub fn unplaced_units_of_symbol(design: &Design, id: Kiid) -> Option<BTreeSet<i32>> {
    let (doc, symbol) = design.documents().into_iter().find_map(|doc| match doc {
        DocId::Screen(_) => design.sch_symbol(doc, id).map(|symbol| (doc, symbol)),
        _ => None,
    })?;
    let sheet = current_sheet(design, doc)?;
    let unit_count = design.lib_symbol(doc, &symbol.sch_symbol_library_name())?.unit_count;
    Some(unplaced_units(design, symbol, &sheet.path, unit_count))
}

pub fn sheet_of_other_unit(design: &Design, id: Kiid, unit: i32) -> Option<String> {
    let doc = design.documents().into_iter().find(|doc| matches!(doc, DocId::Screen(_)) && design.screen(*doc).items.iter().any(|item| item.uuid() == id))?;
    let symbol = design.sch_symbol(doc, id)?;
    let sheet = current_sheet(design, doc)?;
    let other = find_symbol_by_ref_and_unit(design, &symbol_ref(symbol, &sheet.path), unit).filter(|other| other.symbol != id)?;
    let schematic = design.schematic();
    let index = schematic.hierarchy.iter().position(|path| path.path == other.sheet_path)?;
    let resolver = Resolver::new(schematic, Vec::new(), design.text_vars.clone());
    let name = resolver.path_human_readable(index, true, true);
    Some(if name.is_empty() { "Root".to_owned() } else { name })
}

fn symbol_place_unit(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (doc, source) = symbol_of(commit, args.id("id"))?;
    let design = commit.design();
    let sheet = current_sheet(design, doc).cloned().ok_or_else(|| CommandError::Refused("the document is on no sheet path".to_string()))?;
    let unit_count = design.lib_symbol(doc, &source.sch_symbol_library_name()).map_or(0, |lib| lib.unit_count);
    if unit_count <= 1 {
        return Err(CommandError::Refused("this symbol has only one unit".to_string()));
    }
    let missing = unplaced_units(design, &source, &sheet.path, unit_count);
    let Some(&lowest) = missing.first() else {
        return Err(CommandError::Refused("all units of this symbol are already placed".to_string()));
    };
    let unit = match args.opt_int("unit") {
        Some(requested) if requested > 0 => {
            let requested = positive("unit", requested)?;
            if !missing.contains(&requested) {
                return Err(CommandError::Refused(format!("unit {requested} is already placed")));
            }
            requested
        }
        _ => lowest,
    };
    let at = sch_create::point_iu("at", args.point("at"))?;
    let mut symbol = source.clone();
    symbol.uuid = args.opt_id("new_id").unwrap_or_else(Kiid::random);
    for pin in &mut symbol.pins {
        pin.uuid = Kiid::random();
    }
    for instance in &mut symbol.instances {
        instance.unit = unit;
    }
    symbol.unit = unit;
    let reference = symbol_ref(&source, &sheet.path);
    let project_name = design.schematic().project_name.clone();
    sch_create::set_reference_on_paths(&mut symbol, std::slice::from_ref(&sheet.path), &reference, &project_name);
    let mut item = SchItem::Symbol(symbol);
    sch_item::move_item(&mut item, at - source.position);
    let SchItem::Symbol(mut symbol) = item else { unreachable!("the item is a symbol") };
    sch_edit::autoplace_placed_symbol(design, doc, &mut symbol);
    let id = symbol.uuid;
    commit.add(doc, Item::Sch(SchItem::Symbol(symbol)))?;
    let screen = commit.design().screen(doc);
    let points: Vec<Vec<_>> =
        screen.items.iter().filter(|item| item.uuid() == id).map(|item| wires::connection_points(item, &screen.lib_symbols)).collect();
    sch_create::trim_overlapping_wires(commit, doc, &points)?;
    sch_create::add_junctions_if_needed(commit, doc, &[id])
}
