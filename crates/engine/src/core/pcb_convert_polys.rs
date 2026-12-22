// Port of KiCad 10.0.8 pcbnew/tools/convert_tool.cpp (CreatePolys, makePolysFromChainedSegs,
// makePolysFromOpenGraphics, makePolysFromClosedGraphics) as commands.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::geom::V2;
use crate::geom::convert_basic_shapes_to_polygon::{transform_arc_to_polygon, transform_oval_to_polygon};
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::seg::Seg;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_arc::ShapeArc;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::import::common::chain::line_chain;
use crate::kiid::Kiid;
use crate::pcb::barcode::Barcode;
use crate::pcb::drc::geometry::zone_outline_poly_set;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::footprint_editor::holder_board;
use crate::pcb::pad::Pad;
use crate::pcb::layer::UNDEFINED_LAYER;
use crate::pcb::item::Drawing;
use crate::pcb::shape::{FillType, LineStyle, Shape, ShapeType};
use crate::pcb::text::Text;
use crate::pcb::text_polygons::text_to_poly_set;
use crate::pcb::track::{BoardTrack, Track};
use crate::pcb::zone::Zone;
use crate::geom::util::ki_round;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::pcb_align::parent_footprint;
use super::pcb_delete::{child_and_members, modify_footprint, remove_children};
use super::footprint_edit::{children_document, modify_footprint as modify_library_footprint};
use super::pcb_draw::{drawing_layer_in, line_thickness};
use super::pcb_item::BoardItem;
use super::pcb_zone_create::zone_template;
use super::pcb_zone_edit::{EDIT_ZONE, edit_zones};
use super::CommandError;

const CHAINING_EPSILON: i32 = 100;

const IDS_DOC: &str = "The items to convert: graphic shapes, zones, board texts and tracks.";
const STRATEGY_DOC: &str = "How the items give outlines: \"centerline\" (the default), \"bounding_hull\" (outlines of the \
                            items with their line widths, inflated by the gap) or \"copy_linewidth\" (as the centerline, \
                            with the line width of the top left shape).";
const GAP_DOC: &str = "The gap of a bounding hull in nanometres.";
const WIDTH_DOC: &str = "The line width in nanometres; 0 takes the width of the layer class in the board setup.";
const DELETE_DOC: &str = "Delete the converted items.";
const ZONE_SETTINGS_DOC: &str = "The properties that the dialog of the tool sets, as an object with the arguments of board.edit_zone except selection.";

pub(super) const CONVERT_TO_POLYGON: CommandDef = CommandDef {
    name: "board_item.convert_to_polygon",
    effects: &[],
    title: "Create polygon from selection",
    description: "Converts the selected closed shapes, zones, texts and chains of connected lines and arcs into graphic \
                  polygons, as KiCad's Create Polygon from Selection in the board editor. Chains of segments, arcs, \
                  Bezier curves and tracks must close within 100 nm. With the centerline strategy the polygons are \
                  filled; with the bounding hull strategy, open lines and tracks join the hull and the hull is inflated \
                  by the gap. A track via and a pad are left out. Refused when no closed shape results.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, IDS_DOC).required(),
        ArgDef::new("layer", ArgKind::Text, "The layer of the new polygons.").default("\"F.SilkS\""),
        ArgDef::new("strategy", ArgKind::Text, STRATEGY_DOC).default("\"centerline\""),
        ArgDef::new("gap", ArgKind::Integer, GAP_DOC).default("0"),
        ArgDef::new("line_width", ArgKind::Integer, WIDTH_DOC).default("0"),
        ArgDef::new("delete_originals", ArgKind::Bool, DELETE_DOC).default("true"),
    ],
    kicad_actions: &["pcbnew.Convert.convertToPoly"],
    run: convert_to_polygon,
};

