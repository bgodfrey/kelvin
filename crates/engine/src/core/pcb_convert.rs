// Port of KiCad 10.0.8 pcbnew/tools/convert_tool.cpp (SegmentToArc, getStartEndPoints, CreateLines) as commands.

use crate::geom::roundrect::RoundRect;
use crate::geom::seg::Seg;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::shape_rect::ShapeRect;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::footprint_editor::holder_board;
use crate::pcb::item::Drawing;
use crate::pcb::layer::PcbLayerId;
use crate::geom::shape_arc::ShapeArc;
use crate::pcb::polyline::{LineChain, PolySegment};
use crate::pcb::shape::{Shape, ShapeType};
use crate::pcb::track::{BoardTrack, Track};
use crate::pcb::trigo::calc_arc_center;
use crate::pcb::zone::Zone;

use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{DocId, Item};
use super::footprint_edit::{children_document, modify_footprint as modify_library_footprint};
use super::pcb_delete::{child_and_members, remove_children};
use super::pcb_draw::drawing_layer_in;
use super::pcb_item::BoardItem;
use super::pcb_outset::board_item_width;
use super::CommandError;

pub(super) const CONVERT_TO_LINES: CommandDef = CommandDef {
    name: "board_item.convert_to_lines",
    effects: &[],
    title: "Create lines from selection",
    description: "Converts graphic rectangles, polygons and zones into graphic lines on a layer, as KiCad's Create \
                  Lines from Selection in the board editor: one line per polygon edge, holes included, each with the \
                  line width of its item (the default width when the item has none). A graphic segment or arc among \
                  the ids is made into a track or an arc track on the layer, as KiCad's tool does. Other items among \
                  the ids are left out.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The graphic segments, arcs, rectangles, polygons and zones of the board.").required(),
        ArgDef::new("layer", ArgKind::Text, "The layer of the new items.").default("\"F.Cu\""),
        ArgDef::new("delete_originals", ArgKind::Bool, "Delete the selected items.").default("true"),
    ],
    kicad_actions: &["pcbnew.Convert.convertToLines"],
    run: convert_to_lines,
};

pub(super) const CONVERT_TO_TRACKS: CommandDef = CommandDef {
    name: "board_item.convert_to_tracks",
    effects: &[],
    title: "Create tracks from selection",
    description: "Converts graphic segments, arcs, rectangles, polygons and zones into tracks and arc tracks on a copper \
                  layer, as KiCad's Create Tracks from Selection in the board editor: one track per polygon edge, \
                  holes included, with the net of the item and the line width of the item (0.2 mm when it has none). \
                  The selected items are deleted.",
    args: &[
        ArgDef::new("ids", ArgKind::Ids, "The graphic segments, arcs, rectangles, polygons and zones of the board.").required(),
        ArgDef::new("layer", ArgKind::Text, "The copper layer of the new tracks.").default("\"F.Cu\""),
    ],
    kicad_actions: &["pcbnew.Convert.convertToTracks"],
    run: convert_to_tracks,
};

pub(super) const CONVERT_TO_ARC: CommandDef = CommandDef {
    name: "board_item.convert_to_arc",
    effects: &[],
    title: "Create arc from selection",
    description: "Converts the first selected graphic shape or track into an arc, as KiCad's Create Arc from Selection \
                  in the board editor. A graphic segment gives a graphic arc, a straight track gives an arc track with \
                  the same net and width, a graphic arc gives an arc track, and an arc track gives a graphic arc. The \
                  midpoint of a segment or a straight track is offset by a tenth of its length along its normal. The \
                  source stays. A graphic polygon or Bezier curve adds nothing. The first item that is a graphic shape \
                  or track must be a segment, an arc, a polygon or a Bezier curve with different ends, or a track.",
    args: &[ArgDef::new("ids", ArgKind::Ids, "The graphic shapes and tracks of the board; the first one is converted.").required()],
    kicad_actions: &["pcbnew.Convert.convertToArc"],
    run: convert_to_arc,
};

