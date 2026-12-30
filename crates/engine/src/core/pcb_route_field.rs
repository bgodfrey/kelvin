use std::cmp::Reverse;
use std::collections::HashSet;

use crate::pcb::layer_direction::{Pace, Tolls, TrackDirections};
use crate::geom::seg::Seg;
use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::geom::vector2d::V2L;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::track::BoardTrack;
use crate::router::pns_kicad_iface::BoardChange;
use crate::router::pns_item::NetHandle;
use crate::router::router_tool::{FieldProbe, RouterTool};

use super::job::Job;
use super::pcb_route_connect::STOPPED;
use super::pcb_route_limits::{apart, replaced, written};

mod grid;
mod levels;
mod memo;
mod open;
mod reach;
mod stamp;
mod store;

use grid::{Grid, Window};
use levels::Levels;
use memo::{Memo, Read, Record, Seed, trace};
use open::{Entry, Open};
pub(super) use stamp::stamp;
use store::Key;
pub(super) use store::TileStore;

pub(super) const PITCH: i32 = 50_000;
const REFINE: [i32; 5] = [6_000, 600, 60, 6, 1];
pub(super) const TILE: i32 = 32;
const CELLS: usize = (TILE * TILE) as usize;
pub(super) const CAP: i32 = 60_000;
const STEP: u32 = 100;
const DIAGONAL: u32 = 141;
const TURN: u32 = 80;
const SHARP: u32 = 500;
const MAYBE: u32 = 600;
const VIA_NEAR_END: i32 = 200_000;
const REACH: i32 = 12_000_000;
const WIDEST_REACH: i32 = 4 * REACH;
const BUDGET: usize = 3_000_000;
const SEALED_CAP: usize = 1 << 16;
const EFFORTS: [(u32, usize); 2] = [(4, BUDGET), (12, 10 * BUDGET)];
const DIRECTED_EFFORTS: [(u32, usize); 2] = [(4, BUDGET), (5, 10 * BUDGET)];
const DX: [i32; 8] = [1, 1, 0, -1, -1, -1, 0, 1];
const DY: [i32; 8] = [0, 1, 1, 1, 0, -1, -1, -1];
const START: u8 = 255;
const UNSEEN: u8 = 254;
const UNKNOWN: u8 = 2;

#[derive(Clone, Copy, Default)]
pub(super) struct Experiment {
    pub(super) direction: u32,
    pub(super) turns: u32,
    pub(super) shove_first: bool,
    pub(super) force_rebuild: bool,
}

impl Experiment {
    fn direction_cost(self, layer: PcbLayerId, step: u8) -> u32 {
        if self.direction == 0 || step % 2 != 0 {
            return 0;
        }
        let vertical = layer == crate::pcb::layer::B_CU || layer.0 > 2 && layer.0 % 4 == 0;
        if vertical == (DX[step as usize] == 0) { 0 } else { self.direction }
    }
}

pub(super) struct Request<'r> {
    pub(super) keepouts: Option<&'r std::sync::Arc<super::pcb_route_auto::dfm::keepouts::Keepouts>>,
    pub(super) experiment: Experiment,
    pub(super) directions: Option<&'r TrackDirections>,
    pub(super) plane: Option<super::pcb_route_auto::planes::Penalty<'r>>,
    pub(super) no_via: &'r dyn Fn(V2) -> bool,
    pub(super) net: NetHandle,
    pub(super) partner: Option<NetHandle>,
    pub(super) from: V2,
    pub(super) to: V2,
    pub(super) source: Vec<PcbLayerId>,
    pub(super) target: Vec<PcbLayerId>,
    pub(super) layers: Vec<PcbLayerId>,
    pub(super) width: i32,
    pub(super) diameter: i32,
    pub(super) drill: i32,
    pub(super) vias: bool,
    pub(super) via_cost: i64,
    pub(super) retry_max: Option<i64>,
    pub(super) at_end: &'r dyn Fn(V2) -> bool,
    pub(super) own: Option<Own<'r>>,
    pub(super) area: Option<&'r dyn Fn(PcbLayerId, V2) -> Fit>,
    pub(super) allows: Option<&'r dyn Fn(Option<PcbLayerId>, V2) -> bool>,
    pub(super) bias: Option<&'r Bias>,
    pub(super) guard: Option<&'r super::pcb_route_intent::Guard>,
    pub(super) job: &'r Job,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Fit {
    pub(super) width: i32,
    pub(super) diameter: i32,
    pub(super) drill: i32,
    pub(super) via: (i32, i32),
}

pub(super) struct Own<'r> {
    free: &'r dyn Fn(V2) -> bool,
    ends: OwnEnds,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct OwnEnds {
    gap: i32,
    ends: [V2; 2],
    near: i64,
    pads: [Option<ItemRef>; 2],
}

impl OwnEnds {
    pub(super) fn of(board: &Board, kept: &[BoardChange], net: i32, ends: [V2; 2], pads: [Option<ItemRef>; 2], gap: i32, width: i32, floor: i64) -> Option<OwnEnds> {
        let gone: HashSet<Kiid> = kept.iter().filter_map(replaced).collect();
        let widest = board
            .tracks
            .iter()
            .filter(|track| !gone.contains(&track.uuid()))
            .chain(kept.iter().filter_map(written))
            .filter(|track| track.net() == net)
            .map(|track| match track {
                BoardTrack::Track(track) => track.width,
                BoardTrack::Via(via) => via.width(via.top_layer()),
            })
            .max()?;
        let near = floor.max(i64::from(gap + width / 2 + widest / 2));
        Some(OwnEnds { gap, ends, near, pads })
    }

    pub(super) fn free(&self, at: V2) -> bool {
        self.ends.iter().any(|&end| apart(at, end) <= self.near as f64)
    }

    pub(super) fn probe<'r>(&self, free: &'r dyn Fn(V2) -> bool) -> Own<'r> {
        Own { free, ends: *self }
    }
}

