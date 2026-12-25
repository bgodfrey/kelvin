// Port of KiCad 10.0.8 eeschema/tools/sch_point_editor.cpp as the symbol editor runs it (SCH_POINT_EDITOR with m_isSymbolEditor).

use crate::core::ReadScope;
use serde_json::Value;

use crate::geom::V2;
use crate::geom::seg::Seg;
use crate::sch::common::unescape_string;
use crate::sch::bounding_box::pin_root;
use crate::sch::lib_symbol::LibItem;
use crate::sch::point_editor;
use crate::sch::shape::ShapeKind;

use super::super::args::{ArgDef, ArgKind, Args};
use super::super::commands::CommandDef;
use super::super::commit::Commit;
use super::super::pcb_corner::{arc_mode, edited_handle};
use super::super::queries::QueryDef;
use super::super::sch_create::point_iu;
use super::super::sch_draw::text_box_min_size_shown;
use super::super::sch_point_editor::{ARC_MODE, LINE, POINT, TO, edit_points_value};
use super::super::{CommandError, Engine};
use super::{Edit, LIBRARY, SYMBOL, item_index, symbol_in};

const ID: ArgDef = ArgDef::new("id", ArgKind::Id, "A graphic shape or a text box of the symbol, as lib_symbol.items lists it.").required();

const DRAG_PINS: ArgDef = ArgDef::new(
    "drag_pins",
    ArgKind::Bool,
    "A side of a rectangle takes the pins that lie on it along (the symbol editor setting \"Drag pins along with edges of rectangle\").",
)
.default("true");

pub(in crate::core) const LIB_SHAPE_EDIT_POINTS: QueryDef = QueryDef {
    name: "lib_shape.edit_points",
    effects: &[],
    scope: ReadScope::Any,
    title: "Edit points of a symbol shape or text box",
    description: "The handles of KiCad's point editor on a rectangle, circle, arc, Bezier curve or polyline of a library \
                  symbol: the points, and the sides, each with its two points and the centre that lib_shape.move_point \
                  moves, in nanometres. An indicator side has no centre.",
    args: &[LIBRARY, SYMBOL, ID],
    run: lib_shape_edit_points,
};

pub(in crate::core) const LIB_SHAPE_MOVE_POINT: CommandDef = CommandDef {
    name: "lib_shape.move_point",
    effects: &[],
    title: "Move a point of a symbol shape",
    description: "One step of a drag of the point editor on a graphic shape of a library symbol: the edit point, or the \
                  centre of the side, goes to `to`, and the shape follows as KiCad's point editor updates it. \
                  lib_shape.edit_points lists the points and the sides.",
    args: &[LIBRARY, SYMBOL, ID, POINT, LINE, TO, ARC_MODE, DRAG_PINS],
    kicad_actions: &["pcbnew.PointEditor.arcKeepCenter", "pcbnew.PointEditor.arcKeepRadius", "pcbnew.PointEditor.arcKeepEndpoint"],
    run: lib_shape_move_point,
};

const AT: ArgDef = ArgDef::new("at", ArgKind::Point, "The corner in nanometres, a multiple of 100.").required();

pub(in crate::core) const LIB_SHAPE_ADD_CORNER: CommandDef = CommandDef {
    name: "lib_shape.add_corner",
    effects: &[],
    title: "Add a corner to a symbol polyline",
    description: "Adds a corner to a polyline of a library symbol, as KiCad's point editor does: the corner divides the                   segment nearest to the point, the first one of equal distances.",
    args: &[LIBRARY, SYMBOL, ID, AT],
    kicad_actions: &["eeschema.PointEditor.addCorner"],
    run: lib_shape_add_corner,
};

pub(in crate::core) const LIB_SHAPE_REMOVE_CORNER: CommandDef = CommandDef {
    name: "lib_shape.remove_corner",
    effects: &[],
    title: "Remove a corner from a symbol polyline",
    description: "Removes the corner at the point from a polyline of a library symbol with more than two corners, as KiCad's                   point editor does. When the first corner also closes the outline as the last one, the new first corner closes it.",
    args: &[LIBRARY, SYMBOL, ID, AT],
    kicad_actions: &["eeschema.PointEditor.removeCorner"],
    run: lib_shape_remove_corner,
};

