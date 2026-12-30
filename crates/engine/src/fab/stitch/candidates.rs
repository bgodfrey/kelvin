use std::collections::BTreeSet;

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
                let (right, bottom) = (left + bounds.width(), top + bounds.height());
                let dx = (left - i64::from(point.x)).max(i64::from(point.x) - right).max(0);
                let dy = (top - i64::from(point.y)).max(i64::from(point.y) - bottom).max(0);
                (dx as f64).hypot(dy as f64)
            }
            Copper::Segment(segment, half_width) => f64::from(segment.distance(point) - half_width),
        }
    }
}

pub struct Way {
    pub spot: V2,
    pub nets: BTreeSet<i32>,
    pub spots: usize,
}

struct Hole {
    center: V2,
    radius: i32,
    movable: Option<i32>,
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
                holes.push(Hole { center: pad.pos, radius: drill.x.max(drill.y) / 2, movable: None });
            }
            if pad.attribute != PadAttrib::Npth {
                copper.push((Copper::Box(pad_bbox(pad, board.design.max_error)), pad.net));
            }
        }
        for item in &board.tracks {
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
                    holes.push(Hole { center: via.pos, radius: via.padstack.drill.size.x / 2, movable: Some(via.net).filter(|&net| net != rules.net) });
                }
            }
        }
        let (clearances, avoided) = (rules.clearances(), copper_to_avoid(&rules));
        Obstacles { rules, board_area: closed.then(|| Area::new(outline)), pours, keepouts, copper, holes, avoided, clearances, accepted: Vec::new() }
    }

    pub(super) fn clearance(&self, other: i32) -> i32 {
        usize::try_from(other).ok().and_then(|net| self.clearances.get(net)).copied().unwrap_or(self.clearances[0])
    }

    fn wall(&self, point: V2) -> Option<&'static str> {
        let Rules { design, diameter, .. } = self.rules;
        let radius = diameter / 2;
        if self.board_area.as_ref().is_some_and(|area| !area.holds(point, radius + design.copper_edge_clearance)) {
            return Some("board edge clearance");
        }
        if self.keepouts.iter().any(|keepout| keepout.touches(point, radius)) {
            return Some("via keepout");
        }
        let layers = self.pours.iter().filter(|(_, area)| area.holds(point, radius)).fold(Lset::EMPTY, |all, (layers, _)| all.or(*layers));
        (layers.count() < 2).then_some("ground pour on fewer than two layers")
    }

    fn hole_gap(&self, point: V2, other: &Hole) -> bool {
        between(point, other.center) >= f64::from(self.rules.drill / 2 + other.radius + self.rules.design.hole_to_hole_min)
    }

    fn kept_away(&self, point: V2) -> bool {
        self.avoided.iter().any(|(copper, distance)| copper.touches(point, (self.rules.diameter / 2).saturating_add(*distance)))
    }

    fn too_near(&self, point: V2, shape: &Copper, other: i32) -> bool {
        let Rules { design, net, diameter, drill, pad_gap, .. } = self.rules;
        let radius = diameter / 2;
        let needed = if other == net {
            match shape {
                Copper::Box(_) => radius + pad_gap,
                Copper::Segment(segment, _) if segment.a == segment.b => radius + SAME_NET_VIA_GAP,
                Copper::Segment(..) => return false,
            }
        } else {
            (radius + self.clearance(other)).max(drill / 2 + design.hole_clearance)
        };
        shape.distance(point) < f64::from(needed)
    }

    pub(super) fn blocked(&self, point: V2) -> Option<String> {
        if let Some(wall) = self.wall(point) {
            return Some(wall.into());
        }
        if !self.holes.iter().all(|hole| self.hole_gap(point, hole)) {
            return Some("drill clearance".into());
        }
        if self.kept_away(point) {
            return Some("keep-away copper".into());
        }
        self.copper.iter().find(|(shape, other)| self.too_near(point, shape, *other)).map(|(_, other)| format!("copper clearance on {}", self.rules.board.net_name(*other)))
    }

    fn in_the_way(&self, point: V2) -> Option<BTreeSet<i32>> {
        if self.wall(point).is_some() || self.kept_away(point) {
            return None;
        }
        let mut nets = self.holes.iter().filter(|hole| !self.hole_gap(point, hole)).map(|hole| hole.movable).collect::<Option<BTreeSet<i32>>>()?;
        for (shape, other) in self.copper.iter().filter(|(shape, other)| self.too_near(point, shape, *other)) {
            if *other == self.rules.net || matches!(shape, Copper::Box(_)) {
                return None;
            }
            nets.insert(*other);
        }
        Some(nets)
    }

    fn has_via(&self, point: V2, reach: i32) -> bool {
        let own = |(shape, net): &(Copper, i32)| match shape {
            Copper::Segment(at, _) if at.a == at.b && *net == self.rules.net => Some(at.a),
            _ => None,
        };
        self.copper.iter().filter_map(own).chain(self.accepted.iter().copied()).any(|via| between(point, via) <= f64::from(reach))
    }

    pub fn accept(&mut self, point: V2) -> bool {
        self.reject(point).is_none()
    }

    pub fn reject(&mut self, point: V2) -> Option<String> {
        let apart = (self.rules.diameter + self.clearance(0)).max(self.rules.drill + self.rules.design.hole_to_hole_min);
        if self.accepted.iter().any(|other| between(point, *other) < f64::from(apart)) {
            return Some("adjacent stitching via clearance".into());
        }
        let reason = self.blocked(point);
        if reason.is_none() {
            self.accepted.push(point);
        }
        reason
    }
}