const UNCOUPLED: u32 = 100;
const LOOSE: u32 = 30;
const IN_NECK: u32 = 800;
const VIA_IN_NECK: u32 = 8_000;
const NECK_MARGIN: i32 = 50_000;

#[derive(Debug, Clone, Default)]
pub(super) struct Bias {
    pub(super) partner: Vec<(Option<PcbLayerId>, Seg)>,
    pub(super) necks: Vec<(Option<PcbLayerId>, V2)>,
    pub(super) pitch: i32,
}

fn within(a: V2, b: V2, reach: i32) -> bool {
    i64::from(a.x - b.x).pow(2) + i64::from(a.y - b.y).pow(2) < i64::from(reach).pow(2)
}

impl Bias {
    fn track(&self, layer: PcbLayerId, at: V2, width: i32, diameter: i32) -> u32 {
        let gap = self.pitch - width + NECK_MARGIN;
        let necks = self.necks.iter().filter(|&&(on, neck)| match on {
            Some(on) => on == layer && within(at, neck, width + gap),
            None => within(at, neck, (diameter + width) / 2 + gap),
        });
        let necks = IN_NECK * necks.count() as u32;
        if self.partner.is_empty() {
            return necks;
        }
        let pitch = i64::from(self.pitch);
        let beside = self.partner.iter().filter(|(on, _)| on.is_none_or(|on| on == layer));
        let closest = beside.map(|(_, seg)| seg.squared_distance(at)).min().unwrap_or(i64::MAX);
        necks + if closest <= (pitch * 3 / 2).pow(2) { 0 } else if closest <= (pitch * 2).pow(2) { LOOSE } else { UNCOUPLED }
    }

