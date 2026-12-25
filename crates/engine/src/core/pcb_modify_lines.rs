// Port of KiCad 10.0.8 pcbnew/tools/edit_tool.cpp (ModifyLines) and pcbnew/tools/item_modification_routine.cpp
// (ITEM_MODIFICATION_ROUTINE::ModifyLineOrDeleteIfZeroLength, LINE_FILLET_ROUTINE, LINE_CHAMFER_ROUTINE,
// DOGBONE_CORNER_ROUTINE, LINE_EXTENSION_ROUTINE) as commands.

use crate::geom::V2;
use crate::geom::corner_operations::{ChamferParams, compute_chamfer_points, compute_dogbone};
use crate::geom::geometry_utils::get_clamped_coords_l;
use crate::geom::seg::Seg;
use crate::geom::shape::MIN_PRECISION_IU;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::vector2d::V2L;
use crate::kiid::Kiid;
use crate::pcb::item::Drawing;
use crate::pcb::shape::{Shape, ShapeType, poly_set_vertices};
use crate::pcb::units::mm_to_iu;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_align::refuse_locked;
use super::pcb_item::BoardItem;
use super::CommandError;

const IDS: ArgDef = ArgDef::new("ids", ArgKind::Ids, "The graphic lines, rectangles and polygons on the board.").required();

pub(super) const FILLET_LINES: CommandDef = CommandDef {
    name: "board_item.fillet_lines",
    effects: &[],
    title: "Fillet lines",
    description: "Rounds each corner where two of the graphic lines share an end with an arc of the radius, as KiCad's \
                  Fillet Lines. Rectangles and polygons among the ids are first replaced by their edges as lines. The \
                  lines are shortened to the arc, and a line of length 0 is deleted. At least two lines are needed.",
    args: &[
        IDS,
        ArgDef::new("radius", ArgKind::Integer, "The fillet radius in nanometres; 0 does nothing and is refused.").default("1000000"),
    ],
    kicad_actions: &["pcbnew.InteractiveEdit.filletLines"],
    run: fillet_lines,
};

pub(super) const CHAMFER_LINES: CommandDef = CommandDef {
    name: "board_item.chamfer_lines",
    effects: &[],
    title: "Chamfer lines",
    description: "Cuts each corner where two of the graphic lines share an end with a straight line, set back by the \
                  same distance along both lines, as KiCad's Chamfer Lines. Rectangles and polygons among the ids are \
                  first replaced by their edges as lines. At least two lines are needed.",
    args: &[
        IDS,
        ArgDef::new("setback", ArgKind::Integer, "The setback along each line in nanometres; 0 is refused.").default("1000000"),
    ],
    kicad_actions: &["pcbnew.InteractiveEdit.chamferLines"],
    run: chamfer_lines,
};

pub(super) const DOGBONE_CORNERS: CommandDef = CommandDef {
    name: "board_item.dogbone_corners",
    effects: &[],
    title: "Dogbone corners",
    description: "Adds a dogbone relief arc of the radius at each corner where two of the graphic lines share an end, as \
                  KiCad's Dogbone Corners, so that a round cutter reaches the corner. With add_slots, an acute corner \
                  too narrow for the cutter gets a slot. Rectangles and polygons among the ids are first replaced by \
                  their edges as lines. At least two lines are needed.",
    args: &[
        IDS,
        ArgDef::new("radius", ArgKind::Integer, "The cutter radius in nanometres.").default("1000000"),
        ArgDef::new("add_slots", ArgKind::Bool, "Add slots in acute corners.").default("true"),
    ],
    kicad_actions: &["pcbnew.InteractiveEdit.dogboneCorners"],
    run: dogbone_corners,
};

