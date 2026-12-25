use std::collections::BTreeSet;

use crate::geom::V2;
use crate::geom::shape::ErrorLoc;
use crate::pcb::board::Board;
use crate::pcb::board_outline::board_polygon_outlines;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::item_polygons::pad_effective_polygon;
use crate::pcb::layer::{B_CU, B_MASK, F_CU, F_MASK, Lset, PcbLayerId};
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::padstack::PadShape;
use crate::pcb::track::{BoardTrack, Track, Via};
use crate::pcb::trigo::rotate_point;

use super::super::pcb_route_mesh::openings::bare_openings;
use super::super::pcb_route_spec::Beside;
use super::frame::Frame;
use super::lattice::{Block, SHUT};
use super::outline::{Bounds, Outline};
use super::problem::{Rules, Wall};

const POLYGON_ERROR: i32 = 1_000;
const NO_LAYER: u64 = 0;

pub(super) fn pad_outline(pad: &Pad, layer: PcbLayerId, frame: &Frame) -> Option<Outline> {
    let shape = &pad.padstack.copper_layer(layer).shape;
    let (half_x, half_y) = (shape.size.x / 2, shape.size.y / 2);
    let middle = pad.shape_pos(layer);
    let at = |x: i32, y: i32| frame.local(middle + rotate_point(V2::new(x, y), pad.padstack.orientation));
    match shape.shape {
        PadShape::Circle => Some(Outline::Disc { at: at(0, 0), radius: half_x }),
        PadShape::Oval => Some(rounded(half_x, half_y, half_x.min(half_y), at)),
        PadShape::RoundRect => Some(rounded(half_x, half_y, pad.padstack.round_rect_radius(layer), at)),
        _ => {
            let polygon = pad_effective_polygon(pad, layer, POLYGON_ERROR, ErrorLoc::Outside);
            let widest = (0..polygon.outline_count()).max_by_key(|&index| polygon.coutline(index).point_count())?;
            let points: Vec<V2> = polygon.coutline(widest).cpoints().iter().map(|&at| frame.local(at)).collect();
            (points.len() > 2).then_some(Outline::Polygon { points, radius: 0 })
        }
    }
}

fn rounded(half_x: i32, half_y: i32, radius: i32, at: impl Fn(i32, i32) -> V2) -> Outline {
    let (x, y) = (half_x - radius, half_y - radius);
    match (x <= 0, y <= 0) {
        (true, true) => Outline::Disc { at: at(0, 0), radius },
        (true, false) => Outline::Capsule { a: at(0, -y), b: at(0, y), radius },
        (false, true) => Outline::Capsule { a: at(-x, 0), b: at(x, 0), radius },
        (false, false) => Outline::Polygon { points: vec![at(-x, -y), at(x, -y), at(x, y), at(-x, y)], radius },
    }
}

pub(in crate::core) struct Near {
    pub(in crate::core) net: i32,
    pub(in crate::core) at: V2,
    pub(in crate::core) beside: Beside,
    pub(in crate::core) layers: u64,
}

pub(in crate::core) struct Walls<'a> {
    board: &'a Board,
    design: &'a BoardDesignSettings,
    frame: Frame,
    area: Bounds,
    layers: &'a [PcbLayerId],
    rules: Rules,
    found: Vec<Wall>,
}