const FINE_STEP: i32 = 50_000;
const FINE_PLACES: i32 = 72;
const NETS_MOVED: usize = 2;
const WAYS_TRIED: usize = 4;
const RING_STEP: i32 = 100_000;
const RING_PLACES: i32 = 24;
const ROW_SHIFTS: [(i32, i32); 12] = [(0, 0), (0, 100_000), (0, -100_000), (0, 200_000), (0, -200_000), (125_000, 0), (125_000, 100_000), (125_000, -100_000), (250_000, 0), (250_000, 100_000), (250_000, -100_000), (0, 300_000)];
const ROW_STEP: i32 = 100_000;
const ROW_WIDER: i32 = 800_000;

fn toward(from: V2, x: f64, y: f64) -> V2 {
    V2::new(from.x + x.round() as i32, from.y + y.round() as i32)
}

pub fn beside_vias(obstacles: &mut Obstacles, signals: &[i32], reach: i32) -> Vec<(V2, bool)> {
    let own = obstacles.rules.diameter / 2;
    let mut signal_vias: Vec<(V2, i32)> = Vec::new();
    for item in &obstacles.rules.board.tracks {
        if let BoardTrack::Via(via) = item && signals.contains(&via.net) && !signal_vias.iter().any(|(at, _)| *at == via.pos) {
            signal_vias.push((via.pos, via.padstack.copper_layer(crate::pcb::layer::F_CU).shape.size.x / 2));
        }
    }
    let mut places = Vec::new();
    for (at, radius) in signal_vias {
        let farthest = radius + own + reach;
        if obstacles.has_via(at, farthest) {
            continue;
        }
        let rings = (radius + own + RING_STEP..=farthest).step_by(RING_STEP as usize);
        let spots = rings.flat_map(|ring| (0..RING_PLACES).map(move |turn| (f64::from(turn) * std::f64::consts::TAU / f64::from(RING_PLACES)).sin_cos()).map(move |(sin, cos)| toward(at, f64::from(ring) * cos, f64::from(ring) * sin)));
        let found = spots.into_iter().find(|spot| obstacles.accept(*spot));
        places.push((found.unwrap_or(at), found.is_some()));
    }
    places
}