pub(super) const EXTEND_LINES: CommandDef = CommandDef {
    name: "board_item.extend_lines",
    effects: &[],
    title: "Extend lines to meet",
    description: "Extends two graphic lines to the point where their lines cross, as KiCad's Extend Lines to Meet: each \
                  line keeps its end farther from the crossing. Lines that already cross, or are parallel, stay. \
                  Exactly two lines are needed; a rectangle or a polygon counts as its edges.",
    args: &[IDS],
    kicad_actions: &["pcbnew.InteractiveEdit.extendLines"],
    run: |commit, args| modify_lines(commit, args, Routine::Extend),
};

enum Routine {
    Fillet(i32),
    Chamfer(ChamferParams),
    Dogbone { radius: i32, add_slots: bool },
    Extend,
}

struct Line {
    id: Option<Kiid>,
    shape: Shape,
    modified: bool,
    deleted: bool,
}

struct Run {
    lines: Vec<Line>,
    added: Vec<Shape>,
    successes: usize,
}

fn new_shape(kind: ShapeType, source: &Shape) -> Shape {
    let mut shape = Shape::new(kind);
    shape.base.stroke.width = source.base.width();
    shape.set_layer(source.layer);
    shape.locked = source.locked;
    shape
}

fn segment_between(source: &Shape, start: V2, end: V2) -> Shape {
    let mut line = new_shape(ShapeType::Segment, source);
    (line.base.start, line.base.end) = (start, end);
    line
}

fn seg(line: &Line) -> Seg {
    Seg::new(line.shape.base.start, line.shape.base.end)
}

impl Run {
    fn modify_or_delete(&mut self, line: usize, seg: Option<Seg>) {
        let line = &mut self.lines[line];
        match seg.filter(|seg| seg.length() != 0) {
            Some(seg) => {
                line.modified = true;
                (line.shape.base.start, line.shape.base.end) = (seg.a, seg.b);
            }
            None => line.deleted = true,
        }
    }

    fn process_pair(&mut self, routine: &Routine, a: usize, b: usize) {
        if self.lines[a].shape.base.start == self.lines[a].shape.base.end || self.lines[b].shape.base.start == self.lines[b].shape.base.end {
            return;
        }
        let (seg_a, seg_b) = (seg(&self.lines[a]), seg(&self.lines[b]));
        match *routine {
            Routine::Fillet(radius) => self.fillet(a, b, seg_a, seg_b, radius),
            Routine::Chamfer(params) => {
                if shared_endpoints(&seg_a, &seg_b).is_none() {
                    return;
                }
                let Some(result) = compute_chamfer_points(&seg_a, &seg_b, &params) else { return };
                let chamfer = segment_between(&self.lines[a].shape, result.chamfer.a, result.chamfer.b);
                self.added.push(chamfer);
                self.modify_or_delete(a, result.updated_seg_a);
                self.modify_or_delete(b, result.updated_seg_b);
                self.successes += 1;
            }
            Routine::Dogbone { radius, add_slots } => self.dogbone(a, b, seg_a, seg_b, radius, add_slots),
            Routine::Extend => self.extend(a, b, seg_a, seg_b),
        }
    }

    fn fillet(&mut self, a: usize, b: usize, mut seg_a: Seg, mut seg_b: Seg, radius: i32) {
        let Some((a_end, b_end)) = shared_endpoints(&seg_a, &seg_b) else { return };
        if seg_a.angle(&seg_b).is_horizontal() {
            return;
        }
        let arc = ShapeArc::from_segments(&seg_a, &seg_b, radius, 0);
        let on_seg = |segment: &Seg, point: V2| (segment.nearest_point(point) - point).euclidean_norm() < MIN_PRECISION_IU;
        let (mut t1, mut t2) = (V2::default(), V2::default());
        for point in [arc.p0(), arc.p1()] {
            if on_seg(&seg_a, point) {
                t1 = point;
            } else if on_seg(&seg_b, point) {
                t2 = point;
            } else {
                return;
            }
        }
        let mut fillet = new_shape(ShapeType::Arc, &self.lines[a].shape);
        fillet.base.set_arc_geometry(arc.p0(), arc.arc_mid(), arc.p1());
        self.added.push(fillet);
        set_seg_end(&mut seg_a, a_end, t1);
        set_seg_end(&mut seg_b, b_end, t2);
        self.modify_or_delete(a, Some(seg_a));
        self.modify_or_delete(b, Some(seg_b));
        self.successes += 1;
    }

