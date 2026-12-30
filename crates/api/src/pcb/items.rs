// Port of KiCad 10.0.8 BOARD::ResolveItem of pcbnew/board.cpp, with the item lists that handleGetItems of
// pcbnew/api/api_handler_pcb.cpp reads and the `Serialize` that each item's class gives.

use std::collections::HashMap;

use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::dimension::DimensionKind;
use kelvin_engine::pcb::footprint::Footprint;
use kelvin_engine::pcb::generator::Generator;
use kelvin_engine::pcb::group::Group;
use kelvin_engine::pcb::item::Drawing;
use kelvin_engine::pcb::pad::Pad;
use kelvin_engine::pcb::point::Point;
use kelvin_engine::pcb::text::Field;
use kelvin_engine::pcb::track::BoardTrack;
use kelvin_engine::pcb::zone::Zone;
use prost_types::Any;

use crate::board::*;
use crate::enums::KicadT;
use crate::utils::pack_any;

#[derive(Clone, Copy)]
pub enum ItemRef<'a> {
    Track(&'a BoardTrack),
    Footprint(&'a Footprint),
    Pad(&'a Pad, &'a Footprint),
    Field(&'a Field, &'a Footprint),
    Drawing(&'a Drawing, Option<&'a Footprint>),
    Zone(&'a Zone, Option<&'a Footprint>),
    Group(&'a Group, Option<&'a Footprint>),
    Point(&'a Point, Option<&'a Footprint>),
    Generator(&'a Generator),
    Board,
}

pub fn drawing_type(drawing: &Drawing) -> KicadT {
    match drawing {
        Drawing::Shape(_) => KicadT::PcbShape,
        Drawing::Text(_) => KicadT::PcbText,
        Drawing::TextBox(_) => KicadT::PcbTextbox,
        Drawing::Dimension(dimension) => match dimension.kind {
            DimensionKind::Aligned { .. } => KicadT::PcbDimAligned,
            DimensionKind::Orthogonal { .. } => KicadT::PcbDimOrthogonal,
            DimensionKind::Radial { .. } => KicadT::PcbDimRadial,
            DimensionKind::Leader { .. } => KicadT::PcbDimLeader,
            DimensionKind::Center => KicadT::PcbDimCenter,
        },
        Drawing::Target(_) => KicadT::PcbTarget,
        Drawing::ReferenceImage(_) => KicadT::PcbReferenceImage,
        Drawing::Table(_) => KicadT::PcbTable,
        Drawing::Barcode(_) => KicadT::PcbBarcode,
    }
}

impl ItemRef<'_> {
    pub fn kicad_type(self) -> Option<KicadT> {
        Some(match self {
            ItemRef::Track(BoardTrack::Track(track)) if track.mid.is_some() => KicadT::PcbArc,
            ItemRef::Track(BoardTrack::Track(_)) => KicadT::PcbTrace,
            ItemRef::Track(BoardTrack::Via(_)) => KicadT::PcbVia,
            ItemRef::Footprint(_) => KicadT::PcbFootprint,
            ItemRef::Pad(..) => KicadT::PcbPad,
            ItemRef::Field(..) => KicadT::PcbField,
            ItemRef::Drawing(drawing, _) => drawing_type(drawing),
            ItemRef::Zone(..) => KicadT::PcbZone,
            ItemRef::Group(..) => KicadT::PcbGroup,
            ItemRef::Point(..) => KicadT::PcbPoint,
            ItemRef::Generator(_) => KicadT::PcbGenerator,
            ItemRef::Board => return None,
        })
    }

    pub fn pack(self, ctx: &BoardCtx) -> Any {
        match self {
            ItemRef::Track(BoardTrack::Track(track)) if track.mid.is_some() => pack_any(&pack_arc(ctx, track)),
            ItemRef::Track(BoardTrack::Track(track)) => pack_any(&pack_track(ctx, track)),
            ItemRef::Track(BoardTrack::Via(via)) => pack_any(&pack_via(ctx, via)),
            ItemRef::Footprint(footprint) => pack_any(&pack_footprint(ctx, footprint)),
            ItemRef::Pad(pad, footprint) => pack_any(&pack_pad(ctx, pad, footprint)),
            ItemRef::Field(field, footprint) => pack_any(&pack_field(ctx, field, footprint.uuid)),
            ItemRef::Drawing(drawing, footprint) => pack_drawing(ctx, drawing, footprint.map(|f| f.uuid)),
            ItemRef::Zone(zone, footprint) => pack_any(&pack_zone(ctx, zone, footprint.map(|f| f.uuid))),
            ItemRef::Group(group, footprint) => pack_any(&pack_group(ctx, group, footprint.map(|f| f.uuid))),
            ItemRef::Point(point, footprint) => pack_any(&pack_point(ctx, point, footprint.map(|f| f.uuid))),
            ItemRef::Generator(_) | ItemRef::Board => Any::default(),
        }
    }
}

pub fn child_ref(footprint: &Footprint, id: Kiid) -> Option<ItemRef<'_>> {
    footprint
        .pads
        .iter()
        .find(|pad| pad.uuid == id)
        .map(|pad| ItemRef::Pad(pad, footprint))
        .or_else(|| footprint.fields.iter().find(|field| field.text.uuid == id).map(|field| ItemRef::Field(field, footprint)))
        .or_else(|| footprint.drawings.iter().find(|drawing| drawing.uuid() == id).map(|drawing| ItemRef::Drawing(drawing, Some(footprint))))
        .or_else(|| footprint.zones.iter().find(|zone| zone.uuid == id).map(|zone| ItemRef::Zone(zone, Some(footprint))))
        .or_else(|| footprint.groups.iter().find(|group| group.uuid == id).map(|group| ItemRef::Group(group, Some(footprint))))
        .or_else(|| footprint.points.iter().find(|point| point.uuid == id).map(|point| ItemRef::Point(point, Some(footprint))))
}

