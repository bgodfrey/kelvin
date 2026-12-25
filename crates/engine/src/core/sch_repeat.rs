// Port of KiCad 10.0.8 eeschema/tools/sch_edit_tool.cpp (SCH_EDIT_TOOL::RepeatDrawItem), with SCH_ITEM::Duplicate
// (eeschema/sch_item.cpp), SCH_LABEL_BASE::IncrementLabel (eeschema/sch_label.cpp), IncrementString
// (common/increment.cpp), and the defaults of drawing.default_repeat_offset_x, default_repeat_offset_y, and
// repeat_label_increment (eeschema/eeschema_settings.cpp).

use crate::kiid::Kiid;
use crate::sch::lib_symbol::LibSymbol;
use crate::sch::screen::SchItem;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use crate::sch::annotate::{self, AnnotateScope, SymbolFilter};

use super::sch_change_symbols::append_lib_symbol;
use super::sch_annotate::{AnnotateOptions, annotate_symbols};
use super::sch_edit::{Target, clean_up_selection, selection};
use super::{CommandError, sch_item};

pub(super) const ITEM_REPEAT: CommandDef = CommandDef {
    name: "item.repeat",
    effects: &[],
    title: "Repeat items",
    description: "Adds a copy of each item, moved by an offset, as KiCad's repeat of the last drawn items does: a \
                  label's last number goes up by the increment, unless it would go below zero. The copies get new \
                  identifiers; wires that a copy shorts are trimmed, junctions are added, and wires are cleaned up. \
                  A symbol copy moves by the offset too, where KiCad moves it with the cursor, and loses its \
                  annotation and is annotated on the sheet as KiCad's automatic annotation does. A sheet copy uses \
                  the same file and keeps the source's page numbers, as KiCad's copy keeps its instances; its symbols \
                  get instances on the new sheet paths. A selected group is repeated as a new group of copies of its members. The command saves a copy of each new item, as KiCad does, and undo restores the                   saved items of before.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The items to repeat, all on one sheet; left out, the items that the last placement or repeat saved."),
        ArgDef::new("document", ArgKind::Text, "The schematic document, as summary names it, whose saved repeat items are copied. Required without ids; omitted when ids is given."),
        ArgDef::new("dx", ArgKind::Integer, "The offset to the right, in nanometres, a multiple of 100.").default("0"),
        ArgDef::new("dy", ArgKind::Integer, "The offset down, in nanometres, a multiple of 100.").default("2540000"),
        ArgDef::new("increment", ArgKind::Integer, "The step of a label's last number.").default("1"),
        ArgDef::new("annotate", ArgKind::Bool, "Annotate a symbol copy, as automatic annotation does; false keeps the source's reference.").default("true"),
    ],
    kicad_actions: &["eeschema.InteractiveEdit.repeatDrawItem"],
    run: item_repeat,
};

pub(super) const ITEM_SAVE_REPEAT: CommandDef = CommandDef {
    name: "item.save_repeat",
    effects: &[],
    title: "Save items for repeat",
    description: "Keeps a copy of each item as the source of the next item.repeat, as KiCad's SaveCopyForRepeatItem                   does after a placement. The copies replace the saved items; the source items may change or go. Undo                   restores the saved items of before.",
    args: &[ArgDef::new("ids", ArgKind::Ids, "The items to save, all on one sheet.").required()],
    kicad_actions: &[],
    run: item_save_repeat,
};

pub(super) fn increment_string(name: &str, increment: i64) -> Option<String> {
    let chars: Vec<char> = name.chars().collect();
    let suffix_start = chars.iter().rposition(|c| c.is_ascii_digit()).map_or(0, |last| last + 1);
    let digits_start = chars[..suffix_start].iter().rposition(|c| !c.is_ascii_digit()).map_or(0, |other| other + 1);
    if digits_start == suffix_start {
        return Some(name.to_string());
    }
    let digits: String = chars[digits_start..suffix_start].iter().collect();
    let number = digits.parse::<i64>().ok()?.checked_add(increment)?;
    if number < 0 {
        return None;
    }
    let prefix: String = chars[..digits_start].iter().collect();
    let suffix: String = chars[suffix_start..].iter().collect();
    Some(format!("{prefix}{number:0width$}{suffix}", width = digits.len()))
}

fn set_new_uuid(item: &mut SchItem) {
    sch_item::set_uuid(item, Kiid::random());
    match item {
        SchItem::Symbol(symbol) => symbol.pins.iter_mut().for_each(|pin| pin.uuid = Kiid::random()),
        SchItem::Sheet(sheet) => sheet.pins.iter_mut().for_each(|pin| pin.uuid = Kiid::random()),
        SchItem::Table(table) => table.cells.iter_mut().for_each(|cell| cell.uuid = Kiid::random()),
        _ => {}
    }
}

struct Repeat {
    doc: DocId,
    delta: crate::geom::V2,
    increment: i64,
    annotate: bool,
    current: Option<crate::sch::hierarchy::SheetPath>,
}

fn find_item(commit: &Commit, doc: DocId, id: Kiid) -> Result<SchItem, CommandError> {
    commit.design().sch_item(doc, id).cloned().ok_or(CommandError::UnknownItem(id))
}

