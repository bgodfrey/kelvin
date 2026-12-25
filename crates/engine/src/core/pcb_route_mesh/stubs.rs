use std::collections::BTreeMap;
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

use crate::geom::V2;
use crate::geom::seg::Seg;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::router::pns_kicad_iface::net_handle;
use crate::router::router_tool::{FieldProbe, RouterTool};

use super::super::job::Job;
use super::super::pcb_route_auto::{PAD_ERROR, layers_of};
use super::couples::Tip;
use super::halo::Piece;
use super::lattice::Lattice;
use super::search::STEP;
use super::style::Style;
use super::walls::{OPEN, SHUT, Walls};

const BEYOND: i32 = 3_000_000;
const LONGER: usize = 6;
const TIP_REACH: i32 = 1_500_000;
const TIP_TURNS: [f64; 5] = [0.0, FRAC_PI_4, -FRAC_PI_4, FRAC_PI_2, -FRAC_PI_2];

#[derive(Clone)]
pub(super) struct Stub {
    pub(super) item: ItemRef,
    pub(super) layer: usize,
    pub(super) node: u32,
    pub(super) points: Vec<V2>,
    pub(super) thin: bool,
    pub(super) beside: Vec<[u32; 2]>,
    pub(super) cost: u32,
}

impl Stub {
    pub(super) fn tip(&self) -> Option<V2> {
        matches!(self.item, ItemRef::Track(_)).then_some(self.points[0])
    }

    pub(super) fn pieces(&self, lattice: &Lattice) -> impl Iterator<Item = Piece> + '_ {
        let spots: Vec<(f64, f64)> = self.points.iter().map(|&at| lattice.exact(at)).collect();
        (1..spots.len()).map(move |end| Piece::Track { layer: self.layer, a: spots[end - 1], b: spots[end], thin: self.thin })
    }
}

pub(super) struct Surveyor<'a> {
    pub(super) lattice: &'a Lattice,
    pub(super) board: &'a Board,
    pub(super) tips: BTreeMap<i32, Vec<Tip>>,
    pub(super) job: &'a Job,
}

struct Ray {
    net: i32,
    from: V2,
    item: ItemRef,
    layer: usize,
    toward: (f64, f64),
}