pub fn resolve_item(board: &Board, board_uuid: Kiid, id: Kiid) -> Option<ItemRef<'_>> {
    if let Some(group) = board.groups.iter().find(|group| group.uuid == id) {
        return Some(ItemRef::Group(group, None));
    }
    if let Some(generator) = board.generators.iter().find(|generator| generator.uuid == id) {
        return Some(ItemRef::Generator(generator));
    }
    if let Some(track) = board.tracks.iter().find(|track| track.uuid() == id) {
        return Some(ItemRef::Track(track));
    }
    for footprint in &board.footprints {
        if footprint.uuid == id {
            return Some(ItemRef::Footprint(footprint));
        }
        if let Some(pad) = footprint.pads.iter().find(|pad| pad.uuid == id) {
            return Some(ItemRef::Pad(pad, footprint));
        }
        if let Some(field) = footprint.fields.iter().find(|field| field.text.uuid == id) {
            return Some(ItemRef::Field(field, footprint));
        }
        if let Some(drawing) = footprint.drawings.iter().find(|drawing| drawing.uuid() == id) {
            return Some(ItemRef::Drawing(drawing, Some(footprint)));
        }
        if let Some(zone) = footprint.zones.iter().find(|zone| zone.uuid == id) {
            return Some(ItemRef::Zone(zone, Some(footprint)));
        }
        if let Some(group) = footprint.groups.iter().find(|group| group.uuid == id) {
            return Some(ItemRef::Group(group, Some(footprint)));
        }
        if let Some(point) = footprint.points.iter().find(|point| point.uuid == id) {
            return Some(ItemRef::Point(point, Some(footprint)));
        }
    }
    if let Some(zone) = board.zones.iter().find(|zone| zone.uuid == id) {
        return Some(ItemRef::Zone(zone, None));
    }
    for drawing in &board.drawings {
        if let Drawing::Table(table) = drawing
            && table.cells.iter().any(|cell| cell.textbox.uuid == id)
        {
            return Some(ItemRef::Drawing(drawing, None));
        }
        if drawing.uuid() == id {
            return Some(ItemRef::Drawing(drawing, None));
        }
    }
    if let Some(point) = board.points.iter().find(|point| point.uuid == id) {
        return Some(ItemRef::Point(point, None));
    }
    (id == board_uuid).then_some(ItemRef::Board)
}