enum Source {
    Shape(Shape),
    Track(Track),
}

fn first_source(commit: &Commit, ids: &[Kiid]) -> Option<Source> {
    let board = commit.design().pcb();
    ids.iter().find_map(|&id| {
        let shape = board.drawings.iter().find_map(|drawing| match drawing {
            Drawing::Shape(shape) if shape.uuid == id => Some(Source::Shape(shape.clone())),
            _ => None,
        });
        shape.or_else(|| {
            board.tracks.iter().find_map(|item| match item {
                BoardTrack::Track(track) if track.uuid == id => Some(Source::Track(track.clone())),
                _ => None,
            })
        })
    })
}

fn start_end_points(source: &Source) -> Option<Seg> {
    match source {
        Source::Shape(shape) => match shape.base.shape {
            ShapeType::Segment | ShapeType::Arc | ShapeType::Poly | ShapeType::Bezier if shape.base.start != shape.base.end => {
                Some(Seg::new(shape.base.start, shape.base.end))
            }
            _ => None,
        },
        Source::Track(track) => Some(Seg::new(track.start, track.end)),
    }
}

fn new_arc_track(start: V2, mid: V2, end: V2, width: i32, layer: PcbLayerId, net: i32) -> BoardItem {
    BoardItem::Track(BoardTrack::Track(Track {
        start,
        mid: Some(mid),
        end,
        width,
        layer,
        has_solder_mask: false,
        local_solder_mask_margin: None,
        net,
        locked: false,
        uuid: Kiid::random(),
    }))
}

fn convert_to_arc(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let source = first_source(commit, args.ids("ids"))
        .ok_or_else(|| CommandError::Refused("select a graphic line, arc or track".to_string()))?;
    let seg = start_end_points(&source)
        .ok_or_else(|| CommandError::Refused("the selected item has no start and end to make an arc from".to_string()))?;
    let (start, end) = (seg.a, seg.b);
    let normal = (seg.b - seg.a).perpendicular().resize((0.1 * f64::from(seg.length())) as i32);
    let mid = seg.center() + normal;

    let item = match &source {
        Source::Shape(line) if line.base.shape == ShapeType::Segment => {
            let mut arc = Shape::new(ShapeType::Arc);
            arc.set_layer(line.layer);
            arc.base.stroke = line.base.stroke.clone();
            arc.base.arc_center = calc_arc_center(start, mid, end);
            arc.base.start = start;
            arc.base.end = end;
            BoardItem::Drawing(Drawing::Shape(arc))
        }
        Source::Shape(arc) if arc.base.shape == ShapeType::Arc => {
            new_arc_track(start, arc.base.arc_mid(), end, arc.base.width(), arc.layer, 0)
        }
        Source::Shape(_) => return Ok(()),
        Source::Track(Track { mid: None, width, layer, net, .. }) => new_arc_track(start, mid, end, *width, *layer, *net),
        Source::Track(Track { mid: Some(arc_mid), width, layer, .. }) => {
            let mut arc = Shape::new(ShapeType::Arc);
            arc.set_layer(*layer);
            arc.base.stroke.width = *width;
            arc.base.set_arc_geometry(start, *arc_mid, end);
            BoardItem::Drawing(Drawing::Shape(arc))
        }
    };
    commit.add(DocId::Board, Item::Board(item))
}

const DEFAULT_TRACK_WIDTH: i32 = 200_000;

enum Selected {
    Shape(Shape),
    Zone(Zone),
}

impl Selected {
    fn uuid(&self) -> Kiid {
        match self {
            Selected::Shape(shape) => shape.uuid,
            Selected::Zone(zone) => zone.uuid,
        }
    }

    fn net(&self) -> i32 {
        match self {
            Selected::Shape(shape) => shape.net,
            Selected::Zone(zone) => zone.net,
        }
    }
}

