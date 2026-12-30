// Port of KiCad 10.0.8 pcbnew/zone_filler.cpp: ZONE_FILLER::fillCopperZone, knockoutThermalReliefs,
// buildCopperItemClearances, buildDifferentNetZoneClearances, subtractHigherPriorityZones,
// postKnockoutMinWidthPrune, dropSubResolutionOutlines and fillNonCopperZone, with the knockout keys that
// deduplicate coincident items.

use crate::pcb::board::indices;
use std::collections::{BTreeSet, HashSet};

use rayon::prelude::*;

use crate::geom::box2::Box2I;
use crate::geom::convert_basic_shapes_to_polygon::transform_circle_to_polygon;
use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::op_trace::{self, Stages};
use crate::geom::shape::{ErrorLoc, ShapeRef};
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::V2;
use crate::libeval::drc_rule::{DrcConstraintType, ZoneConnection};
use crate::properties::ItemRef;

use super::super::footprint_hull::transform_hole_to_polygon;
use super::super::drc::geometry::flash_layer;
use super::super::expr::item::ItemId;
use super::super::layer::{PcbLayerId, EDGE_CUTS, MARGIN, UNDEFINED_LAYER};
use super::super::pad::{Pad, PadAttrib, ZoneLayerOverride};
use super::super::pad_geom::PadEffectiveShape;
use super::super::padstack::{PadShape, Padstack, UnconnectedLayerMode};
use super::super::text::FieldId;
use super::super::track::BoardTrack;
use super::super::units::mm_to_iu;
use super::super::zone::ZoneFillMode;
use super::connect::connect_nearby_polys;
use super::items::pad_can_flash_layer;
use super::{higher_priority, Filler, EXTRA_CLEARANCE};

type PadKnockoutKey = (V2, V2, i32, u64, i32);

type ViaKnockoutKey = (V2, i32, i32);

type TrackKnockoutKey = (V2, V2, i32);

enum Knockout {
    Pad(ItemId),
    Track(ItemId),
    Courtyard(usize),
    Graphic(ItemId),
    FootprintDrawings(usize, Vec<u32>),
    Zone(usize),
}

fn pad_knockout_key(pad: &Pad, layer: PcbLayerId) -> Option<PadKnockoutKey> {
    let shape = &pad.padstack.copper_layer(layer).shape;
    if shape.shape == PadShape::Custom {
        return None;
    }
    let pad_size = shape.size;
    let effective_size = if shape.shape == PadShape::Circle {
        let drill = pad.padstack.drill.size.x.max(pad.padstack.drill.size.y);
        let max_dim = pad_size.x.max(pad_size.y).max(drill);
        V2::new(max_dim, max_dim)
    } else {
        pad_size
    };
    Some((pad.pos, effective_size, shape.shape as i32, pad.padstack.orientation.degrees().to_bits(), pad.net))
}

fn track_knockout_key(start: V2, end: V2, width: i32) -> TrackKnockoutKey {
    if start.x < end.x || (start.x == end.x && start.y <= end.y) {
        (start, end, width)
    } else {
        (end, start, width)
    }
}

fn backdrill_knockout_size(padstack: &Padstack) -> i32 {
    let mut pm_size = 0;
    for pm in [&padstack.front_post_machining, &padstack.back_post_machining] {
        if pm.mode.is_some() {
            pm_size = pm_size.max(pm.size);
        }
    }
    let drill = &padstack.secondary_drill;
    let bd_size = if drill.start != UNDEFINED_LAYER && drill.end != UNDEFINED_LAYER { drill.size.x } else { 0 };
    pm_size.max(bd_size)
}

pub(super) fn outline_without_arcs(outline: &ShapePolySet) -> ShapePolySet {
    let mut poly = outline.clone_drop_triangulation();
    poly.clear_arcs();
    poly
}

pub(super) fn drop_sub_resolution_outlines(polys: &mut ShapePolySet, max_error: i32) {
    let noise_area = f64::from(max_error) * f64::from(max_error);
    for ii in (0..polys.outline_count()).rev() {
        if polys.coutline(ii).area(true) < noise_area {
            polys.delete_polygon(ii);
        }
    }
}

fn delete_blobs(polys: &mut ShapePolySet, min_thickness: i32) {
    for ii in (0..polys.outline_count()).rev() {
        let mut island_extents = Box2I::default();
        for &pt in polys.cpolygon(ii)[0].cpoints() {
            island_extents.merge_point(pt);
            if island_extents.size_max() > min_thickness {
                break;
            }
        }
        if island_extents.size_max() < min_thickness {
            polys.delete_polygon(ii);
        }
    }
}

fn is_inner_copper(layer: PcbLayerId) -> bool {
    layer.is_copper() && !layer.is_external_copper()
}

fn is_zone_fill_keepout(info: &super::ZoneInfo, layer: PcbLayerId, bbox: &Box2I) -> bool {
    let zone = info.zone;
    zone.is_rule_area && zone.has_keepout_parameters_set() && zone.do_not_allow_zone_fills && zone.layers.contains(layer) && info.bbox.intersects(bbox)
}

#[derive(Default)]
struct Connections {
    thermal: Vec<ItemId>,
    no_connection_pads: Vec<ItemId>,
    solid: Vec<ItemId>,
}

