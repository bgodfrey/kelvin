// Port of KiCad 10.0.8 pcbnew/widgets/vertex_editor_pane.cpp (refreshGrid, OnGridCellChange) and pcbnew/tools/pcb_point_editor.cpp
// (addCorner, removeCorner, chamferCorner, movePoint,
// updateItem, makePoints, CanAddCorner, CanRemoveCorner, CanChamferCorner, findVertex) with the SHAPE_POLY_SET index
// walk of libs/kimath/src/geometry/shape_poly_set.cpp (InsertVertex, RemoveVertex, RemoveContour,
// GetNeighbourIndexes).

use crate::core::ReadScope;
use serde_json::{Value, json};

use crate::geom::V2;
use crate::geom::corner_operations::{ChamferParams, compute_chamfer_points};
use crate::geom::seg::Seg;
use crate::geom::shape_arc::ShapeArc;
use crate::kiid::Kiid;
use crate::pcb::item::Drawing;
use crate::pcb::point_editor::{
    ArcEditMode, EditPoints, Edited, barcode_constraint, build_for_poly_outline, make_barcode_points, make_pad_points, make_reference_image_points, make_shape_points, make_textbox_points, shape_45_degree_constrainer, update_barcode, update_pad, update_reference_image, update_outline_from_points, update_shape, update_textbox,
};
use crate::pcb::board::Board;
use crate::pcb::item_bbox::textbox_min_size;
use crate::pcb::layer::F_CU;
use crate::pcb::pad::Pad;
use crate::pcb::point_editor_dimension::{constrain_dimension_point, dimension_45_degree_constrainer, make_dimension_points, update_dimension};
use crate::pcb::point_editor_group::{GroupEdit, apply_group_edit, group_box, make_group_points, shape_of, update_group};
use crate::pcb::point_editor_table::{make_table_cell_points, update_table_cell};
use crate::pcb::table::Table;
use crate::pcb::textbox::TextBox;
use crate::pcb::polyline::{LineChain, SHAPE_IS_PT};
use crate::pcb::shape::{PolySet, ShapeType};
use crate::pcb::units::{mils_to_iu, mm_to_iu};
use crate::router::pcb_tuning_pattern;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_draw::board_holding;
use super::pcb_edit::{modify_board, reset_uuids};
use super::pcb_item::BoardItem;
use super::pcb_property::is_locked;
use super::queries::QueryDef;
use super::{CommandError, Engine};

pub(super) const ADD_CORNER: CommandDef = CommandDef {
    name: "board_item.add_corner",
    effects: &[],
    title: "Add a corner",
    description: "KiCad's Create Corner in the point editor. On a zone or a graphic polygon: a corner on the side \
                  nearest to at, at the point of the side nearest to at, or at the middle of the side when that \
                  point is a corner. On a graphic line or arc: a split at the point nearest to at, the second part a \
                  new item in the same group. A locked item, and an item of a footprint, are not point-edited in the \
                  board editor.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The zone, polygon, line or arc of the board.").required(),
        ArgDef::new("at", ArgKind::Point, "The cursor [x, y] in nanometres.").required(),
    ],
    kicad_actions: &["pcbnew.PointEditor.addCorner"],
    run: add_corner,
};

pub(super) const REMOVE_CORNER: CommandDef = CommandDef {
    name: "board_item.remove_corner",
    effects: &[],
    title: "Remove a corner",
    description: "KiCad's Remove Corner in the point editor, on a zone or a graphic polygon: the first corner at \
                  exactly corner, in the order of the outlines and their holes. An outline keeps at least three \
                  corners. A hole of three corners goes whole; KiCad takes the hole of that number from the last \
                  outline.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The zone or polygon of the board.").required(),
        ArgDef::new("corner", ArgKind::Point, "The corner [x, y] in nanometres.").required(),
    ],
    kicad_actions: &["pcbnew.PointEditor.removeCorner"],
    run: remove_corner,
};

pub(super) const CHAMFER_CORNER: CommandDef = CommandDef {
    name: "board_item.chamfer_corner",
    effects: &[],
    title: "Chamfer a corner",
    description: "KiCad's Chamfer Corner in the point editor, on a zone or a graphic polygon: the corner nearest to \
                  at becomes two corners, set back by the least of 5 mm and a quarter of each side.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The zone or polygon of the board.").required(),
        ArgDef::new("at", ArgKind::Point, "The cursor [x, y] in nanometres.").required(),
    ],
    kicad_actions: &["pcbnew.PointEditor.chamferCorner"],
    run: chamfer_corner,
};

