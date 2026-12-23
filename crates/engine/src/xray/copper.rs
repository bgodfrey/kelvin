use crate::geom::convert_basic_shapes_to_polygon::{transform_arc_to_polygon, transform_circle_to_polygon_min_segs, transform_oval_to_polygon};
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::vector2d::V2;
use crate::pcb::board::Board;
use crate::pcb::item_polygons::pad_to_polygon;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::DrillShape;
use crate::pcb::track::BoardTrack;

const CIRCLE_SEGMENTS: i32 = 24;

#[derive(Debug, Clone)]
pub struct Barrel {
    pub at: V2,
    pub ends: (V2, V2),
    pub radius: i32,
    pub perimeter_mm: f64,
    pub layers: Vec<PcbLayerId>,
}

impl Barrel {
    pub fn wall_distance(&self, x: f64, y: f64) -> f64 {
        let (a, b) = self.ends;
        let (ax, ay, bx, by) = (a.x as f64, a.y as f64, b.x as f64, b.y as f64);
        let (dx, dy) = (bx - ax, by - ay);
        let length = dx * dx + dy * dy;
        let along = if length > 0.0 { (((x - ax) * dx + (y - ay) * dy) / length).clamp(0.0, 1.0) } else { 0.0 };
        ((x - ax - along * dx).hypot(y - ay - along * dy) - self.radius as f64).abs()
    }
}

fn drill_slot(pos: V2, size: V2, shape: DrillShape, pad: &Pad) -> (V2, V2, i32) {
    let radius = size.x.min(size.y) / 2;
    if shape != DrillShape::Oblong || size.x == size.y {
        return (pos, pos, radius);
    }
    let half = V2::new((size.x / 2 - radius).max(0), (size.y / 2 - radius).max(0));
    let turned = crate::pcb::trigo::rotate_point(half, pad.padstack.orientation);
    (pos - turned, pos + turned, radius)
}

fn perimeter_mm(ends: (V2, V2), radius: i32, plating_mm: f64) -> f64 {
    let length = ((ends.1.x - ends.0.x) as f64).hypot((ends.1.y - ends.0.y) as f64) * 1e-6;
    std::f64::consts::PI * (2.0 * radius as f64 * 1e-6 + plating_mm) + 2.0 * length
}

fn pad_copper_layers(board: &Board, pad: &Pad) -> Vec<PcbLayerId> {
    board.enabled_layers.cu_stack().into_iter().filter(|&layer| pad.is_on_layer(layer)).collect()
}

pub fn barrels_of(board: &Board, net: i32, plating_mm: f64) -> Vec<Barrel> {
    let stack = board.enabled_layers.cu_stack();
    let mut barrels = Vec::new();
    for item in board.tracks.iter() {
        let BoardTrack::Via(via) = item else { continue };
        if via.net != net {
            continue;
        }
        let drill = &via.padstack.drill;
        let radius = drill.size.x / 2;
        let position = |layer| stack.iter().position(|&other| other == layer);
        let (Some(first), Some(last)) = (position(drill.start), position(drill.end)) else { continue };
        let layers = stack[first.min(last)..=first.max(last)].to_vec();
        let ends = (via.pos, via.pos);
        barrels.push(Barrel { at: via.pos, ends, radius, perimeter_mm: perimeter_mm(ends, radius, plating_mm), layers });
    }
    for pad in board.footprints.iter().flat_map(|footprint| footprint.pads.iter()) {
        let drill = &pad.padstack.drill;
        if pad.net != net || pad.attribute != PadAttrib::Pth || drill.size.x <= 0 {
            continue;
        }
        let (from, to, radius) = drill_slot(pad.pos, drill.size, drill.shape, pad);
        let ends = (from, to);
        barrels.push(Barrel { at: pad.pos, ends, radius, perimeter_mm: perimeter_mm(ends, radius, plating_mm), layers: pad_copper_layers(board, pad) });
    }
    barrels
}

fn unplated_holes(board: &Board, buffer: &mut ShapePolySet, error: i32) {
    for pad in board.footprints.iter().flat_map(|footprint| footprint.pads.iter()) {
        if pad.attribute == PadAttrib::Npth && pad.padstack.drill.size.x > 0 {
            let (from, to, radius) = drill_slot(pad.pos, pad.padstack.drill.size, pad.padstack.drill.shape, pad);
            transform_oval_to_polygon(buffer, from, to, radius * 2, error, ErrorLoc::Inside, CIRCLE_SEGMENTS);
        }
    }
}

fn add_copper(board: &Board, net: Option<i32>, layer: PcbLayerId, error: i32, copper: &mut ShapePolySet) {
    let wanted = |other: i32| net.is_none_or(|net| net == other);
    let stack = board.enabled_layers.cu_stack();
    let depth = |layer| stack.iter().position(|&other| other == layer);
    for zone in board.zones.iter().filter(|zone| wanted(zone.net) && !zone.is_rule_area) {
        copper.append_set(&zone.fill_poly_set(layer));
    }
    for item in board.tracks.iter().filter(|item| wanted(item.net())) {
        match item {
            BoardTrack::Track(track) if track.layer == layer => match track.mid {
                Some(mid) => transform_arc_to_polygon(copper, track.start, mid, track.end, track.width, error, ErrorLoc::Inside),
                None => transform_oval_to_polygon(copper, track.start, track.end, track.width, error, ErrorLoc::Inside, 8),
            },
            BoardTrack::Via(via) => {
                let drill = &via.padstack.drill;
                let spanned = match (depth(drill.start), depth(drill.end), depth(layer)) {
                    (Some(a), Some(b), Some(at)) => (a.min(b)..=a.max(b)).contains(&at),
                    _ => false,
                };
                if spanned {
                    let diameter = via.padstack.copper_layer(layer).shape.size.x;
                    transform_circle_to_polygon_min_segs(copper, via.pos, diameter / 2, error, ErrorLoc::Inside, CIRCLE_SEGMENTS);
                }
            }
            BoardTrack::Track(_) => {}
        }
    }
    for pad in board.footprints.iter().flat_map(|footprint| footprint.pads.iter()) {
        if wanted(pad.net) && pad.attribute != PadAttrib::Npth && pad.is_on_layer(layer) {
            pad_to_polygon(pad, copper, layer, 0, error, ErrorLoc::Inside, error);
        }
    }
}

pub fn all_copper(board: &Board, layer: PcbLayerId, error: i32) -> ShapePolySet {
    let mut copper = ShapePolySet::new();
    add_copper(board, None, layer, error, &mut copper);
    copper.simplify();
    copper
}

pub fn net_copper(board: &Board, net: i32, layer: PcbLayerId, barrels: &[Barrel], error: i32) -> ShapePolySet {
    let mut copper = ShapePolySet::new();
    add_copper(board, Some(net), layer, error, &mut copper);
    copper.simplify();
    let mut holes = ShapePolySet::new();
    for barrel in barrels.iter().filter(|barrel| barrel.layers.contains(&layer)) {
        transform_oval_to_polygon(&mut holes, barrel.ends.0, barrel.ends.1, barrel.radius * 2, error, ErrorLoc::Inside, CIRCLE_SEGMENTS);
    }
    unplated_holes(board, &mut holes, error);
    if holes.outline_count() > 0 {
        holes.simplify();
        copper.boolean_subtract(&holes);
    }
    copper
}