impl Filler<'_> {
    pub(super) fn eval_rules_for_items(&self, ty: DrcConstraintType, a: ItemId, b: ItemId, layer: PcbLayerId) -> i32 {
        let constraint = self.engine.eval_rules(self.expr, ty, Some(a), Some(b), layer);
        if constraint.is_null() { -1 } else { constraint.value.min() }
    }

    fn eval_min(&self, ty: DrcConstraintType, a: ItemId, b: ItemId, layer: PcbLayerId) -> i32 {
        self.engine.eval_rules(self.expr, ty, Some(a), Some(b), layer).value.min()
    }

    fn fill_collides_with_flashed_pad(&self, fill: &ShapePolySet, item: ItemId, pad: &Pad, layer: PcbLayerId) -> bool {
        let ItemId::Pad { footprint, pad: index } = item else { unreachable!("a pad item names a pad") };
        let shapes = self.expr.pad_shapes(footprint, index);
        match pad.effective_shape(shapes, layer, true, self.board()) {
            PadEffectiveShape::Null => fill.collide_shape(ShapeRef::Null, 0, None, None),
            PadEffectiveShape::Hole(hole) => fill.collide_shape(ShapeRef::Segment(&hole), 0, None, None),
            PadEffectiveShape::Circle(circle) => fill.collide_shape(ShapeRef::Circle(&circle), 0, None, None),
            PadEffectiveShape::Layer(l) => fill.collide_shape(ShapeRef::Compound(&shapes.layers[&l]), 0, None, None),
        }
    }

    fn knockout_thermal_reliefs(&self, zone: usize, layer: PcbLayerId, fill: &mut ShapePolySet, connections: &mut Connections) {
        let board = self.board();
        let info = &self.zones[zone];
        let z = info.zone;
        let hatch = z.fill_mode == ZoneFillMode::HatchPattern;
        let mut holes = ShapePolySet::new();
        let mut processed_pads: HashSet<PadKnockoutKey> = HashSet::new();
        let mut processed_vias: HashSet<ViaKnockoutKey> = HashSet::new();
        for (f, fp) in (0..).zip(board.footprints.iter()) {
            for (p, pad) in (0..).zip(fp.pads.iter()) {
                let item = ItemId::Pad { footprint: f, pad: p };
                let npth_with_hole = pad.attribute == PadAttrib::Npth && pad.padstack.drill.size.x > 0;
                if !pad.is_on_layer(layer) && !npth_with_hole {
                    continue;
                }
                if !self.item_bbox(item).inflated_by(self.state.worst_clearance).intersects(&info.bbox) {
                    continue;
                }
                if let Some(key) = pad_knockout_key(pad, layer) {
                    if !processed_pads.insert(key) {
                        continue;
                    }
                }
                let mut no_connection = pad.net != z.net;
                if !z.is_teardrop_area() && (z.net == 0 || pad.zone_layer_override(layer) == ZoneLayerOverride::ForceNoZoneConnection) {
                    no_connection = true;
                }
                if pad.is_backdrilled_or_post_machined(layer, board) {
                    no_connection = true;
                }
                if no_connection {
                    connections.no_connection_pads.push(item);
                    continue;
                }
                let mut connection = if z.is_teardrop_area() && !hatch {
                    ZoneConnection::Full
                } else {
                    self.engine.eval_zone_connection(self.expr, item, info.item, layer).zone_connection
                };
                if connection == ZoneConnection::Thermal && !pad_can_flash_layer(pad, layer) {
                    connection = ZoneConnection::None;
                }
                match connection {
                    ZoneConnection::Thermal => {
                        if self.fill_collides_with_flashed_pad(fill, item, pad, layer) {
                            let gap = self.eval_min(DrcConstraintType::ThermalReliefGap, item, info.item, layer);
                            connections.thermal.push(item);
                            self.add_item_knockout(item, layer, gap, &mut holes);
                        }
                    }
                    ZoneConnection::None if hatch => connections.no_connection_pads.push(item),
                    ZoneConnection::None => {
                        let physical = self.eval_min(DrcConstraintType::PhysicalClearance, item, info.item, layer);
                        let pad_clearance = if physical > z.clearance { physical } else { z.clearance };
                        if flash_layer(self.expr, item, layer) {
                            self.add_item_knockout(item, layer, pad_clearance, &mut holes);
                        } else if pad.padstack.drill.size.x > 0 {
                            let hole = self.eval_min(DrcConstraintType::PhysicalHoleClearance, item, info.item, layer);
                            let hole_clearance = if hole > pad_clearance { hole } else { pad_clearance };
                            transform_hole_to_polygon(pad, &mut holes, hole_clearance, self.max_error, ErrorLoc::Outside);
                        }
                    }
                    _ => {}
                }
            }
        }
        if hatch {
            for (t, track) in (0..).zip(board.tracks.iter()) {
                let BoardTrack::Via(via) = track else { continue };
                let item = ItemId::Track(t);
                if !via.is_on_layer(layer, board) || !via.bounding_box().inflated_by(self.state.worst_clearance).intersects(&info.bbox) {
                    continue;
                }
                if !processed_vias.insert((via.pos, via.drill_value(&board.legacy, board.net_name(via.net)).max(via.width(layer)), via.net)) {
                    continue;
                }
                let drill = &via.padstack.drill;
                let mut no_connection = via.net != z.net
                    || (via.padstack.unconnected_layer_mode == UnconnectedLayerMode::StartEndOnly && layer != drill.start && layer != drill.end);
                if via.zone_layer_override(layer) == ZoneLayerOverride::ForceNoZoneConnection {
                    no_connection = true;
                }
                if via.is_backdrilled_or_post_machined(layer, board) {
                    no_connection = true;
                    let knockout_size = backdrill_knockout_size(&via.padstack);
                    if knockout_size > 0 {
                        transform_circle_to_polygon(&mut holes, via.pos, knockout_size / 2 + z.clearance, self.max_error, ErrorLoc::Outside);
                    }
                }
                if no_connection {
                    continue;
                }
                match self.engine.eval_zone_connection(self.expr, item, info.item, layer).zone_connection {
                    ZoneConnection::Thermal => {
                        let gap = self.eval_min(DrcConstraintType::ThermalReliefGap, item, info.item, layer);
                        if gap > 0 {
                            connections.thermal.push(item);
                            self.add_item_knockout(item, layer, gap, &mut holes);
                        }
                    }
                    ZoneConnection::None => {}
                    _ => connections.solid.push(item),
                }
            }
        }
        fill.boolean_subtract(&holes);
    }

    fn knockout_pad_clearance(&self, zone: ItemId, item: ItemId, pad: &Pad, layer: PcbLayerId, holes: &mut ShapePolySet) {
        let init_gap = self.eval_rules_for_items(DrcConstraintType::PhysicalClearance, zone, item, layer);
        let mut gap = init_gap;
        let has_hole = pad.padstack.drill.size.x > 0;
        let flash = flash_layer(self.expr, item, layer);
        let plated_hole = has_hole && pad.attribute == PadAttrib::Pth;
        if flash || plated_hole {
            gap = gap.max(self.eval_rules_for_items(DrcConstraintType::Clearance, zone, item, layer));
        }
        if flash && gap >= 0 {
            self.add_item_knockout(item, layer, gap + EXTRA_CLEARANCE, holes);
        }
        if has_hole {
            if pad.attribute == PadAttrib::Npth {
                gap = init_gap;
            }
            gap = gap.max(self.eval_rules_for_items(DrcConstraintType::PhysicalHoleClearance, zone, item, layer));
            gap = gap.max(self.eval_rules_for_items(DrcConstraintType::HoleClearance, zone, item, layer));
            if pad.attribute == PadAttrib::Npth && pad.padstack.drill.size.x != pad.padstack.drill.size.y {
                gap = gap.max(self.eval_rules_for_items(DrcConstraintType::EdgeClearance, zone, item, layer));
            }
            if gap >= 0 {
                self.add_hole_knockout(pad, gap + EXTRA_CLEARANCE, holes);
            }
        }
        if pad.is_backdrilled_or_post_machined(layer, self.board()) {
            let knockout_size = backdrill_knockout_size(&pad.padstack);
            if knockout_size > 0 {
                let clearance = gap.max(0) + EXTRA_CLEARANCE;
                transform_circle_to_polygon(holes, pad.pos, knockout_size / 2 + clearance, self.max_error, ErrorLoc::Outside);
            }
        }
    }

    fn knockout_track_clearance(&self, zone: usize, item: ItemId, layer: PcbLayerId, zone_boundingbox: &Box2I, holes: &mut ShapePolySet) {
        let board = self.board();
        let info = &self.zones[zone];
        let z = info.zone;
        if !self.item_bbox(item).intersects(zone_boundingbox) {
            return;
        }
        let net = item.net(board).unwrap_or(0);
        let mut same_net = net == z.net;
        if !z.is_teardrop_area() && z.net == 0 {
            same_net = false;
        }
        let mut gap = self.eval_rules_for_items(DrcConstraintType::PhysicalClearance, info.item, item, layer);
        let via = match item.view(board) {
            ItemRef::Via(via) => Some(via),
            _ => None,
        };
        if via.is_some_and(|via| via.zone_layer_override(layer) == ZoneLayerOverride::ForceNoZoneConnection) {
            same_net = false;
        }
        if !same_net {
            gap = gap.max(self.eval_rules_for_items(DrcConstraintType::Clearance, info.item, item, layer));
        }
        let Some(via) = via else {
            if gap >= 0 {
                self.expr.transform_shape_to_polygon(item, holes, layer, gap + EXTRA_CLEARANCE, self.max_error, ErrorLoc::Outside);
            }
            return;
        };
        if flash_layer(self.expr, item, layer) && gap > 0 {
            self.expr.transform_shape_to_polygon(item, holes, layer, gap + EXTRA_CLEARANCE, self.max_error, ErrorLoc::Outside);
        }
        gap = gap.max(self.eval_rules_for_items(DrcConstraintType::PhysicalHoleClearance, info.item, item, layer));
        if !same_net {
            gap = gap.max(self.eval_rules_for_items(DrcConstraintType::HoleClearance, info.item, item, layer));
        }
        if gap >= 0 {
            let radius = via.drill_value(&board.legacy, board.net_name(via.net)) / 2;
            transform_circle_to_polygon(holes, via.pos, radius + gap + EXTRA_CLEARANCE, self.max_error, ErrorLoc::Outside);
        }
        if via.is_backdrilled_or_post_machined(layer, board) {
            let knockout_size = backdrill_knockout_size(&via.padstack);
            if knockout_size > 0 {
                let clearance = gap.max(0) + EXTRA_CLEARANCE;
                transform_circle_to_polygon(holes, via.pos, knockout_size / 2 + clearance, self.max_error, ErrorLoc::Outside);
            }
        }
    }

    fn knockout_graphic_clearance(&self, zone: usize, item: ItemId, layer: PcbLayerId, zone_boundingbox: &Box2I, holes: &mut ShapePolySet) {
        let board = self.board();
        let info = &self.zones[zone];
        let z = info.zone;
        let shape_net = match item.view(board) {
            ItemRef::PcbShape(shape) => shape.net,
            _ => -1,
        };
        let mut same_net = shape_net == z.net;
        if !z.is_teardrop_area() && z.net == 0 {
            same_net = false;
        }
        let on_layer = item.is_on_layer(board, layer);
        let on_edge = item.is_on_layer(board, EDGE_CUTS);
        let on_margin = item.is_on_layer(board, MARGIN);
        if !(on_layer || on_edge || on_margin) || !self.item_bbox(item).intersects(zone_boundingbox) {
            return;
        }
        let mut ignore_line_widths = false;
        let mut gap = self.eval_rules_for_items(DrcConstraintType::PhysicalClearance, info.item, item, layer);
        if on_layer && !same_net {
            gap = gap.max(self.eval_rules_for_items(DrcConstraintType::Clearance, info.item, item, layer));
        } else if on_edge {
            gap = gap.max(self.eval_rules_for_items(DrcConstraintType::EdgeClearance, info.item, item, layer));
            ignore_line_widths = true;
        } else if on_margin {
            gap = gap.max(self.eval_rules_for_items(DrcConstraintType::EdgeClearance, info.item, item, layer));
        }
        if gap >= 0 {
            self.add_graphic_knockout(item, layer, gap + EXTRA_CLEARANCE, ignore_line_widths, holes);
        }
    }

    fn allowed_net_tie_pads(&self, zone: usize, footprint: usize, layer: PcbLayerId) -> BTreeSet<usize> {
        let z = self.zones[zone].zone;
        let fp = &self.board().footprints[footprint];
        let mut allowed = BTreeSet::new();
        if !fp.is_net_tie() {
            return allowed;
        }
        let groups = super::super::drc::item_props::map_pad_numbers_to_net_tie_groups(fp);
        for pad in &fp.pads {
            let same_net = pad.net == z.net && (z.is_teardrop_area() || z.net != 0);
            if !same_net {
                continue;
            }
            if let Some(p) = fp.pads.iter().position(|other| std::ptr::eq(other, pad)) {
                if pad.is_on_layer(layer) {
                    allowed.insert(p);
                }
            }
            let group = groups.get(&pad.number).copied().unwrap_or(-1);
            if group < 0 {
                continue;
            }
            for (o, other) in fp.pads.iter().enumerate() {
                if groups.get(&other.number).copied().unwrap_or(-1) == group && other.is_on_layer(layer) {
                    allowed.insert(o);
                }
            }
        }
        allowed
    }

    fn build_copper_item_clearances(&self, zone: usize, layer: PcbLayerId, no_connection_pads: &[ItemId], holes: &mut ShapePolySet, include_zone_clearances: bool) {
        let board = self.board();
        let info = &self.zones[zone];
        let mut zone_boundingbox = info.bbox;
        zone_boundingbox.inflate_by(self.state.worst_clearance + EXTRA_CLEARANCE);

        let mut jobs: Vec<Knockout> = Vec::new();
        let mut processed_pads: HashSet<PadKnockoutKey> = HashSet::new();
        for &item in no_connection_pads {
            let ItemRef::Pad(pad) = item.view(board) else { unreachable!("a no-connection pad is a pad") };
            if let Some(key) = pad_knockout_key(pad, layer) {
                if !processed_pads.insert(key) {
                    continue;
                }
            }
            jobs.push(Knockout::Pad(item));
        }

        let mut processed_vias: HashSet<ViaKnockoutKey> = HashSet::new();
        let mut processed_tracks: HashSet<TrackKnockoutKey> = HashSet::new();
        for (t, track) in (0..).zip(board.tracks.iter()) {
            let item = ItemId::Track(t);
            if !item.is_on_layer(board, layer) {
                continue;
            }
            let fresh = match track {
                BoardTrack::Via(via) => processed_vias.insert((via.pos, via.drill_value(&board.legacy, board.net_name(via.net)).max(via.width(layer)), via.net)),
                BoardTrack::Track(track) => processed_tracks.insert(track_knockout_key(track.start, track.end, track.width)),
            };
            if fresh {
                jobs.push(Knockout::Track(item));
            }
        }

        for (f, fp) in board.footprints.iter().enumerate() {
            jobs.push(Knockout::Courtyard(f));
            for id in [FieldId::Reference, FieldId::Value] {
                if let Some(field) = fp.fields.iter().position(|field| field.id == id) {
                    jobs.push(Knockout::Graphic(ItemId::Field { footprint: f as u32, field: field as u32 }));
                }
            }
            let drawings: Vec<u32> = match self.index {
                Some(index) => index.copper_drawings[f].clone(),
                None => indices(&fp.drawings).collect(),
            };
            if !drawings.is_empty() {
                jobs.push(Knockout::FootprintDrawings(f, drawings));
            }
        }
        jobs.extend(indices(&board.drawings).map(|d| Knockout::Graphic(ItemId::Drawing(d))));
        if include_zone_clearances {
            jobs.extend((0..self.zones.len()).map(Knockout::Zone));
        }
        let context = op_trace::context();
        let parts: Vec<ShapePolySet> = super::inner_pool().install(|| {
            jobs.par_chunks(16)
                .map(|chunk| {
                    let _adopted = op_trace::adopt(&context);
                    let _scope = op_trace::scope("knockout_chunk");
                    let mut part = ShapePolySet::new();
                    for job in chunk {
                        self.knockout(zone, layer, job, &zone_boundingbox, &mut part);
                    }
                    part
                })
                .collect()
        });
        for part in &parts {
            holes.append_set(part);
        }
        let _scope = op_trace::scope("holes_simplify");
        if holes.outline_count() > 0 {
            super::memo::simplify(self.memo, holes);
        }
    }

    fn knockout(&self, zone: usize, layer: PcbLayerId, job: &Knockout, zone_boundingbox: &Box2I, holes: &mut ShapePolySet) {
        let board = self.board();
        let info = &self.zones[zone];
        match job {
            Knockout::Pad(item) => {
                let ItemRef::Pad(pad) = item.view(board) else { unreachable!("a no-connection pad is a pad") };
                self.knockout_pad_clearance(info.item, *item, pad, layer, holes);
            }
            Knockout::Track(item) => self.knockout_track_clearance(zone, *item, layer, zone_boundingbox, holes),
            Knockout::Courtyard(f) => {
                let fp = &board.footprints[*f];
                let footprint_item = ItemId::Footprint(*f as u32);
                if self.item_bbox(footprint_item).intersects(zone_boundingbox) {
                    let gap = self.eval_rules_for_items(DrcConstraintType::PhysicalClearance, info.item, footprint_item, layer);
                    let courtyard_side = if is_inner_copper(layer) { fp.layer } else { layer };
                    if gap == 0 {
                        holes.append_set(self.expr.courtyard(*f, courtyard_side));
                    } else if gap > 0 {
                        let mut hole = self.expr.courtyard(*f, courtyard_side).clone_drop_triangulation();
                        hole.inflate(gap, CornerStrategy::RoundAllCorners, self.max_error, false);
                        holes.append_set(&hole);
                    }
                }
            }
            Knockout::Graphic(item) => self.knockout_graphic_clearance(zone, *item, layer, zone_boundingbox, holes),
            Knockout::FootprintDrawings(f, drawings) => {
                let allowed_net_tie_pads = self.allowed_net_tie_pads(zone, *f, layer);
                for &d in drawings {
                    let item = ItemId::FpDrawing { footprint: *f as u32, drawing: d };
                    let item_bbox = self.item_bbox(item);
                    if !zone_boundingbox.intersects(&item_bbox) {
                        continue;
                    }
                    let mut skip_item = false;
                    if item.is_on_layer(board, layer) && !allowed_net_tie_pads.is_empty() {
                        let item_shape = self.expr.effective_shape(item, UNDEFINED_LAYER);
                        skip_item = allowed_net_tie_pads.iter().any(|&p| {
                            let pad_item = ItemId::Pad { footprint: *f as u32, pad: p as u32 };
                            self.item_bbox(pad_item).intersects(&item_bbox)
                                && self.expr.effective_shape(pad_item, layer).as_ref().collide(&item_shape.as_ref(), 0, None, None)
                        });
                    }
                    if !skip_item {
                        self.knockout_graphic_clearance(zone, item, layer, zone_boundingbox, holes);
                    }
                }
            }
            Knockout::Zone(knockout) => {
                let k = &self.zones[*knockout];
                if !k.zone.layers.contains(layer) {
                    return;
                }
                if k.zone.is_rule_area {
                    if k.bbox.intersects(zone_boundingbox) && k.zone.do_not_allow_zone_fills && !info.zone.is_teardrop_area() {
                        self.transform_smoothed_outline_to_polygon(*knockout, holes, 0, ErrorLoc::Outside);
                    }
                } else if higher_priority(k.zone, info.zone) && k.zone.net != info.zone.net && self.zone_knockout_may_interact(zone, *knockout) {
                    let mut gap = self.eval_rules_for_items(DrcConstraintType::PhysicalClearance, info.item, k.item, layer).max(0);
                    gap = gap.max(self.eval_rules_for_items(DrcConstraintType::Clearance, info.item, k.item, layer));
                    if gap < 0 {
                        return;
                    }
                    let mut poly = ShapePolySet::new();
                    self.transform_zone_to_polygon(*knockout, &mut poly, layer, gap + EXTRA_CLEARANCE, ErrorLoc::Outside);
                    holes.append_set(&poly);
                }
            }
        }
    }

    fn build_different_net_zone_clearances(&self, zone: usize, layer: PcbLayerId, holes: &mut ShapePolySet) {
        let info = &self.zones[zone];
        let mut knockouts = Vec::new();
        for knockout in 0..self.zones.len() {
            let k = &self.zones[knockout];
            if k.zone.is_rule_area || !k.zone.layers.contains(layer) {
                continue;
            }
            if !higher_priority(k.zone, info.zone) || k.zone.net == info.zone.net || !self.zone_knockout_may_interact(zone, knockout) {
                continue;
            }
            let mut gap = self.eval_rules_for_items(DrcConstraintType::PhysicalClearance, info.item, k.item, layer).max(0);
            gap = gap.max(self.eval_rules_for_items(DrcConstraintType::Clearance, info.item, k.item, layer));
            if gap < 0 {
                continue;
            }
            if let Some(fill) = self.live_fill(knockout, layer) {
                knockouts.push((fill, gap + EXTRA_CLEARANCE));
            }
        }
        let max_error = self.max_error;
        let context = op_trace::context();
        let polys: Vec<ShapePolySet> = knockouts
            .par_iter()
            .map(|(fill, clearance)| {
                let _adopted = op_trace::adopt(&context);
                let _scope = op_trace::scope("zone_clearance");
                let mut poly = ShapePolySet::new();
                super::zone_geom::zone_fill_to_polygon(fill, &mut poly, *clearance, ErrorLoc::Outside, max_error, self.memo);
                poly
            })
            .collect();
        for poly in &polys {
            holes.append_set(poly);
        }
        let _scope = op_trace::scope("zone_clearances_simplify");
        if holes.outline_count() > 0 {
            super::memo::simplify(self.memo, holes);
        }
    }

    fn higher_priority_knockouts(&self, zone: usize, layer: PcbLayerId) -> ShapePolySet {
        let info = &self.zones[zone];
        let mut knockouts = ShapePolySet::new();
        for other in self.zones.iter() {
            let o = other.zone;
            if o.net == info.zone.net && o.priority > info.zone.priority && !o.is_teardrop_area() && o.layers.contains(layer) && other.bbox.intersects(&info.bbox) {
                knockouts.append_set(&outline_without_arcs(other.outline()));
            }
        }
        knockouts
    }

    pub(super) fn post_knockout_min_width_prune(&self, zone: usize, fill: &mut ShapePolySet, same_net_apron: &ShapePolySet) {
        let min_thickness = self.zones[zone].zone.min_thickness;
        let half_min_width = min_thickness / 2;
        let epsilon = mm_to_iu(0.001);
        if half_min_width - epsilon <= epsilon {
            return;
        }
        let key = self.memo.and_then(|memo| memo.poly_key(9, &[&*fill, same_net_apron], &[i64::from(min_thickness), i64::from(self.max_error)]));
        if let Some(done) = key.and_then(|key| super::memo::get_poly(self.memo, key)) {
            let _scope = crate::geom::op_trace::scope("prune_memo_hit");
            *fill = done.clone_drop_triangulation();
            return;
        }
        let started = std::time::Instant::now();
        let _scope = crate::geom::op_trace::scope("prune");
        let pre_deflate = fill.clone_drop_triangulation();
        if same_net_apron.outline_count() > 0 {
            let mut apron = same_net_apron.clone_drop_triangulation();
            apron.inflate(epsilon, CornerStrategy::RoundAllCorners, self.max_error, false);
            fill.boolean_add(&apron);
        }
        fill.deflate(half_min_width - epsilon, CornerStrategy::ChamferAllCorners, self.max_error);
        fill.fracture(true);
        connect_nearby_polys(fill, min_thickness);
        delete_blobs(fill, min_thickness);
        fill.inflate(half_min_width - epsilon, CornerStrategy::RoundAllCorners, self.max_error, true);
        fill.boolean_intersection(&pre_deflate);
        if let Some(key) = key {
            super::memo::put_poly(self.memo, key, fill, started.elapsed());
        }
    }

    pub(super) fn fill_copper_zone(&self, zone: usize, layer: PcbLayerId, smoothed_outline: &ShapePolySet, max_extents: &ShapePolySet, caches: &mut super::FillCaches) -> ShapePolySet {
        let z = self.zones[zone].zone;
        let half_min_width = z.min_thickness / 2;
        let epsilon = mm_to_iu(0.001);
        let fast_corner_strategy = CornerStrategy::ChamferAllCorners;
        let corner_strategy = CornerStrategy::RoundAllCorners;
        let max_error = self.max_error;
        let hatch = z.fill_mode == ZoneFillMode::HatchPattern;

        let mut stages = Stages::new();
        stages.next("thermal_knockout");
        let mut fill = smoothed_outline.clone();
        let mut connections = Connections::default();
        self.knockout_thermal_reliefs(zone, layer, &mut fill, &mut connections);
        stages.next("hatch_rings");

        let mut thermal_rings = ShapePolySet::new();
        if hatch {
            self.build_hatch_zone_thermal_rings(zone, layer, smoothed_outline, &connections.thermal, &mut fill, &mut thermal_rings);
        }

        let iterative = self.iterative_refill;
        stages.next("clearances_and_spokes");
        let context = op_trace::context();
        let (mut clearance_holes, (thermal_spokes, zone_clearances)) = super::inner_pool().install(|| {
            rayon::join(
                || {
                    let _adopted = op_trace::adopt(&context);
                    let _scope = op_trace::scope("item_clearances");
                    let mut clearance_holes = ShapePolySet::new();
                    self.build_copper_item_clearances(zone, layer, &connections.no_connection_pads, &mut clearance_holes, !iterative);
                    if iterative && !z.is_teardrop_area() {
                        let zone_boundingbox = self.zones[zone].bbox;
                        let mut added_keepout_holes = false;
                        for candidate in 0..self.zones.len() {
                            if is_zone_fill_keepout(&self.zones[candidate], layer, &zone_boundingbox) {
                                self.transform_smoothed_outline_to_polygon(candidate, &mut clearance_holes, 0, ErrorLoc::Outside);
                                added_keepout_holes = true;
                            }
                        }
                        if added_keepout_holes && clearance_holes.outline_count() > 0 {
                            super::memo::simplify(self.memo, &mut clearance_holes);
                        }
                    }
                    clearance_holes
                },
                || {
                    let _adopted = op_trace::adopt(&context);
                    let _scope = op_trace::scope("spokes_and_zone_clearances");
                    let thermal_spokes = self.build_thermal_spokes(zone, layer, &connections.thermal);
                    let mut zone_clearances = ShapePolySet::new();
                    if iterative {
                        self.build_different_net_zone_clearances(zone, layer, &mut zone_clearances);
                    }
                    (thermal_spokes, zone_clearances)
                },
            )
        });
        stages.next("memo_lookup");
        let started = std::time::Instant::now();
        let mut thermal_pad_holes = ShapePolySet::new();
        let board = self.board();
        for &item in &connections.thermal {
            if let ItemRef::Pad(pad) = item.view(board) {
                self.add_hole_knockout(pad, 0, &mut thermal_pad_holes);
            }
        }
        let higher_priority_knockouts = self.higher_priority_knockouts(zone, layer);
        let memo_key = (!hatch).then(|| self.back_half_key(zone, &fill, &clearance_holes, &zone_clearances, &thermal_spokes, &thermal_pad_holes, &higher_priority_knockouts, smoothed_outline, max_extents)).flatten();
        if let Some(job) = memo_key.and_then(|key| super::memo::get_job(self.memo, key)) {
            caches.pre_knockout_fill = job.pre_knockout_fill.as_ref().map(ShapePolySet::clone_drop_triangulation);
            caches.same_net_apron = job.same_net_apron.as_ref().map(ShapePolySet::clone_drop_triangulation);
            return job.fill.clone_drop_triangulation();
        }
        let shared_key = (!hatch && z.layers.seq().count() > 1)
            .then(|| super::fill_cache::back_half_key(z.min_thickness, self.max_error, self.iterative_refill, z.fill_mode == ZoneFillMode::CopperThieving, &fill, &clearance_holes, &zone_clearances, &thermal_spokes, &thermal_pad_holes, &higher_priority_knockouts, smoothed_outline, max_extents))
            .flatten();
        let mut shared_lead = None;
        if let Some(key) = shared_key {
            let job = match self.state.shared_back_half.claim(key) {
                super::fill_cache::SharedClaim::Cached(job) => Some(job),
                super::fill_cache::SharedClaim::Lead(pending) => {
                    shared_lead = Some(pending);
                    None
                }
            };
            if let Some(job) = job {
                caches.pre_knockout_fill = job.pre_knockout_fill.as_ref().map(ShapePolySet::clone_drop_triangulation);
                caches.same_net_apron = job.same_net_apron.as_ref().map(ShapePolySet::clone_drop_triangulation);
                return job.fill.clone_drop_triangulation();
            }
        }
        stages.next("spoke_test");
        if !thermal_spokes.is_empty() {
            let mut test_areas = fill.clone_drop_triangulation();
            test_areas.boolean_subtract(&clearance_holes);
            if zone_clearances.outline_count() > 0 {
                test_areas.boolean_subtract(&zone_clearances);
            }
            if half_min_width - epsilon > epsilon {
                test_areas.deflate(half_min_width - epsilon, fast_corner_strategy, max_error);
                test_areas.inflate(half_min_width - epsilon, fast_corner_strategy, max_error, false);
            }
            test_areas.build_bbox_caches();
            let outline_boxes: Vec<Box2I> = (0..test_areas.outline_count()).map(|i| *test_areas.coutline(i).cached_bbox()).collect();
            for (s, spoke) in thermal_spokes.iter().enumerate() {
                let test_pt = spoke.cpoint(3);
                if (0..).zip(outline_boxes.iter()).any(|(i, outline_box)| outline_box.contains(test_pt) && test_areas.contains(test_pt, i, 1, true)) {
                    fill.add_outline(spoke);
                    continue;
                }
                for (o, other) in thermal_spokes.iter().enumerate() {
                    if o != s && other.point_inside(test_pt, 1, true) && spoke.point_inside(other.cpoint(3), 1, true) {
                        fill.add_outline(spoke);
                        break;
                    }
                }
            }
        }

        stages.next("subtract_holes_deflate");
        fill.boolean_subtract(&clearance_holes);
        if half_min_width - epsilon > epsilon {
            fill.deflate(half_min_width - epsilon, fast_corner_strategy, max_error);
            if thermal_rings.outline_count() > 0 {
                thermal_rings.deflate(half_min_width - epsilon, fast_corner_strategy, max_error);
            }
        }
        delete_blobs(&mut fill, z.min_thickness);
        stages.next("fracture_connect");

        if hatch && !self.state.prototype_zone_fill {
            let mut rings_to_protect = thermal_rings.clone();
            rings_to_protect.boolean_add(&clearance_holes);
            let board = self.board();
            for &item in &connections.solid {
                let ItemRef::Via(via) = item.view(board) else { continue };
                if !item.is_on_layer(board, layer) {
                    continue;
                }
                let mut disc = ShapePolySet::new();
                transform_circle_to_polygon(&mut disc, via.pos, via.width(layer) / 2, max_error, ErrorLoc::Outside);
                disc.boolean_intersection(smoothed_outline);
                rings_to_protect.boolean_add(&disc);
            }
            if iterative {
                let mut solid = fill.clone_drop_triangulation();
                if half_min_width - epsilon > epsilon {
                    solid.inflate(half_min_width - epsilon, corner_strategy, max_error, true);
                }
                solid.boolean_intersection(max_extents);
                solid.boolean_subtract(&clearance_holes);
                caches.pre_hatch_solid_fill = Some(solid);
            }
            self.add_hatch_fill_type_on_zone(zone, layer, &mut fill, &rings_to_protect);
        } else if z.fill_mode == ZoneFillMode::CopperThieving {
            self.add_copper_thieving_pattern(zone, layer, &mut fill);
        } else {
            fill.fracture(true);
            connect_nearby_polys(&mut fill, z.min_thickness);
        }

        stages.next("inflate");
        if half_min_width - epsilon > epsilon {
            fill.inflate(half_min_width - epsilon, corner_strategy, max_error, true);
        }
        stages.next("rings_extents_holes");
        fill.boolean_add(&thermal_rings);

        clearance_holes.append_set(&thermal_pad_holes);
        fill.boolean_intersection(max_extents);
        fill.boolean_subtract(&clearance_holes);

        stages.next("apron_and_zone_clearances");
        let mut same_net_apron = ShapePolySet::new();
        let mut knockouts_applied = false;
        if iterative {
            same_net_apron = smoothed_outline.clone_drop_triangulation();
            same_net_apron.boolean_subtract(max_extents);
            same_net_apron.boolean_subtract(&clearance_holes);
            caches.pre_knockout_fill = Some(fill.clone());
            caches.same_net_apron = Some(same_net_apron.clone());
            if zone_clearances.outline_count() > 0 {
                fill.boolean_subtract(&zone_clearances);
                same_net_apron.boolean_subtract(&zone_clearances);
                knockouts_applied = true;
            }
        }
        stages.next("prune");
        if knockouts_applied {
            self.post_knockout_min_width_prune(zone, &mut fill, &same_net_apron);
        }
        stages.next("higher_priority");
        if higher_priority_knockouts.outline_count() > 0 {
            fill.boolean_subtract(&higher_priority_knockouts);
        }
        drop_sub_resolution_outlines(&mut fill, max_error);
        stages.next("final_fracture");
        fill.fracture(true);
        if memo_key.is_some() || shared_lead.is_some() {
            let job = super::memo::JobResult {
                fill: fill.clone_drop_triangulation(),
                pre_knockout_fill: caches.pre_knockout_fill.as_ref().map(ShapePolySet::clone_drop_triangulation),
                same_net_apron: caches.same_net_apron.as_ref().map(ShapePolySet::clone_drop_triangulation),
            };
            if let Some(key) = memo_key {
                super::memo::put_job(self.memo, key, &job, started.elapsed());
            }
            if let Some(pending) = shared_lead {
                pending.finish(std::sync::Arc::new(job));
            }
        }
        fill
    }

    #[allow(clippy::too_many_arguments)]
    fn back_half_key(
        &self,
        zone: usize,
        fill: &ShapePolySet,
        clearance_holes: &ShapePolySet,
        zone_clearances: &ShapePolySet,
        thermal_spokes: &[crate::geom::shape_line_chain::ShapeLineChain],
        thermal_pad_holes: &ShapePolySet,
        higher_priority_knockouts: &ShapePolySet,
        smoothed_outline: &ShapePolySet,
        max_extents: &ShapePolySet,
    ) -> Option<super::memo::Digest> {
        let memo = self.memo?;
        let z = self.zones[zone].zone;
        let vertices: i32 = [fill, clearance_holes, zone_clearances, thermal_pad_holes, higher_priority_knockouts, smoothed_outline, max_extents].iter().map(|poly| poly.total_vertices()).sum();
        if !memo.worth_keeping(vertices) {
            return None;
        }
        let mut hasher = memo.hasher(3);
        hasher.int(i64::from(z.min_thickness)).int(i64::from(self.max_error)).flag(self.iterative_refill).int(thermal_spokes.len() as i64);
        for spoke in thermal_spokes {
            if !hasher.chain(spoke) {
                return None;
            }
        }
        for poly in [fill, clearance_holes, zone_clearances, thermal_pad_holes, higher_priority_knockouts, smoothed_outline, max_extents] {
            if !hasher.poly(poly) {
                return None;
            }
        }
        Some(hasher.finish())
    }

    pub(super) fn fill_non_copper_zone(&self, zone: usize, layer: PcbLayerId, smoothed_outline: &ShapePolySet) -> ShapePolySet {
        let board = self.board();
        let info = &self.zones[zone];
        let z = info.zone;
        let zone_boundingbox = info.bbox;
        let mut clearance_holes = ShapePolySet::new();
        let mut knockout_graphic_item = |item: ItemId| {
            if self.is_knockout(item) && item.is_on_layer(board, layer) && self.item_bbox(item).intersects(&zone_boundingbox) {
                self.add_graphic_knockout(item, layer, 0, true, &mut clearance_holes);
            }
        };
        for (f, fp) in (0..).zip(board.footprints.iter()) {
            for id in [FieldId::Reference, FieldId::Value] {
                if let Some(field) = fp.fields.iter().position(|field| field.id == id) {
                    knockout_graphic_item(ItemId::Field { footprint: f, field: field as u32 });
                }
            }
            for d in indices(&fp.drawings) {
                knockout_graphic_item(ItemId::FpDrawing { footprint: f, drawing: d });
            }
        }
        for d in indices(&board.drawings) {
            knockout_graphic_item(ItemId::Drawing(d));
        }

        let mut fill = smoothed_outline.clone();
        fill.boolean_subtract(&clearance_holes);
        let mut keepout_holes = ShapePolySet::new();
        for candidate in self.zones.iter() {
            if is_zone_fill_keepout(candidate, layer, &zone_boundingbox) {
                keepout_holes.append_set(&outline_without_arcs(candidate.outline()));
            }
        }
        if keepout_holes.outline_count() > 0 {
            fill.boolean_subtract(&keepout_holes);
        }
        let half_min_width = z.min_thickness / 2;
        let epsilon = mm_to_iu(0.001);
        fill.deflate(half_min_width - epsilon, CornerStrategy::ChamferAllCorners, self.max_error);
        if z.fill_mode == ZoneFillMode::HatchPattern {
            self.add_hatch_fill_type_on_zone(zone, layer, &mut fill, &ShapePolySet::new());
        } else if z.fill_mode == ZoneFillMode::CopperThieving {
            self.add_copper_thieving_pattern(zone, layer, &mut fill);
        }
        if half_min_width - epsilon > epsilon {
            fill.inflate(half_min_width - epsilon, CornerStrategy::RoundAllCorners, self.max_error, false);
        }
        fill.fracture(true);
        fill
    }

    fn is_knockout(&self, item: ItemId) -> bool {
        match item.view(self.board()) {
            ItemRef::PcbText(text) => text.knockout,
            ItemRef::PcbField(field) => field.text.knockout,
            ItemRef::PcbTextBox(textbox) => textbox.knockout,
            ItemRef::Barcode(barcode) => barcode.knockout,
            _ => false,
        }
    }
}