pub(super) const ARC_MODES: &[&str] = &["keep_center_adjust_angle_radius", "keep_center_ends_adjust_angle", "keep_endpoints_or_start_direction"];

pub(super) const MOVE_POINT: CommandDef = CommandDef {
    name: "board_item.move_point",
    effects: &[],
    title: "Move a corner or a midpoint",
    description: "KiCad's Move Corner To and Move Midpoint To of the point editor, and one step of a point drag: the \
                  edit point, or the centre of the side, goes to `to`, and the item follows as the point editor updates \
                  it. A side's centre moves both its ends. board_item.edit_points lists the points and the sides. \
                  Graphic shapes and zones; a moved point of a polygon or zone outline turns its arcs into corners, \
                  as KiCad does, and a zone loses its fill. On a tuning pattern, point 0 moves the origin and 1 the \
                  end along the line, 2 sets the maximum amplitude and the side and 3 the spacing (in steps of \
                  0.01 mm), and the router tunes the line again. A locked item, and an item of a footprint on the board, are not \
                  point-edited; a shape or a zone of an open library footprint is, by the id of the child.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The graphic shape, the zone or the tuning pattern of the board.").required(),
        ArgDef::new("point", ArgKind::Integer, "The 0-based index of an edit point, from board_item.edit_points. Give exactly one of point and line: omit point to move a side."),
        ArgDef::new("line", ArgKind::Integer, "The 0-based index of a side whose centre moves, from board_item.edit_points. Give exactly one of point and line: omit line to move a point."),
        ArgDef::new("to", ArgKind::Point, "The new position [x, y] in nanometres; an arc edit also takes it as the cursor.").required(),
        ArgDef::new("arc_mode", ArgKind::Text, "How an arc follows a moved point (arcs only): keep the center and adjust the angle or radius, keep the center and ends and adjust the angle, or keep the end points or start direction.")
            .default("\"keep_center_adjust_angle_radius\"")
            .values(ARC_MODES),
    ],
    kicad_actions: &["pcbnew.InteractiveEdit.moveCorner", "pcbnew.InteractiveEdit.moveMidpoint", "pcbnew.PointEditor.arcKeepCenter", "pcbnew.PointEditor.arcKeepRadius", "pcbnew.PointEditor.arcKeepEndpoint"],
    run: move_point,
};

pub(super) const SET_VERTICES: CommandDef = CommandDef {
    name: "board_item.set_vertices",
    effects: &[],
    title: "Edit the vertices",
    description: "KiCad's Edit Vertices pane on a zone or a graphic polygon: every corner of the outlines and their                   holes, in the order of the pane's table (each outline, then its holes), goes to the coordinates                   given, and a zone loses its fill. The list holds one point for each corner that the item has. A                   locked item and an item of a footprint on the board are not edited; a corner that is a point of an arc turns the arc into corners; a polygon or a zone of an open library footprint is edited by the id of the child.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The zone or polygon of the board.").required(),
        ArgDef::new("vertices", ArgKind::Points, "One point [x, y] in nanometres for each corner, in the order of board_item.vertices.").required(),
    ],
    kicad_actions: &["pcbnew.InteractiveEdit.editVertices"],
    run: set_vertices,
};

pub(super) const VERTICES: QueryDef = QueryDef {
    name: "board_item.vertices",
    effects: &[],
    scope: ReadScope::Board,
    title: "Vertices",
    description: "The rows of KiCad's Edit Vertices pane on a zone or a graphic polygon of the board: the corners of                   each outline and then of its holes, as [x, y] in nanometres.",
    args: &[ArgDef::new("id", ArgKind::Id, "The zone or polygon of the board.").required()],
    run: vertices,
};