impl<'a> Walls<'a> {
    pub(in crate::core) fn new(board: &'a Board, design: &'a BoardDesignSettings, frame: Frame, area: Bounds, layers: &'a [PcbLayerId], rules: Rules) -> Walls<'a> {
        Walls { board, design, frame, area, layers, rules, found: Vec::new() }
    }

    pub(in crate::core) fn collect(mut self, own: impl Fn(usize, usize) -> bool, mut gap: impl FnMut(Near) -> i32) -> Vec<Wall> {
        for (footprint, owner) in self.board.footprints.iter().enumerate() {
            for (index, pad) in owner.pads.iter().enumerate() {
                if !own(footprint, index) {
                    self.pad(pad, Beside::Pad { footprint: footprint as u32, pad: index as u32 }, &mut gap);
                }
            }
        }
        for track in self.board.tracks.iter() {
            match track {
                BoardTrack::Track(track) => self.track(track, &mut gap),
                BoardTrack::Via(via) => self.via(via, &mut gap),
            }
        }
        self.teardrops(&mut gap);
        self.openings();
        self.keepouts();
        self.edges();
        self.found
    }

    fn mask(&self, layers: Lset) -> u64 {
        self.layers.iter().enumerate().filter(|(_, layer)| layers.contains(**layer)).map(|(index, _)| 1 << index).sum()
    }

    fn all(&self) -> u64 {
        (1 << self.layers.len()) - 1
    }

    fn add(&mut self, layers: u64, vias: bool, outline: Outline, net: i32, gap: i32) {
        if outline.bounds().grown(gap).meets(self.area) {
            self.found.push(Wall { layers, vias, block: Block { outline, net: if net > 0 { net } else { SHUT }, gap } });
        }
    }

    fn is_far(&self, at: V2, reach: i32) -> bool {
        !self.area.grown(reach).holds(self.frame.local(at))
    }

    fn hole(&mut self, a: V2, b: V2, radius: i32, net: i32) {
        let outline = Outline::Capsule { a: self.frame.local(a), b: self.frame.local(b), radius };
        self.add(self.all(), true, outline.clone(), net, self.design.hole_clearance);
        let ring = (self.rules.via - self.rules.drill) / 2;
        self.add(NO_LAYER, true, outline, SHUT, self.rules.hole_gap - ring);
    }

    fn pad(&mut self, pad: &Pad, beside: Beside, gap: &mut impl FnMut(Near) -> i32) {
        let copper = pad.padstack.layer_set.and(self.board.enabled_layers).copper_only();
        let size = copper.cu_stack().iter().map(|&layer| pad.size(layer)).fold(pad.padstack.drill.size, |most, size| V2::new(most.x.max(size.x), most.y.max(size.y)));
        if self.is_far(pad.pos, size.x.saturating_add(size.y).saturating_mul(2)) {
            return;
        }
        let gap = gap(Near { net: pad.net, at: pad.pos, beside, layers: self.mask(copper) });
        let holds = pad.attribute != PadAttrib::Npth;
        let mut shapes: Vec<(Outline, u64)> = Vec::new();
        for layer in copper.cu_stack().into_iter().filter(|_| holds) {
            let Some(outline) = pad_outline(pad, layer, &self.frame) else { continue };
            let mask = self.mask(Lset::of(&[layer]));
            match shapes.iter_mut().find(|(known, _)| *known == outline) {
                Some((_, layers)) => *layers |= mask,
                None => shapes.push((outline, mask)),
            }
        }
        for (outline, mask) in shapes {
            self.add(mask, true, outline, pad.net, gap);
        }
        if pad.padstack.drill.size.x > 0 {
            let hole = pad.effective_hole_shape();
            self.hole(hole.get_start(), hole.get_end(), hole.width() / 2, if holds { pad.net } else { SHUT });
        }
    }

    fn track(&mut self, track: &Track, gap: &mut impl FnMut(Near) -> i32) {
        let points: Vec<V2> = [Some(track.start), track.mid, Some(track.end)].into_iter().flatten().collect();
        for pair in points.windows(2) {
            let outline = Outline::Capsule { a: self.frame.local(pair[0]), b: self.frame.local(pair[1]), radius: track.width / 2 };
            if outline.bounds().grown(self.rules.clearance).meets(self.area) {
                let layers = self.mask(Lset::of(&[track.layer]));
                self.add(layers, true, outline, track.net, gap(Near { net: track.net, at: track.start, beside: Beside::Track, layers }));
            }
        }
    }

    fn via(&mut self, via: &Via, gap: &mut impl FnMut(Near) -> i32) {
        if self.is_far(via.pos, 2_000_000) {
            return;
        }
        let layers = via.layer_set(self.board.copper_layer_count, false, false).copper_only();
        let gap = gap(Near { net: via.net, at: via.pos, beside: Beside::Via, layers: self.mask(layers) });
        for layer in layers.cu_stack() {
            let outline = Outline::Disc { at: self.frame.local(via.pos), radius: via.width(layer) / 2 };
            self.add(self.mask(Lset::of(&[layer])), true, outline, via.net, gap);
        }
        self.hole(via.pos, via.pos, via.padstack.drill.size.x / 2, via.net);
    }

    fn teardrops(&mut self, gap: &mut impl FnMut(Near) -> i32) {
        for zone in self.board.zones.iter().filter(|zone| zone.is_teardrop_area()) {
            if let Some(outline) = zone.outline.first() {
                let points = outline.points.iter().map(|&at| self.frame.local(at)).collect();
                let layers = self.mask(zone.layers);
                self.add(layers, true, Outline::Polygon { points, radius: 0 }, zone.net, gap(Near { net: zone.net, at: outline.points[0], beside: Beside::Track, layers }));
            }
        }
    }

    fn openings(&mut self) {
        for (mask, copper) in [(F_MASK, F_CU), (B_MASK, B_CU)] {
            let open = bare_openings(self.board, mask, copper, 0);
            let pads: Vec<&Pad> = self.board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.is_on_layer(copper)).collect();
            for index in 0..open.outline_count() {
                let nets: BTreeSet<i32> = pads.iter().filter(|pad| open.contains(pad.pos, index, 0, false)).map(|pad| pad.net).collect();
                if nets.len() > 1 {
                    continue;
                }
                let net = nets.first().copied().unwrap_or(SHUT);
                let points = open.coutline(index).cpoints().iter().map(|&at| self.frame.local(at)).collect();
                self.add(self.mask(Lset::of(&[copper])), true, Outline::Polygon { points, radius: 0 }, net, self.design.solder_mask_min_width);
            }
        }
    }

    fn keepouts(&mut self) {
        let board = self.board;
        let zones = board.zones.iter().map(|zone| &**zone).chain(board.footprints.iter().flat_map(|footprint| footprint.zones.iter()));
        for zone in zones.filter(|zone| zone.is_rule_area && (zone.do_not_allow_tracks || zone.do_not_allow_vias)) {
            let layers = if zone.do_not_allow_tracks { self.mask(zone.layers) } else { NO_LAYER };
            if let Some(outline) = zone.outline.first() {
                let points = outline.points.iter().map(|&at| self.frame.local(at)).collect();
                self.add(layers, zone.do_not_allow_vias, Outline::Polygon { points, radius: 0 }, SHUT, 0);
            }
        }
    }

    fn edges(&mut self) {
        let (_, outlines) = board_polygon_outlines(self.board, true);
        for index in 0..outlines.outline_count() {
            let holes = (0..outlines.hole_count(index)).map(|hole| outlines.chole(index, hole));
            for chain in std::iter::once(outlines.coutline(index)).chain(holes) {
                let points = chain.cpoints();
                for (&a, &b) in points.iter().zip(points.iter().cycle().skip(1)) {
                    let outline = Outline::Capsule { a: self.frame.local(a), b: self.frame.local(b), radius: 0 };
                    self.add(self.all(), true, outline, SHUT, self.design.copper_edge_clearance);
                }
            }
        }
    }
}