pub(super) const CONVERT_TO_ZONE: CommandDef = CommandDef {
    name: "board_item.convert_to_zone",
    effects: &[],
    title: "Create zone from selection",
    description: "Converts the selected items into zones with the outlines of the polygon conversion, as KiCad's \
                  Create Zone from Selection in the board editor. The zone settings are the zone defaults of the board \
                  setup with priority 0; the copy_linewidth strategy acts as centerline.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, IDS_DOC).required(),
        ArgDef::new("layer", ArgKind::Text, "The layer of the zones.").default("\"F.Cu\""),
        ArgDef::new("strategy", ArgKind::Text, STRATEGY_DOC).default("\"centerline\""),
        ArgDef::new("gap", ArgKind::Integer, GAP_DOC).default("0"),
        ArgDef::new("delete_originals", ArgKind::Bool, DELETE_DOC).default("true"),
        ArgDef::new("net", ArgKind::Text, "The net of a copper zone; without it, no net."),
        ArgDef::new("name", ArgKind::Text, "The zone name; without it, none."),
        ArgDef::new("settings", ArgKind::Json, ZONE_SETTINGS_DOC),
    ],
    kicad_actions: &["pcbnew.Convert.convertToZone"],
    run: convert_to_zone,
};

pub(super) const CONVERT_TO_RULE_AREA: CommandDef = CommandDef {
    name: "board_item.convert_to_rule_area",
    effects: &[],
    title: "Create rule area from selection",
    description: "Converts the selected items into rule areas with the outlines of the polygon conversion, as KiCad's \
                  Create Rule Area from Selection in the board editor. The copy_linewidth strategy acts as centerline.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, IDS_DOC).required(),
        ArgDef::new("layer", ArgKind::Text, "The layer of the rule areas.").default("\"F.Cu\""),
        ArgDef::new("strategy", ArgKind::Text, STRATEGY_DOC).default("\"centerline\""),
        ArgDef::new("gap", ArgKind::Integer, GAP_DOC).default("0"),
        ArgDef::new("delete_originals", ArgKind::Bool, DELETE_DOC).default("true"),
        ArgDef::new("name", ArgKind::Text, "The rule area name; without it, none."),
        ArgDef::new("settings", ArgKind::Json, ZONE_SETTINGS_DOC),
    ],
    kicad_actions: &["pcbnew.Convert.convertToKeepout"],
    run: convert_to_rule_area,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Strategy {
    CopyLinewidth,
    Centerline,
    BoundingHull,
}

#[derive(Clone)]
enum Selected {
    Shape(Shape),
    Zone(Zone),
    Text(Text),
    Track(Track),
    Barcode(Barcode),
    Pad(Pad),
}

type Parents = BTreeMap<Kiid, Kiid>;

impl Selected {
    fn uuid(&self) -> Kiid {
        match self {
            Selected::Shape(shape) => shape.uuid,
            Selected::Zone(zone) => zone.uuid,
            Selected::Text(text) => text.uuid,
            Selected::Track(track) => track.uuid,
            Selected::Barcode(barcode) => barcode.uuid,
            Selected::Pad(pad) => pad.uuid,
        }
    }
}

fn child_source(footprint: &Footprint, id: Kiid, pads: bool) -> Option<Selected> {
    if pads && let Some(pad) = footprint.pads.iter().find(|pad| pad.uuid == id) {
        return Some(Selected::Pad(pad.clone()));
    }
    if let Some(field) = footprint.fields.iter().find(|field| field.text.uuid == id) {
        return Some(Selected::Text(field.text.clone()));
    }
    if let Some(zone) = footprint.zones.iter().find(|zone| zone.uuid == id) {
        return Some(Selected::Zone(zone.clone()));
    }
    footprint.drawings.iter().find(|drawing| drawing.uuid() == id).and_then(|drawing| match drawing {
        Drawing::Shape(shape) => Some(Selected::Shape(shape.clone())),
        Drawing::Text(text) => Some(Selected::Text(Text::clone(text))),
        Drawing::Barcode(barcode) => Some(Selected::Barcode(barcode.clone())),
        _ => None,
    })
}