pub(super) const EDIT_POINTS: QueryDef = QueryDef {
    name: "board_item.edit_points",
    effects: &[],
    scope: ReadScope::Board,
    title: "Edit points",
    description: "The handles of KiCad's point editor on a graphic shape, a zone or a tuning pattern of the board: the \
                  points, and the sides, each with its two points and the centre that board_item.move_point moves. An \
                  indicator side (an arc's radius, a Bezier's control arm) has no centre. A tuning pattern has four \
                  points (origin, end, amplitude handle, spacing handle) and no side. The indices are those of \
                  board_item.move_point.",
    args: &[ArgDef::new("id", ArgKind::Id, "The graphic shape, the zone or the tuning pattern of the board.").required()],
    run: edit_points,
};

fn point(args: &Args, name: &str) -> Result<V2, CommandError> {
    point_of(name, args.point(name))
}

fn point_of(name: &str, [x, y]: [i64; 2]) -> Result<V2, CommandError> {
    let coordinate = |value: i64| i32::try_from(value).map_err(|_| CommandError::argument(name, format!("{value} is outside the board's coordinate range")));
    Ok(V2::new(coordinate(x)?, coordinate(y)?))
}

fn read_item(design: &super::design::Design, id: Kiid) -> Result<BoardItem, CommandError> {
    if let Ok(doc) = super::footprint_edit::child_document(design, id) {
        return super::footprint_edit::child_item(design, doc, id).ok_or_else(|| CommandError::Refused(format!("{id} is an item whose point editing is not ported")));
    }
    let (doc, slot) = design.find_one(id)?;
    let Item::Board(item) = design.get(doc, slot) else {
        return Err(CommandError::Refused(format!("{id} is not a board item")));
    };
    if doc != DocId::Board {
        return Err(CommandError::Refused(format!("{id} is not a board item")));
    }
    Ok(item)
}

pub(super) fn edited_item(design: &super::design::Design, id: Kiid) -> Result<BoardItem, CommandError> {
    let item = read_item(design, id)?;
    if super::footprint_edit::child_document(design, id).is_err() && is_locked(design, id)? {
        return Err(CommandError::Refused(format!("{id} is locked. Unlock it to edit its points.")));
    }
    Ok(item)
}

fn outline_mut(item: &mut BoardItem) -> Option<OutlineMut<'_>> {
    match item {
        BoardItem::Zone(zone) => Some(OutlineMut::Zone(&mut zone.outline)),
        BoardItem::Drawing(Drawing::Shape(shape)) if shape.base.shape == ShapeType::Poly => Some(OutlineMut::Poly(&mut shape.base.poly)),
        _ => None,
    }
}

enum OutlineMut<'a> {
    Zone(&'a mut Vec<LineChain>),
    Poly(&'a mut PolySet),
}

impl OutlineMut<'_> {
    fn contours(&mut self) -> Vec<(usize, usize, &mut LineChain)> {
        match self {
            OutlineMut::Zone(chains) => chains.iter_mut().enumerate().map(|(contour, chain)| (0, contour, chain)).collect(),
            OutlineMut::Poly(polygons) => polygons
                .iter_mut()
                .enumerate()
                .flat_map(|(polygon, contours)| contours.iter_mut().enumerate().map(move |(contour, chain)| (polygon, contour, chain)))
                .collect(),
        }
    }

    fn vertices(&mut self) -> Vec<V2> {
        self.contours().into_iter().flat_map(|(_, _, chain)| chain.points.clone()).collect()
    }

    fn relative(&mut self, global: usize) -> Option<(usize, usize, usize)> {
        let mut offset = 0;
        for (polygon, contour, chain) in self.contours() {
            if global < offset + chain.points.len() {
                return Some((polygon, contour, global - offset));
            }
            offset += chain.points.len();
        }
        None
    }

    fn chain(&mut self, polygon: usize, contour: usize) -> &mut LineChain {
        match self {
            OutlineMut::Zone(chains) => &mut chains[contour],
            OutlineMut::Poly(polygons) => &mut polygons[polygon][contour],
        }
    }

    fn refuse_arcs(&mut self) -> Result<(), CommandError> {
        if self.contours().iter().any(|(_, _, chain)| !chain.arcs.is_empty()) {
            return Err(CommandError::Refused("the outline holds arcs, whose corner edits are not ported".to_string()));
        }
        Ok(())
    }

    fn insert_vertex(&mut self, global: usize, vertex: V2) {
        let Some((polygon, contour, index)) = self.relative(global) else {
            let outer = match self {
                OutlineMut::Zone(chains) => &mut chains[0],
                OutlineMut::Poly(polygons) => &mut polygons.last_mut().expect("a set with a vertex has a polygon")[0],
            };
            if outer.points.last() != Some(&vertex) {
                outer.points.push(vertex);
                outer.shapes.push((SHAPE_IS_PT, SHAPE_IS_PT));
            }
            return;
        };
        let chain = self.chain(polygon, contour);
        chain.points.insert(index, vertex);
        chain.shapes.insert(index, (SHAPE_IS_PT, SHAPE_IS_PT));
    }

    fn remove_vertex(&mut self, global: usize) {
        let (polygon, contour, index) = self.relative(global).expect("the index of a vertex of the set");
        let chain = self.chain(polygon, contour);
        chain.points.remove(index);
        chain.shapes.remove(index);
    }

    fn remove_contour_of_last_polygon(&mut self, contour: usize) -> Result<(), CommandError> {
        let contours = match self {
            OutlineMut::Zone(chains) => chains,
            OutlineMut::Poly(polygons) => polygons.last_mut().expect("a set with a vertex has a polygon"),
        };
        if contour >= contours.len() {
            return Err(CommandError::Refused(format!("the last outline has no hole {contour} to remove")));
        }
        contours.remove(contour);
        Ok(())
    }
}

