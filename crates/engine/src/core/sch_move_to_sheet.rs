// Port of KiCad 10.0.8 eeschema/tools/sch_move_tool.cpp (isGraphicItemForDrop, refreshSelectionTraits, findTargetSheet, dropWouldRecurse, moveSelectionToSheet).

use crate::core::ReadScope;
use serde_json::{Value, json};

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::sch::bounding_box::{sheet_body_bbox, sheet_pin_bbox};
use crate::sch::format::mils_to_iu;
use crate::sch::items::LineLayer;
use crate::sch::screen::SchItem;
use crate::sch::sheet::Sheet;
use crate::sch::wires;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::{Commit, Extremes, check_extremes};
use super::design::{Design, DocId, Item};
use super::queries::QueryDef;
use super::sch_clipboard::test_for_recursion;
use super::sch_edit::Work;
use super::sch_item;
use super::sch_properties::current_sheet;
use super::{CommandError, Engine};

const OVERLAP_STEP_MILS: f64 = 50.0;

pub(super) const SHEET_DROP_TARGET: QueryDef = QueryDef {
    name: "sheet.drop_target",
    effects: &[],
    scope: ReadScope::Schematic,
    title: "Sheet under a moved selection",
    description: "Returns the sheet that a move of schematic items drops them into, as KiCad's move tool finds it for the \
                  moved items at the given cursor position: the sheet whose body holds the cursor, else the first sheet \
                  whose body holds the bounding box or the centre of the moved items. No sheet is returned when the \
                  items include a sheet pin or a sheet, when a connection point of an item lands on a sheet pin of the \
                  sheet, when a moved sheet would hold itself, or when the items are only graphics and Ctrl is not held.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The moved items, all on one sheet.").required(),
        ArgDef::new("dx", ArgKind::Integer, "The move in x, in nanometres.").required(),
        ArgDef::new("dy", ArgKind::Integer, "The move in y, in nanometres.").required(),
        ArgDef::new("x", ArgKind::Length, "The cursor position in x after the move, in nanometres.").required(),
        ArgDef::new("y", ArgKind::Length, "The cursor position in y after the move, in nanometres.").required(),
        ArgDef::new("ctrl", ArgKind::Bool, "Whether Ctrl is held; a drop of graphics alone needs it.").default("false"),
    ],
    run: sheet_drop_target,
};

pub(super) const ITEM_MOVE_TO_SHEET: CommandDef = CommandDef {
    name: "item.move_to_sheet",
    effects: &[],
    title: "Move items into a sheet",
    description: "Moves schematic items onto the schematic of a sheet, as KiCad's move tool does when items are dropped on a \
                  sheet: the items first move by the given delta, then they leave the sheet, and they join the sheet's \
                  schematic with their top-left corner at the origin, pushed down and right in 50 mil steps until they \
                  touch no item there. The library symbols of moved symbols come along.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The items to move, all on one sheet.").required(),
        ArgDef::new("sheet", ArgKind::Id, "The sheet that receives the items.").required(),
        ArgDef::new("dx", ArgKind::Integer, "The move in x before the drop, in nanometres.").required(),
        ArgDef::new("dy", ArgKind::Integer, "The move in y before the drop, in nanometres.").required(),
    ],
    kicad_actions: &[],
    run: item_move_to_sheet,
};

struct Selection {
    doc: DocId,
    ids: Vec<Kiid>,
    items: Vec<SchItem>,
    has_sheet_pins: bool,
    graphics_only: bool,
}

fn is_graphic_item_for_drop(item: &SchItem) -> bool {
    match item {
        SchItem::Shape(_) | SchItem::Bitmap(_) | SchItem::TextBox(_) | SchItem::Text(_) => true,
        SchItem::Line(line) => line.layer == LineLayer::Notes,
        _ => false,
    }
}