fn selection(commit: &Commit, ids: &[Kiid]) -> (Vec<Selected>, Parents, Option<DocId>) {
    let design = commit.design();
    let mut found: Vec<Selected> = Vec::new();
    let mut parents = Parents::new();
    let library = children_document(design, ids).ok();
    if let Some(doc) = library {
        let footprint = design.footprint(doc);
        for &id in ids {
            if found.iter().all(|item| item.uuid() != id)
                && let Some(item) = child_source(footprint, id, true)
            {
                parents.insert(id, footprint.uuid);
                found.push(item);
            }
        }
        return (found, parents, library);
    }
    let board = design.pcb();
    for &id in ids {
        if found.iter().any(|item| item.uuid() == id) {
            continue;
        }
        if let Some(footprint) = parent_footprint(design, id) {
            if let Some(item) = child_source(footprint, id, false) {
                parents.insert(id, footprint.uuid);
                found.push(item);
            }
            continue;
        }
        let drawing = board.drawings.iter().find_map(|drawing| match drawing {
            Drawing::Shape(shape) if shape.uuid == id => Some(Selected::Shape(shape.clone())),
            Drawing::Text(text) if text.uuid == id => Some(Selected::Text(Text::clone(text))),
            Drawing::Barcode(barcode) if barcode.uuid == id => Some(Selected::Barcode(barcode.clone())),
            _ => None,
        });
        let zone = || board.zones.iter().find(|zone| zone.uuid == id).map(|zone| Selected::Zone(Zone::clone(zone)));
        let track = || {
            board.tracks.iter().find_map(|item| match item {
                BoardTrack::Track(track) if track.uuid == id => Some(Selected::Track(track.clone())),
                _ => None,
            })
        };
        if let Some(item) = drawing.or_else(zone).or_else(track) {
            found.push(item);
        }
    }
    (found, parents, library)
}

fn parse_strategy(args: &Args) -> Result<Strategy, CommandError> {
    match args.text("strategy") {
        "centerline" => Ok(Strategy::Centerline),
        "bounding_hull" => Ok(Strategy::BoundingHull),
        "copy_linewidth" => Ok(Strategy::CopyLinewidth),
        other => Err(CommandError::argument("strategy", format!("{other:?} is not centerline, bounding_hull or copy_linewidth"))),
    }
}

fn shape_is_closed(shape: &Shape, max_error: i32) -> bool {
    match shape.base.shape {
        ShapeType::Circle | ShapeType::Rectangle => true,
        ShapeType::Arc | ShapeType::Segment => false,
        ShapeType::Poly => shape.base.poly.first().and_then(|polygon| polygon.first()).is_some_and(|chain| chain.closed),
        ShapeType::Bezier => {
            let points = shape.base.bezier_points(max_error);
            points.len() >= 3 && points.first() == points.last()
        }
    }
}

struct Context<'a> {
    max_error: i32,
    flagged: BTreeSet<Kiid>,
    parents: &'a Parents,
}

