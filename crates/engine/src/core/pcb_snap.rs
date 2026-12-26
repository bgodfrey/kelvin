// Port of KiCad 10.0.8 pcbnew/tools/pcb_grid_helper.cpp (PCB_GRID_HELPER::BestSnapAnchor, queryVisible,
// computeAnchors, nearestAnchor, GetBoardIntersectable, FindSquareDistanceToItem), common/tool/grid_helper.cpp
// (GRID_HELPER::Align, AlignGrid, computeNearest) and GAL::GetVisibleGridSize of include/gal/graphics_abstraction_layer.h,
// and common/tool/construction_manager.cpp (CONSTRUCTION_MANAGER::InvolvesAllGivenRealItems), for a grid helper without state:
// no snap lines; the items whose construction geometry is active come in as an argument.

use crate::core::ReadScope;
use std::collections::{HashMap, HashSet};

use serde_json::{Value as Json, json};

use crate::action::grid_helper::{GridHelper, SNAPPABLE};
use crate::action::pcb_grid_helper::{pad_anchors, track_anchors};
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::circle::Circle;
use crate::geom::half_line::HalfLine;
use crate::geom::line::Line;
use crate::geom::intersection::{IntersectableGeom, find_intersections};
use crate::geom::nearest::{NearableGeom, get_nearest_point, get_nearest_point_of_any};
use crate::geom::point_types::{
    PT_CENTER, PT_CORNER, PT_END, PT_INTERSECTION, PT_MID, PT_NONE, PT_ON_ELEMENT, PT_QUADRANT,
};
use crate::geom::seg::Seg;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::util::ki_round;
use crate::geom::vector2d::V2D;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::connectivity::items::zone_bbox;
use crate::pcb::footprint::Footprint;
use crate::pcb::group::Group;
use crate::pcb::item::Drawing;
use crate::pcb::item_bbox::{drawing_bbox, footprint_bbox, pad_bbox, point_bbox, track_bbox};
use crate::pcb::layer::Lset;
use crate::pcb::pad::Pad;
use crate::pcb::point::Point;
use crate::pcb::shape::{EdaShape, ShapeType};
use crate::pcb::table::Table;
use crate::pcb::track::BoardTrack;
use crate::pcb::trigo::{ANGLE_90, ANGLE_180, ANGLE_270, ANGLE_0};
use crate::pcb::units::mm_to_iu;
use crate::pcb::zone::Zone;

use super::args::{ArgDef, ArgKind, Args};
use super::pcb_property::layer_by_name;
use super::pcb_transform::corners_in_sequence;
use super::queries::QueryDef;
use super::{CommandError, Engine};

mod index;
pub(super) use index::SnapIndex;
use index::Key;