fn store(commit: &mut Commit, id: Kiid, item: BoardItem) -> Result<(), CommandError> {
    match super::footprint_edit::child_document(commit.design(), id) {
        Ok(doc) => super::footprint_edit::store_child(commit, doc, id, item),
        Err(_) => modify_board(commit, id, |slot| *slot = item),
    }
}

fn add_corner(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let cursor = point(args, "at")?;
    let mut item = edited_item(commit.design(), id)?;
    if let Some(mut outline) = outline_mut(&mut item) {
        outline.refuse_arcs()?;
        let mut nearest = (u32::MAX, 0, 0);
        let mut offset = 0;
        let chains: Vec<usize> = outline.contours().iter().map(|(_, _, chain)| chain.points.len()).collect();
        let vertices = outline.vertices();
        for count in chains {
            for vertex in 0..count {
                let current = offset + vertex;
                let next = if vertex + 1 == count { offset } else { current + 1 };
                let distance = Seg::new(vertices[current], vertices[next]).distance(cursor) as u32;
                if distance < nearest.0 {
                    nearest = (distance, current, next);
                }
            }
            offset += count;
        }
        if vertices.is_empty() {
            return Err(CommandError::Refused(format!("{id} has no corner")));
        }
        let (side_origin, side_end) = (vertices[nearest.1], vertices[nearest.2]);
        let mut nearest_point = Seg::new(side_origin, side_end).nearest_point(cursor);
        if nearest_point == side_origin || nearest_point == side_end {
            nearest_point = (side_origin + side_end) / 2.0;
        }
        outline.insert_vertex(nearest.2, nearest_point);
        return store(commit, id, item);
    }
    let BoardItem::Drawing(Drawing::Shape(shape)) = &mut item else {
        return Err(CommandError::Refused(format!("{id} is not a zone, a polygon, a line or an arc")));
    };
    if super::footprint_edit::child_document(commit.design(), id).is_ok() {
        return Err(CommandError::Refused(format!("{id} is a line or an arc of an open library footprint, which does not split here yet")));
    }
    let mut second = shape.clone();
    let base = &mut shape.base;
    match base.shape {
        ShapeType::Segment => {
            let seg = Seg::new(base.start, base.end);
            let nearest_point = seg.nearest_point(cursor);
            base.end = nearest_point;
            second.base.start = nearest_point;
            second.base.end = seg.b;
        }
        ShapeType::Arc => {
            let arc = ShapeArc::new(base.start, base.arc_mid(), base.end, 0);
            let nearest_point = arc.nearest_point(cursor);
            base.end = nearest_point;
            second.base.end = arc.p1();
            second.base.start = nearest_point;
        }
        _ => return Err(CommandError::Refused(format!("{id} is a shape that cannot be split here: only lines, arcs and polygons split."))),
    }
    let mut copy = BoardItem::Drawing(Drawing::Shape(second));
    reset_uuids(&mut copy);
    let copy_id = copy.as_ref().uuid();
    store(commit, id, item)?;
    commit.add(DocId::Board, super::design::Item::Board(copy))?;
    if let Some(group) = commit.design().parent_group(DocId::Board, id) {
        modify_board(commit, group, |group| group.members_mut().expect("a parent group has members").push(copy_id))?;
    }
    Ok(())
}