fn selection(design: &Design, ids: &[Kiid], dx: i64, dy: i64) -> Result<Option<Selection>, CommandError> {
    let mut doc = None;
    let mut found: Vec<Kiid> = Vec::new();
    let mut items = Vec::new();
    let (mut has_sheet_pins, mut has_graphic, mut has_non_graphic) = (false, false, false);
    for &id in ids {
        let (item_doc, item_id) = match design.find_one(id) {
            Ok((item_doc, _)) => (item_doc, id),
            Err(CommandError::InsideItem { parent, .. }) => {
                let (parent_doc, _) = design.find_one(parent)?;
                let is_pin = matches!(design.sch_item(parent_doc, parent), Some(SchItem::Sheet(sheet)) if sheet.pins.iter().any(|pin| pin.uuid == id));
                if !is_pin {
                    return Ok(None);
                }
                has_sheet_pins = true;
                (parent_doc, parent)
            }
            Err(error) => return Err(error),
        };
        if !matches!(item_doc, DocId::Screen(_)) || doc.is_some_and(|doc| doc != item_doc) {
            return Err(CommandError::argument("ids", "the items are not all on one sheet".to_string()));
        }
        doc = Some(item_doc);
        if found.contains(&item_id) {
            continue;
        }
        found.push(item_id);
        let Some(item) = design.sch_item(item_doc, item_id) else { continue };
        if is_graphic_item_for_drop(item) {
            has_graphic = true;
        } else if !matches!(item, SchItem::Sheet(_)) {
            has_non_graphic = true;
        }
        items.push(item.clone());
    }
    let doc = doc.ok_or_else(|| CommandError::argument("ids", "no item is given".to_string()))?;
    let delta = design.offset(doc, dx, dy)?;
    let work = Work::new(design, doc);
    for item in &items {
        check_extremes(&Extremes::of_box(&work.bbox(item)), delta, "dx", "dy")?;
    }
    for item in &mut items {
        sch_item::move_item(item, delta);
    }
    Ok(Some(Selection { doc, ids: found, items, has_sheet_pins, graphics_only: has_graphic && !has_non_graphic }))
}

fn selection_doc(design: &Design, ids: &[Kiid]) -> Option<DocId> {
    let first = *ids.first()?;
    match design.find_one(first) {
        Ok((doc, _)) => Some(doc),
        Err(CommandError::InsideItem { parent, .. }) => design.find_one(parent).ok().map(|(doc, _)| doc),
        Err(_) => None,
    }
}

fn child_screen(design: &Design, doc: DocId, sheet: Kiid) -> Option<usize> {
    let mut path = current_sheet(design, doc)?.path.clone();
    path.0.push(sheet);
    design.schematic().hierarchy.iter().find(|candidate| candidate.path == path).map(|candidate| candidate.screen)
}

fn drop_would_recurse(design: &Design, selection: &Selection, target: Kiid) -> bool {
    let schematic = design.schematic();
    let Some(destination) = child_screen(design, selection.doc, target).map(|screen| &schematic.screens[screen].file) else { return false };
    if destination.as_os_str().is_empty() {
        return false;
    }
    let Some(parent) = current_sheet(design, selection.doc) else { return false };
    for item in &selection.items {
        let SchItem::Sheet(moved) = item else { continue };
        let mut prefix = parent.path.clone();
        prefix.0.push(moved.uuid);
        for path in schematic.hierarchy.iter().filter(|path| path.path.0.starts_with(&prefix.0)) {
            if test_for_recursion(design, &schematic.screens[path.screen].file, destination) {
                return true;
            }
        }
    }
    false
}

