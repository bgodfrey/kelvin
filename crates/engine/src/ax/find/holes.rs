use crate::ax::geometry::{point_box_distance, segment_box_distance, span_box};
use crate::ax::mm;
use crate::ax::names::{pad_label, shown_net};
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::shape_segment::ShapeSegment;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::layer::{B_CU, F_CU, Lset, PcbLayerId, UNDEFINED_LAYER};
use crate::pcb::pad::PadAttrib;
use crate::pcb::padstack::{DrillShape, Padstack};
use crate::pcb::track::{BoardTrack, ViaType};

use super::track_targets::Targets;
use super::{Candidate, Cell, Filter, net_matches};

struct Drill {
    centre: V2,
    ends: (V2, V2),
    width: i32,
    length: i32,
    slot: bool,
}

impl Drill {
    fn bbox(&self) -> Box2I {
        ShapeSegment::new(self.ends.0, self.ends.1, self.width).bbox(0)
    }

    fn bounds(&self) -> Box2I {
        span_box(self.ends.0, self.ends.1)
    }

    fn distance(&self, target: &Box2I) -> i64 {
        let centre = if self.ends.0 == self.ends.1 { point_box_distance(self.ends.0, target) } else { segment_box_distance(self.ends.0, self.ends.1, target) };
        (centre - i64::from(self.width / 2)).max(0)
    }
}

pub(super) fn holes(board: &Board, filter: &Filter, targets: Option<&Targets<'_>>, mut include: impl FnMut() -> bool) -> Vec<Candidate> {
    let mut found = Vec::new();
    let cu_stack = Lset::all_cu().cu_stack();
    let pad_layers = span(board, &cu_stack, F_CU, B_CU);
    let spatial = filter.area.is_some() || targets.is_some();
    if filter.layer.is_none_or(|layer| pad_layers.contains(&layer)) {
        for (f, footprint) in board.footprints.iter().enumerate() {
            if filter.near.as_ref().is_some_and(|(target, _)| target.own_part == Some(f))
                || filter.value.as_ref().is_some_and(|glob| !glob.matches(footprint.value()))
            {
                continue;
            }
            for (index, pad) in footprint.pads.iter().enumerate() {
                let size = pad.padstack.drill.size;
                if size.x == 0
                    || filter.near.as_ref().is_some_and(|(target, _)| target.owns_item(pad.uuid, Some(f), Some(pad.net)))
                {
                    continue;
                }
                let net = board.net_name(pad.net);
                if filter.net.as_ref().is_some_and(|glob| !net_matches(glob, net)) {
                    continue;
                }
                let mut label = None;
                if let Some(glob) = &filter.reference {
                    let name = pad_label(footprint, index);
                    if !glob.names_pad(footprint, &name) {
                        continue;
                    }
                    label = Some(name);
                }
                let slot = pad.padstack.drill.shape != DrillShape::Circle && size.x != size.y;
                let make_drill = || {
                    let hole = pad.effective_hole_shape();
                    Drill { centre: pad.pos, ends: (hole.get_start(), hole.get_end()), width: if slot { size.x.min(size.y) } else { size.x }, length: size.x.max(size.y), slot }
                };
                let (drill, distance) = if !spatial {
                    if !include() {
                        continue;
                    }
                    (make_drill(), None)
                } else {
                    let drill = make_drill();
                    let Some(distance) = reach(filter, targets, &drill) else { continue };
                    if filter.near.is_none() && !include() {
                        continue;
                    }
                    (drill, distance)
                };
                let name = label.unwrap_or_else(|| pad_label(footprint, index));
                let copper = pad.padstack.layer_set.cu_stack().first().map(|&layer| pad.shape_pos(layer)).filter(|&at| at != pad.pos);
                let ps = &pad.padstack;
                let row = vec![
                    ("id", Cell::Text(pad.uuid.to_string())),
                    ("source", Cell::Text("pad".to_owned())),
                    ("type", Cell::Text(format!("{:?}", pad.attribute).to_lowercase())),
                    ("ref", Cell::Text(footprint.reference().to_owned())),
                    ("pad", Cell::Text(name)),
                    ("net", Cell::Text(shown_net(net).into_owned())),
                    ("plated", Cell::Flag(pad.attribute != PadAttrib::Npth)),
                    ("side", Cell::Text(if footprint.layer == B_CU { "back" } else { "front" }.to_owned())),
                    ("part_id", Cell::Text(footprint.uuid.to_string())),
                    ("footprint", Cell::Text(footprint.fpid.format())),
                    ("copper_at", copper.map_or(Cell::Empty, |at| Cell::Numbers(vec![mm(at.x.into()), mm(at.y.into())]))),
                    ("filled", Cell::Empty),
                    ("capped", Cell::Empty),
                    ("backdrill", Cell::Flag(backdrilled(ps))),
                    ("post_machining", Cell::Flag(machined(ps))),
                ];
                found.push(finish(row, &drill, Placed { layers: &pad_layers, distance, uuid: pad.uuid, part: Some(f), net: pad.net }));
            }
        }
    }
    if filter.reference.is_none() && filter.value.is_none() {
        for track in &board.tracks {
            let BoardTrack::Via(via) = track else { continue };
            if filter.near.as_ref().is_some_and(|(target, _)| target.owns_item(via.uuid, None, Some(via.net))) {
                continue;
            }
            let net = board.net_name(via.net);
            if filter.net.as_ref().is_some_and(|glob| !net_matches(glob, net)) {
                continue;
            }
            let width = via.drill_value(&board.legacy, net);
            if width == 0 {
                continue;
            }
            let (top, bottom) = via.layer_pair();
            if filter.layer.is_some_and(|layer| !span_contains(board, &cu_stack, top, bottom, layer)) {
                continue;
            }
            let drill = Drill { centre: via.pos, ends: (via.pos, via.pos), width, length: width, slot: false };
            let distance = if !spatial {
                if !include() {
                    continue;
                }
                None
            } else {
                let Some(distance) = reach(filter, targets, &drill) else { continue };
                if filter.near.is_none() && !include() {
                    continue;
                }
                distance
            };
            let layers = span(board, &cu_stack, top, bottom);
            let ps = &via.padstack;
            let kind = match via.via_type {
                ViaType::Through => "through",
                ViaType::Blind => "blind",
                ViaType::Buried => "buried",
                ViaType::Micro => "micro",
            };
            let row = vec![
                ("id", Cell::Text(via.uuid.to_string())),
                ("source", Cell::Text("via".to_owned())),
                ("type", Cell::Text(kind.to_owned())),
                ("ref", Cell::Empty),
                ("pad", Cell::Empty),
                ("net", Cell::Text(shown_net(net).into_owned())),
                ("plated", Cell::Flag(true)),
                ("side", Cell::Empty),
                ("part_id", Cell::Empty),
                ("footprint", Cell::Empty),
                ("copper_at", Cell::Empty),
                ("filled", Cell::Flag(ps.drill.is_filled.unwrap_or(false))),
                ("capped", Cell::Flag(ps.drill.is_capped.unwrap_or(false))),
                ("backdrill", Cell::Flag(backdrilled(ps))),
                ("post_machining", Cell::Flag(machined(ps))),
            ];
            found.push(finish(row, &drill, Placed { layers: &layers, distance, uuid: via.uuid, part: None, net: via.net }));
        }
    }
    found
}