fn saved_copy(commit: &Commit, doc: DocId, item: SchItem) -> (SchItem, Option<LibSymbol>) {
    let lib = match &item {
        SchItem::Symbol(symbol) => commit.design().screen(doc).lib_symbols.get(&symbol.sch_symbol_library_name()).cloned(),
        _ => None,
    };
    (item, lib)
}

fn repeat_item(commit: &mut Commit, repeat: &Repeat, (mut item, lib): (SchItem, Option<LibSymbol>)) -> Result<Kiid, CommandError> {
    if let (SchItem::Symbol(symbol), Some(lib)) = (&mut item, lib) {
        append_lib_symbol(commit, repeat.doc, symbol, lib)?;
    }
    if let SchItem::Group(group) = &mut item {
        let members = std::mem::take(&mut group.members);
        let copies = members
            .into_iter()
            .map(|member| find_item(commit, repeat.doc, member).and_then(|member| repeat_item(commit, repeat, saved_copy(commit, repeat.doc, member))))
            .collect::<Result<Vec<_>, _>>()?;
        let SchItem::Group(group) = &mut item else { unreachable!("the item is a group") };
        group.members = copies;
        set_new_uuid(&mut item);
        let copy = item.uuid();
        commit.add(repeat.doc, Item::Sch(item))?;
        return Ok(copy);
    }
    set_new_uuid(&mut item);
    if let SchItem::Label(label) = &mut item
        && let Some(text) = increment_string(&label.text.text, repeat.increment)
    {
        label.text.text = text;
    }
    let annotated = match (&mut item, &repeat.current) {
        (SchItem::Symbol(symbol), Some(_)) if repeat.annotate => {
            annotate::clear_annotation(symbol, None, false);
            true
        }
        _ => false,
    };
    sch_item::move_item(&mut item, repeat.delta);
    let copy = item.uuid();
    let sheet = matches!(item, SchItem::Sheet(_));
    commit.add(repeat.doc, Item::Sch(item))?;
    if sheet {
        super::sch_create::add_new_symbol_instances(commit, copy)?;
    }
    if let Some(current) = repeat.current.as_ref().filter(|_| annotated) {
        let settings = commit.design().annotation;
        let options = AnnotateOptions {
            scope: AnnotateScope::Selection,
            order: settings.sort_order,
            method: settings.method,
            start_number: settings.start_number,
            recursive: true,
            reset: false,
            regroup: false,
            filter: SymbolFilter::NonPower,
        };
        annotate_symbols(commit, current, &[copy], &[], options)?;
    }
    Ok(copy)
}

fn item_repeat(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (doc, sources) = match args.opt_ids("ids").filter(|ids| !ids.is_empty()) {
        Some(ids) => {
            let (doc, targets) = selection(commit, ids)?;
            let mut ids = Vec::new();
            for target in targets {
                let Target::Item(id) = target else {
                    return Err(CommandError::argument("ids", "a sheet pin is not repeated by this command".to_string()));
                };
                ids.push(id);
            }
            let grouped: std::collections::HashSet<Kiid> = ids
                .iter()
                .filter_map(|id| find_item(commit, doc, *id).ok())
                .filter_map(|item| match item {
                    SchItem::Group(group) => Some(group.members),
                    _ => None,
                })
                .flatten()
                .collect();
            let sources = ids.into_iter().filter(|id| !grouped.contains(id)).map(|id| find_item(commit, doc, id).map(|item| saved_copy(commit, doc, item))).collect::<Result<Vec<_>, _>>()?;
            (doc, sources)
        }
        None => {
            let name = args.opt_text("document").ok_or_else(|| CommandError::argument("ids", "give ids or a document".to_string()))?;
            let doc = commit.design().document(name)?;
            if !matches!(doc, DocId::Screen(_)) {
                return Err(CommandError::argument("document", format!("{name} is not a schematic")));
            }
            (doc, commit.design().repeat_items.clone())
        }
    };
    if sources.is_empty() {
        return Err(CommandError::Refused("no item is saved for repeat".to_string()));
    }
    let delta = commit.design().offset(doc, args.int("dx"), args.int("dy"))?;
    let DocId::Screen(screen) = doc else { unreachable!("a selection is on a screen") };
    let current = commit.design().schematic().hierarchy.iter().find(|path| path.screen == screen).cloned();
    let repeat = Repeat { doc, delta, increment: args.int("increment"), annotate: args.bool("annotate"), current };
    let mut copies = Vec::new();
    let mut saved = Vec::new();
    for source in sources {
        let copy = repeat_item(commit, &repeat, source)?;
        saved.push(saved_copy(commit, doc, find_item(commit, doc, copy)?));
        copies.push(Target::Item(copy));
    }
    commit.set_repeat_items(saved);
    clean_up_selection(commit, doc, &copies)
}

fn item_save_repeat(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (doc, targets) = selection(commit, args.ids("ids"))?;
    let mut saved = Vec::new();
    for target in targets {
        let Target::Item(id) = target else {
            return Err(CommandError::argument("ids", "a sheet pin is not saved for repeat".to_string()));
        };
        saved.push(saved_copy(commit, doc, find_item(commit, doc, id)?));
    }
    commit.set_repeat_items(saved);
    Ok(())
}

#[cfg(test)]
mod tests;