pub(super) const SNAP: QueryDef = QueryDef {
    name: "board.snap",
    effects: &[],
    scope: ReadScope::Board,
    title: "Snap a point",
    description: "Returns the point where KiCad's board tools put the cursor: the nearest anchor of an item within the \
                  snap range (pad centres, corners and edge midpoints, via centres, track and shape ends, midpoints, \
                  arc and circle centres and quadrants, rectangle and polygon corners, zone corners, footprint \
                  origins and centres, points and targets), else the nearest grid point; with the grid not used, the \
                  nearest point on a line, arc, circle or rectangle within range. The range is 25 screen pixels, \
                  held to the visible grid while the grid is used, less a hysteresis of 5 pixels. Intersections of \
                  lines and tracks are anchors that KiCad offers only after the user hovers over both items, so a \
                  nearest intersection snaps nothing. untested lists items in range whose geometry is not ported \
                  (dimensions, reference images, and footprints and groups that hold them).",
    args: &[
        ArgDef::new("point", ArgKind::Point, "The cursor, [x, y] in nanometres.").required(),
        ArgDef::new("layers", ArgKind::Json, "A list of board layer names whose items attract, such as [\"F.Cu\"]: the active layer, or the layers of the items that move.")
            .required(),
        ArgDef::new("pixel", ArgKind::Number, "The size of one screen pixel in nanometres, which the zoom sets.").required(),
        ArgDef::new("grid", ArgKind::Point, "The grid size [x, y] in nanometres.").required(),
        ArgDef::new("grid_origin", ArgKind::Point, "The grid origin [x, y] in nanometres. Omit to use the board's."),
        ArgDef::new("use_grid", ArgKind::Bool, "The tool uses the grid; KiCad turns it off while the user holds the grid key.")
            .default("true"),
        ArgDef::new("grid_snapping", ArgKind::Bool, "The view snaps to the grid (KiCad's grid snapping setting).").default("true"),
        ArgDef::new("snap", ArgKind::Bool, "Item anchors attract; KiCad turns it off while the user holds the snap key.")
            .default("true"),
        ArgDef::new("magnetic_pads", ArgKind::Bool, "Pads attract always; KiCad's default attracts them in the track tool only, which routes on its own.")
            .default("false"),
        ArgDef::new("magnetic_tracks", ArgKind::Bool, "Tracks and vias attract always; KiCad's default attracts them in the track tool only.")
            .default("false"),
        ArgDef::new("magnetic_graphics", ArgKind::Bool, "Graphic shapes, text boxes and tables attract.").default("true"),
        ArgDef::new("all_layers", ArgKind::Bool, "Items on every layer attract.").default("false"),
        ArgDef::new("skip", ArgKind::Ids, "Ids of items that do not attract, with their children and members, such as the items being moved. Omit to skip none."),
        ArgDef::new("held", ArgKind::Point, "The anchor [x, y] that the previous call snapped to; it holds while the cursor stays within range plus hysteresis. Omit on the first call."),
        ArgDef::new("aux_axis", ArgKind::Point, "A point [x, y] whose x and y attract the grid point, such as the start of a move. Omit for none."),
        ArgDef::new(
            "construction",
            ArgKind::Json,
            "Items with active construction geometry, such as [{\"id\":\"<item id>\",\"extension_only\":false}]. A graphic line gives its line (with extension_only, two half lines past its ends); an arc gives its circle (or its opposite arc) and centre; a circle and a rectangle give their centre. Instead of an item on the board, geometry {\"kind\":\"segment\",\"start\":[x,y],\"end\":[x,y],\"center\":[x,y],\"mid\":[x,y]} describes a removed one (kind: segment, arc, circle or rectangle; nanometres). Only intersections with listed geometry snap. Omit for none.",
        ),
    ],
    run: snap,
};

const SNAP_SIZE: f64 = 25.0;
const SNAP_HYSTERESIS: f64 = 5.0;
const GRID_MIN_SPACING: f64 = 10.0;
const GRID_TICK: f64 = 5.0;