fn reach(filter: &Filter, targets: Option<&Targets<'_>>, drill: &Drill) -> Option<Option<i64>> {
    if !filter.keeps_area(|area| drill.distance(area)) {
        return None;
    }
    if filter.area.is_some_and(|area| !area.intersects(&drill.bbox())) {
        return None;
    }
    match targets {
        Some(targets) => targets.distance_within(&drill.bounds(), i64::from(drill.width.max(0) / 2), targets.radius(), |target| drill.distance(target)).map(Some),
        None => Some(None),
    }
}

struct Placed<'a> {
    layers: &'a [PcbLayerId],
    distance: Option<i64>,
    uuid: Kiid,
    part: Option<usize>,
    net: i32,
}

fn finish(mut row: Vec<(&'static str, Cell)>, drill: &Drill, placed: Placed) -> Candidate {
    let at = |value: i32| Cell::Number(mm(value.into()));
    let (a, b) = drill.ends;
    let named = |layer: Option<&PcbLayerId>| layer.map_or(Cell::Empty, |layer| Cell::Text(layer.standard_name()));
    row.extend([
        ("x", at(drill.centre.x)),
        ("y", at(drill.centre.y)),
        ("drill", at(drill.width)),
        ("shape", Cell::Text(if drill.slot { "slot" } else { "round" }.to_owned())),
        ("length", if drill.slot { at(drill.length) } else { Cell::Empty }),
        ("slot", if drill.slot { Cell::Numbers([a.x, a.y, b.x, b.y].map(|value| mm(value.into())).to_vec()) } else { Cell::Empty }),
        ("from", named(placed.layers.first())),
        ("to", named(placed.layers.last())),
        ("layers", Cell::Text(placed.layers.iter().map(|layer| layer.standard_name()).collect::<Vec<_>>().join(" "))),
    ]);
    Candidate { distance: placed.distance, uuid: placed.uuid, part: placed.part, net: Some(placed.net), row }
}

fn span_contains(board: &Board, stack: &[PcbLayerId], top: PcbLayerId, bottom: PcbLayerId, target: PcbLayerId) -> bool {
    if !board.is_layer_enabled(target) {
        return false;
    }
    let (Some(first), Some(last), Some(at)) = (stack.iter().position(|&layer| layer == top), stack.iter().position(|&layer| layer == bottom), stack.iter().position(|&layer| layer == target)) else { return false };
    at >= first.min(last) && at <= first.max(last)
}

fn span(board: &Board, stack: &[PcbLayerId], top: PcbLayerId, bottom: PcbLayerId) -> Vec<PcbLayerId> {
    let (Some(first), Some(last)) = (stack.iter().position(|&layer| layer == top), stack.iter().position(|&layer| layer == bottom)) else { return Vec::new() };
    stack[first.min(last)..=first.max(last)].iter().copied().filter(|&layer| board.is_layer_enabled(layer)).collect()
}

fn backdrilled(padstack: &Padstack) -> bool {
    [&padstack.secondary_drill, &padstack.tertiary_drill].iter().any(|drill| (drill.size.x > 0 || drill.size.y > 0) && drill.start != UNDEFINED_LAYER && drill.end != UNDEFINED_LAYER)
}

fn machined(padstack: &Padstack) -> bool {
    padstack.front_post_machining.mode.is_some() || padstack.back_post_machining.mode.is_some()
}