fn selected_for_lines(commit: &Commit, ids: &[Kiid], library: Option<DocId>) -> Vec<Selected> {
    let mut found: Vec<Selected> = Vec::new();
    if let Some(doc) = library {
        let footprint = commit.design().footprint(doc);
        for &id in ids {
            if found.iter().any(|item| item.uuid() == id) {
                continue;
            }
            let shape = footprint.drawings.iter().find_map(|drawing| match drawing {
                Drawing::Shape(shape) if shape.uuid == id && matches!(shape.base.shape, ShapeType::Poly | ShapeType::Rectangle) => Some(Selected::Shape(shape.clone())),
                _ => None,
            });
            let zone = || footprint.zones.iter().find(|zone| zone.uuid == id).map(|zone| Selected::Zone(Zone::clone(zone)));
            if let Some(item) = shape.or_else(zone) {
                found.push(item);
            }
        }
        return found;
    }
    let board = commit.design().pcb();
    for &id in ids {
        if found.iter().any(|item| item.uuid() == id) {
            continue;
        }
        let shape = board.drawings.iter().find_map(|drawing| match drawing {
            Drawing::Shape(shape)
                if shape.uuid == id
                    && matches!(shape.base.shape, ShapeType::Segment | ShapeType::Arc | ShapeType::Poly | ShapeType::Rectangle) =>
            {
                Some(Selected::Shape(shape.clone()))
            }
            _ => None,
        });
        let zone = || board.zones.iter().find(|zone| zone.uuid == id).map(|zone| Selected::Zone(Zone::clone(zone)));
        if let Some(item) = shape.or_else(zone) {
            found.push(item);
        }
    }
    found
}

struct Converter {
    layer: PcbLayerId,
    to_tracks: bool,
    items: Vec<BoardItem>,
}

impl Converter {
    fn process_chain(&mut self, chain: &ShapeLineChain, width: Option<i32>, net: i32) {
        if chain.segment_count() == 0 && chain.arc_count() == 0 {
            return;
        }
        let width = width.filter(|&width| width > 0);
        for index in 0..chain.segment_count() {
            let seg = chain.segment(index);
            if seg.length() == 0 || chain.is_arc_segment(index as usize) {
                continue;
            }
            self.add_segment(seg.a, seg.b, width, net);
        }
        for index in 0..chain.arc_count() {
            let arc = chain.arc(index);
            if arc.p0() != arc.p1() {
                self.add_arc(arc.p0(), arc.arc_mid(), arc.p1(), width, net);
            }
        }
    }

    fn add_segment(&mut self, start: V2, end: V2, width: Option<i32>, net: i32) {
        if self.to_tracks {
            self.items.push(BoardItem::Track(BoardTrack::Track(Track {
                start,
                mid: None,
                end,
                width: width.unwrap_or(DEFAULT_TRACK_WIDTH),
                layer: self.layer,
                has_solder_mask: false,
                local_solder_mask_margin: None,
                net,
                locked: false,
                uuid: Kiid::random(),
            })));
            return;
        }
        let mut shape = Shape::new(ShapeType::Segment);
        shape.set_layer(self.layer);
        (shape.base.start, shape.base.end) = (start, end);
        if let Some(width) = width {
            shape.base.stroke.width = width;
        }
        self.items.push(BoardItem::Drawing(Drawing::Shape(shape)));
    }

    fn add_arc(&mut self, start: V2, mid: V2, end: V2, width: Option<i32>, net: i32) {
        if self.to_tracks {
            self.items.push(new_arc_track(start, mid, end, width.unwrap_or(DEFAULT_TRACK_WIDTH), self.layer, net));
            return;
        }
        let mut shape = Shape::new(ShapeType::Arc);
        shape.set_layer(self.layer);
        shape.base.set_arc_geometry(start, mid, end);
        if let Some(width) = width {
            shape.base.stroke.width = width;
        }
        self.items.push(BoardItem::Drawing(Drawing::Shape(shape)));
    }
}

