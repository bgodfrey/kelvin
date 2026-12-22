use crate::geom::corner_strategy::CornerStrategy;
use crate::geom::seg::Seg;
use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::box2::Box2I;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::drc::geometry::zone_outline_poly_set;
use crate::pcb::drc::item_props::is_connected;
use crate::pcb::expr::ExprBoard;
use crate::pcb::expr::item::all_items;
use crate::pcb::item_bbox::pad_bbox;
use crate::pcb::layer::{Lset, PcbLayerId};
use crate::pcb::net_settings::NetSettings;
use crate::pcb::pad::PadAttrib;
use crate::pcb::track::BoardTrack;
use crate::pcb::zone::Zone;

pub const SAME_NET_PAD_GAP: i32 = 150_000;
const SAME_NET_VIA_GAP: i32 = 100_000;

pub struct Rules<'a> {
    pub board: &'a Board,
    pub design: &'a BoardDesignSettings,
    pub nets: &'a NetSettings,
    pub net: i32,
    pub diameter: i32,
    pub drill: i32,
    pub pad_gap: i32,
    pub keep_away: &'a [(i32, i32)],
}

impl Rules<'_> {
    pub fn own_clearance(&self) -> i32 {
        self.nets.effective_net_class(self.board.net_name(self.net)).clearance.get().max(self.design.min_clearance)
    }

    fn clearances(&self) -> Vec<i32> {
        let class = |net: i32| self.nets.effective_net_class(self.board.net_name(net)).clearance.get();
        let own = self.own_clearance();
        (0..self.board.nets.len().max(1) as i32).map(|other| if other > 0 { own.max(class(other)) } else { own }).collect()
    }
}

fn copper_to_avoid(rules: &Rules) -> Vec<(Area, i32)> {
    if rules.keep_away.is_empty() {
        return Vec::new();
    }
    let Rules { board, design, .. } = *rules;
    let connectivity = ConnectivityData::build(&mut board.clone());
    let expr = ExprBoard::new(board, design, rules.nets, &connectivity);
    let items: Vec<_> = all_items(board).into_iter().filter(|&item| is_connected(board, item)).collect();
    let all_copper = Lset::all_cu_mask(board.copper_layer_count);
    let copper_of = |net: i32| {
        let mut copper = ShapePolySet::new();
        for item in items.iter().filter(|item| item.net(board) == Some(net)) {
            for layer in item.layer_set(board).and(all_copper).seq() {
                expr.transform_shape_to_polygon(*item, &mut copper, layer, 0, design.max_error, ErrorLoc::Outside);
            }
        }
        copper.simplify();
        copper
    };
    rules.keep_away.iter().map(|&(net, distance)| (Area::new(copper_of(net)), distance)).collect()
}

fn edges(set: &ShapePolySet) -> Vec<Seg> {
    let mut edges = Vec::new();
    for outline in 0..set.outline_count() {
        let holes = (0..set.hole_count(outline)).map(|hole| set.chole(outline, hole));
        for chain in std::iter::once(set.coutline(outline)).chain(holes) {
            let points = chain.cpoints();
            for index in 0..points.len() {
                edges.push(Seg::new(points[index], points[(index + 1) % points.len()]));
            }
        }
    }
    edges
}

struct Area {
    set: ShapePolySet,
    edges: Vec<Seg>,
}

impl Area {
    fn new(set: ShapePolySet) -> Area {
        let edges = edges(&set);
        Area { set, edges }
    }

    fn holds(&self, point: V2, margin: i32) -> bool {
        self.set.contains(point, -1, 0, false) && self.edges.iter().all(|edge| edge.distance(point) >= margin)
    }

    fn touches(&self, point: V2, margin: i32) -> bool {
        self.set.contains(point, -1, 0, false) || self.edges.iter().any(|edge| edge.distance(point) < margin)
    }
}

enum Copper {
    Box(Box2I),
    Segment(Seg, i32),
}

impl Copper {
    fn distance(&self, point: V2) -> f64 {
        match self {
            Copper::Box(bounds) => {
                let (left, top) = (i64::from(bounds.x()), i64::from(bounds.y()));
                let (right, bottom) = (left + i64::from(bounds.width()), top + i64::from(bounds.height()));
                let dx = (left - i64::from(point.x)).max(i64::from(point.x) - right).max(0);
                let dy = (top - i64::from(point.y)).max(i64::from(point.y) - bottom).max(0);
                (dx as f64).hypot(dy as f64)
            }
            Copper::Segment(segment, half_width) => f64::from(segment.distance(point) - half_width),
        }
    }
}

struct Hole {
    center: V2,
    radius: i32,
}

fn between(a: V2, b: V2) -> f64 {
    f64::from(a.x - b.x).hypot(f64::from(a.y - b.y))
}

pub struct Obstacles<'a> {
    rules: Rules<'a>,
    board_area: Option<Area>,
    pours: Vec<(Lset, Area)>,
    keepouts: Vec<Area>,
    copper: Vec<(Copper, i32)>,
    holes: Vec<Hole>,
    avoided: Vec<(Area, i32)>,
    clearances: Vec<i32>,
    accepted: Vec<V2>,
}

