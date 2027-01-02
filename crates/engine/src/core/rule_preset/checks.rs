use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::{Value, json};

use crate::geom::V2;
use crate::geom::rtree::RTree;
use crate::geom::seg::Seg;
use crate::geom::shape::Shape;
use crate::pcb::board::Board;
use crate::pcb::drc::geometry::flash_layer;
use crate::pcb::expr::{ExprBoard, item::ItemId};
use crate::pcb::layer::{PcbLayerId, copper_stack};
use crate::pcb::setup::StackupItemType;
use crate::pcb::track::BoardTrack;

#[derive(Default)]
pub(super) struct Findings {
    pub issues: Vec<Value>,
    pub skipped: BTreeSet<String>,
    pub entries: usize,
    pub bends: usize,
    pub layer_pairs: usize,
}

struct End {
    id: ItemId,
    to: V2,
    width: i32,
    arc: bool,
}

type Ends = HashMap<(i32, PcbLayerId, V2), Vec<End>>;

fn endpoints(board: &Board, selected: &BTreeSet<i32>) -> Ends {
    let mut ends = Ends::new();
    for (index, item) in board.tracks.iter().enumerate() {
        let BoardTrack::Track(track) = item else { continue };
        if !selected.contains(&track.net) || track.start == track.end { continue; }
        for (at, to) in [(track.start, track.end), (track.end, track.start)] {
            ends.entry((track.net, track.layer, at)).or_default().push(End {
                id: ItemId::Track(index as u32),
                to, width: track.width, arc: track.is_arc(),
            });
        }
    }
    ends
}

fn bend<'a>(ends: &'a Ends, net: i32, layer: PcbLayerId, mut start: V2, mut step: &'a End) -> Option<V2> {
    for _ in 0..ends.len() {
        let at = step.to;
        let next = ends.get(&(net, layer, at))?;
        let mut remaining = next.iter().filter(|other| other.id != step.id);
        let other = remaining.next()?;
        if remaining.next().is_some() { return None; }
        if other.arc || Seg::new(start, at).side(other.to) != 0 {
            return Some(at);
        }
        start = at;
        step = other;
    }
    None
}

pub(super) fn pad_exits(expr: &ExprBoard, selected: &BTreeSet<i32>, minimum: i32, report: &mut Findings) {
    let board = expr.board;
    let ends = endpoints(board, selected);
    let mut by_layer = BTreeMap::<_, Vec<_>>::new();
    for (&(net, layer, point), edges) in &ends {
        by_layer.entry((net, layer)).or_default().push((point, edges));
    }
    for (f, footprint) in board.footprints.iter().enumerate() {
        for (p, pad) in footprint.pads.iter().enumerate() {
            if !selected.contains(&pad.net) { continue; }
            let id = ItemId::Pad { footprint: f as u32, pad: p as u32 };
            for layer in copper_stack(board.copper_layer_count) {
                let Some(candidates) = by_layer.get(&(pad.net, layer)) else { continue };
                if !pad.is_on_layer(layer) || !flash_layer(expr, id, layer) { continue; }
                let shape = expr.effective_shape(id, layer);
                let outline = shape.as_ref();
                let center = pad.shape_pos(layer);
                let bounds = outline.bbox(0);
                for &(point, edges) in candidates {
                    if !bounds.contains(point) || !outline.collide_point(point, 1, None, None) { continue; }
                    for edge in edges {
                        if edge.arc {
                            report.skipped.insert("An arc begins inside a pad. Inspect its tangent manually.".into());
                            continue;
                        }
                        if outline.collide_point(edge.to, 1, None, None) { continue; }
                        report.entries += 1;
                        let projected = Seg::new(point, edge.to).line_project(center);
                        let normal = (edge.to - point).perpendicular();
                        let fits = |width: i32| {
                            let side = normal.resize(width / 2);
                            [projected + side, projected - side].into_iter().all(|pos| outline.collide_point(pos, 1, None, None))
                        };
                        let finding = |kind: &str, at: V2, value: i64, limit: i32| json!({
                            "check": kind, "net": board.net_name(pad.net), "layer": board.layer_name(layer),
                            "pad": pad.uuid.to_string(), "track": edge.id.uuid(board).to_string(),
                            "at": [at.x, at.y], "actual": value, "limit": limit,
                        });
                        if !fits((edge.width - expr.drc_epsilon()).max(0)) {
                            let (mut low, mut high) = (0, edge.width);
                            while high - low > 1 {
                                let mid = low.midpoint(high);
                                if fits(mid) { low = mid; } else { high = mid; }
                            }
                            report.issues.push(finding("pad_entry_span", point, i64::from(edge.width), low));
                        }
                        if minimum > 0 && let Some(at) = bend(&ends, pad.net, layer, point, edge) {
                            report.bends += 1;
                            let gap = outline.distance(at);
                            if gap < minimum {
                                report.issues.push(finding("first_bend", at, i64::from(gap), minimum));
                            }
                        }
                    }
                }
            }
        }
    }
}