    fn dogbone(&mut self, a: usize, b: usize, seg_a: Seg, seg_b: Seg, radius: i32, add_slots: bool) {
        if shared_endpoints(&seg_a, &seg_b).is_none() || seg_a.angle(&seg_b).is_horizontal() {
            return;
        }
        let Some(result) = compute_dogbone(&seg_a, &seg_b, radius, add_slots) else { return };
        let source = self.lines[a].shape.clone();
        let mut arc = new_shape(ShapeType::Arc, &source);
        arc.base.set_arc_geometry(result.arc.p0(), result.arc.arc_mid(), result.arc.p1());
        for (end, updated) in [(result.arc.p0(), result.updated_seg_a), (result.arc.p1(), result.updated_seg_b)] {
            if let Some(updated) = updated
                && Seg::new(end, updated.b).length() != 0
            {
                self.added.push(segment_between(&source, end, updated.b));
            }
        }
        self.added.push(arc);
        self.modify_or_delete(a, result.updated_seg_a);
        self.modify_or_delete(b, result.updated_seg_b);
        self.successes += 1;
    }

    fn extend(&mut self, a: usize, b: usize, seg_a: Seg, seg_b: Seg) {
        if seg_a.intersects(&seg_b) {
            return;
        }
        let Some(intersection) = seg_a.intersect_lines(&seg_b) else { return };
        for (segment, line) in [(seg_a, a), (seg_b, b)] {
            if !segment.contains(intersection) {
                let dist_start = (intersection - segment.a).euclidean_norm();
                let dist_end = (intersection - segment.b).euclidean_norm();
                let furthest = if dist_start < dist_end { segment.b } else { segment.a };
                let new_end = get_clamped_coords_l(V2L::new(intersection.x as i64, intersection.y as i64), mm_to_iu(200.0) as u32);
                let line = &mut self.lines[line];
                line.modified = true;
                (line.shape.base.start, line.shape.base.end) = (furthest, new_end);
            }
        }
        self.successes += 1;
    }
}

fn shared_endpoints(seg_a: &Seg, seg_b: &Seg) -> Option<(usize, usize)> {
    if seg_a.a == seg_b.a {
        Some((0, 0))
    } else if seg_a.a == seg_b.b {
        Some((0, 1))
    } else if seg_a.b == seg_b.a {
        Some((1, 0))
    } else if seg_a.b == seg_b.b {
        Some((1, 1))
    } else {
        None
    }
}

fn set_seg_end(segment: &mut Seg, end: usize, point: V2) {
    if end == 0 {
        segment.a = point;
    } else {
        segment.b = point;
    }
}

fn board_shape(commit: &Commit, id: Kiid) -> Result<Option<Shape>, CommandError> {
    let board = commit.design().pcb();
    if let Some(drawing) = board.drawings.iter().find(|drawing| drawing.uuid() == id) {
        return Ok(match drawing {
            Drawing::Shape(shape) => Some(shape.clone()),
            _ => None,
        });
    }
    let in_footprint = board.footprints.iter().any(|footprint| footprint.drawings.iter().any(|drawing| drawing.uuid() == id));
    if in_footprint {
        return Err(CommandError::Refused(format!("{id} is a footprint's shape; editing it in its footprint is not ported")));
    }
    Ok(None)
}