fn find_target_sheet(design: &Design, selection: &Selection, cursor: V2, ctrl: bool) -> Option<Kiid> {
    if selection.has_sheet_pins || (selection.graphics_only && !ctrl) {
        return None;
    }
    let screen = design.screen(selection.doc);
    let settings = &design.drawing;
    let sheets: Vec<&Sheet> = screen.items.iter().filter_map(|item| if let SchItem::Sheet(sheet) = item { Some(sheet) } else { None }).collect();
    let selected = |sheet: &Sheet| selection.ids.contains(&sheet.uuid);
    let mut target = match sheets.iter().find(|sheet| sheet_body_bbox(sheet, settings).contains(cursor)) {
        Some(sheet) if selected(sheet) => None,
        Some(sheet) => Some(*sheet),
        None => None,
    };
    if target.is_none() {
        let work = Work::new(design, selection.doc);
        let mut bounds = Box2I::default();
        for item in &selection.items {
            bounds.merge(&work.bbox(item));
        }
        if bounds.width() > 0 && bounds.height() > 0 {
            let centre = V2::new(bounds.x() + (bounds.width() / 2) as i32, bounds.y() + (bounds.height() / 2) as i32);
            target = sheets.iter().copied().find(|sheet| {
                let body = sheet_body_bbox(sheet, settings);
                !selected(sheet) && (body.contains_box(&bounds) || body.contains(centre))
            });
        }
    }
    let sheet = target?;
    let on_pin = selection.items.iter().flat_map(|item| wires::connection_points(item, &screen.lib_symbols)).any(|point| sheet.pins.iter().any(|pin| sheet_pin_bbox(pin, settings).contains(point)));
    if on_pin || drop_would_recurse(design, selection, sheet.uuid) {
        return None;
    }
    Some(sheet.uuid)
}

fn sheet_drop_target(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let target = match selection(design, args.ids("ids"), args.int("dx"), args.int("dy"))? {
        Some(selection) => {
            let cursor = V2::new(args.length("x") / 100, args.length("y") / 100);
            find_target_sheet(design, &selection, cursor, args.bool("ctrl"))
        }
        None => None,
    };
    let body = target.and_then(|id| {
        let screen = design.screen(selection_doc(design, args.ids("ids"))?);
        screen.items.iter().find_map(|item| match item {
            SchItem::Sheet(sheet) if sheet.uuid == id => Some(sheet_body_bbox(sheet, &design.drawing)),
            _ => None,
        })
    });
    Ok(json!({
        "sheet": target.map(|sheet| sheet.to_string()),
        "body": body.map(|body| json!([body.left(), body.top(), body.right(), body.bottom()])),
    }))
}

fn item_move_to_sheet(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let design = commit.design();
    let Some(selection) = selection(design, args.ids("ids"), args.int("dx"), args.int("dy"))? else {
        return Err(CommandError::argument("ids", "a field moves with its parent and is not dropped into a sheet".to_string()));
    };
    if selection.has_sheet_pins {
        return Err(CommandError::argument("ids", "a sheet pin is not dropped into a sheet".to_string()));
    }
    let sheet = args.id("sheet");
    if selection.ids.contains(&sheet) {
        return Err(CommandError::argument("sheet", "a selected sheet does not receive the items".to_string()));
    }
    let destination = child_screen(design, selection.doc, sheet).ok_or_else(|| CommandError::argument("sheet", format!("{sheet} is not a sheet of the document with a loaded schematic")))?;
    if drop_would_recurse(design, &selection, sheet) {
        return Err(CommandError::Refused("the sheet would hold itself".to_string()));
    }
    let mut bounds = Box2I::default();
    let work = Work::new(design, selection.doc);
    for item in &selection.items {
        bounds.merge(&work.bbox(item));
    }
    let existing: Vec<Box2I> = {
        let destination_work = Work::new(design, DocId::Screen(destination));
        design.screen(DocId::Screen(destination)).items.iter().map(|item| destination_work.bbox(item)).collect()
    };
    let step = mils_to_iu(OVERLAP_STEP_MILS);
    let mut offset = V2::new(0, 0) - bounds.position();
    loop {
        let mut moved = bounds;
        moved.move_by(offset);
        if !existing.iter().any(|other| moved.intersects(other)) {
            break;
        }
        offset = offset + V2::new(step, step);
    }
    let libraries: Vec<_> = selection
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => {
                let name = symbol.sch_symbol_library_name();
                design.lib_symbol(selection.doc, &name).map(|lib| (name, lib.clone()))
            }
            _ => None,
        })
        .collect();
    let source = selection.doc;
    let target = DocId::Screen(destination);
    for (name, lib) in libraries {
        if commit.design().lib_symbol(target, &name).is_none() {
            commit.insert_lib_symbol(target, &name, lib)?;
        }
    }
    for mut item in selection.items {
        let id = item.uuid();
        commit.remove(source, id)?;
        sch_item::move_item(&mut item, offset);
        commit.add(target, Item::Sch(item))?;
    }
    Ok(())
}
