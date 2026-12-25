// Port of KiCad 10.0.8 pcbnew/tools/edit_tool.cpp (BooleanPolygons) and pcbnew/tools/item_modification_routine.cpp
// (POLYGON_BOOLEAN_ROUTINE, POLYGON_MERGE_ROUTINE, POLYGON_SUBTRACT_ROUTINE, POLYGON_INTERSECT_ROUTINE) as commands.

use crate::geom::V2;
use crate::geom::eda_angle::FULL_CIRCLE;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::kiid::Kiid;
use crate::pcb::item::Drawing;
use crate::pcb::item_bbox::drawing_bbox;
pub(super) use crate::pcb::polyline::file_poly;
use crate::pcb::shape::{PolySet, Shape, ShapeType};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_align::refuse_locked;
use super::pcb_item::BoardItem;
use super::CommandError;

const IDS: ArgDef =
    ArgDef::new("ids", ArgKind::Ids, "The graphic polygons, rectangles and circles on the board; the last one gives the layer, width and fill.")
        .required();

pub(super) const MERGE_POLYGONS: CommandDef = CommandDef {
    name: "board_item.merge_polygons",
    effects: &[],
    title: "Merge polygons",
    description: "Replaces graphic polygons, rectangles and circles by their union, as KiCad's Merge Polygons: one new \
                  polygon per outline of the result, on the layer and with the width and fill of the last id. Arcs \
                  in polygons become their points, a circle becomes a polygon, and a polygon with holes is fractured.",
    args: &[IDS],
    kicad_actions: &["pcbnew.InteractiveEdit.mergePolygons"],
    run: |commit, args| boolean_polygons(commit, args, Operation::Merge),
};

pub(super) const SUBTRACT_POLYGONS: CommandDef = CommandDef {
    name: "board_item.subtract_polygons",
    effects: &[],
    title: "Subtract polygons",
    description: "Subtracts graphic polygons, rectangles and circles from the last id, as KiCad's Subtract Polygons. \
                  When nothing is left, KiCad tries again from the shape with the largest box down. The result \
                  replaces the shapes as for board_item.merge_polygons.",
    args: &[IDS],
    kicad_actions: &["pcbnew.InteractiveEdit.subtractPolygons"],
    run: |commit, args| boolean_polygons(commit, args, Operation::Subtract),
};

pub(super) const INTERSECT_POLYGONS: CommandDef = CommandDef {
    name: "board_item.intersect_polygons",
    effects: &[],
    title: "Intersect polygons",
    description: "Replaces graphic polygons, rectangles and circles by their common part, as KiCad's Intersect \
                  Polygons. A shape that does not meet the part so far is skipped and stays. The result replaces the \
                  other shapes as for board_item.merge_polygons.",
    args: &[IDS],
    kicad_actions: &["pcbnew.InteractiveEdit.intersectPolygons"],
    run: |commit, args| boolean_polygons(commit, args, Operation::Intersect),
};

#[derive(Clone, Copy, PartialEq)]
enum Operation {
    Merge,
    Subtract,
    Intersect,
}

struct Outcome {
    deleted: Vec<Kiid>,
    added: Vec<Shape>,
}

fn poly_set(poly: &PolySet) -> ShapePolySet {
    let mut set = ShapePolySet::new();
    for polygon in poly {
        set.add_polygon(&polygon.iter().map(|chain| ShapeLineChain::from_points(&chain.points, true)).collect::<Vec<_>>());
    }
    set
}


fn shape_polygon(shape: &Shape) -> Option<ShapePolySet> {
    let mut poly = ShapePolySet::new();
    match shape.base.shape {
        ShapeType::Poly => poly = poly_set(&shape.base.poly),
        ShapeType::Rectangle => {
            poly.new_outline();
            for corner in shape.base.rect_corners() {
                poly.append(corner, -1, -1);
            }
        }
        ShapeType::Circle => {
            let center = shape.base.start;
            let arc = ShapeArc::from_center(center, center + V2::new(shape.base.radius(), 0), FULL_CIRCLE, 0);
            poly.new_outline();
            poly.append_arc(&arc, -1, -1, None);
        }
        _ => return None,
    }
    poly.clear_arcs();
    Some(poly)
}