impl Context<'_> {
    fn footprint_of<'b>(&self, board: &'b crate::pcb::board::Board, id: Kiid) -> Option<&'b Footprint> {
        let parent = self.parents.get(&id)?;
        board.footprints.iter().find(|footprint| footprint.uuid == *parent).map(|footprint| &**footprint)
    }

    fn closed_graphics(&mut self, board: &crate::pcb::board::Board, items: &[Selected], strategy: Strategy) -> ShapePolySet {
        let mut poly = ShapePolySet::new();
        for item in items {
            if self.flagged.contains(&item.uuid()) {
                continue;
            }
            match item {
                Selected::Shape(shape) => {
                    if !shape_is_closed(shape, self.max_error) {
                        continue;
                    }
                    if shape.base.shape == ShapeType::Circle && strategy != Strategy::BoundingHull {
                        let (center, radius) = (shape.base.start, shape.base.radius());
                        let left = center - V2::new(radius, 0);
                        let arc = ShapeArc::new(left, center + V2::new(radius, 0), left, 0);
                        let outline = poly.new_outline();
                        poly.append_arc(&arc, outline, -1, None);
                    } else {
                        let mut copy = shape.base.clone();
                        if strategy != Strategy::BoundingHull {
                            copy.fill = FillType::FilledShape;
                            copy.stroke.width = 0;
                        }
                        copy.transform_shape_to_polygon(&mut poly, 0, self.max_error, ErrorLoc::Inside, false);
                    }
                }
                Selected::Zone(zone) => poly.append_set(&zone_outline_poly_set(zone)),
                Selected::Text(text) => {
                    let footprint = self.footprint_of(board, text.uuid);
                    text_to_poly_set(board, footprint, text, text.knockout, &mut poly, 0, self.max_error, ErrorLoc::Inside);
                }
                Selected::Barcode(barcode) => {
                    let footprint = self.footprint_of(board, barcode.uuid);
                    if strategy == Strategy::BoundingHull {
                        barcode.bounding_hull(&barcode.assemble(board, footprint), &mut poly, UNDEFINED_LAYER, 0);
                    } else {
                        barcode.transform_shape_to_polygon(board, footprint, &mut poly, UNDEFINED_LAYER, 0, self.max_error, ErrorLoc::Inside);
                    }
                }
                Selected::Pad(pad) => {
                    for layer in pad.padstack.for_each_unique_layer() {
                        let mut layer_poly = ShapePolySet::new();
                        pad.transform_shape_to_polygon(&mut layer_poly, layer, 0, self.max_error, ErrorLoc::Inside, self.max_error);
                        poly.boolean_add(&layer_poly);
                    }
                }
                Selected::Track(_) => continue,
            }
            self.flagged.insert(item.uuid());
        }
        poly
    }

    fn open_graphics(&mut self, items: &[Selected]) -> ShapePolySet {
        let mut poly = ShapePolySet::new();
        for item in items {
            if self.flagged.contains(&item.uuid()) {
                continue;
            }
            match item {
                Selected::Shape(shape) => {
                    if shape_is_closed(shape, self.max_error) {
                        continue;
                    }
                    shape.base.transform_shape_to_polygon(&mut poly, 0, self.max_error, ErrorLoc::Inside, false);
                }
                Selected::Track(track) => {
                    match track.mid {
                        Some(mid) => transform_arc_to_polygon(&mut poly, track.start, mid, track.end, track.width, self.max_error, ErrorLoc::Inside),
                        None => transform_oval_to_polygon(&mut poly, track.start, track.end, track.width, self.max_error, ErrorLoc::Inside, 0),
                    }
                }
                Selected::Zone(_) | Selected::Text(_) | Selected::Barcode(_) | Selected::Pad(_) => continue,
            }
            self.flagged.insert(item.uuid());
        }
        poly
    }
}

enum Piece {
    Line,
    Arc(ShapeArc),
    Bezier(Vec<V2>),
}

struct Link {
    id: Kiid,
    seg: Seg,
    piece: Piece,
}

fn link_of(item: &Selected, max_error: i32) -> Option<Link> {
    match item {
        Selected::Shape(shape) => {
            let base = &shape.base;
            let piece = match base.shape {
                ShapeType::Segment => Piece::Line,
                ShapeType::Arc => Piece::Arc(ShapeArc::new(base.start, base.arc_mid(), base.end, base.width())),
                ShapeType::Poly => Piece::Line,
                ShapeType::Bezier => Piece::Bezier(base.bezier_points(max_error)),
                _ => return None,
            };
            (base.start != base.end).then(|| Link { id: shape.uuid, seg: Seg::new(base.start, base.end), piece })
        }
        Selected::Track(track) => {
            let piece = match track.mid {
                Some(mid) => Piece::Arc(ShapeArc::new(track.start, mid, track.end, track.width)),
                None => Piece::Line,
            };
            Some(Link { id: track.uuid, seg: Seg::new(track.start, track.end), piece })
        }
        Selected::Zone(_) | Selected::Text(_) | Selected::Barcode(_) | Selected::Pad(_) => None,
    }
}

fn close_enough(left: V2, right: V2, limit: i32) -> bool {
    (left - right).squared_euclidean_norm() <= i64::from(limit) * i64::from(limit)
}

struct Walk<'a> {
    links: &'a [Link],
    connections: BTreeMap<(i32, i32), Vec<(usize, usize)>>,
    keys: BTreeMap<(usize, usize), (i32, i32)>,
    done: Vec<bool>,
    outline: ShapeLineChain,
    inserted: Vec<usize>,
}