fn remove_corner(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let corner = point(args, "corner")?;
    let mut item = edited_item(commit.design(), id)?;
    let Some(mut outline) = outline_mut(&mut item) else {
        return Err(CommandError::Refused(format!("{id} is not a zone or a polygon")));
    };
    outline.refuse_arcs()?;
    let global = outline.vertices().iter().position(|&vertex| vertex == corner).ok_or_else(|| CommandError::argument("corner", format!("{id} has no corner at {corner:?}")))?;
    let (polygon, contour, _) = outline.relative(global).expect("a found vertex has indices");
    let count = outline.chain(polygon, contour).points.len();
    if contour == 0 && count <= 3 {
        return Err(CommandError::Refused("an outline keeps at least three corners".to_string()));
    }
    if count > 3 {
        outline.remove_vertex(global);
    } else {
        outline.remove_contour_of_last_polygon(contour)?;
    }
    store(commit, id, item)
}

fn chamfer_corner(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let cursor = point(args, "at")?;
    let mut item = edited_item(commit.design(), id)?;
    let Some(mut outline) = outline_mut(&mut item) else {
        return Err(CommandError::Refused(format!("{id} is not a zone or a polygon")));
    };
    outline.refuse_arcs()?;
    let vertices = outline.vertices();
    let mut nearest = (u32::MAX, 0);
    for (index, vertex) in vertices.iter().enumerate() {
        let distance = vertex.distance(cursor) as u32;
        if distance < nearest.0 {
            nearest = (distance, index);
        }
    }
    let nearest = nearest.1;
    let (polygon, contour, vertex) = outline.relative(nearest).ok_or_else(|| CommandError::Refused(format!("{id} has no corner")))?;
    let points = &outline.chain(polygon, contour).points;
    let count = points.len();
    if count < 2 {
        return Err(CommandError::Refused(format!("the corner of {id} has no neighbours")));
    }
    let (previous, next) = (points[(vertex + count - 1) % count], points[(vertex + 1) % count]);
    let corner = vertices[nearest];
    let seg_a = Seg::new(previous, corner);
    let seg_b = Seg::new(next, corner);
    let setback = mm_to_iu(5.0).min((f64::from(seg_a.length()) * 0.25) as i32).min((f64::from(seg_b.length()) * 0.25) as i32);
    let params = ChamferParams { chamfer_setback_a: setback, chamfer_setback_b: setback };
    let Some(result) = compute_chamfer_points(&seg_a, &seg_b, &params) else {
        return Err(CommandError::Refused("This corner cannot take a chamfer.".to_string()));
    };
    let (Some(updated_a), Some(updated_b)) = (result.updated_seg_a, result.updated_seg_b) else {
        return Err(CommandError::Refused("This corner cannot take a chamfer.".to_string()));
    };
    outline.remove_vertex(nearest);
    outline.insert_vertex(nearest, updated_b.b);
    outline.insert_vertex(nearest, updated_a.b);
    store(commit, id, item)
}

fn set_vertices(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let mut item = edited_item(commit.design(), id)?;
    let Some(mut outline) = outline_mut(&mut item) else {
        return Err(CommandError::Refused(format!("{id} is not a zone or a polygon")));
    };
    let given = args.points("vertices");
    let count = outline.vertices().len();
    if given.len() != count {
        return Err(CommandError::argument("vertices", format!("{id} has {count} corners, not {}", given.len())));
    }
    let moved = given.iter().map(|&[x, y]| point_of("vertices", [x, y])).collect::<Result<Vec<V2>, _>>()?;
    let mut next = moved.into_iter();
    for (_, _, chain) in outline.contours() {
        for index in 0..chain.points.len() {
            let corner = next.next().expect("one point for each corner");
            if chain.points[index] != corner {
                chain.set_point(index as i32, corner);
            }
        }
    }
    if let BoardItem::Zone(zone) = &mut item {
        zone.un_fill();
    }
    store(commit, id, item)
}