impl Surveyor<'_> {
    pub(super) fn stubs(&self, tool: &mut RouterTool, net: i32, style: &Style, walls: &Walls) -> Vec<Stub> {
        let board = self.board;
        let mut stubs = Vec::new();
        for (footprint, part) in board.footprints.iter().enumerate() {
            for (index, pad) in part.pads.iter().enumerate().filter(|(_, pad)| pad.net == net && pad.hit_test(pad.pos, 0, PAD_ERROR)) {
                let item = ItemRef::Pad { footprint: footprint as u32, pad: index as u32 };
                let turn = pad.padstack.orientation.as_radians();
                let (sin, cos) = turn.sin_cos();
                let length = pad.bounding_radius(PAD_ERROR) + BEYOND;
                for layer in layers_of(board, item).into_iter().filter_map(|layer| self.lattice.layer_index(layer)) {
                    if self.job.cancelled() {
                        return stubs;
                    }
                    let rays = [(cos, -sin), (-cos, sin), (sin, cos), (-sin, -cos)].map(|toward| Ray { net, from: pad.pos, item, layer, toward });
                    self.fan(tool, &rays, length, style, walls, &mut stubs);
                }
            }
        }
        for tip in self.tips.get(&net).into_iter().flatten() {
            let Some(layer) = self.lattice.layer_index(tip.layer) else { continue };
            let ahead = f64::from(tip.at.y - tip.back.y).atan2(f64::from(tip.at.x - tip.back.x));
            let rays = TIP_TURNS.map(|turn| {
                let (sin, cos) = (ahead + turn).sin_cos();
                Ray { net, from: tip.at, item: tip.item, layer, toward: (cos, sin) }
            });
            self.fan(tool, &rays, TIP_REACH, style, walls, &mut stubs);
        }
        stubs
    }

    fn fan(&self, tool: &mut RouterTool, rays: &[Ray], length: i32, style: &Style, walls: &Walls, stubs: &mut Vec<Stub>) {
        let mut clear = None;
        for (side, ray) in rays.iter().enumerate() {
            self.along(ray, length, style, walls, &mut || clear.get_or_insert_with(|| self.clear(tool, rays, length, style))[side], stubs);
        }
    }

    fn along(&self, ray: &Ray, length: i32, style: &Style, walls: &Walls, clear: &mut dyn FnMut() -> [f64; 2], stubs: &mut Vec<Stub>) {
        let lattice = self.lattice;
        let net = u16::try_from(ray.net).unwrap_or(SHUT);
        let free = |node: u32| [OPEN, net].contains(&walls.narrowest()[node as usize]);
        let mut more = 0;
        let mut was_open = matches!(ray.item, ItemRef::Pad { .. });
        for step in 0..=length / lattice.pitch {
            let along = f64::from(step * lattice.pitch);
            let ends = ray.beside(lattice, ray.at(along));
            let is_open = free(ends[0]);
            more = if !is_open { 0 } else if was_open { more - more.min(1) } else { LONGER };
            if more > 0 {
                let clear = clear();
                let found = [false, true].into_iter().filter(|&thin| !thin || style.necks()).find(|&thin| clear[usize::from(thin)] >= along);
                let Some(thin) = found else { return };
                stubs.push(ray.stub(lattice, along, thin, ends[0]));
                if ends[1] != ends[0] && lattice.at(ends[0]) != ray.at(along) && free(ends[1]) {
                    stubs.push(ray.stub(lattice, along, thin, ends[1]));
                }
            }
            was_open = is_open;
        }
    }

    fn clear(&self, tool: &mut RouterTool, rays: &[Ray], length: i32, style: &Style) -> Vec<[f64; 2]> {
        let Ray { net, from, layer, .. } = rays[0];
        let probe = FieldProbe::Track { layer: self.lattice.layers[layer], width: style.width[layer] };
        let thinner = style.width[layer] / 2 - style.neck[layer] / 2;
        let mut free = vec![[f64::from(length); 2]; rays.len()];
        tool.visit_obstacle_items(net_handle(net), None, None, None, probe, from, length, &mut |shape, reach, _, _| {
            for (ray, free) in rays.iter().zip(&mut free) {
                for (free, reach) in free.iter_mut().zip([reach, reach - thinner]) {
                    let hits = |along: f64| shape.collide_seg(&Seg::new(from, ray.at(along)), reach, None, None);
                    if !hits(*free) {
                        continue;
                    }
                    let (mut low, mut high) = (0.0, *free);
                    while high - low > 1_000.0 {
                        let middle = (low + high) / 2.0;
                        if hits(middle) { high = middle } else { low = middle }
                    }
                    *free = low;
                }
            }
        });
        free
    }
}

impl Ray {
    fn at(&self, along: f64) -> V2 {
        V2::new(self.from.x + (self.toward.0 * along).round() as i32, self.from.y + (self.toward.1 * along).round() as i32)
    }

    fn stub(&self, lattice: &Lattice, along: f64, thin: bool, node: u32) -> Stub {
        let end = lattice.at(node);
        let (dx, dy) = (f64::from(end.x - self.from.x), f64::from(end.y - self.from.y));
        let ahead = dx * self.toward.0 + dy * self.toward.1;
        let aside = (dx * self.toward.1 - dy * self.toward.0).abs();
        let mut points = vec![self.from, self.at((ahead - aside).max(0.0)), end];
        points.dedup();
        let steps = (along / f64::from(lattice.pitch)) as i32;
        let beside = (0..=steps).map(|step| self.beside(lattice, self.at(f64::from(step * lattice.pitch)))).collect();
        Stub { item: self.item, layer: self.layer, node, points, thin, beside, cost: steps as u32 * STEP + aside as u32 / (lattice.pitch as u32 / STEP) }
    }

    fn beside(&self, lattice: &Lattice, at: V2) -> [u32; 2] {
        let (x, y) = lattice.nearest(at);
        let spot = lattice.place(x, y);
        let side = |along: i32, from: i32| if along >= from { 1 } else { -1 };
        let (ox, oy) = if self.toward.0.abs() > self.toward.1.abs() { (x, y + side(at.y, spot.y)) } else { (x + side(at.x, spot.x), y) };
        let first = lattice.node(self.layer, x, y);
        [first, if lattice.holds(ox, oy) { lattice.node(self.layer, ox, oy) } else { first }]
    }
}
