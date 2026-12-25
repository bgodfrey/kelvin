// Port of KiCad 10.0.8 pcbnew/router/pns_walkaround.h and pns_walkaround.cpp.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::Duration;

use crate::geom::direction45::CornerMode;
use crate::geom::shape_line_chain::ShapeLineChain;

use super::pns_item::{ItemId, ItemRef, ANY_T, SOLID_T};
use super::pns_line::Line;
use super::pns_link_holder::LinkHolder;
use super::pns_node::{CollisionSearchContext, CollisionSearchOptions, NodeId, Obstacle, SidesSeen, World};
use super::pns_routing_settings::RoutingSettings;
use super::pns_topology::{Cluster, Topology};

pub const MAX_WALK_POLICIES: usize = 3;

const PROCESS_CLUSTER_TIMEOUT_MS: u64 = 100;
const LONGEST_SKIPPED: i32 = 900;
const TOUCHING: i32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalkaroundStatus {
    InProgress = 0,
    AlmostDone,
    Done,
    Stuck,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalkPolicy {
    Cw = 0,
    Ccw = 1,
    Shortest = 2,
}

#[derive(Clone, Debug)]
pub struct WalkaroundResult {
    pub status: [WalkaroundStatus; MAX_WALK_POLICIES],
    pub lines: [Line; MAX_WALK_POLICIES],
}

impl Default for WalkaroundResult {
    fn default() -> WalkaroundResult {
        WalkaroundResult {
            status: [WalkaroundStatus::None; MAX_WALK_POLICIES],
            lines: [Line::default(), Line::default(), Line::default()],
        }
    }
}

pub struct Walkaround {
    world: NodeId,
    iteration: i32,
    iteration_limit: i32,
    item_mask: i32,
    restricted_set: BTreeSet<ItemId>,
    length_limit_on: bool,
    length_expansion_factor: f64,
    enabled_policies: [bool; MAX_WALK_POLICIES],
    processed_items: BTreeSet<ItemId>,
    current_result: WalkaroundResult,
    seen: SidesSeen,
}

fn is_apart(hull: &ShapeLineChain, line: &ShapeLineChain) -> bool {
    let hull = hull.bbox(TOUCHING);
    let past = |a: i32, b: i32, low: i32, high: i32| a.max(b) < low || a.min(b) > high;
    line.cpoints().windows(2).all(|side| past(side[0].x, side[1].x, hull.left(), hull.right()) || past(side[0].y, side[1].y, hull.top(), hull.bottom()))
}

impl Walkaround {
    pub fn new(world: NodeId, settings: &RoutingSettings) -> Walkaround {
        Walkaround {
            world,
            iteration: 0,
            iteration_limit: settings.walkaround_iteration_limit,
            item_mask: ANY_T,
            restricted_set: BTreeSet::new(),
            length_limit_on: true,
            length_expansion_factor: 10.0,
            enabled_policies: [false; MAX_WALK_POLICIES],
            processed_items: BTreeSet::new(),
            current_result: WalkaroundResult::default(),
            seen: SidesSeen::default(),
        }
    }

    pub fn set_world(&mut self, node: NodeId) {
        self.world = node;
    }

    pub fn set_iteration_limit(&mut self, iter_limit: i32) {
        self.iteration_limit = iter_limit;
    }

    pub fn set_solids_only(&mut self, solids_only: bool) {
        self.item_mask = if solids_only { SOLID_T } else { ANY_T };
    }

    pub fn set_item_mask(&mut self, mask: i32) {
        self.item_mask = mask;
    }

    pub fn set_length_limit(&mut self, enable: bool, length_expansion_factor: f64) {
        self.length_limit_on = enable;
        self.length_expansion_factor = length_expansion_factor;
    }

    pub fn set_allowed_policies(&mut self, policies: &[WalkPolicy]) {
        self.enabled_policies = [false; MAX_WALK_POLICIES];
        for p in policies {
            self.enabled_policies[*p as usize] = true;
        }
    }

    pub fn restrict_to_cluster(&mut self, world: &World<'_>, enabled: bool, cluster: &Cluster) {
        self.restricted_set.clear();
        if enabled {
            for item in &cluster.items {
                self.restricted_set.insert(*item);
                let item_ref = world.item(*item);
                if item_ref.has_hole() {
                    if let Some(hole) = item_ref.hole().and_then(|h| h.id) {
                        self.restricted_set.insert(hole);
                    }
                }
            }
        }
    }

    fn start(&mut self, initial_path: &Line) {
        self.iteration = 0;
        self.seen.clear();
        for pol in 0..MAX_WALK_POLICIES {
            self.current_result.status[pol] = WalkaroundStatus::InProgress;
            self.current_result.lines[pol] = initial_path.clone();
            self.current_result.lines[pol].clear_links();
        }
    }

    fn nearest_obstacle(&self, world: &World<'_>, corner_mode: CornerMode, path: &Line, seen: &mut SidesSeen) -> Option<Obstacle> {
        let restricted = |item: ItemRef<'_>| item.id.is_some_and(|id| self.restricted_set.contains(&id));
        let opts = CollisionSearchOptions {
            kind_mask: self.item_mask,
            filter: if self.restricted_set.is_empty() { None } else { Some(&restricted) },
            use_clearance_epsilon: true,
            ..CollisionSearchOptions::default()
        };
        world.nearest_obstacle(self.world, path, &opts, corner_mode, seen)
    }

    fn process_cluster(&self, world: &World<'_>, corner_mode: CornerMode, cluster: &Cluster, line: &mut Line, cw: bool) -> bool {
        let start_time = super::time_limit::Started::now();
        let resolver = world.get_rule_resolver().expect("walkaround needs a rule resolver");

        let mut walked = false;
        let mut crosses_itself = None;
        for cl_item in &cluster.items {
            if super::time_limit::elapsed_over(start_time, Duration::from_millis(PROCESS_CLUSTER_TIMEOUT_MS)) {
                return false;
            }

            let item = world.item(*cl_item);
            let clearance = world.get_clearance(item, ItemRef::from(&*line), false);
            let cached_hull = resolver.hull_cache(item, clearance, line.width(), line.base.layers.start(), world.iface());

            let hull = if corner_mode == CornerMode::Mitered90 || corner_mode == CornerMode::Rounded90 {
                let bbox = cached_hull.bbox(0);
                let mut hull = ShapeLineChain::new();
                hull.append_xy(bbox.left(), bbox.top());
                hull.append_xy(bbox.right(), bbox.top());
                hull.append_xy(bbox.right(), bbox.bottom());
                hull.append_xy(bbox.left(), bbox.bottom());
                Rc::new(hull)
            } else {
                cached_hull
            };

            if walked && line.arc_count() == 0 && (1..LONGEST_SKIPPED).contains(&line.segment_count()) {
                let crosses = *crosses_itself.get_or_insert_with(|| {
                    line.line.simplify2(true);
                    line.line.self_intersecting().is_some()
                });
                if !crosses && is_apart(&hull, &line.line) {
                    continue;
                }
            }

            let mut tmp = line.clone();
            line.line.simplify2(true);
            let stat = line.walkaround(&hull, &mut tmp.line, cw);
            if !stat {
                return false;
            }
            line.set_shape(tmp.line);
            walked = true;
            crosses_itself = None;
        }
        true
    }

    fn single_step(&mut self, world: &World<'_>, corner_mode: CornerMode) {
        let topo = Topology::new(self.world, world.iface());
        let mut seen = std::mem::take(&mut self.seen);
        let mut pending_clusters: [Cluster; MAX_WALK_POLICIES] = Default::default();

        for i in 0..MAX_WALK_POLICIES {
            if !self.enabled_policies[i] || self.current_result.status[i] != WalkaroundStatus::InProgress {
                continue;
            }
            let line = &self.current_result.lines[i];
            let Some(obstacle) = self.nearest_obstacle(world, corner_mode, line, &mut seen) else {
                self.current_result.status[i] = WalkaroundStatus::Done;
                continue;
            };
            let item = obstacle.item.stored().expect("walkaround obstacle is a stored item");
            pending_clusters[i] = topo.assemble_cluster(world, item, line.base.layers.start(), 0.0, line.base.net);
        }
        self.seen = seen;

        if self.enabled_policies[WalkPolicy::Cw as usize] {
            let mut line = std::mem::take(&mut self.current_result.lines[WalkPolicy::Cw as usize]);
            if !self.process_cluster(world, corner_mode, &pending_clusters[WalkPolicy::Cw as usize], &mut line, true) {
                self.current_result.status[WalkPolicy::Cw as usize] = WalkaroundStatus::Stuck;
            }
            self.current_result.lines[WalkPolicy::Cw as usize] = line;
        }

        if self.enabled_policies[WalkPolicy::Ccw as usize] {
            let mut line = std::mem::take(&mut self.current_result.lines[WalkPolicy::Ccw as usize]);
            if !self.process_cluster(world, corner_mode, &pending_clusters[WalkPolicy::Ccw as usize], &mut line, false) {
                self.current_result.status[WalkPolicy::Ccw as usize] = WalkaroundStatus::Stuck;
            }
            self.current_result.lines[WalkPolicy::Ccw as usize] = line;
        }

        if self.enabled_policies[WalkPolicy::Shortest as usize] {
            let shortest_cluster = &pending_clusters[WalkPolicy::Shortest as usize];
            let line = &self.current_result.lines[WalkPolicy::Shortest as usize];
            let mut path_cw = line.clone();
            let mut path_ccw = line.clone();

            let st_cw = self.process_cluster(world, corner_mode, shortest_cluster, &mut path_cw, true);
            let st_ccw = self.process_cluster(world, corner_mode, shortest_cluster, &mut path_ccw, false);

            let cw_coll = st_cw && world.check_colliding(self.world, ItemRef::from(&path_cw), ANY_T).is_some();
            let ccw_coll = st_ccw && world.check_colliding(self.world, ItemRef::from(&path_ccw), ANY_T).is_some();

            let mut shortest: Option<Line> = None;
            let mut shortest_alt: Option<Line> = None;

            if st_cw && st_ccw {
                if (!cw_coll && !ccw_coll) || (cw_coll && ccw_coll) {
                    if path_cw.line.length() > path_ccw.line.length() {
                        shortest = Some(path_ccw);
                        shortest_alt = Some(path_cw);
                    } else {
                        shortest = Some(path_cw);
                        shortest_alt = Some(path_ccw);
                    }
                } else if !cw_coll {
                    shortest = Some(path_cw);
                } else if !ccw_coll {
                    shortest = Some(path_ccw);
                }
            } else if st_ccw {
                shortest = Some(path_ccw);
            } else if st_cw {
                shortest = Some(path_cw);
            }

            let mut any_colliding = false;
            if let Some(sh) = &shortest {
                let sh_ref = ItemRef::from(sh);
                for item in &self.processed_items {
                    let mut obstacles = BTreeSet::new();
                    let options = CollisionSearchOptions::default();
                    let mut ctx = CollisionSearchContext { obstacles: &mut obstacles, options: &options };
                    if sh_ref.collide_ctx(world.item(*item), world, self.world, sh.base.layers.start(), &mut ctx) {
                        any_colliding = true;
                        break;
                    }
                }
            }

            if any_colliding {
                shortest = shortest_alt;
            }

            match shortest {
                None => self.current_result.status[WalkPolicy::Shortest as usize] = WalkaroundStatus::Stuck,
                Some(sh) => self.current_result.lines[WalkPolicy::Shortest as usize] = sh,
            }

            for item in &pending_clusters[WalkPolicy::Shortest as usize].items {
                self.processed_items.insert(*item);
            }
        }
    }

    pub fn route(&mut self, world: &World<'_>, settings: &RoutingSettings, initial_path: &Line) -> WalkaroundResult {
        let _phase = super::pns_counters::phase(super::pns_counters::Counter::PairsInWalkaround, super::pns_counters::Counter::NsWalkaround);
        let corner_mode = settings.get_corner_mode();
        self.start(initial_path);
        self.processed_items.clear();

        while self.iteration < self.iteration_limit {
            self.single_step(world, corner_mode);

            let mut still_in_progress = false;
            for pol in 0..MAX_WALK_POLICIES {
                if !self.enabled_policies[pol] {
                    continue;
                }
                let ln = &self.current_result.lines[pol];
                let length_factor = ln.line.length() as f64 / initial_path.line.length() as f64;
                let st = &mut self.current_result.status[pol];
                if self.length_limit_on && *st != WalkaroundStatus::Done && length_factor > self.length_expansion_factor {
                    *st = WalkaroundStatus::AlmostDone;
                }
                if *st == WalkaroundStatus::InProgress {
                    still_in_progress = true;
                }
            }

            if !still_in_progress {
                break;
            }
            self.iteration += 1;
        }

        for pol in 0..MAX_WALK_POLICIES {
            self.current_result.lines[pol].clear_links();
            let ln = &self.current_result.lines[pol].line;
            let st = &mut self.current_result.status[pol];
            if *st == WalkaroundStatus::InProgress {
                *st = WalkaroundStatus::AlmostDone;
            }
            if ln.segment_count() < 1 || ln.cpoint(0) != initial_path.cpoint(0) {
                *st = WalkaroundStatus::Stuck;
            }
            if ln.point_count() > 0 && ln.clast_point() != initial_path.clast_point() {
                *st = WalkaroundStatus::AlmostDone;
            }
        }

        self.current_result.clone()
    }
}
