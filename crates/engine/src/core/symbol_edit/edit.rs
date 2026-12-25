// Port of KiCad 10.0.8 eeschema/tools/symbol_editor_edit_tool.cpp (Rotate, Mirror, Swap, DoDelete), the move of
// eeschema/tools/symbol_editor_move_tool.cpp, SYMBOL_EDITOR_DRAWING_TOOLS::PlaceAnchor with LIB_SYMBOL::Move, and
// SYMBOL_EDITOR_PIN_TOOL::PushPinProperties.

use crate::geom::V2;
use crate::geom::shape::FlipDirection;
use crate::kiid::Kiid;
use crate::sch::lib_symbol::{LibItem, LibSymbol};
use crate::sch::symbol_editor::pins::{self, PushedProperty};

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::sch_create::point_iu;
use super::super::sch_edit::nearest_half_grid;
use super::super::CommandError;
use super::{Edit, LIBRARY, SYMBOL, item_index, items};

const IDS: ArgDef = ArgDef::new("ids", ArgKind::Ids, "Draw items of the symbol, as lib_symbol.items lists them.");
const FIELDS: ArgDef = ArgDef::new("fields", ArgKind::Json, "Field names of the symbol, such as [\"Reference\"].").default("[]");

pub(in crate::core) const LIB_ITEM_MOVE: CommandDef = CommandDef {
    name: "lib_item.move",
    effects: &[],
    title: "Move symbol items",
    description: "Moves draw items and fields of a library symbol by an offset in nanometres, a multiple of 100 nm.",
    args: &[
        LIBRARY,
        SYMBOL,
        IDS,
        FIELDS,
        ArgDef::new("dx", ArgKind::Integer, "The offset to the right, in nanometres.").default("0"),
        ArgDef::new("dy", ArgKind::Integer, "The offset down, in nanometres.").default("0"),
    ],
    kicad_actions: &["eeschema.InteractiveMove.move"],
    run: lib_item_move,
};

pub(in crate::core) const LIB_ITEM_ROTATE: CommandDef = CommandDef {
    name: "lib_item.rotate",
    effects: &[],
    title: "Rotate symbol items",
    description: "Turns draw items and fields of a library symbol by 90 degrees, as the symbol editor's rotate does: \
                  one item about its own position, several about the half-grid point nearest their centre.",
    args: &[
        LIBRARY,
        SYMBOL,
        IDS,
        FIELDS,
        ArgDef::new("direction", ArgKind::Text, "The sense of the turn.").values(&["ccw", "cw"]).default("\"ccw\""),
    ],
    kicad_actions: &["eeschema.InteractiveEdit.rotateCCW", "eeschema.InteractiveEdit.rotateCW"],
    run: lib_item_rotate,
};

pub(in crate::core) const LIB_ITEM_MIRROR: CommandDef = CommandDef {
    name: "lib_item.mirror",
    effects: &[],
    title: "Mirror symbol items",
    description: "Mirrors draw items and fields of a library symbol, as the symbol editor's mirror does: one item \
                  about its own position (a single field only changes its justification), several about the half-grid \
                  point nearest their centre.",
    args: &[
        LIBRARY,
        SYMBOL,
        IDS,
        FIELDS,
        ArgDef::new("flip", ArgKind::Text, "left_right mirrors the X coordinates; top_bottom mirrors the Y coordinates.")
            .values(&["left_right", "top_bottom"])
            .required(),
    ],
    kicad_actions: &["eeschema.InteractiveEdit.mirrorH", "eeschema.InteractiveEdit.mirrorV"],
    run: lib_item_mirror,
};

pub(in crate::core) const LIB_ITEM_SWAP: CommandDef = CommandDef {
    name: "lib_item.swap",
    effects: &[],
    title: "Swap symbol items",
    description: "Swaps the positions of consecutive pairs of draw items in the given order; two pins also swap their \
                  orientations.",
    args: &[LIBRARY, SYMBOL, ArgDef::new("ids", ArgKind::Ids, "Two or more draw items, in selection order.").required()],
    kicad_actions: &["eeschema.InteractiveEdit.swap"],
    run: lib_item_swap,
};

pub(in crate::core) const LIB_ITEM_DELETE: CommandDef = CommandDef {
    name: "lib_item.delete",
    effects: &[],
    title: "Delete symbol items",
    description: "Deletes draw items of a library symbol. With synchronized pins, a deleted pin takes with it one pin \
                  of each other unit at the same place with the same body style, type, and name. A named field is \
                  hidden, as KiCad hides a field that is deleted; the symbol properties remove fields.",
    args: &[
        LIBRARY,
        SYMBOL,
        IDS,
        FIELDS,
        ArgDef::new("synchronized", ArgKind::Bool, "Synchronized pins mode; without it, on for a symbol with interchangeable units."),
    ],
    kicad_actions: &["common.Interactive.delete"],
    run: lib_item_delete,
};

