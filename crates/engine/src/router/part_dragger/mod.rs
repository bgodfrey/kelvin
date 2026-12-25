use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;
use crate::kiid::Kiid;

use super::maze::Patience;
use super::pns_algo_base::AlgoCtx;
use super::pns_counters::{self, Counter};
use super::pns_item::{ItemId, ItemRef, NetHandle, ANY_T, ARC_T, HOLE_T, MK_LOCKED, SEGMENT_T, SOLID_T, VIA_T};
use super::pns_itemset::ItemSet;
use super::pns_line::Line;
use super::pns_link_holder::LinkHolder;
use super::pns_node::{CollisionSearchOptions, NodeId, Obstacle, World};
use super::pns_optimizer::{Optimizer, KEEP_TOPOLOGY, MERGE_SEGMENTS};
use super::pns_router::commit_routing;
use super::pns_walkaround::{WalkPolicy, Walkaround, WalkaroundStatus};
use pieces::{holds, lift, pieces, touching};

mod mend;
pub(super) mod pieces;
mod push;
mod tether;
mod vias;

pub use push::PartBody;

const WAYS_TRIED: usize = 14;
const TIDIED_BESIDE: usize = 3;
const WALK_STRETCH: f64 = 2.0;
const WALK_ROOM: f64 = 4e6;

#[derive(Clone, Copy)]
struct Effort {
    checks: u64,
    cells: usize,
}

const PLACE_RULE_COST: u64 = 3;
const AT_ONCE: Effort = Effort { checks: 6_000, cells: 60_000 };
const AT_REST: Effort = Effort { checks: 2_000_000, cells: 40_000_000 };

fn checks_done() -> u64 {
    pns_counters::get(Counter::CollisionPairs) + PLACE_RULE_COST * pns_counters::get(Counter::PlaceRuleChecks)
}

#[derive(Default)]
struct Budget {
    checks_end_at: u64,
    cells_left: Cell<usize>,
    patience: Patience,
}

impl Budget {
    fn new(effort: Effort, patience: Patience) -> Budget {
        Budget { checks_end_at: checks_done() + effort.checks, cells_left: Cell::new(effort.cells), patience }
    }

    fn is_spent(&self) -> bool {
        checks_done() > self.checks_end_at || self.patience.is_out()
    }

    fn takes_cells(&self, count: usize) -> bool {
        let left = self.cells_left.get().checked_sub(count);
        self.cells_left.set(left.unwrap_or(0));
        left.is_some() && !self.is_spent()
    }
}

#[derive(Clone)]
struct Tether {
    source: usize,
    line: Line,
    ends: [Option<usize>; 2],
    held: [bool; 2],
}

struct Rider {
    item: ItemId,
    body: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocked {
    ByPart(Kiid),
    ByCopper(Option<Kiid>),
    NoRoom,
}

struct Placed {
    node: NodeId,
    moved: ItemSet,
    offsets: Vec<V2>,
}

struct Attempt {
    node: NodeId,
    moved: Vec<ItemId>,
    rigid: Vec<Line>,
    waiting: Vec<Line>,
}

pub struct PartDragger {
    world: NodeId,
    start: V2,
    bodies: Vec<PartBody>,
    dragged: usize,
    push_parts: bool,
    active: BTreeSet<usize>,
    riders: Vec<Rider>,
    sources: Vec<Line>,
    tethers: Vec<Tether>,
    known: BTreeSet<ItemId>,
    legal: Option<Placed>,
    blocked: Option<Blocked>,
    budget: Budget,
    unfinished: Option<V2>,
}

impl PartDragger {
    pub fn new(world: NodeId, bodies: Vec<PartBody>, dragged: usize) -> PartDragger {
        PartDragger {
            world,
            start: V2::ZERO,
            bodies,
            dragged,
            push_parts: false,
            active: BTreeSet::new(),
            riders: Vec::new(),
            sources: Vec::new(),
            tethers: Vec::new(),
            known: BTreeSet::new(),
            legal: None,
            blocked: None,
            budget: Budget::default(),
            unfinished: None,
        }
    }

    pub fn set_world(&mut self, world: NodeId) {
        self.world = world;
    }

    pub fn set_push_parts(&mut self, push_parts: bool, neighbours: Option<Vec<PartBody>>) {
        self.push_parts = push_parts;
        self.bodies.extend(neighbours.into_iter().flatten());
    }