fn closed_chain(chain: &LineChain) -> ShapeLineChain {
    let mut out = ShapeLineChain::new();
    for segment in chain.segments() {
        match segment {
            PolySegment::Point(point) => out.append(point, false),
            PolySegment::Arc(arc) => out.append_arc(&ShapeArc::new(arc.start, arc.mid, arc.end, 0)),
        }
    }
    out.set_closed(true);
    out
}

fn convert_lines(commit: &mut Commit, args: &Args, to_tracks: bool) -> Result<(), CommandError> {
    let library = children_document(commit.design(), args.ids("ids")).ok();
    if to_tracks && library.is_some() {
        return Err(CommandError::Refused("the footprint editor has no Create Tracks from Selection: tracks do not exist in footprints".to_string()));
    }
    let layer = drawing_layer_in(commit.design(), library, args)?;
    if to_tracks && !layer.is_copper() {
        return Err(CommandError::argument("layer", "tracks go on a copper layer".to_string()));
    }
    let selected = selected_for_lines(commit, args.ids("ids"), library);
    if selected.is_empty() {
        return Err(CommandError::Refused("select graphic segments, arcs, rectangles, polygons or zones".to_string()));
    }
    let max_error = match library {
        Some(doc) => holder_board(commit.design().footprint(doc), None, &commit.design().footprint_editor.settings).design.max_error,
        None => commit.design().pcb().design.max_error,
    };
    let mut converter = Converter { layer, to_tracks, items: Vec::new() };
    for item in &selected {
        let net = item.net();
        let shape = match item {
            Selected::Shape(shape) => shape,
            Selected::Zone(zone) => {
                for chain in &zone.outline {
                    converter.process_chain(&closed_chain(chain), None, net);
                }
                continue;
            }
        };
        let width = board_item_width(shape);
        match shape.base.shape {
            ShapeType::Segment => converter.add_segment(shape.base.start, shape.base.end, Some(shape.base.width()), net),
            ShapeType::Arc => converter.add_arc(shape.base.start, shape.base.arc_mid(), shape.base.end, Some(shape.base.width()), net),
            ShapeType::Rectangle => {
                let rect = ShapeRect::from_corners(shape.base.start, shape.base.end);
                let mut poly = ShapePolySet::new();
                RoundRect::new(rect, shape.base.corner_radius, true).transform_to_polygon(&mut poly, max_error);
                for outline in 0..poly.outline_count() {
                    converter.process_chain(poly.coutline(outline), width, net);
                    for hole in 0..poly.hole_count(outline) {
                        converter.process_chain(poly.chole(outline, hole), width, net);
                    }
                }
            }
            _ => {
                for chain in shape.base.poly.iter().flatten() {
                    converter.process_chain(&closed_chain(chain), width, net);
                }
            }
        }
    }
    if let Some(doc) = library {
        let drawings: Vec<Drawing> = converter.items.into_iter().filter_map(|item| if let BoardItem::Drawing(drawing) = item { Some(drawing) } else { None }).collect();
        return modify_library_footprint(commit, doc, |footprint| {
            footprint.drawings.extend(drawings);
            if args.bool("delete_originals") {
                for item in &selected {
                    let gone = child_and_members(footprint, item.uuid());
                    remove_children(footprint, &gone);
                }
            }
            Ok(())
        });
    }
    for item in converter.items {
        commit.add(DocId::Board, Item::Board(item))?;
    }
    if to_tracks || args.bool("delete_originals") {
        for item in &selected {
            commit.remove(DocId::Board, item.uuid())?;
        }
    }
    Ok(())
}

fn convert_to_lines(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    convert_lines(commit, args, false)
}

fn convert_to_tracks(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    convert_lines(commit, args, true)
}