fn heights(board: &Board) -> Option<BTreeMap<PcbLayerId, (i64, i64)>> {
    if !board.design.has_stackup { return None; }
    let mut z = 0i64;
    let mut ranges = BTreeMap::new();
    for item in &board.design.stackup.items {
        if !matches!(item.item_type, StackupItemType::Copper | StackupItemType::Dielectric) { continue; }
        let depth = item.sublayers.iter().map(|s| i64::from(s.thickness)).sum::<i64>();
        if depth <= 0 { return None; }
        if item.item_type == StackupItemType::Copper && ranges.insert(item.layer, (z, z + depth)).is_some() {
            return None;
        }
        z += depth;
    }
    copper_stack(board.copper_layer_count).iter().all(|l| ranges.contains_key(l)).then_some(ranges)
}

struct Copper {
    id: ItemId,
    net: i32,
    shape: Shape,
}

struct CopperLayer {
    pieces: Vec<Copper>,
    index: RTree<usize, i32>,
}

fn copper(expr: &ExprBoard, layer: PcbLayerId, report: &mut Findings) -> CopperLayer {
    let board = expr.board;
    let mut pieces = Vec::new();
    let mut add = |id: ItemId| {
        if !id.is_on_layer(board, layer) { return; }
        let Some(net) = id.net(board) else { return };
        let shape = match id {
            ItemId::Zone(_) | ItemId::FpZone { .. } => {
                let fill = expr.zone_fill(id, layer);
                if fill.is_empty() {
                    report.skipped.insert("A zone has no saved copper on a layer. Refill zones before checking.".into());
                    return;
                }
                Shape::PolySet(Box::new((*fill).clone()))
            }
            _ => expr.effective_shape(id, layer),
        };
        if !matches!(shape, Shape::Null) { pieces.push(Copper { id, net, shape }); }
    };
    for i in 0..board.tracks.len() { add(ItemId::Track(i as u32)); }
    for (i, zone) in board.zones.iter().enumerate() {
        if !zone.is_rule_area { add(ItemId::Zone(i as u32)); }
    }
    for i in 0..board.drawings.len() { add(ItemId::Drawing(i as u32)); }
    for (i, fp) in board.footprints.iter().enumerate() {
        let footprint = i as u32;
        for pad in 0..fp.pads.len() { add(ItemId::Pad { footprint, pad: pad as u32 }); }
        for drawing in 0..fp.drawings.len() { add(ItemId::FpDrawing { footprint, drawing: drawing as u32 }); }
        for (zone, data) in fp.zones.iter().enumerate() {
            if !data.is_rule_area { add(ItemId::FpZone { footprint, zone: zone as u32 }); }
        }
    }
    let mut index = RTree::new();
    for (i, part) in pieces.iter().enumerate() {
        let bbox = part.shape.as_ref().bbox(0);
        index.insert([bbox.x(), bbox.y()], [bbox.right(), bbox.bottom()], i);
    }
    CopperLayer { pieces, index }
}

pub(super) fn interlayer(expr: &ExprBoard, selected: &BTreeSet<i32>, limit: i32, report: &mut Findings) {
    let board = expr.board;
    let Some(heights) = heights(board) else {
        report.skipped.insert("Interlayer spacing needs a stackup with explicit copper and dielectric thicknesses.".into());
        return;
    };
    let mut pieces = BTreeMap::new();
    for (&a, &(top_a, bottom_a)) in &heights {
        for (&b, &(top_b, bottom_b)) in &heights {
            if b <= a { continue; }
            report.layer_pairs += 1;
            let dz = (top_b - bottom_a).max(top_a - bottom_b).max(0);
            let remaining = i64::from(limit).pow(2) - dz.pow(2);
            if remaining <= 0 { continue; }
            let search = (remaining as f64).sqrt().ceil() as i32;
            for layer in [a, b] {
                pieces.entry(layer).or_insert_with(|| copper(expr, layer, report));
            }
            let other = &pieces[&b];
            for lhs in &pieces[&a].pieces {
                let bounds = lhs.shape.as_ref().bbox(search);
                other.index.search([bounds.x(), bounds.y()], [bounds.right(), bounds.bottom()], |i| {
                    let rhs = &other.pieces[i];
                    if lhs.net == rhs.net || !(selected.contains(&lhs.net) || selected.contains(&rhs.net)) { return true; }
                    let mut distance = 0;
                    let mut point = V2::ZERO;
                    if !lhs.shape.as_ref().collide(&rhs.shape.as_ref(), search, Some(&mut distance), Some(&mut point)) { return true; }
                    let horizontal = i64::from(distance.max(0));
                    if horizontal.pow(2) >= remaining { return true; }
                    report.issues.push(json!({
                        "check": "interlayer_spacing", "layers": [board.layer_name(a), board.layer_name(b)],
                        "nets": [lhs.id.net_name(board), rhs.id.net_name(board)],
                        "items": [lhs.id.uuid(board).to_string(), rhs.id.uuid(board).to_string()],
                        "at": [point.x, point.y], "vertical": dz, "horizontal": horizontal,
                        "actual": (horizontal.pow(2) + dz.pow(2)).isqrt(), "limit": limit,
                    }));
                    true
                });
            }
        }
    }
}