    pub fn knows_neighbours(&self) -> bool {
        self.bodies.len() > self.dragged
    }

    pub fn dragged_parts(&self) -> Vec<Kiid> {
        self.bodies[..self.dragged].iter().map(|body| body.uuid).collect()
    }

    pub fn start(&mut self, world: &World<'_>, p: V2) -> bool {
        self.start = p;
        self.prepare(world, 0..self.dragged);
        !self.riders.is_empty()
    }

    fn prepare(&mut self, world: &World<'_>, moving: impl Iterator<Item = usize>) {
        let known = self.active.len();
        self.active.extend(moving);
        if self.active.len() == known {
            return;
        }
        self.riders.clear();
        self.sources.clear();
        self.tethers.clear();

        let mut anchors: BTreeMap<(V2, NetHandle), usize> = BTreeMap::new();
        let mut tied: Vec<ItemId> = Vec::new();
        let mut riding = BTreeSet::new();
        for &body in &self.active {
            for &solid in &self.bodies[body].solids {
                self.riders.push(Rider { item: solid, body });
                riding.insert(solid);
                let item = world.item(solid);
                if !item.is_routable() || item.net().is_null() {
                    continue;
                }
                let pad = item.as_solid().expect("a part moves its pads as solids");
                let joint = world.find_joint_for(self.world, pad.pos, &item);
                let linked = joint.iter().flat_map(|joint| joint.link_list().iter().copied()).collect::<BTreeSet<ItemId>>();
                for link in linked.into_iter().chain(touching(world, self.world, item, SEGMENT_T | ARC_T | VIA_T)) {
                    let linked = world.item(link);
                    if !linked.of_kind(VIA_T) {
                        tied.push(link);
                    } else if !linked.is_virtual() && linked.base().marker & MK_LOCKED == 0 && pad.base.layers.overlaps(&linked.layers()) && holds(&item, pad.base.layers.start(), linked.anchor(0)) && riding.insert(link) {
                        self.riders.push(Rider { item: link, body });
                        anchors.insert((linked.anchor(0), linked.net()), body);
                        let joint = world.find_joint_for(self.world, linked.anchor(0), &linked);
                        tied.extend(joint.iter().flat_map(|joint| joint.link_list().iter().copied()));
                    }
                }
            }
        }

        let mut pads: BTreeMap<NetHandle, Vec<(ItemId, usize)>> = BTreeMap::new();
        for rider in &self.riders {
            pads.entry(world.item(rider.item).net()).or_default().push((rider.item, rider.body));
        }
        let mut gone = BTreeSet::new();
        for link in tied {
            if !world.item(link).of_kind(SEGMENT_T | ARC_T) || gone.contains(&link) {
                continue;
            }
            let line = world.assemble_line(self.world, link);
            gone.extend(line.links().iter().copied());
            let layer = line.base.layers.start();
            let body_at = |end: V2| {
                let in_pad = || pads.get(&line.base.net)?.iter().find(|(pad, _)| holds(&world.item(*pad), layer, end)).map(|(_, body)| *body);
                anchors.get(&(end, line.base.net)).copied().or_else(in_pad)
            };
            let locked: Vec<ItemId> = line.links().iter().copied().filter(|link| world.item(*link).base().marker & MK_LOCKED != 0).collect();
            let held_at = |end: V2| locked.iter().any(|link| holds(&world.item(*link), layer, end));
            let source = self.sources.len();
            self.tethers.extend(pieces(world, self.world, &line).into_iter().map(|line| {
                let ends = [line.cpoint(0), line.clast_point()];
                Tether { source, ends: ends.map(body_at), held: ends.map(held_at), line }
            }));
            self.sources.push(line);
        }

        let mut known = BTreeSet::new();
        let riders = self.riders.iter().map(|rider| world.item(rider.item));
        for item in riders.chain(self.sources.iter().map(ItemRef::from)) {
            let mut found = BTreeSet::new();
            world.query_colliding(self.world, item, &mut found, &CollisionSearchOptions::default());
            known.extend(found.iter().filter_map(|obstacle| obstacle.item.stored()));
        }
        self.known = known;
    }