fn vertices(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let id = args.id("id");
    let mut item = read_item(engine.design(), id)?;
    let Some(mut outline) = outline_mut(&mut item) else {
        return Err(CommandError::Refused(format!("{id} is not a zone or a polygon")));
    };
    Ok(json!({ "vertices": outline.vertices().iter().map(|vertex| [vertex.x, vertex.y]).collect::<Vec<_>>() }))
}

fn make_points(item: &BoardItem, max_error: i32) -> Option<EditPoints> {
    match item {
        BoardItem::Drawing(Drawing::Shape(shape)) => Some(make_shape_points(&shape.base, max_error)),
        BoardItem::Zone(zone) => Some(build_for_poly_outline(zone.outline.iter())),
        BoardItem::Drawing(Drawing::TextBox(textbox)) => make_textbox_points(textbox, max_error),
        BoardItem::Drawing(Drawing::Dimension(dimension)) => Some(make_dimension_points(dimension)),
        BoardItem::Drawing(Drawing::Barcode(barcode)) => make_barcode_points(barcode, max_error),
        BoardItem::Drawing(Drawing::ReferenceImage(image)) => Some(make_reference_image_points(image)),
        _ => None,
    }
}

fn textbox_min_size_of(design: &super::design::Design, library: Option<DocId>, textbox: &TextBox) -> V2 {
    match library {
        Some(doc) => textbox_min_size(&Board::default(), Some(design.footprint(doc)), textbox),
        None => textbox_min_size(design.pcb(), None, textbox),
    }
}

pub(super) fn arc_mode(name: &str) -> ArcEditMode {
    match name {
        "keep_center_ends_adjust_angle" => ArcEditMode::KeepCenterEndsAdjustAngle,
        "keep_endpoints_or_start_direction" => ArcEditMode::KeepEndpointsOrStartDirection,
        _ => ArcEditMode::KeepCenterAdjustAngleRadius,
    }
}

pub(super) fn edited_handle(args: &Args) -> Result<Edited, CommandError> {
    let index = |name: &str, value: i64| usize::try_from(value).map_err(|_| CommandError::argument(name, format!("{value} is not an index")));
    match (args.opt_int("point"), args.opt_int("line")) {
        (Some(point), None) => Ok(Edited::Point(index("point", point)?)),
        (None, Some(line)) => Ok(Edited::Line(index("line", line)?)),
        _ => Err(CommandError::bad_argument("point", "give exactly one of point and line")),
    }
}

fn table_cell_of(design: &super::design::Design, id: Kiid) -> Option<(Table, usize)> {
    let (_, board) = design.board.as_ref()?;
    board.drawings.iter().find_map(|drawing| match drawing {
        Drawing::Table(table) => table.cells.iter().position(|cell| cell.textbox.uuid == id).map(|at| (Table::clone(table), at)),
        _ => None,
    })
}

fn group_shapes(design: &super::design::Design, id: Kiid) -> Option<Vec<(Kiid, Drawing)>> {
    let Ok((DocId::Board, slot)) = design.find_one(id) else { return None };
    let Item::Board(BoardItem::Group(group)) = design.get(DocId::Board, slot) else { return None };
    let members: Option<Vec<(Kiid, Drawing)>> = group
        .members
        .iter()
        .map(|member| {
            let (doc, slot) = design.find_one(*member).ok()?;
            match design.get(doc, slot) {
                Item::Board(BoardItem::Drawing(drawing)) if shape_of(&drawing).is_some() => Some((*member, drawing)),
                _ => None,
            }
        })
        .collect();
    members.filter(|members| !members.is_empty())
}

fn group_bounding_box(design: &super::design::Design, shapes: &[(Kiid, Drawing)]) -> crate::geom::box2::Box2I {
    let max_error = design.pcb().design.max_error;
    group_box(shapes.iter().filter_map(|(_, drawing)| shape_of(drawing).map(|shape| shape.bounding_box(max_error))))
}