impl Walk<'_> {
    fn insert(&mut self, link: usize, anchor: V2, direction: bool) {
        match &self.links[link].piece {
            Piece::Arc(arc) => {
                let arc = if anchor == arc.p0() { arc.clone() } else { arc.reversed() };
                if direction {
                    self.outline.append_arc(&arc);
                } else {
                    self.outline.insert_arc(0, &arc);
                }
            }
            Piece::Bezier(points) => {
                let ordered: Vec<V2> = if anchor == self.links[link].seg.a { points.clone() } else { points.iter().rev().copied().collect() };
                for point in ordered {
                    if direction {
                        self.outline.append(point, false);
                    } else {
                        self.outline.insert(0, point);
                    }
                }
            }
            Piece::Line => {
                let seg = self.links[link].seg;
                let point = if anchor == seg.a { seg.b } else { seg.a };
                if direction {
                    self.outline.append(point, false);
                } else {
                    self.outline.insert(0, point);
                }
            }
        }
        self.inserted.push(link);
    }

    fn process(&mut self, link: usize, anchor: usize, direction: bool) {
        if self.done[link] {
            return;
        }
        self.done[link] = true;
        let seg = self.links[link].seg;
        self.insert(link, if anchor == 0 { seg.a } else { seg.b }, direction);
        let next = 1 - anchor;
        let neighbours = self.connections[&self.keys[&(link, next)]].clone();
        for (other_anchor, other) in neighbours {
            if other != link {
                self.process(other, other_anchor, direction);
            }
        }
    }
}

fn chained_segments(items: &[Selected], context: &mut Context) -> ShapePolySet {
    let mut poly = ShapePolySet::new();
    let links: Vec<Link> = items.iter().filter_map(|item| link_of(item, context.max_error)).collect();
    let mut connections: BTreeMap<(i32, i32), Vec<(usize, usize)>> = BTreeMap::new();
    let mut keys: BTreeMap<(usize, usize), (i32, i32)> = BTreeMap::new();
    let find_insertion_point = |connections: &BTreeMap<(i32, i32), Vec<(usize, usize)>>, point: V2| {
        if connections.contains_key(&(point.x, point.y)) {
            return (point.x, point.y);
        }
        connections
            .keys()
            .find(|&&(x, y)| close_enough(point, V2::new(x, y), CHAINING_EPSILON))
            .copied()
            .unwrap_or((point.x, point.y))
    };
    for (index, link) in links.iter().enumerate() {
        let key_a = find_insertion_point(&connections, link.seg.a);
        let key_b = find_insertion_point(&connections, link.seg.b);
        connections.entry(key_a).or_default().push((0, index));
        connections.entry(key_b).or_default().push((1, index));
        keys.insert((index, 0), key_a);
        keys.insert((index, 1), key_b);
    }
    let mut walk = Walk { links: &links, connections, keys, done: vec![false; links.len()], outline: ShapeLineChain::new(), inserted: Vec::new() };
    for index in 0..links.len() {
        if walk.done[index] || context.flagged.contains(&links[index].id) {
            continue;
        }
        walk.outline = ShapeLineChain::new();
        walk.inserted.clear();
        if !matches!(links[index].piece, Piece::Arc(_)) {
            walk.insert(index, links[index].seg.a, true);
        }
        walk.process(index, 1, true);
        let left = walk.connections[&walk.keys[&(index, 0)]].iter().find(|&&(_, other)| other != index).copied();
        if let Some((left_anchor, left)) = left {
            walk.process(left, left_anchor, false);
        }
        let closed = walk.outline.point_count() >= 3
            && close_enough(walk.outline.cpoint(0), walk.outline.clast_point(), CHAINING_EPSILON);
        if !closed {
            for &inserted in &walk.inserted {
                walk.done[inserted] = false;
            }
            continue;
        }
        walk.outline.set_closed(true);
        poly.add_outline(&walk.outline);
        for &inserted in &walk.inserted {
            context.flagged.insert(links[inserted].id);
        }
    }
    poly
}

struct Outlines {
    polys: Vec<ShapePolySet>,
    flagged: BTreeSet<Kiid>,
}