    fn collisions(&self, world: &World<'_>, node: NodeId, item: ItemRef<'_>) -> BTreeSet<Obstacle> {
        let fresh = |item: ItemRef<'_>| item.id.is_none_or(|id| !self.known.contains(&id));
        let options = CollisionSearchOptions { filter: (!self.known.is_empty()).then_some(&fresh), ..CollisionSearchOptions::default() };
        let mut found = BTreeSet::new();
        world.query_colliding(node, item, &mut found, &options);
        found
    }

    fn free(&self, world: &World<'_>, node: NodeId, line: &Line, kinds: i32) -> bool {
        let fresh = |item: ItemRef<'_>| item.id.is_none_or(|id| !self.known.contains(&id));
        let options = CollisionSearchOptions { kind_mask: kinds, limit_count: 1, filter: (!self.known.is_empty()).then_some(&fresh), ..CollisionSearchOptions::default() };
        world.check_colliding_opts(node, ItemRef::from(line), &options).is_none()
    }

    fn best_way(&self, world: &World<'_>, node: NodeId, tether: &Tether, ways: Vec<ShapeLineChain>) -> Result<Line, Line> {
        let shaped = |chain: ShapeLineChain| {
            let mut line = tether.line.clone();
            line.clear_links();
            line.set_shape(chain);
            line
        };
        let mut past_solids = None;
        let mut tidiest = None;
        for line in ways.into_iter().map(shaped).filter(|line| !line.has_loops()).take(WAYS_TRIED) {
            if self.free(world, node, &line, ANY_T) {
                return Ok(line);
            }
            if past_solids.is_none() && self.free(world, node, &line, SOLID_T) {
                past_solids = Some(line);
            } else if tidiest.is_none() {
                tidiest = Some(line);
            }
        }
        match past_solids.or(tidiest) {
            Some(line) => Err(line),
            None => Ok(shaped(ShapeLineChain::new())),
        }
    }

    fn reroute(&self, world: &World<'_>, node: NodeId, tether: &Tether, shift: [Option<V2>; 2]) -> Result<Line, Line> {
        let width = tether.line.width();
        let first = &tether.line.line;
        let to = |chain: &ShapeLineChain, end: usize| chain.cpoint(0) + shift[end].unwrap_or_default();
        let backward = |chain: ShapeLineChain| tether::rerouted(&chain.reverse(), to(&chain.reverse(), 1), width, tether.held[1]);
        let ways = match shift {
            [Some(_), None] => tether::rerouted(first, to(first, 0), width, tether.held[0]),
            [Some(_), Some(_)] => tether::rerouted(first, to(first, 0), width, tether.held[0]).into_iter().next().map(backward).unwrap_or_default(),
            _ => backward(first.clone()),
        };
        self.best_way(world, node, tether, ways)
    }

    fn ride(&self, world: &mut World<'_>, node: NodeId, offsets: &[V2]) -> Vec<ItemId> {
        let mut moved = Vec::with_capacity(self.riders.len());
        let moving = || self.riders.iter().filter(|rider| offsets[rider.body] != V2::ZERO);
        for rider in moving() {
            world.remove(node, rider.item);
        }
        for rider in moving() {
            let offset = offsets[rider.body];
            let marker = world.item(rider.item).base().marker;
            let id = if let Some(solid) = world.item(rider.item).as_solid() {
                let mut copy = solid.clone();
                copy.set_pos(solid.pos + offset);
                world.add_solid(node, copy)
            } else {
                let mut copy = world.item(rider.item).as_via().expect("a rider is a pad or a via").clone_item();
                copy.set_pos(copy.pos + offset);
                world.add_via(node, copy)
            };
            world.base_mut(id).mark(marker);
            moved.push(id);
        }
        moved
    }