#[derive(Clone, Copy)]
enum View<'a> {
    Footprint(&'a Footprint),
    Pad(&'a Pad),
    Drawing(Option<&'a Footprint>, &'a Drawing),
    Track(&'a BoardTrack),
    Zone(Option<&'a Footprint>, &'a Zone),
    Point(Option<&'a Footprint>, &'a Point),
    Group(&'a Group),
}

impl<'a> View<'a> {
    fn uuid(self) -> Kiid {
        match self {
            View::Footprint(footprint) => footprint.uuid,
            View::Pad(pad) => pad.uuid,
            View::Drawing(_, drawing) => drawing.uuid(),
            View::Track(track) => track.uuid(),
            View::Zone(_, zone) => zone.uuid,
            View::Point(_, point) => point.uuid,
            View::Group(group) => group.uuid,
        }
    }
}

struct Anchor {
    pos: V2,
    constructed: bool,
    types: i32,
    items: Vec<usize>,
}

struct Source {
    id: Kiid,
    geom: Option<IntersectableGeom>,
}

struct Magnetic {
    pads: bool,
    tracks: bool,
    graphics: bool,
    all_layers: bool,
}

#[derive(Clone, Copy)]
struct Lookup<'a, 'i> {
    board: &'a Board,
    keys: &'i [Key],
    by_id: &'i [u32],
}

impl<'a, 'i> Lookup<'a, 'i> {
    fn get(&self, id: &Kiid) -> Option<View<'a>> {
        let board = self.board;
        let view = |index: u32| self.keys[index as usize].view(board);
        let past = self.by_id.partition_point(|&index| view(index).uuid() <= *id);
        self.by_id[..past].last().map(|&index| view(index)).filter(|found| found.uuid() == *id)
    }

    fn len(&self) -> usize {
        self.keys.len()
    }

    fn layer_set(&self, view: View<'a>, depth: usize) -> Lset {
        match view {
            View::Footprint(footprint) => Lset::of(&[footprint.layer]),
            View::Pad(pad) => pad.padstack.layer_set,
            View::Drawing(_, drawing) => drawing.layer_set(),
            View::Track(BoardTrack::Track(track)) => track.layer_set(),
            View::Track(BoardTrack::Via(via)) => via.board_layer_set(self.board),
            View::Zone(_, zone) => zone.layers,
            View::Point(_, point) => Lset::of(&[point.layer]),
            View::Group(group) if depth < self.len() => group
                .members
                .iter()
                .filter_map(|member| self.get(member))
                .fold(Lset::EMPTY, |layers, member| layers.or(self.layer_set(member, depth + 1))),
            View::Group(_) => Lset::EMPTY,
        }
    }

    fn bounding_box(&self, view: View<'a>, depth: usize) -> Option<Box2I> {
        let board = self.board;
        match view {
            View::Footprint(footprint) => footprint_bbox(board, footprint, true),
            View::Pad(pad) => Some(pad_bbox(pad, board.design.max_error)),
            View::Drawing(footprint, drawing) => drawing_bbox(board, footprint, drawing),
            View::Track(track) => Some(track_bbox(board, track)),
            View::Zone(_, zone) => Some(zone_bbox(zone)),
            View::Point(_, point) => Some(point_bbox(point)),
            View::Group(group) => {
                let mut bbox = Box2I::default();
                for member in group.members.iter().filter_map(|member| self.get(member)) {
                    if depth >= self.len() {
                        return None;
                    }
                    bbox.merge(&self.bounding_box(member, depth + 1)?);
                }
                bbox.inflate_by(mm_to_iu(0.25));
                Some(bbox)
            }
        }
    }

    fn view_bbox(&self, view: View<'a>) -> Option<Box2I> {
        let bbox = self.bounding_box(view, 0)?;
        Some(match view {
            View::Drawing(_, Drawing::Shape(shape)) => bbox.inflated_by(shape.base.width()),
            _ => bbox,
        })
    }
}

struct Snapper<'a, 'i> {
    involved: HashSet<Kiid>,
    board: &'a Board,
    lookup: Lookup<'a, 'i>,
    cursor: V2,
    grid: V2,
    magnetic: Magnetic,
    anchors: Vec<Anchor>,
    sources: Vec<Source>,
    source_index: HashMap<Kiid, usize>,
    untested: Vec<Kiid>,
}

impl<'a, 'i> Snapper<'a, 'i> {
    fn source(&mut self, view: View<'a>) -> usize {
        let id = view.uuid();
        if let Some(&index) = self.source_index.get(&id) {
            return index;
        }
        self.sources.push(Source { id, geom: intersectable(view) });
        self.source_index.insert(id, self.sources.len() - 1);
        self.sources.len() - 1
    }

    fn virtual_source(&mut self, id: Kiid) -> usize {
        self.sources.push(Source { id, geom: None });
        self.sources.len() - 1
    }

    fn anchor(&mut self, pos: V2, view: View<'a>, types: i32) {
        let item = self.source(view);
        self.anchors.push(Anchor { pos, constructed: false, types, items: vec![item] });
    }

    fn compute_anchors(&mut self, view: View<'a>, depth: usize) {
        match view {
            View::Footprint(footprint) => self.footprint_anchors(footprint, view),
            View::Pad(pad) => {
                if self.magnetic.pads {
                    self.pad_anchors(pad, view);
                }
            }
            View::Drawing(footprint, drawing) => match drawing {
                Drawing::Shape(shape) if self.magnetic.graphics => self.shape_anchors(&shape.base, view),
                Drawing::TextBox(text_box) if self.magnetic.graphics => self.shape_anchors(&text_box.shape, view),
                Drawing::Table(table) if self.magnetic.graphics => self.table_anchors(table, view),
                Drawing::Target(target) => self.anchor(target.pos, view, PT_CENTER),
                Drawing::Barcode(barcode) if self.magnetic.graphics => {
                    let bbox = barcode.assemble(self.board, footprint).symbol_poly.bbox(0);
                    self.anchor(barcode.pos, view, PT_CENTER);
                    self.rect_anchors(bbox.origin(), bbox.end(), view);
                }
                Drawing::Dimension(_) | Drawing::ReferenceImage(_) => self.untested.push(view.uuid()),
                _ => {}
            },
            View::Track(BoardTrack::Track(track)) => {
                if self.magnetic.tracks {
                    for spec in track_anchors(track, false).into_iter().filter(|spec| spec.flags & SNAPPABLE != 0) {
                        self.anchor(spec.pos, view, spec.point_type);
                    }
                }
            }
            View::Track(BoardTrack::Via(via)) => {
                if self.magnetic.tracks {
                    self.anchor(via.pos, view, PT_CENTER);
                }
            }
            View::Zone(_, zone) => {
                for &point in zone.outline.iter().flat_map(|chain| &chain.points) {
                    self.anchor(point, view, PT_CORNER);
                }
            }
            View::Point(_, point) => self.anchor(point.pos, view, PT_CENTER),
            View::Group(group) => {
                if depth < self.lookup.len() {
                    for member in group.members.iter().filter_map(|member| self.lookup.get(member)).collect::<Vec<_>>() {
                        self.compute_anchors(member, depth + 1);
                    }
                }
            }
        }
    }

    fn footprint_anchors(&mut self, footprint: &'a Footprint, view: View<'a>) {
        for pad in &footprint.pads {
            if self.magnetic.pads && pad_bbox(pad, self.board.design.max_error).contains(self.cursor) {
                self.pad_anchors(pad, View::Pad(pad));
            }
        }
        for point in &footprint.points {
            self.anchor(point.pos, view, PT_CENTER);
        }
        self.anchor(footprint.pos, view, PT_CENTER);
        let Some(bbox) = footprint_bbox(self.board, footprint, false) else {
            self.untested.push(footprint.uuid);
            return;
        };
        let centre = bbox.centre();
        if squared(centre - footprint.pos) > squared(self.grid) {
            self.anchor(centre, view, PT_CENTER);
        }
    }

    fn pad_anchors(&mut self, pad: &'a Pad, view: View<'a>) {
        for layer in pad.padstack.unique_layers() {
            self.pad_shape_anchors(pad, layer, view);
        }
    }

    fn pad_shape_anchors(&mut self, pad: &'a Pad, layer: crate::pcb::layer::PcbLayerId, view: View<'a>) {
        for spec in pad_anchors(pad, layer, self.board.design.max_error, false) {
            self.anchor(spec.pos, view, spec.point_type);
        }
    }

    fn rect_anchors(&mut self, start: V2, end: V2, view: View<'a>) {
        let top_right = V2::new(end.x, start.y);
        let bottom_left = V2::new(start.x, end.y);
        let centre = Box2I::by_corners(start, end).centre();
        self.anchor(centre, view, PT_CENTER);
        for (a, b) in [(start, top_right), (top_right, end), (end, bottom_left), (bottom_left, start)] {
            self.anchor(a, view, PT_CORNER);
            self.anchor(Seg::new(a, b).center(), view, PT_MID);
        }
    }

    fn shape_anchors(&mut self, shape: &EdaShape, view: View<'a>) {
        let (start, end) = (shape.start, shape.end);
        match shape.shape {
            ShapeType::Circle => {
                let r = (start - end).euclidean_norm();
                self.anchor(start, view, PT_CENTER);
                for offset in [V2::new(-r, 0), V2::new(r, 0), V2::new(0, -r), V2::new(0, r)] {
                    self.anchor(start + offset, view, PT_QUADRANT);
                }
            }
            ShapeType::Arc => {
                self.anchor(start, view, PT_END);
                self.anchor(end, view, PT_END);
                self.anchor(shape.arc_mid(), view, PT_MID);
                self.anchor(shape.arc_center, view, PT_CENTER);
            }
            ShapeType::Rectangle => self.rect_anchors(start, end, view),
            ShapeType::Segment => {
                self.anchor(start, view, PT_END);
                self.anchor(end, view, PT_END);
                self.anchor(shape.shape_center(self.board.design.max_error), view, PT_MID);
            }
            ShapeType::Poly => {
                for &point in shape.poly.iter().filter_map(|polygon| polygon.first()).flat_map(|outline| &outline.points) {
                    self.anchor(point, view, PT_CORNER);
                }
            }
            ShapeType::Bezier => {
                self.anchor(start, view, PT_END);
                self.anchor(end, view, PT_END);
                self.anchor(start, view, PT_NONE);
            }
            ShapeType::Ellipse => {
                let ellipse = shape.ellipse;
                self.anchor(ellipse.center, view, PT_CENTER);
                for angle in [0.0, 90.0, 180.0, 270.0] {
                    self.anchor(ellipse.point_at(angle), view, PT_QUADRANT);
                }
            }
            ShapeType::EllipseArc => {
                self.anchor(start, view, PT_END);
                self.anchor(end, view, PT_END);
                self.anchor(shape.ellipse.center, view, PT_CENTER);
            }
        }
    }

    fn table_anchors(&mut self, table: &'a Table, view: View<'a>) {
        let (rows, cols) = (table.row_count(), table.col_count as usize);
        if rows == 0 || cols == 0 {
            return;
        }
        let cell = |row: usize, col: usize| &table.cells[row * cols + col].textbox;
        let angle = cell(0, 0).text.angle.normalized();
        if ![ANGLE_0, ANGLE_90, ANGLE_180, ANGLE_270].contains(&angle) {
            self.untested.push(table.uuid);
            return;
        }
        let corner = |row: usize, col: usize, index: usize| corners_in_sequence(&cell(row, col).shape, angle)[index];
        for point in [corner(0, 0, 0), corner(rows - 1, 0, 3), corner(0, cols - 1, 1), corner(rows - 1, cols - 1, 2)] {
            self.anchor(point, view, PT_END);
        }
    }

    fn nearest_anchor(&self) -> Option<&Anchor> {
        let mut min_dist = i64::MAX;
        let mut at_min: Vec<&Anchor> = Vec::new();
        for anchor in &self.anchors {
            if at_min.first().is_some_and(|front| front.pos == anchor.pos) {
                at_min.push(anchor);
            } else {
                let dist = anchor.pos.squared_distance(self.cursor) as f64;
                if dist < min_dist as f64 {
                    min_dist = dist as i64;
                    at_min.clear();
                    at_min.push(anchor);
                }
            }
        }
        at_min.retain(|anchor| !anchor.constructed || anchor.items.iter().all(|&item| self.involved.contains(&self.sources[item].id)));
        let mut min_to_item = i64::MAX;
        let mut best = None;
        for anchor in at_min {
            let mut to_item = anchor
                .items
                .iter()
                .filter_map(|&item| self.sources[item].geom.as_ref())
                .map(|geom| get_nearest_point(&nearable(geom), self.cursor).squared_distance(self.cursor))
                .min()
                .unwrap_or(i64::MAX);
            to_item = to_item.min(min_dist);
            if to_item < min_to_item {
                min_to_item = to_item;
                best = Some(anchor);
            }
        }
        best
    }
}

fn intersectable(view: View) -> Option<IntersectableGeom> {
    match view {
        View::Drawing(_, Drawing::Shape(shape)) => {
            let shape = &shape.base;
            match shape.shape {
                ShapeType::Segment => Some(IntersectableGeom::Seg(Seg::new(shape.start, shape.end))),
                ShapeType::Circle => Some(IntersectableGeom::Circle(Circle { center: shape.start, radius: shape.radius() })),
                ShapeType::Arc => Some(IntersectableGeom::Arc(ShapeArc::new(shape.start, shape.arc_mid(), shape.end, 0))),
                ShapeType::Rectangle => Some(IntersectableGeom::Box(Box2I::by_corners(shape.start, shape.end))),
                _ => None,
            }
        }
        View::Track(BoardTrack::Track(track)) => Some(match track.mid {
            Some(mid) => IntersectableGeom::Arc(ShapeArc::new(track.start, mid, track.end, 0)),
            None => IntersectableGeom::Seg(Seg::new(track.start, track.end)),
        }),
        _ => None,
    }
}

struct ConstructionShape {
    kind: ShapeType,
    start: V2,
    end: V2,
    center: V2,
    mid: V2,
    radius: i32,
}

fn construction_shape_of(view: View, max_error: i32) -> Option<ConstructionShape> {
    let View::Drawing(_, Drawing::Shape(shape)) = view else { return None };
    let shape = &shape.base;
    let arc = shape.shape == ShapeType::Arc;
    Some(ConstructionShape {
        kind: shape.shape,
        start: shape.start,
        end: shape.end,
        center: match shape.shape {
            ShapeType::Arc => shape.arc_center,
            ShapeType::Rectangle => shape.shape_center(max_error),
            _ => shape.start,
        },
        mid: if arc { shape.arc_mid() } else { shape.start },
        radius: if arc { shape.radius() } else { 0 },
    })
}

fn construction_shape_from(geometry: &Json) -> Option<ConstructionShape> {
    let point = |name: &str| Some(V2::new(i32::try_from(geometry[name][0].as_i64()?).ok()?, i32::try_from(geometry[name][1].as_i64()?).ok()?));
    let kind = match geometry["kind"].as_str()? {
        "segment" => ShapeType::Segment,
        "arc" => ShapeType::Arc,
        "circle" => ShapeType::Circle,
        "rectangle" => ShapeType::Rectangle,
        _ => return None,
    };
    let (start, center) = (point("start")?, point("center")?);
    Some(ConstructionShape { kind, start, end: point("end")?, center, mid: point("mid")?, radius: ki_round(center.distance(start)) })
}

fn construction_geometry(shape: &ConstructionShape, extension_only: bool) -> (Vec<IntersectableGeom>, Vec<V2>) {
    let (mut geoms, mut points) = (Vec::new(), Vec::new());
    match shape.kind {
        ShapeType::Segment if !extension_only => geoms.push(IntersectableGeom::Line(Line::new(shape.start, shape.end))),
        ShapeType::Segment => {
            let along = shape.end - shape.start;
            geoms.push(IntersectableGeom::HalfLine(HalfLine::new(shape.start, shape.start - along)));
            geoms.push(IntersectableGeom::HalfLine(HalfLine::new(shape.end, shape.end + along)));
        }
        ShapeType::Arc => {
            if extension_only {
                let opposite = shape.center + (shape.center - shape.mid);
                geoms.push(IntersectableGeom::Arc(ShapeArc::new(shape.start, opposite, shape.end, 0)));
            } else {
                geoms.push(IntersectableGeom::Circle(Circle { center: shape.center, radius: shape.radius }));
            }
            points.push(shape.center);
        }
        ShapeType::Circle => points.push(shape.start),
        ShapeType::Rectangle => points.push(shape.center),
        _ => {}
    }
    (geoms, points)
}

fn nearable(geom: &IntersectableGeom) -> NearableGeom {
    match geom {
        IntersectableGeom::Line(line) => NearableGeom::Line(line.clone()),
        IntersectableGeom::HalfLine(half_line) => NearableGeom::HalfLine(half_line.clone()),
        IntersectableGeom::Seg(seg) => NearableGeom::Seg(*seg),
        IntersectableGeom::Circle(circle) => NearableGeom::Circle(circle.clone()),
        IntersectableGeom::Arc(arc) => NearableGeom::Arc(arc.clone()),
        IntersectableGeom::Box(bbox) => NearableGeom::Box(*bbox),
    }
}

fn squared(v: V2) -> i64 {
    i64::from(v.x) * i64::from(v.x) + i64::from(v.y) * i64::from(v.y)
}

fn visible_grid(grid: V2, pixel: f64) -> (f64, f64) {
    let (mut x, mut y) = (f64::from(grid.x).max(100.0), f64::from(grid.y).max(100.0));
    let threshold = GRID_MIN_SPACING * pixel;
    while x.min(y) <= threshold {
        x *= GRID_TICK;
        y *= GRID_TICK;
    }
    (x, y)
}

fn align(point: V2, grid: V2, origin: V2, aux_axis: Option<V2>) -> V2 {
    GridHelper { manual_grid: V2D::from(grid), manual_origin: origin, aux_axis, ..GridHelper::default() }.align(point)
}

fn to_v2(point: [i64; 2], name: &str) -> Result<V2, CommandError> {
    match (i32::try_from(point[0]), i32::try_from(point[1])) {
        (Ok(x), Ok(y)) => Ok(V2::new(x, y)),
        _ => Err(CommandError::bad_argument(name, "a coordinate is out of range")),
    }
}

fn layers_arg(board: &Board, args: &Args) -> Result<Lset, CommandError> {
    let names = args.json("layers").as_array().ok_or_else(|| CommandError::bad_argument("layers", "a list of layer names"))?;
    let mut layers = Lset::EMPTY;
    for name in names {
        let name = name.as_str().ok_or_else(|| CommandError::bad_argument("layers", "a list of layer names"))?;
        layers.set(layer_by_name(board, name).ok_or_else(|| CommandError::argument("layers", format!("no layer {name}")))?);
    }
    Ok(layers)
}

fn type_names(types: i32) -> Vec<&'static str> {
    [
        (PT_CENTER, "center"),
        (PT_END, "end"),
        (PT_MID, "mid"),
        (PT_QUADRANT, "quadrant"),
        (PT_CORNER, "corner"),
        (PT_INTERSECTION, "intersection"),
        (PT_ON_ELEMENT, "on_element"),
    ]
    .into_iter()
    .filter(|(bit, _)| types & bit != 0)
    .map(|(_, name)| name)
    .collect()
}

pub(super) fn snap_index(engine: &Engine) -> std::sync::Arc<SnapIndex> {
    let items = engine.board_items();
    let board = engine.design().pcb();
    engine.snap_index.get_from(engine.revision(), |previous| engine.board_lineage.snap(previous, board, &items, engine.revision()))
}

fn snap(engine: &Engine, args: &Args) -> Result<Json, CommandError> {
    snap_on(engine.design().pcb(), args, &snap_index(engine))
}

pub fn snap_board(board: &Board, args: &Json) -> Result<Json, CommandError> {
    snap_on(board, &Args::parse(SNAP.args, args)?, &SnapIndex::build(board))
}

fn snap_on(board: &Board, args: &Args, index: &SnapIndex) -> Result<Json, CommandError> {
    let cursor = to_v2(args.point("point"), "point")?;
    let grid = to_v2(args.point("grid"), "grid")?;
    if grid.x <= 0 || grid.y <= 0 {
        return Err(CommandError::bad_argument("grid", "a grid size is positive"));
    }
    let pixel = args.number("pixel");
    if !(pixel > 0.0) {
        return Err(CommandError::bad_argument("pixel", "a pixel size is positive"));
    }
    let origin = args.opt_point("grid_origin").map(|point| to_v2(point, "grid_origin")).transpose()?.unwrap_or(board.design.grid_origin);
    let aux_axis = args.opt_point("aux_axis").map(|point| to_v2(point, "aux_axis")).transpose()?;
    let held = args.opt_point("held").map(|point| to_v2(point, "held")).transpose()?;
    let layers = layers_arg(board, args)?;
    let use_grid = args.bool("use_grid");
    let can_use_grid = use_grid && args.bool("grid_snapping");
    let magnetic = Magnetic {
        pads: args.bool("magnetic_pads"),
        tracks: args.bool("magnetic_tracks"),
        graphics: args.bool("magnetic_graphics"),
        all_layers: args.bool("all_layers"),
    };

    let mut snapper = Snapper {
        involved: HashSet::new(),
        board,
        lookup: Lookup { board, keys: &index.keys, by_id: &index.by_id },
        cursor,
        grid,
        magnetic,
        anchors: Vec::new(),
        sources: Vec::new(),
        source_index: HashMap::new(),
        untested: Vec::new(),
    };

    let skipped = index.skipped(board, args.opt_ids("skip").unwrap_or_default());

    let snap_scale = SNAP_SIZE * pixel;
    let snap_range = ki_round(if use_grid { snap_scale.min(visible_grid(grid, pixel).0) } else { snap_scale });
    let left = f64::from(cursor.x) - f64::from(snap_range) / 2.0;
    let top = f64::from(cursor.y) - f64::from(snap_range) / 2.0;
    let clamp = |v: f64| v.clamp(-f64::from(i32::MAX), f64::from(i32::MAX)) as i64;
    let horizon = Box2I::by_corners(
        V2::new(clamp(left) as i32, clamp(top) as i32),
        V2::new(clamp(left + f64::from(snap_range)) as i32, clamp(top + f64::from(snap_range)) as i32),
    );

    let mut intersectables: Vec<(usize, IntersectableGeom)> = Vec::new();
    for at in index.near(&horizon) {
        let view = index.keys[at].view(board);
        let boxed = index.is_boxed(at);
        if skipped.contains(&view.uuid()) {
            continue;
        }
        let private = match view {
            View::Drawing(Some(footprint), drawing) => drawing.layer_set().without(footprint.private_layers) == Lset::EMPTY,
            View::Zone(Some(footprint), zone) => zone.layers.without(footprint.private_layers) == Lset::EMPTY,
            View::Point(Some(footprint), point) => footprint.private_layers.contains(point.layer),
            _ => false,
        };
        if private || !(snapper.magnetic.all_layers || layers.and(index.layer_set(board, at)).any()) {
            continue;
        }
        if !boxed {
            snapper.untested.push(view.uuid());
            continue;
        }
        snapper.compute_anchors(view, 0);
        if let Some(geom) = intersectable(view) {
            let source = snapper.source(view);
            intersectables.push((source, geom));
        }
    }
    for entry in args.opt_json("construction").and_then(Json::as_array).into_iter().flatten() {
        let Some(id) = entry["id"].as_str().and_then(Kiid::parse) else { continue };
        let (shape, source) = if entry["geometry"].is_object() {
            let Some(shape) = construction_shape_from(&entry["geometry"]) else { continue };
            (shape, snapper.virtual_source(id))
        } else {
            let Some(view) = snapper.lookup.get(&id) else { continue };
            if skipped.contains(&id) {
                continue;
            }
            let Some(shape) = construction_shape_of(view, board.design.max_error) else { continue };
            (shape, snapper.source(view))
        };
        let (geoms, points) = construction_geometry(&shape, entry["extension_only"].as_bool().unwrap_or(false));
        snapper.involved.insert(id);
        intersectables.extend(geoms.into_iter().map(|geom| (source, geom)));
        snapper.anchors.extend(points.into_iter().map(|pos| Anchor { pos, constructed: true, types: PT_NONE, items: vec![source] }));
    }
    for ii in 0..intersectables.len() {
        for jj in ii + 1..intersectables.len() {
            let ((a, a_geom), (b, b_geom)) = (&intersectables[ii], &intersectables[jj]);
            if snapper.sources[*a].id == snapper.sources[*b].id {
                continue;
            }
            let mut points = Vec::new();
            find_intersections(b_geom, a_geom, &mut points);
            for pos in points {
                snapper.anchors.push(Anchor { pos, constructed: true, types: PT_INTERSECTION, items: vec![*a, *b] });
            }
        }
    }

    let hysteresis = ki_round(SNAP_HYSTERESIS * pixel);
    let snap_in = (snap_range - hysteresis).max(0);
    let snap_out = snap_range + hysteresis;
    let nearest_grid = if can_use_grid { align(cursor, grid, origin, aux_axis) } else { cursor };
    let mut untested = std::mem::take(&mut snapper.untested);
    untested.sort_unstable();
    untested.dedup();
    let answer = |point: V2, how: &str, items: Vec<String>, types: i32| {
        json!({ "point": [point.x, point.y], "snapped": how, "items": items, "types": type_names(types), "untested": untested })
    };
    if args.bool("snap") {
        if let Some(held) = held
            && held.distance(cursor) <= f64::from(snap_out)
        {
            return Ok(answer(held, "held", Vec::new(), PT_NONE));
        }
        if let Some(nearest) = snapper.nearest_anchor()
            && nearest.pos.distance(cursor) <= f64::from(snap_in)
        {
            let ids = nearest.items.iter().map(|&item| snapper.sources[item].id.to_string()).collect();
            let mut anchor = answer(nearest.pos, "anchor", ids, nearest.types);
            anchor["constructed"] = json!(nearest.constructed);
            return Ok(anchor);
        }
        if !use_grid {
            let candidates: Vec<NearableGeom> = intersectables.iter().map(|(_, geom)| nearable(geom)).collect();
            if let Some(point) = get_nearest_point_of_any(&candidates, cursor)
                && point.distance(cursor) <= f64::from(snap_range)
            {
                return Ok(answer(point, "element", Vec::new(), PT_ON_ELEMENT));
            }
        }
    }
    Ok(answer(nearest_grid, if can_use_grid { "grid" } else { "none" }, Vec::new(), PT_NONE))
}