impl<'a> Obstacles<'a> {
    pub fn new(rules: Rules<'a>) -> Obstacles<'a> {
        let board = rules.board;
        let (closed, outline) = crate::pcb::board_outline::board_polygon_outlines(board, false);
        let zones: Vec<&Zone> = board.zones.iter().map(|zone| &**zone).chain(board.footprints.iter().flat_map(|footprint| &footprint.zones)).collect();
        let pours = zones
            .iter()
            .filter(|zone| !zone.is_rule_area && !zone.is_teardrop_area() && zone.net == rules.net)
            .map(|zone| (zone.layers.and(Lset::all_cu()), Area::new(zone_outline_poly_set(zone))))
            .collect();
        let keepouts = zones.iter().filter(|zone| zone.is_rule_area && zone.do_not_allow_vias).map(|zone| Area::new(zone_outline_poly_set(zone))).collect();
        let mut copper = Vec::new();
        let mut holes = Vec::new();
        for pad in board.footprints.iter().flat_map(|footprint| &footprint.pads) {
            let drill = pad.padstack.drill.size;
            if drill.x > 0 {
                holes.push(Hole { center: pad.pos, radius: drill.x.max(drill.y) / 2 });
            }
            if pad.attribute != PadAttrib::Npth {
                copper.push((Copper::Box(pad_bbox(pad, board.design.max_error)), pad.net));
            }
        }
        for item in board.tracks.iter() {
            match item {
                BoardTrack::Track(track) => match track.mid {
                    Some(mid) => {
                        copper.push((Copper::Segment(Seg::new(track.start, mid), track.width / 2), track.net));
                        copper.push((Copper::Segment(Seg::new(mid, track.end), track.width / 2), track.net));
                    }
                    None => copper.push((Copper::Segment(Seg::new(track.start, track.end), track.width / 2), track.net)),
                },
                BoardTrack::Via(via) => {
                    let radius = via.padstack.copper_layer(crate::pcb::layer::F_CU).shape.size.x / 2;
                    copper.push((Copper::Segment(Seg::new(via.pos, via.pos), radius), via.net));
                    holes.push(Hole { center: via.pos, radius: via.padstack.drill.size.x / 2 });
                }
            }
        }
        let (clearances, avoided) = (rules.clearances(), copper_to_avoid(&rules));
        Obstacles { rules, board_area: closed.then(|| Area::new(outline)), pours, keepouts, copper, holes, avoided, clearances, accepted: Vec::new() }
    }

    fn clearance(&self, other: i32) -> i32 {
        usize::try_from(other).ok().and_then(|net| self.clearances.get(net)).copied().unwrap_or(self.clearances[0])
    }

    fn free(&self, point: V2) -> bool {
        let Rules { design, net, diameter, drill, pad_gap, .. } = self.rules;
        let radius = diameter / 2;
        if self.board_area.as_ref().is_some_and(|area| !area.holds(point, radius + design.copper_edge_clearance)) {
            return false;
        }
        if self.keepouts.iter().any(|keepout| keepout.touches(point, radius)) {
            return false;
        }
        let layers = self.pours.iter().filter(|(_, area)| area.holds(point, radius)).fold(Lset::EMPTY, |all, (layers, _)| all.or(*layers));
        if layers.seq().len() < 2 {
            return false;
        }
        let hole_gap = |other: &Hole| between(point, other.center) >= f64::from(drill / 2 + other.radius + design.hole_to_hole_min);
        if !self.holes.iter().all(hole_gap) {
            return false;
        }
        if self.avoided.iter().any(|(copper, distance)| copper.touches(point, radius.saturating_add(*distance))) {
            return false;
        }
        self.copper.iter().all(|(shape, other)| {
            let needed = if *other == net {
                match shape {
                    Copper::Box(_) => radius + pad_gap,
                    Copper::Segment(segment, _) if segment.a == segment.b => radius + SAME_NET_VIA_GAP,
                    Copper::Segment(..) => return true,
                }
            } else {
                (radius + self.clearance(*other)).max(drill / 2 + design.hole_clearance)
            };
            shape.distance(point) >= f64::from(needed)
        })
    }

    pub fn accept(&mut self, point: V2) -> bool {
        let apart = (self.rules.diameter + self.clearance(0)).max(self.rules.drill + self.rules.design.hole_to_hole_min);
        let fits = self.accepted.iter().all(|other| between(point, *other) >= f64::from(apart)) && self.free(point);
        if fits {
            self.accepted.push(point);
        }
        fits
    }
}

pub fn along(set: &ShapePolySet, offset: i32, spacing: i32, max_error: i32) -> Vec<V2> {
    let mut inner = set.clone();
    inner.inflate(-offset, CornerStrategy::RoundAllCorners, max_error, true);
    (0..inner.outline_count()).flat_map(|outline| evenly(inner.coutline(outline).cpoints(), spacing)).collect()
}

pub fn filled(board: &Board, id: Kiid, inset: i32, max_error: i32) -> ShapePolySet {
    let copper = |zone: &Zone, layer: PcbLayerId| {
        let mut set = zone.fill_poly_set(layer);
        set.unfracture();
        set.inflate(-inset, CornerStrategy::RoundAllCorners, max_error, true);
        set
    };
    let poured = |zone: &Zone| -> Vec<PcbLayerId> { zone.fills.iter().filter(|(_, fill)| !fill.outlines.is_empty()).map(|(&layer, _)| layer).collect() };
    let mut region = ShapePolySet::new();
    let Some(zone) = board.zones.iter().find(|zone| zone.uuid == id) else { return region };
    let layers = poured(zone);
    for (index, &layer) in layers.iter().enumerate() {
        match index {
            0 => region = copper(zone, layer),
            _ => region.boolean_intersection(&copper(zone, layer)),
        }
    }
    if let [only] = layers[..] {
        let mut elsewhere = ShapePolySet::new();
        for other in board.zones.iter().filter(|other| !other.is_rule_area && !other.is_teardrop_area() && other.net == zone.net) {
            poured(other).into_iter().filter(|layer| *layer != only).for_each(|layer| elsewhere.boolean_add(&copper(other, layer)));
        }
        region.boolean_intersection(&elsewhere);
    }
    region
}

pub fn grid(set: &ShapePolySet, spacing: i32) -> Vec<V2> {
    let edges = edges(set);
    let bounds = set.bbox(0);
    let step = i64::from(spacing);
    let first = |start: i32, length: i64| i64::from(start) + (length - 1).max(0) % step / 2;
    let (left, top) = (first(bounds.x(), bounds.width()), first(bounds.y(), bounds.height()));
    let mut places = Vec::new();
    for y in (top..=i64::from(bounds.bottom())).step_by(spacing as usize) {
        let crossing = |edge: &&Seg| (i64::from(edge.a.y) <= y) != (i64::from(edge.b.y) <= y);
        let at = |edge: &Seg| f64::from(edge.a.x) + (y - i64::from(edge.a.y)) as f64 * f64::from(edge.b.x - edge.a.x) / f64::from(edge.b.y - edge.a.y);
        let mut crossings: Vec<f64> = edges.iter().filter(crossing).map(at).collect();
        crossings.sort_by(f64::total_cmp);
        for inside in crossings.chunks_exact(2) {
            let mut x = left + ((inside[0] - left as f64) / step as f64).ceil() as i64 * step;
            while x as f64 <= inside[1] {
                places.push(V2::new(x as i32, y as i32));
                x += step;
            }
        }
    }
    places
}

fn evenly(points: &[V2], spacing: i32) -> Vec<V2> {
    if points.len() < 2 {
        return Vec::new();
    }
    let sides: Vec<(V2, V2, f64)> = (0..points.len()).map(|index| (points[index], points[(index + 1) % points.len()])).map(|(a, b)| (a, b, between(a, b))).collect();
    let length: f64 = sides.iter().map(|side| side.2).sum();
    let count = (length / f64::from(spacing)).floor().max(1.0) as usize;
    let step = length / count as f64;
    let mut placed = Vec::with_capacity(count);
    let mut walked = 0.0;
    for (a, b, side) in sides {
        while placed.len() < count && placed.len() as f64 * step < walked + side {
            let part = if side > 0.0 { (placed.len() as f64 * step - walked) / side } else { 0.0 };
            let at = |from: i32, to: i32| from + (f64::from(to - from) * part).round() as i32;
            placed.push(V2::new(at(a.x, b.x), at(a.y, b.y)));
        }
        walked += side;
    }
    placed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidates_are_spread_evenly_round_the_outline() {
        let square = [V2::new(0, 0), V2::new(1000, 0), V2::new(1000, 1000), V2::new(0, 1000)];
        let placed = evenly(&square, 450);
        assert_eq!(placed.len(), 8);
        assert_eq!(&placed[..4], &[V2::new(0, 0), V2::new(500, 0), V2::new(1000, 0), V2::new(1000, 500)]);
    }

    fn ring(points: &[(i32, i32)]) -> crate::geom::shape_line_chain::ShapeLineChain {
        let mut chain = crate::geom::shape_line_chain::ShapeLineChain::new();
        points.iter().for_each(|&(x, y)| chain.append(V2::new(x, y), false));
        chain.set_closed(true);
        chain
    }

    #[test]
    fn the_grid_is_centred_and_holds_every_step_inside_the_copper_and_none_in_a_void() {
        let mut set = ShapePolySet::new();
        set.add_outline(&ring(&[(0, 0), (20_000, 0), (20_000, 7_000), (12_000, 10_000), (0, 10_000)]));
        set.add_hole(&ring(&[(5_100, 2_100), (11_900, 4_100), (6_100, 8_900)]), -1);
        let placed = grid(&set, 1_000);
        let expected: Vec<V2> = (0..10).flat_map(|row| (0..20).map(move |column| V2::new(499 + column * 1_000, 499 + row * 1_000))).filter(|&at| set.contains(at, -1, 0, false)).collect();
        assert_eq!(placed, expected);
        assert!(placed.len() > 100 && placed.len() < 200, "{}", placed.len());
        assert!(grid(&ShapePolySet::new(), 1_000).is_empty());
    }
}