    fn place(&self, ctx: &mut AlgoCtx<'_, '_>, top: NodeId, offsets: &[V2]) -> Result<ItemSet, Blocked> {
        let world = &mut *ctx.world;
        let moved = self.ride(world, top, offsets);
        let mut attempt = Attempt { node: top, moved, rigid: Vec::new(), waiting: Vec::new() };
        let shift = |tether: &Tether| tether.ends.map(|end| end.map(|body| offsets[body]).filter(|offset| *offset != V2::ZERO));
        let moving: BTreeSet<usize> = self.tethers.iter().filter(|tether| shift(tether).iter().any(Option::is_some)).map(|tether| tether.source).collect();
        for source in &moving {
            world.remove_line(top, &mut self.sources[*source].clone());
        }
        for (tether, shift) in self.tethers.iter().filter(|tether| moving.contains(&tether.source)).map(|tether| (tether, shift(tether))) {
            if shift == [None, None] {
                world.add_line(top, &mut tether.line.clone(), false);
                continue;
            }
            if let Some(offset) = shift[0].filter(|_| shift[0] == shift[1]) {
                let mut line = tether.line.clone();
                line.clear_links();
                line.line.move_by(offset);
                world.add_line(top, &mut line, false);
                attempt.rigid.push(line);
                continue;
            }
            match self.reroute(world, top, tether, shift) {
                Ok(line) if line.segment_count() == 0 => {}
                Ok(mut line) => world.add_line(top, &mut line, false),
                Err(line) => attempt.waiting.push(line),
            }
            if self.budget.is_spent() {
                return Err(Blocked::NoRoom);
            }
        }

        let pressed = self.pressed(world, &attempt)?;
        self.move_vias(ctx.world, &mut attempt, pressed)?;
        self.lift_traces(ctx.world, &mut attempt)?;
        self.make_way(ctx, &mut attempt)?;
        let mut moved = ItemSet::new();
        attempt.moved.iter().for_each(|id| moved.add(*id));
        Ok(moved)
    }

    fn pressed(&self, world: &World<'_>, attempt: &Attempt) -> Result<BTreeSet<ItemId>, Blocked> {
        let mut pressed = BTreeSet::new();
        let solids = attempt.moved.iter().map(|id| world.item(*id));
        for item in solids.chain(attempt.rigid.iter().map(ItemRef::from)) {
            for hit in self.collisions(world, attempt.node, item).iter().filter_map(|obstacle| obstacle.item.stored()) {
                let hit = if world.item(hit).of_kind(HOLE_T) { ItemId(hit.0 - 1) } else { hit };
                let item = world.item(hit);
                let fixed = item.base().marker & MK_LOCKED != 0 || !item.of_kind(SEGMENT_T | ARC_T | VIA_T);
                if fixed || attempt.moved.contains(&hit) {
                    let owner = item.parent().map(|parent| Blocked::ByPart(parent.uuid));
                    return Err(owner.unwrap_or(Blocked::ByCopper(item.board_item().map(|on_board| on_board.uuid))));
                }
                pressed.insert(hit);
            }
        }
        Ok(pressed)
    }

    fn lift_traces(&self, world: &mut World<'_>, attempt: &mut Attempt) -> Result<(), Blocked> {
        let mut lifted = BTreeSet::new();
        for id in self.pressed(world, attempt)? {
            if world.item(id).of_kind(VIA_T) {
                return Err(Blocked::NoRoom);
            }
            attempt.waiting.extend(lift(world, attempt.node, id, &mut lifted).ok_or(Blocked::ByCopper(None))?);
        }
        Ok(())
    }

    fn make_way(&self, ctx: &mut AlgoCtx<'_, '_>, attempt: &mut Attempt) -> Result<(), Blocked> {
        let mut stuck = std::mem::take(&mut attempt.waiting);
        stuck.retain(|line| !self.budget.is_spent() && !self.walk(ctx, attempt.node, line));
        if self.budget.is_spent() || !self.mend(ctx, attempt.node, stuck) {
            return Err(Blocked::NoRoom);
        }
        Ok(())
    }

    fn walk(&self, ctx: &mut AlgoCtx<'_, '_>, node: NodeId, line: &Line) -> bool {
        if self.free(ctx.world, node, line, ANY_T) {
            return self.lay(ctx, node, line, line.clone()).is_some();
        }
        let mut walkaround = Walkaround::new(node, ctx.settings);
        walkaround.set_allowed_policies(&[WalkPolicy::Shortest]);
        walkaround.set_length_limit(true, WALK_STRETCH + WALK_ROOM / (line.line.length() as f64).max(1.0));
        let mut result = walkaround.route(ctx.world, ctx.settings, line);
        let shortest = WalkPolicy::Shortest as usize;
        result.status[shortest] == WalkaroundStatus::Done && self.lay(ctx, node, line, std::mem::take(&mut result.lines[shortest])).is_some()
    }