fn process_subsequent(operation: Operation, working: &mut ShapePolySet, poly: &ShapePolySet) -> bool {
    match operation {
        Operation::Merge => working.boolean_add(poly),
        Operation::Subtract => working.boolean_subtract(poly),
        Operation::Intersect => {
            let mut copy = working.clone();
            copy.boolean_intersection(poly);
            if copy.outline_count() == 0 {
                return false;
            }
            *working = copy;
        }
    }
    true
}

fn run(operation: Operation, shapes: &[(Kiid, Shape)]) -> Outcome {
    let mut outcome = Outcome { deleted: Vec::new(), added: Vec::new() };
    let mut first: Option<(&Shape, ShapePolySet)> = None;
    for (id, shape) in shapes {
        let Some(poly) = shape_polygon(shape) else { continue };
        match &mut first {
            None => {
                first = Some((shape, poly));
                outcome.deleted.push(*id);
            }
            Some((_, working)) => {
                if process_subsequent(operation, working, &poly) {
                    outcome.deleted.push(*id);
                }
            }
        }
    }
    let Some((donor, working)) = first else { return outcome };
    for index in 0..working.outline_count() {
        let mut unit = working.unit_set(index);
        if (0..unit.outline_count()).any(|outline| unit.hole_count(outline) > 0) {
            unit.fracture(true);
        }
        let mut polygon = Shape::new(ShapeType::Poly);
        polygon.base.poly = file_poly(&unit);
        polygon.base.stroke.width = donor.base.width();
        polygon.set_layer(donor.layer);
        polygon.base.fill = donor.base.fill;
        outcome.added.push(polygon);
    }
    outcome
}

fn selection(commit: &Commit, ids: &[Kiid]) -> Result<Vec<(Kiid, Shape)>, CommandError> {
    let board = commit.design().pcb();
    let mut shapes: Vec<(Kiid, Shape)> = Vec::new();
    for &id in ids {
        if shapes.iter().any(|(seen, _)| *seen == id) {
            continue;
        }
        if board.footprints.iter().any(|footprint| footprint.drawings.iter().any(|drawing| drawing.uuid() == id)) {
            return Err(CommandError::Refused(format!("{id} is a footprint's shape; editing it in its footprint is not ported")));
        }
        if let Some(Drawing::Shape(shape)) = board.drawings.iter().find(|drawing| drawing.uuid() == id)
            && matches!(shape.base.shape, ShapeType::Poly | ShapeType::Rectangle | ShapeType::Circle)
        {
            shapes.push((id, shape.clone()));
        }
    }
    let kept: Vec<Kiid> = shapes.iter().map(|(id, _)| *id).collect();
    refuse_locked(commit, &kept)?;
    if shapes.is_empty() {
        return Err(CommandError::argument("ids", "no graphic polygon, rectangle or circle among the ids".to_string()));
    }
    let last = shapes.len() - 1;
    shapes.swap(0, last);
    Ok(shapes)
}

fn boolean_polygons(commit: &mut Commit, args: &Args, operation: Operation) -> Result<(), CommandError> {
    let mut shapes = selection(commit, args.ids("ids"))?;
    let mut outcome = run(operation, &shapes);
    if operation == Operation::Subtract && outcome.added.is_empty() {
        let board = commit.design().pcb();
        let area = |shape: &Shape| {
            drawing_bbox(board, None, &Drawing::Shape(shape.clone())).map_or(0, |bbox| bbox.area())
        };
        shapes.sort_by_key(|(_, shape)| std::cmp::Reverse(area(shape)));
        outcome = run(operation, &shapes);
    }
    for id in outcome.deleted {
        commit.remove(DocId::Board, id)?;
    }
    for polygon in outcome.added {
        commit.add(DocId::Board, Item::Board(BoardItem::Drawing(Drawing::Shape(polygon))))?;
    }
    Ok(())
}