fn polyline_points(edit: &mut Edit, id: crate::kiid::Kiid) -> Result<(usize, Vec<V2>), CommandError> {
    let index = item_index(&edit.symbol, id, "id")?;
    match &edit.symbol.items[index] {
        LibItem::Shape(shape) if shape.kind == ShapeKind::Poly => Ok((index, shape.points.clone())),
        _ => Err(CommandError::argument("id", format!("{id} is not a polyline"))),
    }
}

fn lib_shape_add_corner(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open_drawing(commit, args)?;
    let (index, mut points) = polyline_points(&mut edit, args.id("id"))?;
    if points.is_empty() {
        return Err(CommandError::Refused(format!("{} has no corners", args.id("id"))));
    }
    let at = point_iu("at", args.point("at"))?;
    let mut nearest = (i32::MAX, 0);
    for segment in 0..points.len() - 1 {
        let distance = Seg::new(points[segment], points[segment + 1]).distance(at);
        if distance < nearest.0 {
            nearest = (distance, segment);
        }
    }
    points.insert(nearest.1 + 1, at);
    if let LibItem::Shape(shape) = &mut edit.symbol.items[index] {
        shape.points = points;
    }
    edit.store(commit);
    Ok(())
}

fn lib_shape_remove_corner(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open_drawing(commit, args)?;
    let id = args.id("id");
    let (index, mut points) = polyline_points(&mut edit, id)?;
    if points.len() <= 2 {
        return Err(CommandError::Refused(format!("{id} has {} corners, the fewest it can have", points.len())));
    }
    let at = point_iu("at", args.point("at"))?;
    let found = points.iter().position(|&point| point == at).ok_or_else(|| CommandError::bad_argument("at", "no corner is at the point"))?;
    let last = points.len() - 1;
    if found == 0 && points[0] == points[last] {
        points.remove(0);
        points[last - 1] = points[0];
    } else {
        points.remove(found);
    }
    if let LibItem::Shape(shape) = &mut edit.symbol.items[index] {
        shape.points = points;
    }
    edit.store(commit);
    Ok(())
}

fn lib_shape_edit_points(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let lib = engine.design().library_view(args.text("library"))?;
    let symbol = symbol_in(&lib, args.text("symbol"))?;
    let id = args.id("id");
    match &symbol.items[item_index(symbol, id, "id")?] {
        LibItem::Shape(shape) => Ok(edit_points_value(&point_editor::edit_points(shape))),
        LibItem::TextBox(text_box) => Ok(edit_points_value(&point_editor::text_box_points(text_box))),
        _ => Err(CommandError::argument("id", format!("{id} is not a shape or a text box"))),
    }
}

fn lib_shape_move_point(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let mut edit = Edit::open_drawing(commit, args)?;
    let id = args.id("id");
    let index = item_index(&edit.symbol, id, "id")?;
    let to = point_iu("to", args.point("to"))?;
    let edited = edited_handle(args)?;
    let mut dragged_edge = None;
    let moved = match &mut edit.symbol.items[index] {
        LibItem::Shape(shape) => {
            let before = shape.clone();
            let moved = point_editor::move_point(shape, edited, to, arc_mode(args.text("arc_mode")));
            if moved && shape.kind == ShapeKind::Rectangle && args.bool("drag_pins") {
                dragged_edge = point_editor::rectangle_edge_drag(&before, shape, edited).map(|(edge, vector)| (edge, vector, shape.unit));
            }
            moved
        }
        LibItem::TextBox(text_box) => {
            let min_size = if text_box.text.text.is_empty() { V2::ZERO } else { text_box_min_size_shown(text_box, &unescape_string(&text_box.text.text)) };
            point_editor::move_text_box_point(text_box, edited, to, min_size)
        }
        _ => return Err(CommandError::argument("id", format!("{id} is not a shape or a text box"))),
    };
    if !moved {
        return Err(CommandError::argument("point", format!("{id} has no movable handle {edited:?}")));
    }
    if let Some((edge, vector, unit)) = dragged_edge {
        for item in &mut edit.symbol.items {
            let LibItem::Pin(pin) = item else { continue };
            let root = pin_root(pin);
            let on_unit = unit == 0 || pin.unit == 0 || pin.unit == unit;
            if on_unit && edge.contains(root) && root != edge.a && root != edge.b {
                pin.position = pin.position + vector;
            }
        }
    }
    edit.store(commit);
    Ok(())
}