fn move_group_point(commit: &mut Commit, id: Kiid, shapes: Vec<(Kiid, Drawing)>, edited: Edited, to: V2) -> Result<(), CommandError> {
    edited_item(commit.design(), id)?;
    let old_box = group_bounding_box(commit.design(), &shapes);
    let mut points = make_group_points(&old_box);
    if !points.has(edited) {
        return Err(CommandError::argument("point", format!("{id} has no movable handle {edited:?}")));
    }
    points.set_position(edited, to);
    let edit: GroupEdit = update_group(&old_box, edited, &points);
    let mut widths = std::mem::take(commit.group_widths());
    for (member, _) in shapes {
        modify_board(commit, member, |slot| {
            if let BoardItem::Drawing(drawing) = slot {
                let current = shape_of(drawing).map_or(0, |shape| shape.stroke.width);
                let original = match widths.get(&member) {
                    Some(&(kept, rounded)) if rounded == current => kept,
                    _ => f64::from(current),
                };
                let kept = apply_group_edit(drawing, &edit, original);
                widths.insert(member, (kept, shape_of(drawing).map_or(0, |shape| shape.stroke.width)));
            }
        })?;
    }
    *commit.group_widths() = widths;
    Ok(())
}

fn move_table_cell_point(commit: &mut Commit, mut table: Table, cell: usize, edited: Edited, to: V2) -> Result<(), CommandError> {
    let id = table.cells[cell].textbox.uuid;
    if table.locked {
        return Err(CommandError::Refused(format!("{id} is locked. Unlock it to edit its points.")));
    }
    let Some(points) = make_table_cell_points(&table, cell) else {
        return Err(CommandError::Refused(format!("{id} is a cell whose point editing is not ported")));
    };
    if !points.has(edited) {
        return Err(CommandError::argument("point", format!("{id} has no movable handle {edited:?}")));
    }
    update_table_cell(&mut table, cell, edited, to);
    super::pcb_table_cells::replace_table(commit, table)
}

fn move_point(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let to = point(args, "to")?;
    let edited = edited_handle(args)?;
    if let Some((table, cell)) = table_cell_of(commit.design(), id) {
        return move_table_cell_point(commit, table, cell, edited, to);
    }
    if let Some(shapes) = group_shapes(commit.design(), id) {
        return move_group_point(commit, id, shapes, edited, to);
    }
    if let Some((doc, pad)) = library_pad(commit.design(), id) {
        return move_pad_point(commit, doc, pad, edited, to);
    }
    let mut item = edited_item(commit.design(), id)?;
    if let BoardItem::Generator(_) = item {
        return match edited {
            Edited::Point(index) if index < 4 => super::pcb_generators::move_point(commit, id, index, to),
            _ => Err(CommandError::argument("point", format!("{id} is a tuning pattern, whose edit points are 0 to 3"))),
        };
    }
    let library = super::footprint_edit::child_document(commit.design(), id).ok();
    let max_error = board_holding(commit.design(), library).design.max_error;
    let Some(mut points) = make_points(&item, max_error) else {
        return Err(CommandError::Refused(format!("{id} is an item whose point editing is not ported")));
    };
    if !points.has(edited) {
        return Err(CommandError::argument("point", format!("{id} has no movable handle {edited:?}")));
    }
    let to = match &item {
        BoardItem::Drawing(Drawing::Dimension(dimension)) => constrain_dimension_point(dimension, edited, to),
        BoardItem::Drawing(Drawing::Barcode(barcode)) => barcode_constraint(barcode, &points, edited).map_or(to, |constraint| constraint.apply(to, false, &|point| point)),
        _ => to,
    };
    points.set_position(edited, to);
    match &mut item {
        BoardItem::Drawing(Drawing::Shape(shape)) => update_shape(&mut shape.base, edited, &mut points, to, arc_mode(args.text("arc_mode")), max_error, mils_to_iu(1.0)),
        BoardItem::Zone(zone) => {
            zone.un_fill();
            update_outline_from_points(zone.outline.iter_mut(), &points);
        }
        BoardItem::Drawing(Drawing::Dimension(dimension)) => update_dimension(dimension, edited, to),
        BoardItem::Drawing(Drawing::Barcode(barcode)) => update_barcode(barcode, edited, &mut points, max_error, mils_to_iu(1.0)),
        BoardItem::Drawing(Drawing::ReferenceImage(image)) => update_reference_image(image, edited, &points),
        BoardItem::Drawing(Drawing::TextBox(textbox)) => {
            let min_size = textbox_min_size_of(commit.design(), library, textbox);
            update_textbox(textbox, edited, &mut points, max_error, min_size, mils_to_iu(1.0));
        }
        _ => unreachable!("make_points has a behaviour for the item"),
    }
    store(commit, id, item)
}