    fn via(&self, at: V2, width: i32, diameter: i32) -> u32 {
        let gap = self.pitch - width + NECK_MARGIN;
        let necks = self.necks.iter().filter(|&&(on, neck)| within(at, neck, if on.is_some() { (diameter + width) / 2 + gap } else { diameter + gap }));
        VIA_IN_NECK * necks.count() as u32
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct Closed {
    layer: Option<u8>,
    x: i32,
    y: i32,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Pinch {
    pub(super) cell: Closed,
    pub(super) neck: Neck,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Waypoint {
    pub(super) at: V2,
    pub(super) via_to: Option<PcbLayerId>,
    pub(super) via_size: Option<(i32, i32)>,
    pub(super) width: Option<i32>,
}

#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Work {
    pub(super) expanded: usize,
    pub(super) tiles: usize,
    pub(super) obstacles: usize,
    pub(super) stamped: usize,
    pub(super) stamp_ns: u64,
    pub(super) search_ns: u64,
    pub(super) rule_border_tiles: usize,
    pub(super) tile_hits: usize,
    pub(super) tile_misses: usize,
}

impl Work {
    pub(super) fn add(&mut self, other: Work) {
        self.expanded += other.expanded;
        self.tiles += other.tiles;
        self.obstacles += other.obstacles;
        self.stamped += other.stamped;
        self.stamp_ns += other.stamp_ns;
        self.search_ns += other.search_ns;
        self.rule_border_tiles += other.rule_border_tiles;
        self.tile_hits += other.tile_hits;
        self.tile_misses += other.tile_misses;
    }
}

#[derive(Debug)]
pub(super) struct Found {
    pub(super) start_layer: PcbLayerId,
    pub(super) points: Vec<Waypoint>,
    pub(super) vias: usize,
    pub(super) tight: usize,
    pub(super) pinches: Vec<Pinch>,
    pub(super) band: Vec<Closed>,
    pub(super) work: Work,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Blocker {
    pub(super) uuid: Option<crate::kiid::Kiid>,
    pub(super) net: i32,
    pub(super) gap: i32,
    pub(super) needed: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Neck {
    pub(super) slack: i32,
    pub(super) at: V2,
    pub(super) layer: Option<PcbLayerId>,
    pub(super) proven: bool,
    pub(super) blocker: Option<Blocker>,
}

#[derive(Debug)]
pub(super) struct Blocked {
    pub(super) reason: String,
    pub(super) neck: Option<Neck>,
    pub(super) spent: bool,
    pub(super) window: bool,
    pub(super) cancelled: bool,
    pub(super) work: Work,
}

impl Blocked {
    fn stopped(work: Work) -> Blocked {
        Blocked { reason: STOPPED.to_string(), neck: None, spent: false, window: false, cancelled: true, work }
    }
}

#[derive(Clone, Copy)]
struct Cell {
    slack: i32,
    cost: u32,
    from: u8,
}


struct Field<'t> {
    tool: &'t mut RouterTool,
    request: &'t Request<'t>,
    pitch: i32,
    tiles: Vec<Box<[Cell]>>,
    track_grid: Grid,
    via_grid: Grid,
    via_tiles: Vec<Box<[i32]>>,
    allowed_grid: Grid,
    allowed_tiles: Vec<Box<[u8]>>,
    closed: &'t [Closed],
    store: &'t mut TileStore,
    clearance: i32,
    reuse: bool,
    counted: bool,
    reads: Vec<Read>,
    asked: Vec<(i32, i32, usize)>,
    work: Work,
}

impl<'t> Field<'t> {
    fn new(tool: &'t mut RouterTool, request: &'t Request<'t>, closed: &'t [Closed], store: &'t mut TileStore, (pitch, window, (reuse, counted), clearance): (i32, Window, (bool, bool), i32)) -> Field<'t> {
        Field { clearance, tool, request, pitch, tiles: Vec::new(), track_grid: Grid::new(window, request.layers.len()), via_grid: Grid::new(window, 1), via_tiles: Vec::new(), allowed_grid: Grid::new(window, 1), allowed_tiles: Vec::new(), closed, store, reuse, counted, reads: Vec::new(), asked: Vec::new(), work: Work::default() }
    }

    fn corner(&self, tx: i32, ty: i32) -> V2 {
        V2::new(self.request.from.x + tx * TILE * self.pitch, self.request.from.y + ty * TILE * self.pitch)
    }

    fn raster(&mut self, probe: FieldProbe, corner: V2, pitch: i32, reach: i32) -> Box<[i32]> {
        let half = TILE * pitch / 2;
        let radius = (f64::from(half) * std::f64::consts::SQRT_2).ceil() as i32 + reach + CAP;
        let mut cells = vec![CAP; CELLS].into_boxed_slice();
        let (mut obstacles, mut stamped) = (0, 0);
        let started = std::time::Instant::now();
        let centre = V2::new(corner.x + half, corner.y + half);
        self.tool.visit_obstacles(self.request.net, self.request.partner, None, probe, centre, radius, &mut |shape, reach, _| {
            obstacles += 1;
            stamped += stamp(&mut cells, corner, pitch, &shape, reach);
        });
        if let Some(own) = &self.request.own {
            let mut mine = vec![CAP; CELLS];
            self.tool.visit_obstacles(self.request.net, None, Some(own.ends.gap), probe, centre, radius, &mut |shape, reach, _| {
                obstacles += 1;
                stamped += stamp(&mut mine, corner, pitch, &shape, reach);
            });
            for (index, (cell, slack)) in cells.iter_mut().zip(mine).enumerate() {
                if slack < *cell && !(own.free)(V2::new(corner.x + index as i32 % TILE * pitch, corner.y + index as i32 / TILE * pitch)) {
                    *cell = slack;
                }
            }
        }
        self.work.stamp_ns += started.elapsed().as_nanos() as u64;
        self.work.tiles += 1;
        self.work.obstacles += obstacles;
        self.work.stamped += stamped;
        cells
    }

    fn board_tile(&mut self, probe: FieldProbe, tx: i32, ty: i32, reach: i32) -> Box<[i32]> {
        let corner = self.corner(tx, ty);
        if !self.reuse {
            return self.raster(probe, corner, self.pitch, reach);
        }
        let key = Key { net: self.request.net, partner: self.request.partner, probe, corner, ends: self.request.own.as_ref().map(|own| own.ends) };
        if let Some(kept) = self.store.get(&key) {
            self.work.tiles += 1;
            self.work.tile_hits += usize::from(self.counted);
            self.work.obstacles += kept.obstacles;
            self.work.stamped += kept.stamped;
            return kept.cells();
        }
        self.work.tile_misses += usize::from(self.counted);
        let Work { obstacles, stamped, .. } = self.work;
        let cells = self.raster(probe, corner, self.pitch, reach);
        let side = TILE * self.pitch;
        let mut area = Box2I::new(corner, V2L::new(side.into(), side.into()));
        area.inflate_by(reach + self.clearance + CAP);
        self.store.keep(key, area, &cells, self.work.obstacles - obstacles, self.work.stamped - stamped);
        cells
    }

    fn close(&self, cells: &mut [i32], layer: Option<u8>, tx: i32, ty: i32) {
        for closed in self.closed.iter().filter(|closed| closed.layer == layer && closed.x.div_euclid(TILE) == tx && closed.y.div_euclid(TILE) == ty) {
            cells[(closed.y.rem_euclid(TILE) * TILE + closed.x.rem_euclid(TILE)) as usize] = -CAP;
        }
    }

    fn probes(&self, tx: i32, ty: i32) -> [V2; 5] {
        let corner = self.corner(tx, ty);
        let (side, half) = ((TILE - 1) * self.pitch, TILE / 2 * self.pitch);
        [(half, half), (0, 0), (side, 0), (0, side), (side, side)].map(|(x, y)| V2::new(corner.x + x, corner.y + y))
    }

    fn fit(&self, layer: PcbLayerId, tx: i32, ty: i32) -> (Fit, bool) {
        let (width, diameter, drill) = (self.request.width, self.request.diameter, self.request.drill);
        let own = Fit { width, diameter, drill, via: (diameter, drill) };
        let Some(area) = self.request.area else { return (own, false) };
        let found = self.probes(tx, ty).map(|at| area(layer, at));
        let largest = found.into_iter().fold(found[0], |most, fit| Fit { width: most.width.max(fit.width), diameter: most.diameter.max(fit.diameter), drill: most.drill.max(fit.drill), via: (most.via.0.max(fit.via.0), most.via.1.max(fit.via.1)) });
        (largest, found.iter().any(|&fit| fit != found[0]))
    }

    fn fit_at(&self, layer: PcbLayerId, at: V2) -> Fit {
        let cell = |along: i32, from: i32| (along - from).div_euclid(self.pitch).div_euclid(TILE);
        self.fit(layer, cell(at.x, self.request.from.x), cell(at.y, self.request.from.y)).0
    }

    fn allowed_on(&self, layer: Option<PcbLayerId>, tx: i32, ty: i32) -> bool {
        self.request.allows.is_none_or(|allows| self.probes(tx, ty).into_iter().all(|at| allows(layer, at)))
    }

    fn tile(&mut self, layer: u8, tx: i32, ty: i32) -> usize {
        let place = self.track_grid.place(layer, tx, ty);
        if let Some(slot) = self.track_grid.get(place) {
            return slot;
        }
        let on = self.request.layers[layer as usize];
        let (Fit { width, .. }, mixed) = self.fit(on, tx, ty);
        self.work.rule_border_tiles += usize::from(mixed);
        let mut slack = self.board_tile(FieldProbe::Track { layer: on, width }, tx, ty, width / 2);
        self.close(&mut slack, Some(layer), tx, ty);
        if !self.allowed_on(Some(on), tx, ty) {
            slack.fill(-CAP);
        }
        self.reads.push(Read::of(Some(layer), tx, ty, &slack));
        self.tiles.push(slack.iter().map(|&slack| Cell { slack, cost: u32::MAX, from: UNSEEN }).collect());
        self.track_grid.set(place, self.tiles.len() - 1);
        self.tiles.len() - 1
    }

    fn at(&mut self, layer: u8, x: i32, y: i32) -> (usize, usize) {
        let tile = self.tile(layer, x.div_euclid(TILE), y.div_euclid(TILE));
        (tile, (y.rem_euclid(TILE) * TILE + x.rem_euclid(TILE)) as usize)
    }

    fn via_slack(&mut self, x: i32, y: i32) -> i32 {
        let (tx, ty) = (x.div_euclid(TILE), y.div_euclid(TILE));
        let place = self.via_grid.place(0, tx, ty);
        let tile = match self.via_grid.get(place) {
            Some(tile) => tile,
            None => {
                let (Fit { diameter, drill, .. }, mixed) = self.fit(self.request.layers[0], tx, ty);
                self.work.rule_border_tiles += usize::from(mixed);
                let mut slack = self.board_tile(FieldProbe::Via { diameter, drill }, tx, ty, diameter / 2);
                self.close(&mut slack, None, tx, ty);
                self.reads.push(Read::of(None, tx, ty, &slack));
                self.via_tiles.push(slack);
                self.via_grid.set(place, self.via_tiles.len() - 1);
                self.via_tiles.len() - 1
            }
        };
        self.via_tiles[tile][(y.rem_euclid(TILE) * TILE + x.rem_euclid(TILE)) as usize]
    }

    fn via_allowed(&mut self, x: i32, y: i32) -> bool {
        let place = self.allowed_grid.place(0, x.div_euclid(TILE), y.div_euclid(TILE));
        let tile = self.allowed_grid.get(place).unwrap_or_else(|| {
            self.allowed_tiles.push(vec![UNKNOWN; CELLS].into_boxed_slice());
            self.allowed_grid.set(place, self.allowed_tiles.len() - 1);
            self.asked.push((x.div_euclid(TILE), y.div_euclid(TILE), self.allowed_tiles.len() - 1));
            self.allowed_tiles.len() - 1
        });
        let slot = (y.rem_euclid(TILE) * TILE + x.rem_euclid(TILE)) as usize;
        if self.allowed_tiles[tile][slot] == UNKNOWN {
            let here = V2::new(self.request.from.x + x * self.pitch, self.request.from.y + y * self.pitch);
            let banned = (self.request.no_via)(here) || self.request.allows.is_some_and(|allows| !allows(None, here));
            self.allowed_tiles[tile][slot] = u8::from(!banned);
        }
        self.allowed_tiles[tile][slot] == 1
    }

    fn slack_at(&mut self, (probe, reach): (FieldProbe, i32), at: V2) -> i32 {
        self.raster(probe, V2::new(at.x - TILE / 2, at.y - TILE / 2), 1, reach)[(TILE / 2 * TILE + TILE / 2) as usize]
    }

    fn refine(&mut self, probes: &[(FieldProbe, i32)], at: V2) -> (i32, V2) {
        let half = self.pitch / 2;
        let (mut best, mut point) = (i32::MIN, at);
        for step in REFINE {
            let corner = V2::new(point.x - TILE / 2 * step, point.y - TILE / 2 * step);
            let mut cells = vec![CAP; CELLS].into_boxed_slice();
            for &(probe, reach) in probes {
                for (cell, slack) in cells.iter_mut().zip(self.raster(probe, corner, step, reach)) {
                    *cell = (*cell).min(slack);
                }
            }
            let key = |slack: i32, here: V2| (slack, Reverse((i64::from(here.x - at.x).pow(2) + i64::from(here.y - at.y).pow(2), here.y, here.x)));
            for (index, &slack) in cells.iter().enumerate() {
                let here = V2::new(corner.x + index as i32 % TILE * step, corner.y + index as i32 / TILE * step);
                if (here.x - at.x).abs() <= half && (here.y - at.y).abs() <= half && key(slack, here) > key(best, point) {
                    (best, point) = (slack, here);
                }
            }
            if best >= 0 {
                break;
            }
        }
        (best, point)
    }

    fn leg_slack(&mut self, layer: PcbLayerId, a: V2, b: V2) -> i32 {
        let width = self.fit_at(layer, a).width.max(self.fit_at(layer, b).width);
        let centre = V2::new((a.x + b.x) / 2, (a.y + b.y) / 2);
        let radius = (f64::from(b.x - a.x).hypot(f64::from(b.y - a.y)) / 2.0).ceil() as i32 + width / 2 + CAP;
        let mut worst = CAP;
        self.tool.visit_obstacles(self.request.net, self.request.partner, None, FieldProbe::Track { layer, width }, centre, radius, &mut |shape, reach, _| {
            let mut gap = 0;
            if shape.collide_seg(&Seg::new(a, b), reach + CAP, Some(&mut gap), None) {
                worst = worst.min(gap - reach);
            }
        });
        worst
    }

    fn bend(&mut self, layer: PcbLayerId, a: V2, b: V2) -> Option<V2> {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let diagonal = dx.abs().min(dy.abs());
        if diagonal == 0 || dx.abs() == dy.abs() {
            return None;
        }
        let step = V2::new(diagonal * dx.signum(), diagonal * dy.signum());
        let room = |field: &mut Self, corner: V2| field.leg_slack(layer, a, corner).min(field.leg_slack(layer, corner, b));
        let (early, late) = (V2::new(a.x + step.x, a.y + step.y), V2::new(b.x - step.x, b.y - step.y));
        Some(if room(self, early) >= room(self, late) { early } else { late })
    }
}

fn octile(dx: i32, dy: i32) -> u32 {
    let (dx, dy) = (dx.unsigned_abs(), dy.unsigned_abs());
    STEP * dx.max(dy) + (DIAGONAL - STEP) * dx.min(dy)
}

const NO_TURN: u32 = u32::MAX;
const TURNS: [[u32; 8]; 9] = turns();

const fn turns() -> [[u32; 8]; 9] {
    let mut table = [[0; 8]; 9];
    let mut from = 0;
    while from < 8 {
        let mut to = 0;
        while to < 8 {
            let delta = (from + 8 - to) % 8;
            let eighths = if delta > 4 { 8 - delta } else { delta };
            table[from][to] = match eighths {
                0 => 0,
                1 => TURN,
                2 => SHARP,
                _ => NO_TURN,
            };
            to += 1;
        }
        from += 1;
    }
    table
}

fn widest(field: &mut Field<'_>, goal: (i32, i32), is_target: &[bool], window: (i32, i32, i32, i32)) -> Option<Seed> {
    for cell in field.tiles.iter_mut().flat_map(|tile| tile.iter_mut()) {
        cell.cost = u32::MAX;
        cell.from = UNSEEN;
    }
    let request = field.request;
    let floor = CAP + request.width.max(request.diameter);
    let badness = |slack: i32| (floor - slack.min(CAP)).max(0) as u32;
    let mut open = Levels::default();
    let distance = |x: i32, y: i32| (x - goal.0).unsigned_abs().max((y - goal.1).unsigned_abs());
    for &layer in &request.source {
        let Some(layer) = request.layers.iter().position(|&known| known == layer) else { continue };
        let (tile, slot) = field.at(layer as u8, 0, 0);
        let cell = &mut field.tiles[tile][slot];
        let worst = badness(cell.slack);
        cell.cost = worst;
        cell.from = START;
        open.push(worst, distance(0, 0), (layer as u8, 0, 0));
    }
    let mut expanded = 0;
    let mut reached = None;
    while let Some((worst, rank, (layer, x, y))) = open.pop() {
        let steps = rank - distance(x, y);
        let (tile, slot) = field.at(layer, x, y);
        if field.tiles[tile][slot].cost != worst || field.tiles[tile][slot].from == UNSEEN {
            continue;
        }
        if (x, y) == goal && is_target[layer as usize] {
            reached = Some((layer, worst));
            break;
        }
        expanded += 1;
        if expanded > BUDGET || (expanded & 0xFFF == 0 && request.job.cancelled()) {
            return None;
        }
        let (lx, ly) = (x.rem_euclid(TILE), y.rem_euclid(TILE));
        for direction in 0..8u8 {
            let (dx, dy) = (DX[direction as usize], DY[direction as usize]);
            let (nx, ny) = (x + dx, y + dy);
            if nx < window.0 || nx > window.1 || ny < window.2 || ny > window.3 {
                continue;
            }
            let (next_tile, next_slot) = if (0..TILE).contains(&(lx + dx)) && (0..TILE).contains(&(ly + dy)) { (tile, (slot as i32 + dy * TILE + dx) as usize) } else { field.at(layer, nx, ny) };
            let next = &mut field.tiles[next_tile][next_slot];
            let next_worst = worst.max(badness(next.slack));
            if next_worst < next.cost {
                next.cost = next_worst;
                next.from = direction;
                open.push(next_worst, steps + 1 + distance(nx, ny), (layer, nx, ny));
            }
        }
        let near = VIA_NEAR_END / field.pitch;
        if request.vias && x.abs().max(y.abs()) >= near && (x - goal.0).abs().max((y - goal.1).abs()) >= near && field.via_allowed(x, y) {
            let via = badness(field.via_slack(x, y));
            for other in 0..request.layers.len() as u8 {
                if other == layer {
                    continue;
                }
                let (next_tile, next_slot) = field.at(other, x, y);
                let next = &mut field.tiles[next_tile][next_slot];
                let next_worst = worst.max(via).max(badness(next.slack));
                if next_worst < next.cost {
                    next.cost = next_worst;
                    next.from = 8 + layer;
                    open.push(next_worst, steps + 1 + distance(x, y), (other, x, y));
                }
            }
        }
    }
    let (mut layer, worst) = reached?;
    let slack = floor - worst as i32;
    let (mut x, mut y) = goal;
    let pitch = field.pitch;
    let point = |x: i32, y: i32| V2::new(request.from.x + x * pitch, request.from.y + y * pitch);
    let proven = f64::from(slack) < -f64::from(pitch) * std::f64::consts::FRAC_1_SQRT_2;
    loop {
        let (tile, slot) = field.at(layer, x, y);
        let Cell { slack: here, from, .. } = field.tiles[tile][slot];
        let on = request.layers[layer as usize];
        if badness(here) == worst || from == START {
            let width = field.fit_at(on, point(x, y)).width;
            return Some(Seed { slack, at: point(x, y), layer: Some(on), proven, probe: FieldProbe::Track { layer: on, width } });
        }
        if from >= 8 {
            if badness(field.via_slack(x, y)) == worst {
                let Fit { diameter, drill, .. } = field.fit_at(request.layers[0], point(x, y));
                return Some(Seed { slack, at: point(x, y), layer: None, proven, probe: FieldProbe::Via { diameter, drill } });
            }
            layer = from - 8;
            continue;
        }
        x -= DX[from as usize];
        y -= DY[from as usize];
    }
}

fn witness(field: &mut Field<'_>, probe: FieldProbe, at: V2) -> Option<Blocker> {
    let mut worst: Option<(i32, Blocker)> = None;
    let radius = field.request.width.max(field.request.diameter) + CAP;
    field.tool.visit_obstacle_items(field.request.net, field.request.partner, None, None, probe, at, radius, &mut |shape, reach, net, uuid| {
        let mut gap = 0;
        if shape.collide_seg(&Seg::new(at, at), reach + CAP, Some(&mut gap), None) && worst.is_none_or(|(slack, _)| gap - reach < slack) {
            worst = Some((gap - reach, Blocker { uuid, net, gap, needed: reach }));
        }
    });
    worst.map(|(_, blocker)| blocker)
}

pub(super) fn search(tool: &mut RouterTool, request: &Request<'_>, strict: bool, closed: &[Closed], store: &mut TileStore) -> Result<Found, Blocked> {
    let started = std::time::Instant::now();
    let mut before = Work::default();
    let mut reach = REACH;
    let efforts = if request.directions.is_some_and(|directions| !directions.is_empty()) { DIRECTED_EFFORTS } else { EFFORTS };
    let mut outcome = loop {
        let mut outcome = search_at(tool, request, strict, closed, store, (efforts[0], reach), false);
        let mut spent = false;
        if let Err(blocked) = &outcome {
            if blocked.spent {
                spent = true;
                before.add(blocked.work);
                outcome = search_at(tool, request, strict, closed, store, (efforts[1], reach), true);
            }
        }
        match outcome {
            Err(blocked) if blocked.window && !spent && reach < WIDEST_REACH => {
                before.add(blocked.work);
                reach *= 2;
            }
            outcome => break outcome,
        }
    };
    let work = match &mut outcome {
        Ok(found) => &mut found.work,
        Err(blocked) => &mut blocked.work,
    };
    work.add(before);
    work.search_ns = (started.elapsed().as_nanos() as u64).saturating_sub(work.stamp_ns);
    outcome
}

fn search_at(tool: &mut RouterTool, request: &Request<'_>, strict: bool, closed: &[Closed], store: &mut TileStore, ((greed, budget), reach_nm): ((u32, usize), i32), last: bool) -> Result<Found, Blocked> {
    let pitch = if request.bias.is_some() { PITCH / 2 } else { PITCH };
    let margin = PITCH / 10;
    let floor = if strict { margin } else { -(f64::from(pitch) * std::f64::consts::FRAC_1_SQRT_2) as i32 };
    let tight = |slack: i32| if slack < margin { MAYBE } else { 0 };
    let cell = |point: V2| ((f64::from(point.x - request.from.x) / f64::from(pitch)).round() as i32, (f64::from(point.y - request.from.y) / f64::from(pitch)).round() as i32);
    let goal = cell(request.to);
    let via_cost = (request.via_cost / i64::from(pitch)) as u32 * STEP;
    let near = VIA_NEAR_END / pitch;
    let layer_index = |layer: PcbLayerId| request.layers.iter().position(|&known| known == layer).map(|index| index as u8);
    let is_target: Vec<bool> = request.layers.iter().map(|layer| request.target.contains(layer)).collect();
    let mut cap = request.retry_max.map(|max| {
        let heights = request.layers.iter().map(|&layer| (i64::from(tool.copper_depth(layer)).max(0) * i64::from(STEP) / i64::from(pitch)) as u32).collect();
        cap::LengthCap::new(max, pitch, heights, &is_target, goal)
    });
    let reach = reach_nm / pitch;
    let (min_x, max_x) = (0.min(goal.0) - reach, 0.max(goal.0) + reach);
    let (min_y, max_y) = (0.min(goal.1) - reach, 0.max(goal.1) + reach);
    let layers = request.layers.len();
    let tolls: Vec<Option<Tolls>> = request.layers.iter().map(|&layer| request.directions.filter(|directions| directions.get(layer).is_some()).map(|directions| directions.tolls(layer, STEP))).collect();
    let paces: Vec<Pace> = tolls.iter().map(|tolls| Pace::new(STEP, DIAGONAL, tolls.unwrap_or_default())).collect();
    let best = paces.iter().copied().reduce(Pace::least).unwrap_or(Pace::new(STEP, DIAGONAL, [0; 8]));
    let back = if is_target.iter().filter(|&&target| target).count() == 1 { via_cost } else { 0 };
    let ahead = |greed: u32, layer: u8, x: i32, y: i32| {
        let (dx, dy) = (goal.0 - x, goal.1 - y);
        let moved = best.over(dx, dy) * greed / 4 + via_cost;
        if is_target[layer as usize] { (moved + back).min(paces[layer as usize].over(dx, dy) * greed / 4) } else { moved }
    };
    let estimate = |layer: u8, x: i32, y: i32| ahead(4, layer, x, y);

    let place = |x: i32, y: i32| V2::new(request.from.x + x * pitch, request.from.y + y * pitch);
    let biased = |layer: u8, x: i32, y: i32| request.bias.map_or(0, |bias| bias.track(request.layers[layer as usize], place(x, y), request.width, request.diameter));
    let biased_via = |x: i32, y: i32| request.bias.map_or(0, |bias| bias.via(place(x, y), request.width, request.diameter));
    let window = Window { min_x, max_x, min_y, max_y };
    let reuse = pitch == PITCH;
    let counted = reuse && tool.clearances_read_only_item_classes();
    let clearance = tool.max_clearance().max(tool.hole_to_hole_min()).max(request.own.as_ref().map_or(0, |own| own.ends.gap));
    let shape = (pitch, window, (reuse, counted), clearance);
    let key = memo::Key::of(request, strict, closed, (greed, budget), reach_nm);
    let proof = if key.as_ref().is_none_or(|key| !store.paths.holds(key)) {
        let mut probe = Field::new(tool, request, closed, store, shape);
        reach::sealed(&mut probe, window, goal, &is_target, floor, if last { usize::MAX } else { SEALED_CAP }).map(|sealed| (sealed, std::mem::take(&mut probe.reads), probe.asked()))
    } else {
        None
    };
    let mut field = Field::new(tool, request, closed, store, shape);
    let record = key.as_ref().and_then(|key| field.store.paths.take(key)).filter(|record| field.replays(&record.reads, &record.asked));
    let record = match (record, proof) {
        (Some(record), _) => record,
        (None, Some((sealed, reads, asked))) => {
            field.replays(&reads, &asked);
            Record { reads, asked, expanded: sealed.seen, cut_by_window: sealed.cut, path: None }
        }
        (None, None) => {
            let guarded = |layer: u8, x: i32, y: i32| if request.guard.is_some_and(|guard| guard.crowds(request.layers[layer as usize], place(x, y))) { STEP } else { 0 };
            let mut open = Open::default();
            let entry = |cost: u32, layer: u8, x: i32, y: i32| Entry { priority: cost + ahead(greed, layer, x, y), estimate: estimate(layer, x, y), layer, x, y };
            let mut started = false;
            for &layer in &request.source {
                let Some(layer) = layer_index(layer) else { continue };
                let (tile, slot) = field.at(layer, 0, 0);
                let cell = &mut field.tiles[tile][slot];
                if cell.slack < floor {
                    continue;
                }
                cell.cost = 0;
                cell.from = START;
                open.push(Entry { priority: estimate(layer, 0, 0), ..entry(0, layer, 0, 0) });
                started = true;
            }
            if !started {
                return Err(Blocked { reason: "the start point has no room for a track of this width on its layers".to_string(), neck: None, spent: false, window: false, cancelled: false, work: field.work });
            }

            let mut reached = None;
            let mut cut_by_window = false;
            while let Some(Entry { priority: queued, layer, x, y, .. }) = open.pop() {
                let cost = queued.saturating_sub(ahead(greed, layer, x, y));
                let (tile, slot) = field.at(layer, x, y);
                if field.tiles[tile][slot].cost != cost {
                    continue;
                }
                if (x, y) == goal && is_target[layer as usize] {
                    reached = Some(layer);
                    break;
                }
                field.work.expanded += 1;
                if field.work.expanded > budget {
                    break;
                }
                if field.work.expanded & 0xFFF == 0 && request.job.cancelled() {
                    return Err(Blocked::stopped(field.work));
                }
                let arrived = field.tiles[tile][slot].from;
                let length = cap.as_mut().map_or(0, |cap| cap.settle((layer, x, y), arrived));
                let fits = |to| cap.as_ref().is_none_or(|cap| cap.fits(length, (layer, x, y), to));
                let turns = &TURNS[usize::from(arrived.min(8))];
                let (lx, ly) = (x.rem_euclid(TILE), y.rem_euclid(TILE));
                for direction in 0..8u8 {
                    let turn = turns[usize::from(direction)];
                    if turn == NO_TURN {
                        continue;
                    }
                    let (dx, dy) = (DX[direction as usize], DY[direction as usize]);
                    let (nx, ny) = (x + dx, y + dy);
                    if !fits((layer, nx, ny)) {
                        continue;
                    }
                    if nx < min_x || nx > max_x || ny < min_y || ny > max_y {
                        cut_by_window = true;
                        continue;
                    }
                    let (next_tile, next_slot) = if (0..TILE).contains(&(lx + dx)) && (0..TILE).contains(&(ly + dy)) { (tile, (slot as i32 + dy * TILE + dx) as usize) } else { field.at(layer, nx, ny) };
                    let next = &mut field.tiles[next_tile][next_slot];
                    if next.slack < floor || next.cost <= cost + STEP {
                        continue;
                    }
                    let split = if let Some(plane) = &request.plane {
                        let Some(cost) = plane.step(request.layers[layer as usize],place(x,y),place(nx,ny)) else {continue};
                        cost * STEP
                    } else {0};
                    let axis = tolls[layer as usize].map_or_else(|| request.experiment.direction_cost(request.layers[layer as usize], direction), |tolls| tolls[usize::from(direction)]);
                    let turn = turn + turn * request.experiment.turns / 100;
                    let next_cost = cost + split + axis + if direction % 2 == 0 { STEP } else { DIAGONAL } + turn + tight(next.slack) + biased(layer, nx, ny) + guarded(layer, nx, ny);
                    if next_cost < next.cost {
                        next.cost = next_cost;
                        next.from = direction;
                        open.push(entry(next_cost, layer, nx, ny));
                    }
                }
                let far_from_ends = x.abs().max(y.abs()) >= near && (x - goal.0).abs().max((y - goal.1).abs()) >= near;
                let via_slack = if request.vias && arrived < 8 && far_from_ends { field.via_slack(x, y) } else { floor - 1 };
                if via_slack >= floor && field.via_allowed(x, y) {
                    let (tx, ty) = (x.div_euclid(TILE), y.div_euclid(TILE));
                    let under = field.track_grid.place(0, tx, ty);
                    let next_slot = (ly * TILE + lx) as usize;
                    for other in 0..layers as u8 {
                        if other == layer || !fits((other, x, y)) {
                            continue;
                        }
                        let next_tile = match field.track_grid.get(under + usize::from(other)) {
                            Some(next_tile) => next_tile,
                            None => field.tile(other, tx, ty),
                        };
                        let next = &mut field.tiles[next_tile][next_slot];
                        if next.slack < floor || next.cost <= cost + via_cost {
                            continue;
                        }
                        let split = if let Some(plane) = &request.plane {
                            let Some(cost) = plane.transition(request.layers[layer as usize], request.layers[other as usize], place(x, y)) else { continue };
                            cost * STEP
                        } else { 0 };
                        let next_cost = cost + split + via_cost + tight(via_slack) + tight(next.slack) + biased(other, x, y) + biased_via(x, y) + request.keepouts.map_or(0, |k| STEP * k.extra(place(x,y)));
                        if next_cost < next.cost {
                            next.cost = next_cost;
                            next.from = 8 + layer;
                            open.push(entry(next_cost, other, x, y));
                        }
                    }
                }
            }
            let path = reached.map(|layer| trace(&mut field, layer, goal));
            Record { reads: field.reads.clone(), asked: field.asked(), expanded: field.work.expanded, cut_by_window, path }
        }
    };
    field.work.expanded = record.expanded;
    let cut_by_window = record.cut_by_window;
    let path = record.path.clone();
    let spent = field.work.expanded > budget;
    let seed = if path.is_none() && !(spent && !last) { widest(&mut field, goal, &is_target, (min_x, max_x, min_y, max_y)) } else { None };
    if let Some(key) = key {
        field.store.paths.keep(key, record);
    }

    let Some(path) = path else {
        if spent && !last {
            return Err(Blocked { reason: String::new(), neck: None, spent, window: false, cancelled: false, work: field.work });
        }
        let neck = seed.map(|seed| {
            let blocker = witness(&mut field, seed.probe, seed.at);
            Neck { slack: seed.slack, at: seed.at, layer: seed.layer, proven: seed.proven, blocker }
        });
        let neck = neck.filter(|neck| neck.slack < 0);
        if request.job.cancelled() {
            return Err(Blocked::stopped(field.work));
        }
        let reason = match (spent, neck) {
            (_, Some(_)) => String::new(),
            (true, None) => format!("no path within {budget} cells of search"),
            (false, None) => format!("no path within {} mm of the connection", reach_nm / 1_000_000),
        };
        return Err(Blocked { reason, neck, spent, window: !spent && cut_by_window && neck.is_none_or(|neck| neck.blocker.is_none_or(|blocker| blocker.gap == 0)), cancelled: false, work: field.work });
    };

    Ok(waypoints(&mut field, &path, margin))
}

#[derive(Clone, Copy)]
struct Step {
    layer: u8,
    x: i32,
    y: i32,
    from: u8,
    slack: i32,
}

fn waypoints(field: &mut Field<'_>, path: &[Step], margin: i32) -> Found {
    let request = field.request;
    let pitch = field.pitch;
    let place = |step: &Step| V2::new(request.from.x + step.x * pitch, request.from.y + step.y * pitch);
    let short: Vec<bool> = path.iter().map(|step| step.slack < margin && !(request.at_end)(place(step))).collect();
    let mut wanted = vec![false; path.len()];
    let mut first = 0;
    while first < path.len() {
        if !short[first] {
            first += 1;
            continue;
        }
        let end = (first..path.len()).find(|&index| !short[index] || path[index].layer != path[first].layer).unwrap_or(path.len());
        let middle = first + (end - first) / 2;
        let lowest = (first..end).min_by_key(|&index| (path[index].slack, index.abs_diff(middle))).unwrap_or(first);
        for index in [first, lowest, end - 1] {
            wanted[index] = true;
        }
        first = end;
    }

    let widths: Option<Vec<i32>> = request.area.map(|_| path.iter().map(|step| field.fit(request.layers[step.layer as usize], step.x.div_euclid(TILE), step.y.div_euclid(TILE)).0.width).collect());
    let mut breaks = vec![false; path.len()];
    for (index, pair) in widths.iter().flat_map(|widths| widths.windows(2)).enumerate() {
        if path[index + 1].from < 8 && pair[0] != pair[1] {
            breaks[index + usize::from(pair[0] < pair[1])] = true;
        }
    }

    let mut laid_to = 0;
    let mut points: Vec<Waypoint> = Vec::new();
    let mut pinches: Vec<Pinch> = Vec::new();
    let mut vias = 0;
    let mut previous: Option<(V2, bool)> = None;
    for (index, step) in path.iter().enumerate().skip(usize::from(path.len() > 1)) {
        let next = path.get(index + 1);
        let via_to = next.filter(|next| next.from >= 8).map(|next| next.layer);
        let corner = match next {
            None => true,
            Some(next) => step.from < 8 && next.from < 8 && step.from != next.from,
        };
        let after_via = step.from >= 8 && via_to.is_none();
        if via_to.is_none() && !(corner || breaks[index] || (wanted[index] && !after_via)) {
            continue;
        }
        let mut at = place(step);
        let judged = !(request.at_end)(at) && (short[index] || via_to.is_some_and(|_| field.via_slack(step.x, step.y) < margin));
        if judged {
            let track = |layer: u8| {
                let (layer, at) = (request.layers[layer as usize], at);
                let width = field.fit_at(layer, at).width;
                (FieldProbe::Track { layer, width }, width / 2)
            };
            let mut probes = vec![track(step.layer)];
            if let Some(to) = via_to {
                probes.push(track(to));
                let Fit { diameter, drill, .. } = field.fit_at(request.layers[0], at);
                probes.push((FieldProbe::Via { diameter, drill }, diameter / 2));
            }
            let (slack, best) = field.refine(&probes, at);
            if slack < 0 {
                let tightest = (0..probes.len()).min_by_key(|&index| (field.slack_at(probes[index], best), (index + 1) % probes.len())).unwrap_or(0);
                let via = via_to.is_some() && tightest + 1 == probes.len();
                let on = via_to.filter(|_| tightest == 1).unwrap_or(step.layer);
                let blocker = witness(field, probes[tightest].0, best);
                let layer = (!via).then(|| request.layers[on as usize]);
                pinches.push(Pinch { cell: Closed { layer: (!via).then_some(on), x: step.x, y: step.y }, neck: Neck { slack, at: best, layer, proven: true, blocker } });
            }
            at = best;
        }
        let width = widths.as_ref().and_then(|widths| widths[laid_to + 1..=index].iter().copied().min());
        laid_to = index;
        let moved = at != place(step);
        if let Some((from, was_moved)) = previous {
            if moved || was_moved {
                if let Some(corner) = field.bend(request.layers[step.layer as usize], from, at) {
                    points.push(Waypoint { at: corner, via_to: None, via_size: None, width });
                }
            }
        }
        previous = Some((at, moved));
        vias += usize::from(via_to.is_some());
        let via_size = via_to.and(request.area).map(|_| field.fit_at(request.layers[0], place(step)).via);
        points.push(Waypoint { at, via_to: via_to.map(|layer| request.layers[layer as usize]), via_size, width });
    }
    let tight = path.iter().filter(|step| step.slack < margin).count();
    let band = path.iter().zip(&short).filter(|(_, short)| **short).map(|(step, _)| Closed { layer: Some(step.layer), x: step.x, y: step.y }).collect();
    Found { start_layer: request.layers[path[0].layer as usize], points, vias, tight, pinches, band, work: field.work }
}

#[cfg(test)]
mod tests;
mod cap;
