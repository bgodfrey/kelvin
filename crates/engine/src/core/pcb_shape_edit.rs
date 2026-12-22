// Port of KiCad 10.0.8 pcbnew/tools/edit_tool.cpp (HealShapes, SimplifyPolygons) as commands.

use crate::geom::shape_line_chain::simplify_points;
use crate::kiid::Kiid;
use crate::pcb::fix_board_shape::connect_board_shapes;
use crate::pcb::item::Drawing;
use crate::pcb::polyline::LineChain;
use crate::pcb::shape::{EdaShape, ShapeType};
use crate::pcb::zone::{TeardropType, Zone};

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, DocId, Item};
use super::pcb_align::refuse_locked;
use super::pcb_item::BoardItem;
use super::CommandError;

pub(super) const HEAL_SHAPES: CommandDef = CommandDef {
    name: "board_item.heal_shapes",
    effects: &[],
    title: "Heal shapes",
    description: "Joins the ends of graphic segments, arcs and beziers that lie within a tolerance of each other, as \
                  KiCad's Heal Shapes does. Two segments meet where their lines cross when they cross or turn by more \
                  than 45 degrees; nearly straight segments with a gap of at most 0.01 mm meet in the middle of the \
                  gap. A segment takes the end of an arc or a bezier; two arcs or two beziers meet in the middle. \
                  Other items among the ids are left out. A locked shape makes KiCad do nothing, so it is refused.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The graphic shapes, on the board or in footprints.").required(),
        ArgDef::new("tolerance", ArgKind::Integer, "The largest distance between two ends that are joined, in nanometres.")
            .default("3000000"),
    ],
    kicad_actions: &["pcbnew.InteractiveEdit.healShapes"],
    run: heal_shapes,
};

pub(super) fn find_shape(design: &Design, id: Kiid) -> Option<(Kiid, &EdaShape)> {
    fn in_drawings(drawings: &[Drawing], id: Kiid) -> Option<&EdaShape> {
        drawings.iter().find_map(|drawing| match drawing {
            Drawing::Shape(shape) if shape.uuid == id => Some(&shape.base),
            _ => None,
        })
    }
    let board = design.pcb();
    if let Some(shape) = in_drawings(&board.drawings, id) {
        return Some((id, shape));
    }
    board.footprints.iter().find_map(|footprint| in_drawings(&footprint.drawings, id).map(|shape| (footprint.uuid, shape)))
}

pub(super) fn set_shape(commit: &mut Commit, owner: Kiid, id: Kiid, base: EdaShape) -> Result<(), CommandError> {
    commit.modify(DocId::Board, owner, |item| {
        let drawings = match item {
            Item::Board(BoardItem::Drawing(drawing)) => std::slice::from_mut(drawing),
            Item::Board(BoardItem::Footprint(footprint)) => &mut footprint.drawings[..],
            _ => unreachable!("a graphic shape is a board drawing or a footprint's drawing"),
        };
        for drawing in drawings {
            if let Drawing::Shape(shape) = drawing
                && shape.uuid == id
            {
                shape.base = base;
                return;
            }
        }
    })
}

fn heal_shapes(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let tolerance = positive_tolerance(args)?;
    let mut found: Vec<(Kiid, Kiid, EdaShape)> = Vec::new();
    for &id in args.ids("ids") {
        if found.iter().any(|(_, seen, _)| *seen == id) {
            continue;
        }
        if let Some((owner, shape)) = find_shape(commit.design(), id)
            && matches!(shape.shape, ShapeType::Segment | ShapeType::Arc | ShapeType::Bezier)
        {
            found.push((owner, id, shape.clone()));
        }
    }
    if found.is_empty() {
        return Err(CommandError::argument("ids", "no graphic segment, arc or bezier among the ids".to_string()));
    }
    let ids: Vec<Kiid> = found.iter().map(|(_, id, _)| *id).collect();
    refuse_locked(commit, &ids)?;
    let mut shapes: Vec<EdaShape> = found.iter().map(|(_, _, shape)| shape.clone()).collect();
    connect_board_shapes(&mut shapes, tolerance);
    for ((owner, id, _), shape) in found.into_iter().zip(shapes) {
        set_shape(commit, owner, id, shape)?;
    }
    Ok(())
}