pub(super) fn library_pad(design: &super::design::Design, id: Kiid) -> Option<(DocId, Pad)> {
    let doc = super::footprint_edit::child_document(design, id).ok()?;
    design.footprint(doc).pads.iter().find(|pad| pad.uuid == id).map(|pad| (doc, pad.clone()))
}

fn move_pad_point(commit: &mut Commit, doc: DocId, mut pad: Pad, edited: Edited, to: V2) -> Result<(), CommandError> {
    let id = pad.uuid;
    let locked = commit.design().footprint(doc).locked;
    let mut points = make_pad_points(&pad, F_CU, locked);
    if !points.has(edited) {
        return Err(CommandError::argument("point", format!("{id} has no movable handle {edited:?}")));
    }
    points.set_position(edited, to);
    update_pad(&mut pad, F_CU, edited, &points);
    super::footprint_edit::modify_footprint(commit, doc, |footprint| {
        let slot = footprint.pads.iter_mut().find(|slot| slot.uuid == id).ok_or(CommandError::UnknownItem(id))?;
        *slot = pad;
        Ok(())
    })
}

pub(super) fn pad_points_value(points: &EditPoints) -> Value {
    json!({ "points": points.points.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(), "lines": [] })
}

pub(super) fn points_value(points: &EditPoints, outline: bool, constrainers: &[Value]) -> Value {
    let lines: Vec<Value> = points
        .lines
        .iter()
        .enumerate()
        .map(|(index, line)| {
            let center = line.has_center_point.then(|| points.position(Edited::Line(index))).map(|c| [c.x, c.y]);
            json!({ "origin": line.origin, "end": line.end, "center": center })
        })
        .collect();
    json!({ "points": points.points.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(), "lines": lines, "outline": outline, "constrainers": constrainers })
}

fn edit_points(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let id = args.id("id");
    let design = engine.design();
    if let Some((doc, pad)) = library_pad(design, id) {
        let points = make_pad_points(&pad, F_CU, design.footprint(doc).locked);
        return Ok(pad_points_value(&points));
    }
    if let Some((table, cell)) = table_cell_of(design, id) {
        let Some(points) = make_table_cell_points(&table, cell) else {
            return Err(CommandError::Refused(format!("{id} is a cell whose point editing is not ported")));
        };
        return Ok(json!({ "points": points.points.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(), "lines": [] }));
    }
    if let Some(shapes) = group_shapes(design, id) {
        let bbox = group_bounding_box(design, &shapes);
        let points = make_group_points(&bbox);
        let lines: Vec<Value> = points.lines.iter().map(|line| json!({ "origin": line.origin, "end": line.end, "center": Value::Null })).collect();
        return Ok(json!({ "points": points.points.iter().map(|p| [p.x, p.y]).collect::<Vec<_>>(), "lines": lines }));
    }
    let item = read_item(design, id)?;
    if let BoardItem::Generator(generator) = &item {
        let points = pcb_tuning_pattern::edit_points(generator);
        return Ok(json!({ "points": points.map(|p| [p.x, p.y]), "lines": [] }));
    }
    let Some(points) = make_points(&item, board_holding(design, super::footprint_edit::child_document(design, id).ok()).design.max_error) else {
        return Err(CommandError::Refused(format!("{id} is an item whose point editing is not ported")));
    };
    let outline = matches!(&item, BoardItem::Zone(_)) || matches!(&item, BoardItem::Drawing(Drawing::Shape(shape)) if shape.base.shape == ShapeType::Poly);
    let constrainers: Vec<Value> = (0..points.points.len())
        .map(|index| {
            let found = match &item {
                BoardItem::Drawing(Drawing::Shape(shape)) => shape_45_degree_constrainer(&shape.base, &points, index),
                BoardItem::Drawing(Drawing::Dimension(dimension)) => dimension_45_degree_constrainer(dimension, &points, index),
                _ => None,
            };
            found.map_or(Value::Null, |p| json!([p.x, p.y]))
        })
        .collect();
    Ok(points_value(&points, outline, &constrainers))
}