pub(in crate::core) const LIB_SYMBOL_MOVE_ANCHOR: CommandDef = CommandDef {
    name: "lib_symbol.move_anchor",
    effects: &[],
    title: "Move symbol anchor",
    description: "Moves the anchor of a library symbol to a point: every field and draw item moves by the opposite \
                  offset, as Move Symbol Anchor does.",
    args: &[LIBRARY, SYMBOL, ArgDef::new("at", ArgKind::Point, "The new anchor, in nanometres from the old one.").required()],
    kicad_actions: &["eeschema.SymbolDrawing.placeSymbolAnchor"],
    run: lib_symbol_move_anchor,
};

pub(in crate::core) const LIB_PIN_PUSH: CommandDef = CommandDef {
    name: "lib_pin.push",
    effects: &[],
    title: "Push pin properties",
    description: "Copies one property of a pin to every other pin of the symbol: the length (to pins common to all body \
                  styles or of the given body style), the name size, or the number size.",
    args: &[
        LIBRARY,
        SYMBOL,
        ArgDef::new("id", ArgKind::Id, "The source pin.").required(),
        ArgDef::new("property", ArgKind::Text, "The property to copy.").values(&["length", "name_size", "number_size"]).required(),
        ArgDef::new("body_style", ArgKind::Integer, "The body style that the editor shows, from 1.").default("1"),
    ],
    kicad_actions: &["eeschema.PinEditing.pushPinLength", "eeschema.PinEditing.pushPinNameSize", "eeschema.PinEditing.pushPinNumSize"],
    run: lib_pin_push,
};

fn selection(commit: &mut Commit, symbol: &LibSymbol, args: &Args) -> Result<(Vec<usize>, Vec<usize>), CommandError> {
    let mut items = Vec::new();
    for &id in args.opt_ids("ids").unwrap_or_default() {
        let index = item_index(symbol, id, "ids")?;
        if !items.contains(&index) {
            items.push(index);
        }
    }
    let names: Vec<String> = serde_json::from_value(args.json("fields").clone())
        .map_err(|_| CommandError::argument("fields", "a list of field names".to_string()))?;
    let mut fields = Vec::new();
    for name in names {
        let index = symbol
            .fields
            .iter()
            .position(|field| field.display_name() == name)
            .ok_or_else(|| CommandError::argument("fields", format!("symbol {} has no field {name:?}", symbol.name)))?;
        if !fields.contains(&index) {
            fields.push(index);
        }
    }
    if items.is_empty() && fields.is_empty() {
        return Err(CommandError::argument("ids", "name at least one draw item or field".to_string()));
    }
    if !items.is_empty() && symbol.is_derived {
        Edit::open_drawing(commit, args)?;
    }
    Ok((items, fields))
}

fn lib_item_move(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open(commit, args)?;
    let delta = point_iu("dx", [args.int("dx"), args.int("dy")])?;
    let (items, fields) = selection(commit, &edit.symbol, args)?;
    for index in items {
        items::move_by(&mut edit.symbol.items[index], delta);
    }
    for index in fields {
        edit.symbol.fields[index].text.pos += delta;
    }
    edit.store(commit);
    Ok(())
}

fn lib_item_rotate(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open(commit, args)?;
    let (items, fields) = selection(commit, &edit.symbol, args)?;
    let ccw = args.text("direction") == "ccw";
    let centre = match (items.as_slice(), fields.as_slice()) {
        ([index], []) => items::position(&edit.symbol.items[*index]),
        ([], [index]) => edit.symbol.fields[*index].text.pos,
        _ => nearest_half_grid(items::selection_center(&edit.symbol, &items, &fields)),
    };
    for index in items {
        items::rotate(&mut edit.symbol.items[index], centre, ccw);
    }
    for index in fields {
        items::field_rotate_in_library(&mut edit.symbol.fields[index], centre, ccw);
    }
    edit.store(commit);
    Ok(())
}

