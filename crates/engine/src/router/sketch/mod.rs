// Port of Backplane KiCad bp.17.3 pcbnew/router/pns_sketch_router.h and pns_sketch_router.cpp (SKETCH_ROUTER::Route
// and routePass).

mod attempts;
mod board;
mod bundles;
mod commit;
mod connection;
mod corridor;
mod exits;
mod field;
mod geometry;
mod lanes;
mod queue;
pub mod route_board;
mod search;

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use crate::geom::box2::Box2I;
use crate::geom::direction45::CornerMode;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::vector2d::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::footprint::Footprint;
use crate::pcb::layer::B_CU;
use crate::pcb::pad::Pad;

use super::pns_item::{ItemId, NetHandle};
use super::pns_node::{NodeId, World};
use super::pns_router::RouterIface;
use super::pns_sizes_settings::SizesSettings;
use super::pns_via::ViaType;

use field::SketchField;
use geometry::step;
use lanes::exit_tip;

pub use board::{board_conventions, collect_connections, routable_layers};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Connection {
    pub start: ItemId,
    pub start_pos: V2,
    pub end: ItemId,
    pub end_pos: V2,
    pub net: NetHandle,
}

impl Connection {
    fn turned(&self) -> Connection {
        Connection { start: self.end, start_pos: self.end_pos, end: self.start, end_pos: self.start_pos, net: self.net }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SketchExit {
    pub dir: u8,
    pub length: i32,
    pub penalty: i32,
    pub min_length: i32,
}

impl SketchExit {
    fn min_length(&self) -> i32 {
        if self.min_length > 0 { self.min_length.min(self.length) } else { self.length }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SketchViaKind {
    pub via_type: ViaType,
    pub layers: (i32, i32),
    pub diameter: i32,
    pub drill: i32,
    pub cost: f64,
    pub in_pad: bool,
    pub like: Option<Kiid>,
}

pub type ViaAllowed<'a> = Box<dyn Fn(&SketchViaKind, NetHandle, V2) -> bool + 'a>;
pub type ProgressCallback<'a> = Box<dyn FnMut(usize, usize) -> bool + Send + 'a>;

pub struct SketchOptions<'a> {
    pub corner_mode: CornerMode,
    pub layers: Vec<i32>,
    pub transit_layers: Vec<i32>,
    pub via_kinds: Vec<SketchViaKind>,
    pub via_allowed: Option<ViaAllowed<'a>>,
    pub preferred_layer: Option<i32>,
    pub guide: ShapeLineChain,
    pub guide_half_width: i32,
    pub boundary: Box2I,
    pub allow_vias: bool,
    pub track_width: i32,
    pub min_track_width: i32,
    pub via_cost: f64,
    pub bend_cost: f64,
    pub wrong_way_cost: f64,
    pub heuristic_weight: f64,
    pub max_passes: usize,
    pub time_limit: Duration,
    pub max_expansions: i32,
    pub max_cells: usize,
    pub optimize: bool,
    pub free_exits: bool,
    pub rip_up: bool,
    pub auto_bundle: bool,
}

impl Default for SketchOptions<'_> {
    fn default() -> Self {
        SketchOptions {
            corner_mode: CornerMode::Mitered45,
            layers: Vec::new(),
            transit_layers: Vec::new(),
            via_kinds: Vec::new(),
            via_allowed: None,
            preferred_layer: None,
            guide: ShapeLineChain::new(),
            guide_half_width: 0,
            boundary: Box2I::default(),
            allow_vias: true,
            track_width: 0,
            min_track_width: 0,
            via_cost: 3000000.0,
            bend_cost: 2.0,
            wrong_way_cost: 0.2,
            heuristic_weight: 1.3,
            max_passes: 3,
            time_limit: Duration::from_secs(30),
            max_expansions: 2000000,
            max_cells: 4000000,
            optimize: true,
            free_exits: true,
            rip_up: true,
            auto_bundle: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SketchStats {
    pub connections: usize,
    pub routed: usize,
    pub vias: usize,
    pub narrowed: usize,
    pub passes: usize,
    pub length: i64,
    pub direct_lanes: usize,
    pub expansions: i64,
    pub collision_checks: i64,
    pub elapsed: Duration,
    pub cancelled: bool,
    pub timed_out: bool,
    pub failed: Vec<usize>,
}

struct Bundle {
    guide: ShapeLineChain,
    lane_pitch: i32,
    members: Vec<usize>,
}

struct Progress<'a> {
    callback: Option<ProgressCallback<'a>>,
    done: usize,
    total: usize,
    cancelled: bool,
}

impl Progress<'_> {
    fn keep_going(&mut self) -> bool {
        if let Some(callback) = self.callback.as_mut().filter(|_| !self.cancelled) {
            self.cancelled = !callback(self.done, self.total);
        }
        !self.cancelled
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Status {
    #[default]
    Failed,
    Ok,
    Detoured,
}

#[derive(Clone, Copy, Default)]
struct Routed {
    cost: f64,
    vias: usize,
    length: i64,
    detoured: bool,
}

struct FieldChange {
    area: Box2I,
    layers: (i32, i32),
}

struct Pass {
    node: NodeId,
    status: Vec<Status>,
    routed: usize,
    detoured: usize,
    total: Routed,
    narrowed: usize,
}

type Fields = HashMap<(NetHandle, i32), SketchField>;

pub struct SketchRouter<'a> {
    pub options: SketchOptions<'a>,
    stats: SketchStats,
    progress: Progress<'a>,
    pads: HashMap<Kiid, (&'a Footprint, &'a Pad)>,
    pad_footprints: HashMap<Kiid, usize>,
    fields: Fields,
    pass_changes: Vec<FieldChange>,
    narrowed: usize,
    route_items: Vec<Vec<ItemId>>,
    item_owner: BTreeMap<ItemId, usize>,
    rip_count: Vec<u32>,
    soft: Option<BTreeSet<ItemId>>,
    victims: Vec<usize>,
    current: usize,
    via_allowed_tiles: HashMap<(NetHandle, usize, i32, i32), Option<bool>>,
    layers: Vec<i32>,
    orthogonal: bool,
    deadline: Instant,
    bundles: Vec<Bundle>,
    bundle_of: Vec<Option<usize>>,
    guide: ShapeLineChain,
    lane_offsets: Vec<f64>,
    lane_pitch: i32,
    guard_plus: bool,
    guard_minus: bool,
}

fn trace(text: impl FnOnce() -> String) {
    static WANTED: OnceLock<bool> = OnceLock::new();
    if *WANTED.get_or_init(|| std::env::var_os("BACKPLANE_SKETCH_TRACE").is_some()) {
        eprintln!("{}", text());
    }
}

fn iface<'r>(world: &World<'r>) -> &'r dyn RouterIface {
    world.iface().expect("the sketch router needs a router interface")
}

impl<'a> SketchRouter<'a> {
    pub fn new(board: &'a Board, options: SketchOptions<'a>, callback: Option<ProgressCallback<'a>>) -> SketchRouter<'a> {
        let pads = || board.footprints.iter().flat_map(|footprint| footprint.pads.iter().map(move |pad| (footprint, pad)));
        SketchRouter {
            options,
            stats: SketchStats::default(),
            progress: Progress { callback, done: 0, total: 0, cancelled: false },
            pads: pads().map(|(footprint, pad)| (pad.uuid, (&**footprint, pad))).collect(),
            pad_footprints: board.footprints.iter().enumerate().flat_map(|(index, footprint)| footprint.pads.iter().map(move |pad| (pad.uuid, index))).collect(),
            fields: HashMap::new(),
            pass_changes: Vec::new(),
            narrowed: 0,
            route_items: Vec::new(),
            item_owner: BTreeMap::new(),
            rip_count: Vec::new(),
            soft: None,
            victims: Vec::new(),
            current: 0,
            via_allowed_tiles: HashMap::new(),
            layers: Vec::new(),
            orthogonal: false,
            deadline: Instant::now(),
            bundles: Vec::new(),
            bundle_of: Vec::new(),
            guide: ShapeLineChain::new(),
            lane_offsets: Vec::new(),
            lane_pitch: 0,
            guard_plus: false,
            guard_minus: false,
        }
    }

    pub fn stats(&self) -> &SketchStats {
        &self.stats
    }

    fn cancelled(&mut self) -> bool {
        self.stats.cancelled = self.progress.cancelled;
        if !self.stats.cancelled && Instant::now() > self.deadline {
            self.stats.timed_out = true;
        }
        self.stats.cancelled || self.stats.timed_out
    }

    fn import_sizes(&self, world: &World<'_>, conn: &Connection) -> Option<SizesSettings> {
        let mut sizes = SizesSettings::default();
        if !iface(world).import_sizes(world, &mut sizes, Some(world.item(conn.start)), conn.net, conn.start_pos.to_v2d()) {
            return None;
        }
        if self.options.track_width > 0 {
            sizes.track_width = self.options.track_width;
            sizes.track_width_is_explicit = true;
        }
        Some(sizes)
    }

    pub fn route(&mut self, world: &mut World<'_>, connections: &[Connection]) -> Option<NodeId> {
        let start = Instant::now();
        self.stats = SketchStats { connections: connections.len(), ..SketchStats::default() };
        (self.progress.done, self.progress.total) = (0, connections.len());
        self.deadline = start + self.options.time_limit.max(Duration::from_millis(1));
        self.orthogonal = matches!(self.options.corner_mode, CornerMode::Mitered90 | CornerMode::Rounded90);
        self.layers = self.options.layers.clone();
        if self.layers.is_empty() {
            self.layers = (0..=iface(world).get_pns_layer_from_board_layer(B_CU.0)).collect();
        }
        self.layers.sort_unstable();
        if connections.is_empty() {
            return None;
        }

        let mut conns = connections.to_vec();
        self.make_bundles(world, &mut conns);
        let mut order = self.first_order(&conns);
        let mut best: Option<Pass> = None;

        for pass in 0..self.options.max_passes.max(1) {
            let node = world.branch(World::ROOT);
            for field in self.fields.values_mut() {
                field.node_changed();
                for change in &self.pass_changes {
                    field.changed(world.max_clearance(node), &change.area, change.layers);
                }
            }
            self.pass_changes.clear();

            let done = self.route_pass(world, node, &conns, &order);
            self.stats.passes = pass + 1;
            trace(|| {
                let (count, cost) = (conns.len(), done.total.cost);
                format!("pass {}: {} of {count} routed, {} narrowed, cost {cost:.0}", pass + 1, done.routed, done.narrowed)
            });

            let status = done.status.clone();
            let rank = |pass: &Pass| (std::cmp::Reverse(pass.routed), pass.detoured, pass.total.cost);
            if best.as_ref().is_none_or(|best| rank(&done) < rank(best)) {
                if let Some(old) = best.replace(done) {
                    world.delete_node(old.node);
                }
            } else {
                world.delete_node(done.node);
            }

            if best.as_ref().is_some_and(|best| best.routed == conns.len() && best.detoured == 0) || self.cancelled() {
                break;
            }
            let wanted = [Status::Failed, Status::Detoured, Status::Ok];
            let next: Vec<usize> = wanted.iter().flat_map(|wanted| order.iter().copied().filter(|i| status[*i] == *wanted)).collect();
            if next == order {
                break;
            }
            order = next;
        }

        let best = best?;
        self.stats.routed = best.routed;
        self.stats.vias = best.total.vias;
        self.stats.length = best.total.length;
        self.stats.narrowed = best.narrowed;
        self.stats.failed = (0..conns.len()).filter(|i| best.status[*i] == Status::Failed).collect();
        self.stats.elapsed = start.elapsed();
        self.fields.clear();
        self.pass_changes.clear();
        self.via_allowed_tiles.clear();

        if best.routed == 0 {
            world.delete_node(best.node);
            return None;
        }
        Some(best.node)
    }

    fn make_bundles(&mut self, world: &World<'_>, conns: &mut [Connection]) {
        self.bundles.clear();
        self.bundle_of = vec![None; conns.len()];
        self.lane_offsets = vec![0.0; conns.len()];

        if self.options.guide.point_count() >= 2 {
            let bundle = self.fit_guide(world, conns);
            self.bundles.push(bundle);
        } else if self.options.auto_bundle {
            self.form_bundles(world, conns);
        }
        for b in 0..self.bundles.len() {
            for member in &self.bundles[b].members {
                self.bundle_of[*member] = Some(b);
            }
            self.assign_lanes(world, conns, b);
        }
    }

    fn first_order(&mut self, conns: &[Connection]) -> Vec<usize> {
        let mut keys = Vec::new();
        for (i, conn) in conns.iter().enumerate() {
            self.activate_bundle(self.bundle_of[i]);
            let innerness = if self.guide.point_count() >= 2 { self.bend_innerness(conn) } else { 0.0 };
            keys.push((-innerness, f64::from((conn.end_pos - conn.start_pos).euclidean_norm())));
        }
        let mut order: Vec<usize> = (0..conns.len()).collect();
        order.sort_by(|a, b| keys[*a].partial_cmp(&keys[*b]).unwrap_or(std::cmp::Ordering::Equal));
        order
    }

    fn reserve_exit(&mut self, world: &mut World<'_>, node: NodeId, conn: &Connection, width: i32) -> Option<ItemId> {
        let layers = world.item(conn.start).layers();
        if layers.start() != layers.end() {
            return None;
        }
        let toward = (conn.end_pos - conn.start_pos).to_v2d().resize(1.0);
        let mut best = None;
        let mut best_dot = -2.0;
        for exit in self.pad_exits(world, conn.start, conn.start_pos, width, true) {
            let dot = step(exit.dir).to_v2d().resize(1.0).dot(toward) - f64::from(exit.penalty) / 1e6;
            if dot > best_dot {
                best_dot = dot;
                best = Some(exit);
            }
        }
        let tip = exit_tip(conn.start_pos, &best?);
        let id = world.add_segment(node, field::track(conn.net, width, conn.start_pos, tip, layers.start()), true)?;
        self.item_changed(world, node, id);
        Some(id)
    }

    fn release(&mut self, world: &mut World<'_>, node: NodeId, stubs: &mut Vec<ItemId>) {
        for stub in stubs.drain(..) {
            self.item_changed(world, node, stub);
            world.remove(node, stub);
        }
    }

    fn route_pass(&mut self, world: &mut World<'_>, node: NodeId, conns: &[Connection], order: &[usize]) -> Pass {
        let count = conns.len();
        let mut reserved = vec![Vec::new(); count];
        for &idx in order {
            if self.bundle_of[idx].is_none() {
                continue;
            }
            let Some(sizes) = self.import_sizes(world, &conns[idx]) else { continue };
            let width = sizes.track_width.max(1);
            for conn in [conns[idx], conns[idx].turned()] {
                reserved[idx].extend(self.reserve_exit(world, node, &conn, width));
            }
        }

        self.narrowed = 0;
        self.progress.total = order.len();
        self.route_items = vec![Vec::new(); count];
        self.item_owner.clear();
        self.rip_count = vec![0; count];
        let mut status = vec![Status::Failed; count];
        let mut results = vec![Routed::default(); count];
        let mut rip_budget = 3 * count;
        let mut done = 0;
        let mut completed = true;
        let mut work: VecDeque<usize> = order.iter().copied().collect();

        while let Some(idx) = work.pop_front() {
            if status[idx] != Status::Failed {
                continue;
            }
            self.progress.done = done.min(order.len());
            self.progress.keep_going();
            if self.cancelled() {
                completed = false;
                break;
            }

            self.release(world, node, &mut reserved[idx]);
            self.activate_bundle(self.bundle_of[idx]);
            self.set_guards(idx, &status);

            let narrowed_before = self.narrowed;
            self.current = idx;
            let mut routed = self.route_connection(world, node, &conns[idx], 0);

            if routed.is_none() && self.options.rip_up && self.options.guide.point_count() < 2 && rip_budget > 0 && !self.cancelled() {
                let mine = |owner: usize| owner != idx && self.rip_count[owner] < 2;
                let soft: BTreeSet<ItemId> = self.item_owner.iter().filter(|(_, owner)| mine(**owner)).map(|(item, _)| *item).collect();
                if !soft.is_empty() {
                    rip_budget -= 1;
                    self.victims.clear();
                    self.soft = Some(soft);
                    routed = self.route_connection(world, node, &conns[idx], 0);
                    self.soft = None;
                    trace(|| format!("  rip-up: {}, {} routes taken up", if routed.is_some() { "routed" } else { "no way" }, self.victims.len()));

                    for &victim in self.victims.iter().rev() {
                        self.rip_count[victim] += 1;
                        status[victim] = Status::Failed;
                        results[victim] = Routed::default();
                        work.push_front(victim);
                    }
                }
            }

            if let Some(mut routed) = routed {
                if self.narrowed > narrowed_before {
                    routed.cost += 5.0 * routed.cost + 1e6;
                }
                status[idx] = if routed.detoured { Status::Detoured } else { Status::Ok };
                results[idx] = routed;
            }
            done += 1;
        }

        for stubs in &mut reserved {
            self.release(world, node, stubs);
        }
        if completed {
            (self.progress.done, self.progress.total) = (done, order.len());
            if let Some(callback) = self.progress.callback.as_mut() {
                callback(done, order.len());
            }
        }

        let mut total = Routed::default();
        for result in &results {
            total.cost += result.cost;
            total.vias += result.vias;
            total.length += result.length;
        }
        let with = |wanted: Status| status.iter().filter(|status| **status == wanted).count();
        Pass { node, routed: count - with(Status::Failed), detoured: with(Status::Detoured), total, narrowed: self.narrowed, status }
    }

    fn set_guards(&mut self, idx: usize, status: &[Status]) {
        (self.guard_plus, self.guard_minus) = (false, false);
        let Some(bundle) = self.bundle_of[idx] else { return };
        for &member in &self.bundles[bundle].members {
            if member != idx && status[member] == Status::Failed {
                self.guard_plus |= self.lane_offsets[member] > self.lane_offsets[idx];
                self.guard_minus |= self.lane_offsets[member] < self.lane_offsets[idx];
            }
        }
    }
}