fn make_polys(board: &Board, items: &[Selected], parents: &Parents, strategy: Strategy, gap: i32) -> Option<Outlines> {
    let mut context = Context { max_error: board.design.max_error, flagged: BTreeSet::new(), parents };
    let mut poly_set = context.closed_graphics(board, items, strategy);
    if strategy == Strategy::BoundingHull {
        poly_set.append_set(&context.open_graphics(items));
        poly_set.clear_arcs();
        poly_set.simplify();
        poly_set.inflate(gap, CornerStrategy::RoundAllCorners, context.max_error, false);
    } else {
        poly_set.append_set(&chained_segments(items, &mut context));
    }
    if poly_set.is_empty() {
        return None;
    }
    let polys = (0..poly_set.outline_count())
        .map(|outline| {
            let mut poly = ShapePolySet::from_outline(poly_set.coutline(outline));
            for hole in 0..poly_set.hole_count(outline) {
                poly.add_hole(poly_set.chole(outline, hole), 0);
            }
            poly
        })
        .collect();
    Some(Outlines { polys, flagged: context.flagged })
}

fn position(shape: &Shape) -> V2 {
    match shape.base.shape {
        ShapeType::Arc => shape.base.arc_center,
        ShapeType::Poly => shape.base.poly.first().and_then(|polygon| polygon.first()).and_then(|chain| chain.points.first().copied()).unwrap_or_default(),
        _ => shape.base.start,
    }
}

fn top_left_line_width(items: &[Selected]) -> Option<i32> {
    let mut top_left: Option<(V2, i32)> = None;
    for item in items {
        let Selected::Shape(shape) = item else { continue };
        let pos = position(shape);
        if top_left.is_none_or(|(best, _)| pos.x < best.x || (best.x == pos.x && pos.y < best.y)) {
            top_left = Some((pos, shape.base.stroke.width));
        }
    }
    top_left.map(|(_, width)| width)
}

fn delete_converted(commit: &mut Commit, args: &Args, items: &[Selected], parents: &Parents, flagged: &BTreeSet<Kiid>, library: Option<DocId>) -> Result<(), CommandError> {
    if !args.bool("delete_originals") {
        return Ok(());
    }
    if let Some(doc) = library {
        return modify_library_footprint(commit, doc, |footprint| {
            for item in items.iter().filter(|item| flagged.contains(&item.uuid())) {
                let id = item.uuid();
                if let Some(field) = footprint.fields.iter_mut().find(|field| field.text.uuid == id) {
                    field.text.base.visible = false;
                    continue;
                }
                let gone = child_and_members(footprint, id);
                remove_children(footprint, &gone);
            }
            Ok(())
        });
    }
    for item in items.iter().filter(|item| flagged.contains(&item.uuid())) {
        let id = item.uuid();
        let Some(&footprint) = parents.get(&id) else {
            commit.remove(DocId::Board, id)?;
            continue;
        };
        modify_footprint(commit, footprint, |footprint| {
            if let Some(field) = footprint.fields.iter_mut().find(|field| field.text.uuid == id) {
                field.text.base.visible = false;
                return;
            }
            let gone = child_and_members(footprint, id);
            remove_children(footprint, &gone);
        })?;
    }
    Ok(())
}

fn geometry_board(commit: &Commit, library: Option<DocId>) -> Option<Board> {
    library.map(|doc| holder_board(commit.design().footprint(doc), None, &commit.design().footprint_editor.settings))
}