fn selection(commit: &Commit, ids: &[Kiid]) -> Result<(Vec<Line>, Vec<Kiid>), CommandError> {
    let mut selected: Vec<(Kiid, Shape)> = Vec::new();
    for &id in ids {
        if selected.iter().any(|(seen, _)| *seen == id) {
            continue;
        }
        if let Some(shape) = board_shape(commit, id)?
            && matches!(shape.base.shape, ShapeType::Segment | ShapeType::Poly | ShapeType::Rectangle)
        {
            selected.push((id, shape));
        }
    }
    let ids: Vec<Kiid> = selected.iter().map(|(id, _)| *id).collect();
    refuse_locked(commit, &ids)?;
    let (mut lines, mut edges, mut removed) = (Vec::new(), Vec::new(), Vec::new());
    for (id, shape) in selected {
        let (start, end) = (shape.base.start, shape.base.end);
        let pts: Vec<V2> = match shape.base.shape {
            ShapeType::Segment => {
                lines.push(Line { id: Some(id), shape, modified: false, deleted: false });
                continue;
            }
            ShapeType::Rectangle => vec![start, V2::new(end.x, start.y), end, V2::new(start.x, end.y)],
            _ => poly_set_vertices(&shape.base.poly).collect(),
        };
        removed.push(id);
        for pair in pts.windows(2) {
            edges.push(segment_between(&shape, pair[0], pair[1]));
        }
        if pts.len() > 1 {
            edges.push(segment_between(&shape, pts[pts.len() - 1], pts[0]));
        }
    }
    lines.extend(edges.into_iter().map(|shape| Line { id: None, shape, modified: false, deleted: false }));
    Ok((lines, removed))
}

fn modify_lines(commit: &mut Commit, args: &Args, routine: Routine) -> Result<(), CommandError> {
    let (lines, removed) = selection(commit, args.ids("ids"))?;
    let count = lines.len();
    if matches!(routine, Routine::Extend) && count != 2 {
        return Err(CommandError::argument("ids", "exactly two lines must be selected to extend them".to_string()));
    }
    if count < 2 {
        return Err(CommandError::argument("ids", "a shape with at least two lines must be selected".to_string()));
    }
    let mut run = Run { lines, added: Vec::new(), successes: 0 };
    for a in 0..count {
        for b in a + 1..count {
            if !run.lines[a].deleted && !run.lines[b].deleted {
                run.process_pair(&routine, a, b);
            }
        }
    }
    if run.successes == 0 && removed.is_empty() {
        return Err(CommandError::Refused("No pair of the selected lines could be modified.".to_string()));
    }
    for line in &run.lines {
        if line.id.is_none() && !line.deleted {
            commit.add(DocId::Board, Item::Board(BoardItem::Drawing(Drawing::Shape(line.shape.clone()))))?;
        }
    }
    for id in removed {
        commit.remove(DocId::Board, id)?;
    }
    for line in &run.lines {
        let Some(id) = line.id else { continue };
        if line.deleted {
            commit.remove(DocId::Board, id)?;
        } else if line.modified {
            let (start, end) = (line.shape.base.start, line.shape.base.end);
            commit.modify(DocId::Board, id, |item| {
                if let Item::Board(BoardItem::Drawing(Drawing::Shape(shape))) = item {
                    (shape.base.start, shape.base.end) = (start, end);
                }
            })?;
        }
    }
    for shape in run.added {
        commit.add(DocId::Board, Item::Board(BoardItem::Drawing(Drawing::Shape(shape))))?;
    }
    Ok(())
}

fn nonzero(args: &Args, name: &str) -> Result<i32, CommandError> {
    i32::try_from(args.int(name))
        .ok()
        .filter(|&value| value != 0)
        .ok_or_else(|| CommandError::argument(name, "The value must not be 0 and must fit the board.".to_string()))
}

fn fillet_lines(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let radius = nonzero(args, "radius")?;
    modify_lines(commit, args, Routine::Fillet(radius))
}

fn chamfer_lines(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let setback = nonzero(args, "setback")?;
    modify_lines(commit, args, Routine::Chamfer(ChamferParams { chamfer_setback_a: setback, chamfer_setback_b: setback }))
}

fn dogbone_corners(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let radius = i32::try_from(args.int("radius")).map_err(|_| CommandError::argument("radius", "the radius does not fit a coordinate".to_string()))?;
    modify_lines(commit, args, Routine::Dogbone { radius, add_slots: args.bool("add_slots") })
}