pub(super) const SIMPLIFY_POLYGONS: CommandDef = CommandDef {
    name: "board_item.simplify_polygons",
    effects: &[],
    title: "Simplify polygons",
    description: "Removes the points of graphic polygons and zone outlines that lie within the tolerance of the line \
                  that skips them, as KiCad's Simplify Polygons does. Arc points stay. A polygon or zone of a \
                  footprint changes in its footprint. Teardrop zones and other items among the ids are left out. A \
                  locked item makes KiCad do nothing, so it is refused.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The graphic polygons and zones, on the board or in footprints.").required(),
        ArgDef::new("tolerance", ArgKind::Integer, "The largest distance of a removed point from the new line, in nanometres.")
            .default("3000000"),
    ],
    kicad_actions: &["pcbnew.InteractiveEdit.simplifyPolygons"],
    run: simplify_polygons,
};

fn positive_tolerance(args: &Args) -> Result<i32, CommandError> {
    i32::try_from(args.int("tolerance"))
        .ok()
        .filter(|&tolerance| tolerance > 0)
        .ok_or_else(|| CommandError::argument("tolerance", "The tolerance must be greater than 0.".to_string()))
}

fn simplify_chain(chain: &mut LineChain, tolerance: i32) {
    if chain.point_count() >= 3 {
        (chain.points, chain.shapes) = simplify_points(&chain.points, &chain.shapes, chain.closed, tolerance);
    }
}

pub(super) fn find_zone(design: &Design, id: Kiid) -> Option<(Kiid, &Zone)> {
    let board = design.pcb();
    let wanted = |zone: &&Zone| zone.uuid == id && zone.teardrop_type == TeardropType::None;
    if let Some(zone) = board.zones.iter().map(|zone| &**zone).find(wanted) {
        return Some((id, zone));
    }
    board.footprints.iter().find_map(|footprint| footprint.zones.iter().find(wanted).map(|zone| (footprint.uuid, zone)))
}

pub(super) fn modify_zone(commit: &mut Commit, owner: Kiid, id: Kiid, change: impl FnOnce(&mut Zone)) -> Result<(), CommandError> {
    commit.modify(DocId::Board, owner, |item| {
        let zones = match item {
            Item::Board(BoardItem::Zone(zone)) => std::slice::from_mut(zone),
            Item::Board(BoardItem::Footprint(footprint)) => &mut footprint.zones[..],
            _ => unreachable!("a zone is a board zone or a footprint's zone"),
        };
        if let Some(zone) = zones.iter_mut().find(|zone| zone.uuid == id) {
            change(zone);
        }
    })
}

fn simplify_polygons(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let tolerance = positive_tolerance(args)?;
    let mut found: Vec<(Kiid, Kiid, Option<EdaShape>)> = Vec::new();
    for &id in args.ids("ids") {
        if found.iter().any(|(_, seen, _)| *seen == id) {
            continue;
        }
        if let Some((owner, shape)) = find_shape(commit.design(), id)
            && shape.shape == ShapeType::Poly
        {
            found.push((owner, id, Some(shape.clone())));
        } else if let Some((owner, _)) = find_zone(commit.design(), id) {
            found.push((owner, id, None));
        }
    }
    if found.is_empty() {
        return Err(CommandError::argument("ids", "no graphic polygon or zone among the ids".to_string()));
    }
    let ids: Vec<Kiid> = found.iter().map(|(_, id, _)| *id).collect();
    refuse_locked(commit, &ids)?;
    for (owner, id, shape) in found {
        match shape {
            Some(mut shape) => {
                shape.poly.iter_mut().flatten().for_each(|chain| simplify_chain(chain, tolerance));
                set_shape(commit, owner, id, shape)?;
            }
            None => modify_zone(commit, owner, id, |zone| zone.outline.iter_mut().for_each(|chain| simplify_chain(chain, tolerance)))?,
        }
    }
    Ok(())
}