fn convert_to_polygon(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (items, parents, library) = selection(commit, args.ids("ids"));
    let layer = drawing_layer_in(commit.design(), library, args)?;
    let strategy = parse_strategy(args)?;
    let gap = i32::try_from(args.int("gap")).map_err(|_| CommandError::argument("gap", "does not fit a coordinate".to_string()))?;
    let mut line_width =
        i32::try_from(args.int("line_width")).map_err(|_| CommandError::argument("line_width", "does not fit a coordinate".to_string()))?;
    let holder = geometry_board(commit, library);
    let board = holder.as_ref().unwrap_or_else(|| commit.design().pcb());
    if make_polys(board, &items, &parents, Strategy::BoundingHull, 0).is_none() {
        return Err(CommandError::Refused("select closed shapes, zones, texts or lines and tracks that form a closed chain".to_string()));
    }
    if strategy != Strategy::Centerline && line_width == 0 {
        line_width = line_thickness(commit.project(), layer);
    }
    let mut gap = gap;
    if strategy == Strategy::BoundingHull && gap > 0 {
        gap += ki_round(f64::from(line_width) / 2.0);
    }
    let Some(outlines) = make_polys(board, &items, &parents, strategy, gap) else {
        let reason = if strategy == Strategy::BoundingHull { "Resulting polygon would be empty" } else { "Objects must form a closed shape" };
        return Err(CommandError::Refused(reason.to_string()));
    };
    if strategy == Strategy::CopyLinewidth {
        line_width = top_left_line_width(&items).unwrap_or(line_width);
    }
    for poly in &outlines.polys {
        let mut shape = Shape::new(ShapeType::Poly);
        shape.base.stroke.width = line_width;
        shape.base.stroke.style = LineStyle::Solid;
        shape.base.fill = if strategy == Strategy::Centerline { FillType::FilledShape } else { FillType::NoFill };
        shape.set_layer(layer);
        shape.base.poly = poly.cpolygons().iter().map(|polygon| polygon.iter().map(line_chain).collect()).collect();
        match (library, items.first().and_then(|item| parents.get(&item.uuid()))) {
            (Some(doc), _) => modify_library_footprint(commit, doc, |footprint| {
                footprint.drawings.push(Drawing::Shape(shape));
                Ok(())
            })?,
            (None, Some(&footprint)) => modify_footprint(commit, footprint, |footprint| footprint.drawings.push(Drawing::Shape(shape)))?,
            (None, None) => commit.add(DocId::Board, Item::Board(BoardItem::Drawing(Drawing::Shape(shape))))?,
        }
    }
    delete_converted(commit, args, &items, &parents, &outlines.flagged, library)
}

fn convert_to_zones(commit: &mut Commit, args: &Args, rule_area: bool) -> Result<(), CommandError> {
    let (items, parents, library) = selection(commit, args.ids("ids"));
    let layer = drawing_layer_in(commit.design(), library, args)?;
    let strategy = match parse_strategy(args)? {
        Strategy::CopyLinewidth => Strategy::Centerline,
        other => other,
    };
    let gap = i32::try_from(args.int("gap")).map_err(|_| CommandError::argument("gap", "does not fit a coordinate".to_string()))?;
    let holder = geometry_board(commit, library);
    let Some(outlines) = make_polys(holder.as_ref().unwrap_or_else(|| commit.design().pcb()), &items, &parents, strategy, gap) else {
        return Err(CommandError::Refused("select closed shapes, zones, texts or lines and tracks that form a closed chain".to_string()));
    };
    for poly in &outlines.polys {
        let board = holder.as_ref().unwrap_or_else(|| commit.design().pcb());
        let mut zone = zone_template(commit.project(), board, layer, rule_area);
        zone.priority = 0;
        if !rule_area && let Some(name) = args.opt_text("net") {
            if !zone.is_on_copper_layer() {
                return Err(CommandError::argument("net", "only a copper zone has a net".to_string()));
            }
            zone.net = board.find_net_by_name(name).ok_or_else(|| CommandError::argument("net", format!("no net {name:?}")))?;
        }
        zone.name = args.opt_text("name").unwrap_or_default().to_string();
        zone.outline = poly.cpolygons().iter().flat_map(|polygon| polygon.iter().map(line_chain)).collect();
        let id = zone.uuid;
        match library {
            Some(doc) => modify_library_footprint(commit, doc, |footprint| {
                footprint.zones.push(zone);
                Ok(())
            })?,
            None => commit.add(DocId::Board, Item::Board(BoardItem::Zone(zone)))?,
        }
        if let Some(Value::Object(settings)) = args.opt_json("settings") {
            let mut edit = settings.clone();
            edit.insert("selection".to_string(), json!([id.to_string()]));
            edit_zones(commit, &Args::parse(EDIT_ZONE.args, &Value::Object(edit))?, vec![id])?;
        }
    }
    delete_converted(commit, args, &items, &parents, &outlines.flagged, library)
}

fn convert_to_zone(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    convert_to_zones(commit, args, false)
}

fn convert_to_rule_area(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    convert_to_zones(commit, args, true)
}