fn lib_item_mirror(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open(commit, args)?;
    let (items, fields) = selection(commit, &edit.symbol, args)?;
    let direction = if args.text("flip") == "top_bottom" { FlipDirection::TopBottom } else { FlipDirection::LeftRight };
    let axis = |point: V2| if direction == FlipDirection::TopBottom { point.y } else { point.x };
    match (items.as_slice(), fields.as_slice()) {
        ([index], []) => {
            let centre = axis(items::position(&edit.symbol.items[*index]));
            items::mirror(&mut edit.symbol.items[*index], centre, direction);
        }
        ([], [index]) => {
            let text = &mut edit.symbol.fields[*index].text;
            match direction {
                FlipDirection::TopBottom => text.v_align = text.v_align.flipped(),
                FlipDirection::LeftRight => text.h_align = text.h_align.flipped(),
            }
        }
        _ => {
            let centre = axis(nearest_half_grid(items::selection_center(&edit.symbol, &items, &fields)));
            for index in items {
                items::mirror(&mut edit.symbol.items[index], centre, direction);
            }
            for index in fields {
                items::field_mirror(&mut edit.symbol.fields[index], centre, direction);
            }
        }
    }
    edit.store(commit);
    Ok(())
}

fn lib_item_swap(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open_drawing(commit, args)?;
    let mut order = Vec::new();
    for &id in args.ids("ids") {
        let index = item_index(&edit.symbol, id, "ids")?;
        if !order.contains(&index) {
            order.push(index);
        }
    }
    if order.len() < 2 {
        return Err(CommandError::argument("ids", "a swap takes two or more items".to_string()));
    }
    for pair in order.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let (a_pos, b_pos) = (items::position(&edit.symbol.items[a]), items::position(&edit.symbol.items[b]));
        items::set_position(&mut edit.symbol.items[a], b_pos);
        items::set_position(&mut edit.symbol.items[b], a_pos);
        if let (LibItem::Pin(first), LibItem::Pin(second)) = (edit.symbol.items[a].clone(), edit.symbol.items[b].clone()) {
            if let LibItem::Pin(pin) = &mut edit.symbol.items[a] {
                pin.orientation = second.orientation;
            }
            if let LibItem::Pin(pin) = &mut edit.symbol.items[b] {
                pin.orientation = first.orientation;
            }
        }
    }
    edit.store(commit);
    Ok(())
}

fn lib_item_delete(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open(commit, args)?;
    let (items, fields) = selection(commit, &edit.symbol, args)?;
    let synchronized = args.opt_bool("synchronized").unwrap_or_else(|| pins::synchronized_by_default(&edit.symbol));
    let symbol = &edit.symbol;
    let mut doomed: Vec<Kiid> = Vec::new();
    for &index in &items {
        let item = &symbol.items[index];
        doomed.push(item.uuid());
        let LibItem::Pin(current) = item else { continue };
        if !synchronized {
            continue;
        }
        let mut got_unit = vec![false; symbol.unit_count.max(0) as usize + 1];
        if let Some(slot) = got_unit.get_mut(current.unit.max(0) as usize) {
            *slot = true;
        }
        for other in &symbol.items {
            let LibItem::Pin(pin) = other else { continue };
            let unit = pin.unit.max(0) as usize;
            if got_unit.get(unit).copied().unwrap_or(true) {
                continue;
            }
            if pin.position != current.position || pin.body_style != current.body_style || pin.kind != current.kind || pin.name != current.name {
                continue;
            }
            doomed.push(pin.uuid);
            got_unit[unit] = true;
        }
    }
    edit.symbol.items.retain(|item| !doomed.contains(&item.uuid()));
    let mut hidden = 0;
    for index in fields {
        let text = &mut edit.symbol.fields[index].text;
        if text.visible {
            text.visible = false;
            hidden += 1;
        }
    }
    if doomed.is_empty() && hidden == 0 {
        return Err(CommandError::Refused("Use the Symbol Properties dialog to remove fields.".to_string()));
    }
    edit.store(commit);
    Ok(())
}

fn lib_symbol_move_anchor(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open_drawing(commit, args)?;
    let offset = V2::ZERO - point_iu("at", args.point("at"))?;
    for field in &mut edit.symbol.fields {
        field.text.pos += offset;
    }
    for item in &mut edit.symbol.items {
        items::move_by(item, offset);
    }
    edit.store(commit);
    Ok(())
}

fn lib_pin_push(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open_drawing(commit, args)?;
    let id = args.id("id");
    let index = item_index(&edit.symbol, id, "id")?;
    if !matches!(edit.symbol.items[index], LibItem::Pin(_)) {
        return Err(CommandError::argument("id", format!("{id} is not a pin")));
    }
    let property = match args.text("property") {
        "length" => PushedProperty::Length,
        "name_size" => PushedProperty::NameSize,
        _ => PushedProperty::NumberSize,
    };
    let body_style = i32::try_from(args.int("body_style")).unwrap_or(1);
    pins::push_pin_properties(&mut edit.symbol, id, property, body_style);
    edit.store(commit);
    Ok(())
}