const RESOLVE_MAP_THRESHOLD: usize = 192;

fn resolve_items_map<'a>(board: &'a Board, board_uuid: Kiid) -> HashMap<Kiid, ItemRef<'a>> {
    let capacity = board.groups.len()
        + board.generators.len()
        + board.tracks.len()
        + board.zones.len()
        + board.drawings.len()
        + board.points.len()
        + 1
        + board
            .footprints
            .iter()
            .map(|footprint| {
                1 + footprint.pads.len()
                    + footprint.fields.len()
                    + footprint.drawings.len()
                    + footprint.zones.len()
                    + footprint.groups.len()
                    + footprint.points.len()
            })
            .sum::<usize>();
    let mut items = HashMap::with_capacity(capacity);
    for group in &board.groups {
        items.entry(group.uuid).or_insert(ItemRef::Group(group, None));
    }
    for generator in &board.generators {
        items.entry(generator.uuid).or_insert(ItemRef::Generator(generator));
    }
    for track in &board.tracks {
        items.entry(track.uuid()).or_insert(ItemRef::Track(track));
    }
    for footprint in &board.footprints {
        items.entry(footprint.uuid).or_insert(ItemRef::Footprint(footprint));
        for pad in &footprint.pads {
            items.entry(pad.uuid).or_insert(ItemRef::Pad(pad, footprint));
        }
        for field in &footprint.fields {
            items.entry(field.text.uuid).or_insert(ItemRef::Field(field, footprint));
        }
        for drawing in &footprint.drawings {
            items.entry(drawing.uuid()).or_insert(ItemRef::Drawing(drawing, Some(footprint)));
        }
        for zone in &footprint.zones {
            items.entry(zone.uuid).or_insert(ItemRef::Zone(zone, Some(footprint)));
        }
        for group in &footprint.groups {
            items.entry(group.uuid).or_insert(ItemRef::Group(group, Some(footprint)));
        }
        for point in &footprint.points {
            items.entry(point.uuid).or_insert(ItemRef::Point(point, Some(footprint)));
        }
    }
    for zone in &board.zones {
        items.entry(zone.uuid).or_insert(ItemRef::Zone(zone, None));
    }
    for drawing in &board.drawings {
        if let Drawing::Table(table) = drawing {
            for cell in &table.cells {
                items.entry(cell.textbox.uuid).or_insert(ItemRef::Drawing(drawing, None));
            }
        }
        items.entry(drawing.uuid()).or_insert(ItemRef::Drawing(drawing, None));
    }
    for point in &board.points {
        items.entry(point.uuid).or_insert(ItemRef::Point(point, None));
    }
    items.entry(board_uuid).or_insert(ItemRef::Board);
    items
}

pub(super) enum ItemResolver<'a> {
    Scan(&'a Board, Kiid),
    Map(HashMap<Kiid, ItemRef<'a>>),
}

impl<'a> ItemResolver<'a> {
    pub(super) fn new(board: &'a Board, board_uuid: Kiid, batch_len: usize) -> ItemResolver<'a> {
        if batch_len > RESOLVE_MAP_THRESHOLD {
            ItemResolver::Map(resolve_items_map(board, board_uuid))
        } else {
            ItemResolver::Scan(board, board_uuid)
        }
    }

    pub(super) fn resolve(&self, id: Kiid) -> Option<ItemRef<'a>> {
        match self {
            ItemResolver::Scan(board, board_uuid) => resolve_item(board, *board_uuid, id),
            ItemResolver::Map(items) => items.get(&id).copied(),
        }
    }
}