    fn tidied(&self, ctx: &AlgoCtx<'_, '_>, node: NodeId, before: &Line, line: &Line) -> Line {
        let (old, new) = (before.line.cpoints(), line.line.cpoints());
        let kept = old.iter().zip(new).take_while(|(old, new)| old == new).count();
        let kept_after = old.iter().rev().zip(new.iter().rev()).take_while(|(old, new)| old == new).count();
        let from = kept.saturating_sub(TIDIED_BESIDE) as i32;
        let to = (new.len() + TIDIED_BESIDE).saturating_sub(kept_after).min(new.len() - 1) as i32;
        let mut tidy = line.clone();
        if to - from < 2 || line.arc_count() > 0 {
            return tidy;
        }
        tidy.set_shape(line.line.slice(from, to));
        Optimizer::optimize_line(&mut tidy, MERGE_SEGMENTS | KEEP_TOPOLOGY, ctx.world, node, ctx.settings.get_corner_mode(), V2::ZERO);
        let mut chain = line.line.slice(0, from);
        chain.append_chain(&tidy.line);
        chain.append_chain(&line.line.slice(to, -1));
        chain.simplify2(true);
        tidy.set_shape(chain);
        tidy.clear_links();
        tidy
    }

    fn lay(&self, ctx: &mut AlgoCtx<'_, '_>, node: NodeId, before: &Line, mut line: Line) -> Option<Line> {
        line.clear_links();
        line.remove_via();
        let tidy = self.tidied(ctx, node, before, &line);
        let mut laid = [tidy, line].into_iter().find(|line| self.free(ctx.world, node, line, ANY_T))?;
        ctx.world.add_line(node, &mut laid, false);
        Some(laid)
    }

    fn together(&self, delta: V2) -> Vec<V2> {
        let mut offsets = vec![V2::ZERO; self.bodies.len()];
        offsets[..self.dragged].fill(delta);
        offsets
    }

    pub fn drag(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2) -> bool {
        let done = self.drag_with(ctx, p, AT_ONCE, Patience::default());
        self.unfinished = (!done && !matches!(self.blocked, Some(Blocked::ByPart(_)))).then_some(p);
        done
    }

    pub fn pushes_parts(&self) -> bool {
        self.push_parts
    }

    pub fn is_unfinished(&self) -> bool {
        self.unfinished.is_some()
    }

    pub fn settle(&mut self, ctx: &mut AlgoCtx<'_, '_>, patience: &Patience) {
        if let Some(p) = self.unfinished.take() {
            self.drag_with(ctx, p, AT_REST, patience.clone());
        }
    }

    fn drag_with(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, effort: Effort, patience: Patience) -> bool {
        self.budget = Budget::new(effort, patience);
        let delta = p - self.start;
        let offsets = if self.push_parts { push::make_room(&self.bodies, self.dragged, delta) } else { Ok(self.together(delta)) };
        let offsets = match offsets {
            Ok(offsets) => offsets,
            Err(part) => {
                self.blocked = Some(Blocked::ByPart(part));
                return false;
            }
        };
        self.prepare(ctx.world, offsets.iter().enumerate().filter(|(_, offset)| **offset != V2::ZERO).map(|(body, _)| body));

        let top = ctx.world.branch(self.world);
        match self.place(ctx, top, &offsets) {
            Ok(moved) => {
                if let Some(old) = self.legal.replace(Placed { node: top, moved, offsets }) {
                    ctx.world.delete_node(old.node);
                }
                self.blocked = None;
                true
            }
            Err(blocked) => {
                ctx.world.delete_node(top);
                self.blocked = Some(blocked);
                false
            }
        }
    }

    pub fn fix_route(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> bool {
        let Some(placed) = self.legal.take() else { return false };
        commit_routing(ctx.world, placed.node);
        true
    }

    pub fn offsets(&self) -> Vec<(Kiid, V2)> {
        let Some(placed) = &self.legal else { return Vec::new() };
        self.bodies.iter().zip(&placed.offsets).filter(|(_, offset)| **offset != V2::ZERO).map(|(body, offset)| (body.uuid, *offset)).collect()
    }

    pub fn blocked(&self) -> Option<Blocked> {
        self.blocked
    }

    pub fn current_node(&self) -> NodeId {
        self.legal.as_ref().map_or(self.world, |placed| placed.node)
    }

    pub fn traces(&self) -> ItemSet {
        self.legal.as_ref().map(|placed| placed.moved.clone()).unwrap_or_default()
    }
}
