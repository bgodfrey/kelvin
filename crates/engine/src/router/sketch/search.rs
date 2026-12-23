// Port of Backplane KiCad bp.17.3 pcbnew/router/pns_sketch_router.cpp (SKETCH_ROUTER::GRID_SEARCH).

use std::collections::BTreeSet;
use std::rc::Rc;
use std::time::Instant;

use rustc_hash::FxHashMap;

use crate::geom::box2::Box2I;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::vector2d::{V2, V2D};
use crate::router::pns_item::{ItemId, ItemRef, NetHandle};
use crate::router::pns_line::Line;
use crate::router::pns_node::{CollisionSearchOptions, NodeId, World};
use crate::router::pns_via::Via;

use super::corridor::Corridor;
use super::field::{hole_options, own_copper_options, track, SketchField, State, ViaQuestion};
use super::geometry::{approach_paths, diagonal, dir_length, direction_of, opposite, simplify_exact, step, turn_allowed, turn_steps, DIR_NONE};
use super::queue::{OpenEntry, OpenQueue, GOAL};
use super::{SketchExit, SketchStats};

const NONE: u32 = u32::MAX;
const DIR_SLOTS: usize = 9;
pub(super) const SQRT2: f32 = std::f32::consts::SQRT_2;
const GUARD_COST: f64 = 4.0;

#[derive(Clone)]
pub(super) struct ViaKind {
    pub proto: Via,
    pub cost: f64,
    pub ends_only: bool,
    pub in_pad: bool,
}

#[derive(Clone)]
pub(super) struct Params<'a> {
    pub net: NetHandle,
    pub width: i32,
    pub pitch: i32,
    pub via_kinds: &'a [ViaKind],
    pub no_tracks: &'a [bool],
    pub layers: &'a [i32],
    pub start_layers: &'a [bool],
    pub end_layers: &'a [bool],
    pub start_exits: &'a [SketchExit],
    pub end_exits: &'a [SketchExit],
    pub start: V2,
    pub end: V2,
    pub end_radius: i32,
    pub min_via_spacing: i32,
    pub hole_to_hole: i32,
    pub via_zone_radius: i32,
    pub preferred_layer: Option<usize>,
    pub off_layer_cost: f64,
    pub window: Box2I,
    pub corridor: Option<&'a ShapeLineChain>,
    pub corridor_half_width: i32,
    pub center_cost: f64,
    pub follow_order: bool,
    pub guard_left: bool,
    pub guard_right: bool,
    pub free_radius_start: i32,
    pub free_radius_end: i32,
    pub corridor_start_room: i32,
    pub corridor_end_room: i32,
    pub ignore_nets: Option<&'a BTreeSet<NetHandle>>,
    pub via_field: bool,
    pub soft_cost: f64,
    pub orthogonal: bool,
    pub allow_vias: bool,
    pub bend_cost: f64,
    pub wrong_way_cost: f64,
    pub heuristic_weight: f64,
    pub max_expansions: i32,
    pub deadline: Instant,
}

pub(super) struct Context<'a, 'w> {
    pub world: &'a World<'w>,
    pub node: NodeId,
    pub field: Option<&'a mut SketchField>,
    pub soft: Option<&'a BTreeSet<ItemId>>,
    pub stats: &'a mut SketchStats,
    pub via_allowed: Option<&'a mut dyn FnMut(usize, V2) -> bool>,
    pub keep_going: &'a mut dyn FnMut() -> bool,
}

#[derive(Default)]
pub(super) struct Found {
    pub runs: Vec<ShapeLineChain>,
    pub run_layers: Vec<i32>,
    pub vias: Vec<V2>,
    pub via_kinds: Vec<usize>,
    pub soft_hits: Vec<ItemId>,
    pub cost: f64,
}

pub(super) enum Outcome {
    Found(Found),
    Unreachable,
    Budget,
}

#[derive(Clone, Copy)]
struct Rec {
    ix: i32,
    iy: i32,
    g: f32,
    parent: u32,
    last_via: u32,
    via: u8,
    layer: u8,
    dir: u8,
}

#[derive(Clone, Copy)]
struct Slot {
    g: f32,
    parent: u32,
    last_via: u32,
    via: u8,
    closed: bool,
}

#[derive(Clone, Copy)]
struct Block {
    ix: i32,
    iy: i32,
    layer: u8,
    slots: [Slot; DIR_SLOTS],
}