pub fn blocked_vias(obstacles: &Obstacles, signals: &[i32], reach: i32) -> Vec<(V2, Vec<Way>)> {
    let own = obstacles.rules.diameter / 2;
    let mut blocked: Vec<(V2, Vec<Way>)> = Vec::new();
    for item in &obstacles.rules.board.tracks {
        let BoardTrack::Via(via) = item else { continue };
        let radius = via.padstack.copper_layer(crate::pcb::layer::F_CU).shape.size.x / 2;
        let farthest = radius + own + reach;
        if !signals.contains(&via.net) || blocked.iter().any(|(at, _)| *at == via.pos) || obstacles.has_via(via.pos, farthest) {
            continue;
        }
        let mut ways: Vec<Way> = Vec::new();
        for ring in (radius + own + FINE_STEP..=farthest).step_by(FINE_STEP as usize) {
            for turn in 0..FINE_PLACES {
                let (sin, cos) = (f64::from(turn) * std::f64::consts::TAU / f64::from(FINE_PLACES)).sin_cos();
                let spot = toward(via.pos, f64::from(ring) * cos, f64::from(ring) * sin);
                let Some(nets) = obstacles.in_the_way(spot) else { continue };
                if nets.len() > NETS_MOVED || nets.contains(&via.net) {
                    continue;
                }
                match ways.iter_mut().find(|way| way.nets == nets) {
                    Some(way) => way.spots += 1,
                    None => ways.push(Way { spot, nets, spots: 1 }),
                }
            }
        }
        ways.sort_by_key(|way| (way.nets.len(), std::cmp::Reverse(way.spots)));
        ways.truncate(WAYS_TRIED);
        blocked.push((via.pos, ways));
    }
    blocked.sort_by_key(|(_, ways)| (ways.first().map(|way| way.nets.len()), std::cmp::Reverse(ways.iter().map(|way| way.spots).sum::<usize>())));
    blocked
}

pub fn beside_tracks(obstacles: &mut Obstacles, signals: &[i32], gap: i32, spacing: i32) -> Vec<(V2, bool)> {
    let own = obstacles.rules.diameter / 2;
    let outer = |layer: PcbLayerId| layer == crate::pcb::layer::F_CU || layer == crate::pcb::layer::B_CU;
    let mut lines = Vec::new();
    for item in &obstacles.rules.board.tracks {
        if let BoardTrack::Track(track) = item && signals.contains(&track.net) && outer(track.layer) {
            let middle = track.mid.unwrap_or(track.end);
            lines.extend([(track.start, middle, track.width / 2), (middle, track.end, track.width / 2)].into_iter().filter(|(a, b, _)| a != b));
        }
    }
    let along = spacing / 2 / ROW_STEP;
    let wider: Vec<(i32, i32)> = (0..=ROW_WIDER / ROW_STEP).flat_map(|out| (0..=along).flat_map(move |on| [(out * ROW_STEP, on * ROW_STEP), (out * ROW_STEP, -on * ROW_STEP)])).collect();
    let mut places = Vec::new();
    for (start, end, half) in lines {
        let length = between(start, end);
        let (x, y) = (f64::from(end.x - start.x) / length, f64::from(end.y - start.y) / length);
        for side in [1.0, -1.0] {
            for step in 0..=(length / f64::from(spacing)) as i32 {
                let spot = |(out, on): (i32, i32)| {
                    let (out, on) = (side * f64::from(half + gap + own + out), f64::from(step * spacing + on));
                    toward(start, x * on - y * out, y * on + x * out)
                };
                if obstacles.has_via(spot(ROW_SHIFTS[0]), spacing / 2) {
                    continue;
                }
                let found = ROW_SHIFTS.into_iter().chain(wider.iter().copied()).map(spot).find(|spot| obstacles.accept(*spot));
                places.push((found.unwrap_or(spot(ROW_SHIFTS[0])), found.is_some()));
            }
        }
    }
    places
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
        for &[enter, leave] in crossings.as_chunks().0 {
            let mut x = left + ((enter - left as f64) / step as f64).ceil() as i64 * step;
            while x as f64 <= leave {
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