struct Approach {
    path: ShapeLineChain,
    first_dir: Option<u8>,
    cost: f32,
}

pub(super) struct GridSearch<'a> {
    p: Params<'a>,
    origin: V2,
    w: i32,
    h: i32,
    start_at: (i32, i32),
    tx: f64,
    ty: f64,
    hit_window_edge: bool,
    head: Vec<u32>,
    blocks: Vec<Block>,
    edges: Vec<u8>,
    via_state: Vec<Option<State>>,
    kind_joins: Vec<Vec<usize>>,
    kind_cost: Vec<f32>,
    min_via_cost: f32,
    corridor: Option<Corridor>,
    approaches: FxHashMap<usize, Rc<Vec<Approach>>>,
    open: OpenQueue,
}

impl<'a> GridSearch<'a> {
    pub fn new(p: Params<'a>) -> GridSearch<'a> {
        let window = p.window;
        let cells_to = |edge: i32, start: i32| f64::from(edge.wrapping_sub(start)) / f64::from(p.pitch);
        let ix_min = cells_to(window.left(), p.start.x).floor() as i32;
        let iy_min = cells_to(window.top(), p.start.y).floor() as i32;
        let ix_max = cells_to(window.right(), p.start.x).ceil() as i32;
        let iy_max = cells_to(window.bottom(), p.start.y).ceil() as i32;

        let origin = V2::new(p.start.x + ix_min * p.pitch, p.start.y + iy_min * p.pitch);
        let w = (ix_max - ix_min + 1).max(1);
        let h = (iy_max - iy_min + 1).max(1);
        let cells = w as usize * h as usize;

        let joins = |kind: &ViaKind| -> Vec<usize> {
            let range = kind.proto.base.layers;
            (0..p.layers.len())
                .filter(|k| {
                    let layer = p.layers[*k];
                    if kind.ends_only { layer == range.start() || layer == range.end() } else { range.overlaps_layer(layer) }
                })
                .collect()
        };
        let kind_cost: Vec<f32> = p.via_kinds.iter().map(|kind| (kind.cost / f64::from(p.pitch)) as f32).collect();

        GridSearch {
            origin,
            w,
            h,
            start_at: (-ix_min, -iy_min),
            tx: f64::from(p.end.x - origin.x) / f64::from(p.pitch),
            ty: f64::from(p.end.y - origin.y) / f64::from(p.pitch),
            hit_window_edge: false,
            head: vec![NONE; cells * p.layers.len()],
            blocks: Vec::new(),
            edges: vec![0; cells * p.layers.len()],
            via_state: vec![None; cells * p.via_kinds.len()],
            kind_joins: p.via_kinds.iter().map(joins).collect(),
            min_via_cost: kind_cost.iter().copied().fold(f32::MAX, f32::min),
            kind_cost,
            corridor: p.corridor.map(|path| Corridor::new(&p, path, origin, (w, h))),
            approaches: FxHashMap::default(),
            open: OpenQueue::default(),
            p,
        }
    }

    pub fn cell_count(window: &Box2I, pitch: i32) -> usize {
        let across = |size: i64| (size / i64::from(pitch) + 2) as usize;
        across(window.width()) * across(window.height())
    }

    pub fn run(&mut self, ctx: &mut Context<'_, '_>) -> Outcome {
        self.seed_start(ctx);

        let mut best_goal = f32::MAX;
        let mut best: Option<(u32, usize)> = None;
        let mut expansions = 0;
        let mut over_budget = false;
        let mut found = false;

        while let Some(entry) = self.open.pop() {
            let at = entry.rec;
            if at == GOAL {
                found = true;
                break;
            }
            let known = self.slot(at);
            if known.closed || entry.g > known.g {
                continue;
            }
            known.closed = true;
            let cur = self.rec(at);

            expansions += 1;
            if expansions > self.p.max_expansions
                || (expansions & 0x3FF == 0 && Instant::now() > self.p.deadline)
                || (expansions & 0x3FFF == 0 && !(ctx.keep_going)())
            {
                over_budget = true;
                break;
            }

            if self.p.end_layers[cur.layer as usize] && self.is_goal_candidate(cur.ix, cur.iy) {
                let approaches = self.goal_approaches(ctx, cur.ix, cur.iy, cur.layer as usize);
                for (i, approach) in approaches.iter().enumerate() {
                    let mut turn_cost = 0.0;
                    if let Some(first) = approach.first_dir.filter(|_| cur.dir != DIR_NONE) {
                        let turn = turn_steps(cur.dir, first);
                        if !turn_allowed(turn, self.p.orthogonal) {
                            continue;
                        }
                        if turn != 0 {
                            turn_cost = self.p.bend_cost as f32;
                        }
                    }
                    let total = cur.g + approach.cost + turn_cost;
                    if total < best_goal {
                        best_goal = total;
                        best = Some((at, i));
                        self.open.push(OpenEntry { f: total, g: total, rec: GOAL });
                    }
                }
            }

            if !self.p.no_tracks[cur.layer as usize] {
                self.expand_moves(ctx, &cur, at);
            }
            self.expand_vias(ctx, &cur, at);
        }

        ctx.stats.expansions += i64::from(expansions);

        let Some((goal, approach)) = best.filter(|_| found || over_budget) else {
            return if over_budget { Outcome::Budget } else { Outcome::Unreachable };
        };
        let mut result = self.build_result(ctx, goal, approach);
        result.cost = f64::from(best_goal);
        Outcome::Found(result)
    }

    fn expand_moves(&mut self, ctx: &mut Context<'_, '_>, cur: &Rec, at: u32) {
        let layer = cur.layer as usize;
        for dir in 0..8 {
            if self.p.orthogonal && diagonal(dir) {
                continue;
            }
            let turn = if cur.dir == DIR_NONE { 0 } else { turn_steps(cur.dir, dir) };
            if !turn_allowed(turn, self.p.orthogonal) {
                continue;
            }
            let next = V2::new(cur.ix, cur.iy) + step(dir);
            if !self.inside(next) {
                self.hit_window_edge = true;
                continue;
            }
            let cell = self.cell_index(next.x, next.y);
            if self.corridor.as_ref().is_some_and(|corridor| !corridor.may_enter(self.cell_index(cur.ix, cur.iy), cell)) {
                continue;
            }

            let state = self.edge_state(ctx, cur.ix, cur.iy, dir, layer);
            if state == State::Blocked || (state == State::Soft && ctx.soft.is_none()) {
                continue;
            }

            let mut g = cur.g + self.step_cost(layer, dir);
            if state == State::Soft {
                g += self.p.soft_cost as f32;
            }
            if let Some(corridor) = &self.corridor {
                let long = if diagonal(dir) { SQRT2 } else { 1.0 };
                if let Some(off) = corridor.off_center(cell) {
                    g += (self.p.center_cost * f64::from(off) / 255.0) as f32 * long;
                }
                if let Some(guard) = corridor.guard(cell) {
                    g += (GUARD_COST * self.p.center_cost * f64::from(guard) / 255.0) as f32 * long;
                }
            }
            if turn != 0 {
                g += self.p.bend_cost as f32;
            }
            self.relax((next.x, next.y), layer, dir, g, at, cur.last_via, 0);
        }
    }

    fn expand_vias(&mut self, ctx: &mut Context<'_, '_>, cur: &Rec, at: u32) {
        let stacking = cur.dir == DIR_NONE && cur.via != 0;
        let in_start = cur.dir == DIR_NONE && cur.via == 0 && cur.parent == NONE;
        if !self.p.allow_vias
            || self.p.layers.len() < 2
            || !(cur.dir != DIR_NONE || stacking || in_start)
            || !self.in_via_zone(cur.ix, cur.iy)
            || !(stacking || self.via_spaced(cur))
        {
            return;
        }

        let cell = self.cell_index(cur.ix, cur.iy);
        let layer = cur.layer as usize;
        for kind in 0..self.p.via_kinds.len() {
            if self.kind_joins[kind].len() < 2 || !self.kind_joins[kind].contains(&layer) {
                continue;
            }
            if stacking {
                let below = cur.via as usize - 1;
                if kind == below || !self.p.via_kinds[kind].ends_only || !self.p.via_kinds[below].ends_only {
                    continue;
                }
            }
            if in_start && !self.p.via_kinds[kind].in_pad {
                continue;
            }
            let state = self.via_state(ctx, cur.ix, cur.iy, kind);
            if state == State::Blocked || (state == State::Soft && ctx.soft.is_none()) {
                continue;
            }

            let mut g = cur.g + self.kind_cost[kind];
            if state == State::Soft {
                g += (3.0 * self.p.soft_cost) as f32;
            }
            for i in 0..self.kind_joins[kind].len() {
                let other = self.kind_joins[kind][i];
                if other != layer {
                    self.relax((cur.ix, cur.iy), other, DIR_NONE, g, at, cell as u32, kind as u8 + 1);
                }
            }
        }
    }

    pub fn hit_window_edge(&self) -> bool {
        self.hit_window_edge
    }

    pub fn end_reachable(&mut self, ctx: &mut Context<'_, '_>) -> bool {
        let r = self.p.end_radius / self.p.pitch + 1;
        let cx = self.tx.round() as i32;
        let cy = self.ty.round() as i32;

        for k in 0..self.p.layers.len() {
            if !self.p.end_layers[k] {
                continue;
            }
            for iy in 0.max(cy - r)..=(self.h - 1).min(cy + r) {
                for ix in 0.max(cx - r)..=(self.w - 1).min(cx + r) {
                    if self.is_goal_candidate(ix, iy) && !self.goal_approaches(ctx, ix, iy, k).is_empty() {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn inside(&self, at: V2) -> bool {
        at.x >= 0 && at.y >= 0 && at.x < self.w && at.y < self.h
    }

    fn cell_index(&self, ix: i32, iy: i32) -> usize {
        iy as usize * self.w as usize + ix as usize
    }

    fn cell_pos(&self, ix: i32, iy: i32) -> V2 {
        V2::new(self.origin.x + ix * self.p.pitch, self.origin.y + iy * self.p.pitch)
    }

    fn step_cost(&self, layer: usize, dir: u8) -> f32 {
        let cost = if diagonal(dir) { SQRT2 } else { 1.0 };
        let mut extra = 0.0_f32;
        if self.p.preferred_layer.is_some_and(|preferred| preferred != layer) {
            extra += self.p.off_layer_cost as f32;
        }
        if self.p.layers.len() >= 2 && self.p.wrong_way_cost > 0.0 {
            let horizontal_layer = layer % 2 == 0;
            if diagonal(dir) {
                extra += (self.p.wrong_way_cost * 0.5) as f32;
            } else if (dir == 0 || dir == 4) != horizontal_layer {
                extra += self.p.wrong_way_cost as f32;
            }
        }
        cost * (1.0 + extra)
    }

    fn heuristic(&self, ix: i32, iy: i32, layer: usize) -> f32 {
        let dx = (f64::from(ix) - self.tx).abs();
        let dy = (f64::from(iy) - self.ty).abs();
        let mut h = if self.p.orthogonal { dx + dy } else { dx.max(dy) + (f64::from(SQRT2) - 1.0) * dx.min(dy) };
        if !self.p.end_layers[layer] && self.min_via_cost < f32::MAX {
            h += f64::from(self.min_via_cost);
        }
        (h * self.p.heuristic_weight) as f32
    }

    fn rec(&self, at: u32) -> Rec {
        let (block, dir) = (&self.blocks[at as usize / DIR_SLOTS], at as usize % DIR_SLOTS);
        let Slot { g, parent, last_via, via, .. } = block.slots[dir];
        Rec { ix: block.ix, iy: block.iy, g, parent, last_via, via, layer: block.layer, dir: dir as u8 }
    }

    fn slot(&mut self, at: u32) -> &mut Slot {
        &mut self.blocks[at as usize / DIR_SLOTS].slots[at as usize % DIR_SLOTS]
    }

    fn index(&mut self, ix: i32, iy: i32, layer: usize, dir: u8) -> u32 {
        let cell = self.cell_index(ix, iy) * self.p.layers.len() + layer;
        if self.head[cell] == NONE {
            self.head[cell] = self.blocks.len() as u32;
            let unknown = Slot { g: f32::MAX, parent: NONE, last_via: NONE, via: 0, closed: false };
            self.blocks.push(Block { ix, iy, layer: layer as u8, slots: [unknown; DIR_SLOTS] });
        }
        self.head[cell] * DIR_SLOTS as u32 + u32::from(dir)
    }

    fn relax(&mut self, at: (i32, i32), layer: usize, dir: u8, g: f32, parent: u32, last_via: u32, via: u8) {
        let index = self.index(at.0, at.1, layer, dir);
        let known = self.slot(index);
        if known.closed || g >= known.g {
            return;
        }
        (known.g, known.parent, known.last_via, known.via) = (g, parent, last_via, via);
        let f = g + self.heuristic(at.0, at.1, layer);
        self.open.push(OpenEntry { f, g, rec: index });
    }

    fn seed_start(&mut self, ctx: &mut Context<'_, '_>) {
        for k in 0..self.p.layers.len() {
            if !self.p.start_layers[k] {
                continue;
            }
            if self.p.start_exits.is_empty() {
                self.relax(self.start_at, k, DIR_NONE, 0.0, NONE, NONE, 0);
                continue;
            }
            for exit in self.p.start_exits {
                let dir = exit.dir;
                if self.p.orthogonal && diagonal(dir) {
                    continue;
                }
                let pitch = f64::from(self.p.pitch);
                let steps = ((f64::from(exit.length) / (dir_length(dir) * pitch)).ceil() as i32).max(1);
                let mut at = V2::new(self.start_at.0, self.start_at.1);
                let mut g = (f64::from(exit.penalty) / pitch) as f32;
                let mut ok = true;
                for _ in 0..steps {
                    let next = at + step(dir);
                    ok = self.inside(next) && {
                        let state = self.edge_state(ctx, at.x, at.y, dir, k);
                        state == State::Free || (state == State::Soft && ctx.soft.is_some())
                    };
                    g += self.step_cost(k, dir);
                    at = next;
                    if !ok {
                        break;
                    }
                }
                if ok {
                    self.relax((at.x, at.y), k, dir, g, NONE, NONE, 0);
                }
            }
        }
    }

    fn in_free_zone(&self, at: V2) -> bool {
        let near = |radius: i32, center: V2| radius > 0 && at.distance(center) <= f64::from(radius);
        near(self.p.free_radius_start, self.p.start) || near(self.p.free_radius_end, self.p.end)
    }

    fn segment_state(&self, ctx: &mut Context<'_, '_>, a: V2, b: V2, layer: usize) -> State {
        if self.in_free_zone((a + b) / 2.0) {
            return State::Free;
        }
        ctx.stats.collision_checks += 1;
        let layer = self.p.layers[layer];
        if self.p.ignore_nets.is_none() {
            if let Some(field) = ctx.field.as_deref_mut() {
                return field.segment_state(ctx.world, ctx.node, (a, b), layer, ctx.soft, &mut Vec::new());
            }
        }

        let segment = track(self.p.net, self.p.width, a, b, layer);
        let filter = |candidate: ItemRef<'_>| !self.p.ignore_nets.is_some_and(|nets| nets.contains(&candidate.net()));
        let options = CollisionSearchOptions { limit_count: 1, filter: Some(&filter), ..CollisionSearchOptions::default() };
        match ctx.world.check_colliding_opts(ctx.node, ItemRef::from(&segment), &options) {
            Some(_) => State::Blocked,
            None => State::Free,
        }
    }

    fn edge_state(&mut self, ctx: &mut Context<'_, '_>, ix: i32, iy: i32, dir: u8, layer: usize) -> State {
        let (from, dir) = if dir >= 4 { (V2::new(ix, iy) + step(dir), opposite(dir)) } else { (V2::new(ix, iy), dir) };
        let edge = self.cell_index(from.x, from.y) * self.p.layers.len() + layer;
        let shift = dir * 2;
        match (self.edges[edge] >> shift) & 3 {
            1 => return State::Free,
            2 => return State::Blocked,
            3 => return State::Soft,
            _ => {}
        }
        let to = from + step(dir);
        let state = self.segment_state(ctx, self.cell_pos(from.x, from.y), self.cell_pos(to.x, to.y), layer);
        self.edges[edge] |= (state as u8) << shift;
        state
    }

    fn in_via_zone(&self, ix: i32, iy: i32) -> bool {
        if self.p.via_zone_radius <= 0 {
            return true;
        }
        let r2 = f64::from(self.p.via_zone_radius) * f64::from(self.p.via_zone_radius);
        let pos = self.cell_pos(ix, iy).to_v2d();
        let near = |center: V2| (pos - center.to_v2d()).squared_euclidean_norm() <= r2;
        near(self.p.start) || near(self.p.end)
    }

    fn via_spaced(&self, rec: &Rec) -> bool {
        if rec.last_via == NONE {
            return true;
        }
        let pitch = f64::from(self.p.pitch);
        let apart = V2D::new(
            f64::from(rec.last_via as i32 % self.w - rec.ix) * pitch,
            f64::from(rec.last_via as i32 / self.w - rec.iy) * pitch,
        );
        apart.squared_euclidean_norm() >= f64::from(self.p.min_via_spacing) * f64::from(self.p.min_via_spacing)
    }

    fn via_question(&self, kind: usize) -> ViaQuestion<'a> {
        let via = &self.p.via_kinds[kind];
        ViaQuestion { kind, proto: &via.proto, hole_to_hole: self.p.hole_to_hole, in_own_pad: via.in_pad }
    }

    fn via_state(&mut self, ctx: &mut Context<'_, '_>, ix: i32, iy: i32, kind: usize) -> State {
        let index = self.cell_index(ix, iy) * self.p.via_kinds.len() + kind;
        if let Some(state) = self.via_state[index] {
            return state;
        }
        let pos = self.cell_pos(ix, iy);
        let question = self.via_question(kind);
        ctx.stats.collision_checks += 1;

        let answer = match ctx.field.as_deref_mut() {
            Some(field) if self.p.ignore_nets.is_none() && self.p.via_field => {
                field.via_state(ctx.world, ctx.node, &question, pos, ctx.soft, &mut Vec::new())
            }
            _ => None,
        };
        let mut state = answer.unwrap_or_else(|| if self.via_clear(ctx, &question, pos) { State::Free } else { State::Blocked });
        if state != State::Blocked && ctx.via_allowed.as_mut().is_some_and(|allowed| !allowed(kind, pos)) {
            state = State::Blocked;
        }
        self.via_state[index] = Some(state);
        state
    }

    fn via_clear(&self, ctx: &Context<'_, '_>, question: &ViaQuestion<'_>, pos: V2) -> bool {
        let mut via = question.proto.clone();
        via.set_pos(pos);
        let item = ItemRef::from(&via);
        let own_net = |candidate: ItemRef<'_>| candidate.net() == self.p.net;
        let own = CollisionSearchOptions { filter: Some(&own_net), ..own_copper_options(question.in_own_pad) };
        ctx.world.check_colliding(ctx.node, item, -1).is_none()
            && ctx.world.check_colliding_opts(ctx.node, item, &own).is_none()
            && via_holes_clear(ctx.world, ctx.node, item, question.hole_to_hole)
    }

    fn is_goal_candidate(&self, ix: i32, iy: i32) -> bool {
        let pitch = f64::from(self.p.pitch);
        let dx = (f64::from(ix) - self.tx) * pitch;
        let dy = (f64::from(iy) - self.ty) * pitch;
        let r = f64::from(self.p.end_radius);
        dx * dx + dy * dy <= r * r
    }

    fn approach_state(&self, ctx: &mut Context<'_, '_>, path: &ShapeLineChain, layer: i32) -> State {
        ctx.stats.collision_checks += 1;
        if let (Some(field), Some(_)) = (ctx.field.as_deref_mut(), ctx.soft) {
            let mut worst = State::Free;
            for i in 0..path.segment_count() {
                let seg = path.csegment(i);
                match field.segment_state(ctx.world, ctx.node, (seg.a, seg.b), layer, ctx.soft, &mut Vec::new()) {
                    State::Free => {}
                    State::Soft => worst = State::Soft,
                    State::Blocked => return State::Blocked,
                }
            }
            return worst;
        }
        if line_blocked(ctx.world, ctx.node, path, self.p.width, layer, self.p.net) { State::Blocked } else { State::Free }
    }

    fn goal_approaches(&mut self, ctx: &mut Context<'_, '_>, ix: i32, iy: i32, layer: usize) -> Rc<Vec<Approach>> {
        let key = self.cell_index(ix, iy) * self.p.layers.len() + layer;
        if let Some(known) = self.approaches.get(&key) {
            return Rc::clone(known);
        }

        let free_end = self.in_free_zone(self.p.end);
        let min_segment = if free_end { 0 } else { (self.p.pitch / 4).max(self.p.width) };
        let mut approaches = Vec::new();

        for path in approach_paths(self.cell_pos(ix, iy), self.p.end, self.p.end_exits, self.p.orthogonal, min_segment) {
            let state = if path.point_count() >= 2 && !free_end {
                self.approach_state(ctx, &path, self.p.layers[layer])
            } else {
                State::Free
            };
            if state == State::Blocked {
                continue;
            }

            let first_dir = if path.point_count() >= 2 { direction_of(path.cpoint(1) - path.cpoint(0)) } else { None };
            let steps = (path.length() / i64::from(self.p.pitch)) as f64;
            let bends = f64::from((path.segment_count() - 1).max(0)) * self.p.bend_cost;
            let soft = if state == State::Soft { 3.0 * self.p.soft_cost } else { 0.0 };
            let mut cost = (steps + bends + soft) as f32;

            if path.segment_count() >= 1 {
                let last = path.csegment(-1);
                let out = direction_of(last.a - last.b);
                for exit in self.p.end_exits.iter().filter(|exit| Some(exit.dir) == out) {
                    cost += (f64::from(exit.penalty) / f64::from(self.p.pitch)) as f32;
                }
            }
            approaches.push(Approach { path, first_dir, cost });
        }

        let approaches = Rc::new(approaches);
        self.approaches.insert(key, Rc::clone(&approaches));
        approaches
    }

    fn build_result(&mut self, ctx: &mut Context<'_, '_>, goal: u32, approach: usize) -> Found {
        let mut chain = Vec::new();
        let mut at = goal;
        while at != NONE {
            let rec = self.rec(at);
            chain.push(rec);
            at = rec.parent;
        }
        chain.reverse();

        let last = self.rec(goal);
        let approaches = self.goal_approaches(ctx, last.ix, last.iy, last.layer as usize);
        let approach = &approaches[approach].path;

        let mut result = Found::default();
        let mut run = ShapeLineChain::new();
        let mut layer = chain[0].layer;
        run.append(self.p.start, false);
        run.append(self.cell_pos(chain[0].ix, chain[0].iy), false);

        for rec in &chain[1..] {
            let pos = self.cell_pos(rec.ix, rec.iy);
            if rec.layer != layer {
                result.runs.push(std::mem::replace(&mut run, ShapeLineChain::new()));
                result.run_layers.push(self.p.layers[layer as usize]);
                result.vias.push(pos);
                result.via_kinds.push((rec.via as usize).saturating_sub(1));
                layer = rec.layer;
            }
            run.append(pos, false);
        }
        for &p in approach.cpoints() {
            run.append(p, false);
        }
        result.runs.push(run);
        result.run_layers.push(self.p.layers[layer as usize]);

        if ctx.soft.is_some() {
            self.collect_soft_hits(ctx, &chain, approach, &mut result.soft_hits);
        }
        for run in &mut result.runs {
            *run = simplify_exact(run);
        }
        result
    }

    fn collect_soft_hits(&self, ctx: &mut Context<'_, '_>, chain: &[Rec], approach: &ShapeLineChain, hits: &mut Vec<ItemId>) {
        let (world, node, soft) = (ctx.world, ctx.node, ctx.soft);
        let Some(field) = ctx.field.as_deref_mut() else { return };
        let layer = |rec: &Rec| self.p.layers[rec.layer as usize];

        for pair in chain.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            let to = self.cell_pos(b.ix, b.iy);
            if a.layer == b.layer {
                field.segment_state(world, node, (self.cell_pos(a.ix, a.iy), to), layer(b), soft, hits);
            } else if b.via > 0 {
                field.via_state(world, node, &self.via_question(b.via as usize - 1), to, soft, hits);
            }
        }

        let (first, last) = (&chain[0], &chain[chain.len() - 1]);
        let from = self.cell_pos(first.ix, first.iy);
        if self.p.start != from {
            field.segment_state(world, node, (self.p.start, from), layer(first), soft, hits);
        }
        for i in 0..approach.segment_count() {
            let seg = approach.csegment(i);
            field.segment_state(world, node, (seg.a, seg.b), layer(last), soft, hits);
        }
    }
}

pub(super) fn line_blocked(world: &World<'_>, node: NodeId, path: &ShapeLineChain, width: i32, layer: i32, net: NetHandle) -> bool {
    let mut line = Line::default();
    line.set_shape(path.clone());
    line.set_width(width);
    line.base.set_layer(layer);
    line.base.net = net;
    world.check_colliding(node, ItemRef::from(&line), -1).is_some()
}

pub(super) fn via_holes_clear(world: &World<'_>, node: NodeId, via: ItemRef<'_>, hole_to_hole: i32) -> bool {
    let Some(hole) = via.hole().filter(|_| hole_to_hole > 0) else { return true };
    world.check_colliding_opts(node, hole, &hole_options(hole_to_hole)).is_none()
}
