use std::cell::Cell;

use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;

use super::maze::Patience;
use super::pns_algo_base::AlgoCtx;
use super::pns_item::{ItemRef, ItemView, NetHandle, ANY_T, SOLID_T};
use super::pns_itemset::ItemSet;
use super::pns_layerset::PnsLayerRange;
use super::pns_line::Line;
use super::pns_node::{NodeId, World};
use super::pns_router::commit_routing;
use super::pns_routing_settings::PnsMode;
use super::pns_sizes_settings::SizesSettings;
use super::pns_via::{Via, ViaType};
use super::pns_walkaround::{WalkPolicy, Walkaround, WalkaroundStatus};
use super::room::{drop_branch, shoved_aside};

mod bank;
mod frame;
mod front;
mod gather;
mod ghost;
mod knot;
mod loom;
mod site;
mod thread;
mod ways;

use bank::{exits, via_bank, Exit, Spacing, ViaSpacing};
use frame::Frame;
pub(super) use frame::Heading;
use knot::Knot;
use loom::Loom;
use ways::{ways, Bends};

const TURN: f64 = std::f64::consts::SQRT_2 - 1.0;
const WAYS_TRIED: usize = 48;
const WALKS_TRIED: usize = 3;
const SHOVES_TRIED: usize = 4;
const IN_HAND: usize = 60_000;
const AT_REST: usize = 6_000_000;
const HOMEWARD_EFFORT: usize = 2_000_000;
const SHORTEST_LEG: f64 = 100_000.0;
const PRESSED: f64 = 1e12;
const FAR: f64 = 1_000_000.0;
const TRY_AGAIN: f64 = 1_000_000.0;

#[derive(Clone, Copy, Debug)]
pub struct Target {
    pub at: V2,
    pub layers: PnsLayerRange,
    pub reach: Reach,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Reach([i32; 8]);

impl Reach {
    pub fn of(item: &ItemRef<'_>, at: V2, layer: i32) -> Reach {
        let hull = item.hull(0, 0, layer, None);
        let mut reach = [0; 8];
        for (reach, heading) in reach.iter_mut().zip(Heading::all()) {
            let along = |p: &V2| Frame { origin: at, heading }.ahead(*p) as f64 * heading.step_length();
            *reach = hull.cpoints().iter().map(along).fold(0.0, f64::max) as i32;
        }
        Reach(reach)
    }

    fn round(diameter: i32) -> Reach {
        Reach([(diameter + 1) / 2; 8])
    }

    fn past(&self, heading: Heading, room: i32) -> i64 {
        let reach = self.0[heading.index()];
        if reach == 0 { 0 } else { (f64::from(reach + room) / heading.step_length()).ceil() as i64 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StrandSize {
    pub width: i32,
    pub via_diameter: i32,
    pub via_drill: i32,
}

#[derive(Clone, Debug)]
pub struct Strand {
    pub net: NetHandle,
    pub start: V2,
    pub reach: Reach,
    pub layers: PnsLayerRange,
    pub size: StrandSize,
    pub target: Option<Target>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RibbonBlocked {
    NoRoom,
    NoRoomForVias,
    WrongLayer,
    Crossing { swapped: usize },
}

impl std::fmt::Display for RibbonBlocked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RibbonBlocked::NoRoom => f.write_str("The ribbon has no room here"),
            RibbonBlocked::NoRoomForVias => f.write_str("No room for the vias here"),
            RibbonBlocked::WrongLayer => f.write_str("The pads at the other end are on another layer"),
            RibbonBlocked::Crossing { swapped } => write!(f, "The pads at the other end are in another order: {swapped} traces would cross"),
        }
    }
}

struct Stop {
    node: NodeId,
    open: NodeId,
    layer: i32,
    from: From,
}

#[derive(Clone)]
enum From {
    Scattered(Vec<(V2, Reach)>),
    Flush { frame: Frame, ends: Vec<V2> },
}

struct Shown {
    order: Vec<usize>,
    top: Option<NodeId>,
    node: NodeId,
    heads: Vec<Line>,
    end: Frame,
    flush: bool,
    aim: Aim,
    ghost: Option<Vec<Line>>,
}

pub struct RibbonPlacer {
    strands: Vec<Strand>,
    layer: i32,
    stops: Vec<Stop>,
    shown: Option<Shown>,
    placing_via: bool,
    through: PnsLayerRange,
    via_layers: PnsLayerRange,
    via_type: ViaType,
    posture: usize,
    cursor: V2,
    blocked: Option<RibbonBlocked>,
    committed: bool,
    loom: Option<Loom>,
    knots: Vec<Knot>,
    gave_up: Option<V2>,
    loose: Vec<Knot>,
    allowed: Cell<usize>,
    patience: Patience,
    unfinished: bool,
    at_rest: bool,
    rest_waits: bool,
    ghost_loom: Option<(Vec<usize>, usize, Loom)>,
}

#[derive(Clone)]
struct Way {
    cost: f64,
    exit: Exit,
    landing: Option<Exit>,
    guide: Vec<V2>,
}

#[derive(Clone)]
struct Plan {
    order: Vec<usize>,
    paths: Vec<Vec<V2>>,
    end: Frame,
    flush: bool,
    aim: Aim,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Aim {
    Cursor,
    Vias,
    Targets,
}

impl Shown {
    fn new(plan: Plan, top: Option<NodeId>, node: NodeId, heads: Vec<Line>) -> Shown {
        Shown { order: plan.order, top, node, heads, end: plan.end, flush: plan.flush, aim: plan.aim, ghost: None }
    }
}

impl RibbonPlacer {
    pub fn new(strands: Vec<Strand>, layer: i32, through: PnsLayerRange) -> RibbonPlacer {
        RibbonPlacer {
            strands,
            layer,
            stops: Vec::new(),
            shown: None,
            placing_via: false,
            through,
            via_layers: through,
            via_type: ViaType::Through,
            posture: 0,
            cursor: V2::ZERO,
            blocked: None,
            committed: false,
            loom: None,
            knots: Vec::new(),
            gave_up: None,
            loose: Vec::new(),
            allowed: Cell::new(0),
            patience: Patience::default(),
            unfinished: false,
            at_rest: false,
            rest_waits: false,
            ghost_loom: None,
        }
    }

    pub fn start(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> bool {
        if self.strands.len() < 2 || self.strands.iter().any(|strand| !strand.layers.overlaps_layer(self.layer)) {
            return false;
        }
        let anchors = self.strands.iter().map(|strand| (strand.start, strand.reach)).collect();
        self.push_stop(ctx.world, World::ROOT, From::Scattered(anchors));
        true
    }

    fn push_stop(&mut self, world: &mut World<'_>, node: NodeId, from: From) {
        let open = world.branch(node);
        for strand in &self.strands {
            for item in world.all_items_in_net(open, strand.net, ANY_T) {
                world.remove(open, item);
            }
        }
        self.loom = None;
        self.gave_up = None;
        self.stops.push(Stop { node, open, layer: self.layer, from });
    }

    fn stop(&self) -> &Stop {
        self.stops.last().expect("a ribbon starts at its pads")
    }

    pub fn blocked(&self) -> Option<RibbonBlocked> {
        self.blocked.filter(|_| !self.unfinished)
    }

    pub fn set_sizes(&mut self, sizes: Vec<StrandSize>) {
        self.strands.iter_mut().zip(sizes).for_each(|(strand, size)| strand.size = size);
        self.loosen();
    }

    pub fn update_sizes(&mut self, sizes: &SizesSettings) {
        self.via_type = sizes.via_type;
        self.via_layers = if sizes.via_type == ViaType::Through { self.through } else { PnsLayerRange::new(sizes.get_layer_top(), sizes.get_layer_bottom()) };
    }

    pub fn strands(&self) -> &[Strand] {
        &self.strands
    }

    fn line(&self, strand: usize, points: &[V2]) -> Line {
        let mut line = Line::default();
        line.base.net = self.strands[strand].net;
        line.base.set_layer(self.layer);
        line.set_width(self.strands[strand].size.width);
        let mut chain = ShapeLineChain::from_points(points, false);
        chain.simplify2(true);
        line.set_shape(chain);
        line
    }

    fn via(&self, strand: usize, at: V2) -> Via {
        let size = self.strands[strand].size;
        Via::new(at, self.via_layers, size.via_diameter, size.via_drill, self.strands[strand].net, self.via_type)
    }

    fn corner(&self, world: &World<'_>) -> f64 {
        let half = (1..self.strands.len()).map(|strand| f64::from(self.gap(world, strand - 1, strand))).sum::<f64>() / 2.0;
        half.max(200_000.0) * 0.5
    }

    fn bends(&self, spacing: &Spacing) -> Bends {
        let half = spacing.half_width();
        Bends { lead: half * TURN + SHORTEST_LEG, link: 2.0 * half * TURN + SHORTEST_LEG, corner: half.max(200_000.0) * 0.5 }
    }

    fn via_banks(&self, world: &World<'_>, order: &[usize], at: V2) -> Vec<Exit> {
        let vias: Vec<Via> = order.iter().map(|&strand| self.via(strand, V2::ZERO)).collect();
        let gap = |a: usize, b: usize| self.gap(world, order[a], order[b]);
        let spacing = |a: usize, b: usize| {
            let clearance = |a: ItemRef<'_>, b: ItemRef<'_>| world.get_clearance(a, b, false).max(0);
            let copper = |a: usize, b: usize| clearance(ItemRef::from(&vias[a]), ItemRef::from(&vias[b]));
            let line = |lane: usize| self.line(order[lane], &[V2::ZERO, V2::new(1, 0)]);
            let size = |lane: usize| self.strands[order[lane]].size;
            let past = |via: usize, lane: usize| (size(via).via_diameter + size(lane).width + 1) / 2 + clearance(ItemRef::from(&vias[via]), ItemRef::from(&line(lane)));
            let hole = |via: usize| ItemRef { id: None, view: ItemView::Hole(&vias[via].hole, None) };
            let holes = (size(a).via_drill + size(b).via_drill + 1) / 2 + clearance(hole(a), hole(b));
            ViaSpacing { beside_lane: past(a, b).max(past(b, a)) + self.pitch(world), between_vias: ((size(a).via_diameter + size(b).via_diameter + 1) / 2 + copper(a, b)).max(holes) + 2 }
        };
        let banks = Heading::all().filter_map(|arriving| via_bank(at, arriving, order.len(), gap, spacing));
        banks.map(|mut bank| {
            bank.order.iter_mut().for_each(|lane| *lane = order[*lane]);
            bank
        }).collect()
    }

    fn landings(&self, world: &World<'_>, order: &[usize], aim: Aim, at: V2) -> Result<Vec<Exit>, RibbonBlocked> {
        if aim == Aim::Vias {
            return Ok(self.via_banks(world, order, at));
        }
        let targets: Option<Vec<Target>> = self.strands.iter().map(|strand| strand.target).collect();
        let targets = targets.ok_or(RibbonBlocked::NoRoom)?;
        if targets.iter().any(|target| !target.layers.overlaps_layer(self.layer)) {
            return Err(RibbonBlocked::WrongLayer);
        }
        let points: Vec<(V2, Reach)> = targets.iter().map(|target| (target.at, target.reach)).collect();
        let landings = exits(&points, |a, b| self.gap(world, a, b));
        let backwards: Vec<usize> = order.iter().rev().copied().collect();
        let swapped = landings.iter().map(|landing| bank::swapped(&landing.order, &backwards)).min().unwrap_or(0);
        let fitting: Vec<Exit> = landings.into_iter().filter(|landing| landing.order == backwards).collect();
        if fitting.is_empty() { Err(RibbonBlocked::Crossing { swapped }) } else { Ok(fitting) }
    }

    fn gap(&self, world: &World<'_>, a: usize, b: usize) -> i32 {
        let probe = |strand: usize| self.line(strand, &[V2::ZERO, V2::new(1, 0)]);
        let clearance = world.get_clearance(ItemRef::from(&probe(a)), ItemRef::from(&probe(b)), false).max(0);
        clearance + (self.strands[a].size.width + self.strands[b].size.width + 1) / 2 + 2
    }

    fn departures(&self, world: &World<'_>) -> Vec<Exit> {
        let gap = |a: usize, b: usize| self.gap(world, a, b);
        match &self.stop().from {
            From::Flush { frame, ends } => vec![Exit::flush(*frame, ends, gap)],
            From::Scattered(anchors) => {
                let mut exits = exits(anchors, gap);
                if self.stops.len() > 1 {
                    exits.retain(|exit| exit.order.is_sorted());
                }
                exits
            }
        }
    }

    fn clear(&self, world: &World<'_>, node: NodeId, plan: &Plan, kinds: i32) -> Option<Vec<Line>> {
        let count = plan.order.len();
        let outside_in = (0..count).map(|index| if index % 2 == 0 { index / 2 } else { count - 1 - index / 2 });
        let mut lines: Vec<Option<Line>> = vec![None; count];
        for lane in outside_in {
            let mut line = self.line(plan.order[lane], &plan.paths[lane]);
            if plan.aim == Aim::Vias && line.point_count() > 0 {
                line.append_via(&self.via(plan.order[lane], line.clast_point()));
            }
            if line.segment_count() == 0 || line.has_loops() || world.check_colliding(node, ItemRef::from(&line), kinds).is_some() {
                return None;
            }
            lines[lane] = Some(line);
        }
        let lines: Vec<Line> = lines.into_iter().flatten().collect();
        let reach = if plan.aim == Aim::Vias { 4 } else { 1 };
        let apart = |a: usize, b: usize| !ItemRef::from(&lines[a]).collide(ItemRef::from(&lines[b]), world, node, self.layer);
        let clear = (0..count).all(|a| (a + 1..count.min(a + 1 + reach)).all(|b| apart(a, b)));
        clear.then_some(lines)
    }

    fn plan(&self, way: &Way, aim: Aim) -> Option<Plan> {
        let Way { exit, landing, guide, .. } = way;
        let count = exit.order.len();
        let Some(last) = guide.len().checked_sub(2) else {
            let end = Frame { origin: exit.mouth(), heading: exit.frame.heading };
            return Some(Plan { order: exit.order.clone(), paths: exit.strands.clone(), end, flush: exit.is_flush(), aim });
        };
        let heading = Heading::of(guide[last], guide[last + 1]).unwrap_or_else(|| Heading::nearest(guide[last], guide[last + 1]));
        let paths = (0..count).map(|lane| {
            let mut path = exit.strands[lane].clone();
            path.extend(exit.spacing.lanes.beside(lane, guide)?);
            if let Some(landing) = landing {
                path.extend(landing.strands[count - 1 - lane].iter().rev());
            }
            path.dedup();
            Some(path)
        });
        let origin = landing.as_ref().map_or(guide[last + 1], |landing| landing.frame.origin);
        Some(Plan { order: exit.order.clone(), paths: paths.collect::<Option<_>>()?, end: Frame { origin, heading }, flush: landing.is_none(), aim })
    }

    fn pressed(&self, world: &World<'_>, exit: &Exit) -> f64 {
        let solid = |(&strand, points): (&usize, &Vec<V2>)| points.len() > 1 && world.check_colliding(self.stop().node, ItemRef::from(&self.line(strand, points)), SOLID_T).is_some();
        if exit.order.iter().zip(&exit.strands).any(solid) { PRESSED } else { 0.0 }
    }

    fn ways(&self, world: &World<'_>, to: V2, aim: Aim) -> Result<Vec<Way>, RibbonBlocked> {
        let mut wrong = RibbonBlocked::NoRoom;
        let mut found = Vec::new();
        for exit in self.departures(world) {
            let bends = self.bends(&exit.spacing);
            let cost = |exit: &Exit| bends.corner * f64::from(exit.bent as i32) + exit.depth_length();
            let (mouth, heading) = (exit.mouth(), exit.frame.heading);
            if aim == Aim::Cursor {
                found.extend(ways(mouth, heading, to, None, &bends).into_iter().map(|way| Way { cost: way.cost + cost(&exit), exit: exit.clone(), landing: None, guide: way.points }));
                found.extend(exit.towards(to).map(|exit| Way { cost: cost(&exit), exit, landing: None, guide: Vec::new() }));
                continue;
            }
            match self.landings(world, &exit.order, aim, to) {
                Ok(landings) => {
                    let leaving = cost(&exit) + self.pressed(world, &exit);
                    for landing in landings {
                        let landed = cost(&landing) + self.pressed(world, &landing);
                        let between = ways(mouth, heading, landing.mouth(), Some(landing.frame.heading.turned(4)), &bends);
                        found.extend(between.into_iter().map(|way| Way { cost: way.cost + leaving + landed, exit: exit.clone(), landing: Some(landing.clone()), guide: way.points }));
                    }
                }
                Err(why) => wrong = why,
            }
        }
        found.sort_by(|a, b| a.cost.total_cmp(&b.cost));
        if found.is_empty() { Err(wrong) } else { Ok(found) }
    }

    fn solve(&mut self, ctx: &mut AlgoCtx<'_, '_>, loom: &mut Option<Loom>, to: V2, aim: Aim) -> Result<Shown, RibbonBlocked> {
        let straight = self.ways(ctx.world, to, aim);
        let mut every: Vec<(Option<usize>, Way)> = straight.iter().flatten().take(WAYS_TRIED).map(|way| (None, way.clone())).collect();
        every.extend(self.ways_from_knots(ctx.world, to, aim));
        every.sort_by(|(_, a), (_, b)| a.cost.total_cmp(&b.cost));
        let mut postures = self.posture;
        let mut fallback = None;
        for (knot, way) in &every {
            let shown = match knot {
                None => self.laid(ctx.world, way, aim),
                Some(knot) => self.from_knot(*knot, |ribbon, _| ribbon.laid(ctx.world, way, aim)).and_then(|further| self.onwards(*knot, further)),
            };
            if let Some(shown) = shown {
                if postures == 0 {
                    return Ok(shown);
                }
                postures -= 1;
                fallback = Some(shown);
            }
        }
        if let Some(fallback) = fallback {
            return Ok(fallback);
        }
        let found = match straight {
            Err(why) if aim == Aim::Targets => {
                let onwards = self.woven_from_knots(ctx, to, aim);
                return onwards.or_else(|| self.homeward(ctx, loom)).ok_or(why);
            }
            Err(RibbonBlocked::NoRoom) if aim == Aim::Cursor => Vec::new(),
            found => found?,
        };
        self.rest_waits |= ctx.settings.mode().can_shove() && !self.at_rest;
        let hug_push = ctx.settings.mode() == PnsMode::HugThenShove && self.at_rest;
        if ctx.settings.mode() == PnsMode::Shove && self.at_rest {
            for plan in found.iter().take(SHOVES_TRIED).filter_map(|way| self.plan(way, aim)) {
                if let Some(shown) = self.shoved(ctx, plan) {
                    return Ok(shown);
                }
            }
        }
        if let Some(shown) = self.woven_from_knots(ctx, to, aim) {
            return Ok(shown);
        }
        let near = |gave_up: V2| f64::from(gave_up.x - to.x).hypot(f64::from(gave_up.y - to.y)) < TRY_AGAIN;
        let gave_up_near = aim == Aim::Cursor && self.gave_up.is_some_and(near);
        if gave_up_near && !hug_push {
            return Err(RibbonBlocked::NoRoom);
        }
        let shown = if gave_up_near {
            Err(RibbonBlocked::NoRoom)
        } else {
            let shown = self.woven(ctx, loom, to, aim, &found);
            if aim == Aim::Cursor {
                self.gave_up = (shown.is_err() && !self.is_spent()).then_some(to);
            }
            shown
        };
        if shown.is_err() && hug_push {
            for plan in found.iter().take(SHOVES_TRIED).filter_map(|way| self.plan(way, aim)) {
                if let Some(shoved) = self.shoved(ctx, plan) {
                    return Ok(shoved);
                }
            }
        }
        shown
    }

    fn laid(&self, world: &World<'_>, way: &Way, aim: Aim) -> Option<Shown> {
        let plan = self.plan(way, aim)?;
        let node = self.stop().node;
        self.clear(world, node, &plan, ANY_T).map(|heads| Shown::new(plan, None, node, heads))
    }

    fn woven(&self, ctx: &mut AlgoCtx<'_, '_>, loom: &mut Option<Loom>, to: V2, aim: Aim, found: &[Way]) -> Result<Shown, RibbonBlocked> {
        if aim == Aim::Vias {
            for way in found.iter().filter(|way| !way.guide.is_empty()).take(WALKS_TRIED) {
                let Some(guide) = self.walked(ctx, &way.exit, &way.guide, ANY_T) else { continue };
                if let Some(shown) = self.laid(ctx.world, &Way { guide, ..way.clone() }, aim) {
                    return Ok(shown);
                }
            }
            return Err(RibbonBlocked::NoRoom);
        }
        if loom.as_ref().is_none_or(|loom| !loom.holds(to)) {
            *loom = self.loom(ctx.world, to);
        }
        let holds = loom.as_mut().ok_or(RibbonBlocked::NoRoom)?;
        let at = if aim == Aim::Cursor { holds.nearest_open(to).ok_or(RibbonBlocked::NoRoom)? } else { to };
        let beside = (i64::from(at.x) - i64::from(to.x)).abs().max((i64::from(at.y) - i64::from(to.y)).abs()) > i64::from(holds.grid.pitch());
        let nearby = if beside { self.ways(ctx.world, at, aim).unwrap_or_default() } else { found.to_vec() };
        if aim == Aim::Cursor && self.stops.len() == 1
            && let Some(shown) = self.gathering(ctx, holds, at)
        {
            return Ok(shown);
        }
        for way in nearby.iter().take(WALKS_TRIED) {
            let split = if aim == Aim::Cursor { self.split(ctx.world, holds, way) } else { Some(way.clone()) };
            let Some(plan) = split.and_then(|way| self.plan(&way, aim)) else { continue };
            if let Some(shown) = self.threaded(ctx, holds, &plan) {
                return Ok(shown);
            }
        }
        let last = match aim {
            Aim::Cursor if self.stops.len() > 1 => self.gathering(ctx, holds, at),
            Aim::Cursor => None,
            _ => self.homeward(ctx, loom),
        };
        last.ok_or(RibbonBlocked::NoRoom)
    }

    fn homeward(&self, ctx: &mut AlgoCtx<'_, '_>, loom: &mut Option<Loom>) -> Option<Shown> {
        let targets: Vec<Target> = self.strands.iter().map(|strand| strand.target).collect::<Option<_>>()?;
        if targets.iter().any(|target| !target.layers.overlaps_layer(self.layer)) {
            return None;
        }
        let middle = targets[targets.len() / 2].at;
        if loom.as_ref().is_none_or(|loom| !targets.iter().map(|target| target.at).chain(self.starts()).all(|at| loom.holds(at))) {
            *loom = self.loom(ctx.world, middle);
        }
        let starts = self.starts();
        let end = Frame { origin: middle, heading: Heading::nearest(starts[starts.len() / 2], middle) };
        let paths = starts.iter().zip(&targets).map(|(start, target)| vec![*start, target.at]).collect();
        let loom = loom.as_mut()?;
        self.threaded(ctx, loom, &Plan { order: (0..self.strands.len()).collect(), paths, end, flush: false, aim: Aim::Targets })
    }

    fn starts(&self) -> Vec<V2> {
        match &self.stop().from {
            From::Flush { ends, .. } => ends.clone(),
            From::Scattered(anchors) => anchors.iter().map(|(at, _)| *at).collect(),
        }
    }

    fn walked(&self, ctx: &AlgoCtx<'_, '_>, exit: &Exit, guide: &[V2], kinds: i32) -> Option<Vec<V2>> {
        let widest = exit.order.iter().copied().max_by_key(|strand| self.gap(ctx.world, *strand, *strand))?;
        let mut fat = self.line(widest, guide);
        fat.set_width((2.0 * exit.spacing.half_width()) as i32 + self.strands[widest].size.width);
        let mut walkaround = Walkaround::new(self.stop().open, ctx.settings);
        walkaround.set_item_mask(kinds);
        walkaround.set_length_limit(true, 4.0);
        walkaround.set_allowed_policies(&[WalkPolicy::Shortest]);
        let result = walkaround.route(ctx.world, ctx.settings, &fat);
        let shortest = WalkPolicy::Shortest as usize;
        (result.status[shortest] == WalkaroundStatus::Done).then(|| result.lines[shortest].line.cpoints().to_vec())
    }

    fn shoved(&self, ctx: &mut AlgoCtx<'_, '_>, plan: Plan) -> Option<Shown> {
        let heads = self.clear(ctx.world, self.stop().node, &plan, SOLID_T)?;
        let room = shoved_aside(ctx, self.stop().node, &heads)?;
        Some(Shown::new(plan, Some(room.top), room.node, heads))
    }

    fn loosen(&mut self) {
        self.gave_up = None;
        self.loom = None;
        self.loose.append(&mut self.knots);
    }

    fn drop_shown(&mut self, world: &mut World<'_>) {
        if let Some(top) = self.shown.take().and_then(|shown| shown.top) {
            drop_branch(world, top);
        }
    }

    fn near_targets(&self, p: V2) -> bool {
        let targets: Vec<V2> = self.strands.iter().filter_map(|strand| strand.target).map(|target| target.at).collect();
        if targets.len() < self.strands.len() {
            return false;
        }
        let nearest = targets.iter().map(|at| f64::from(at.x - p.x).hypot(f64::from(at.y - p.y))).fold(f64::MAX, f64::min);
        nearest < 1_000_000.0
    }

    pub(in crate::router) fn is_unfinished(&self) -> bool {
        self.unfinished
    }

    pub(in crate::router) fn settle(&mut self, ctx: &mut AlgoCtx<'_, '_>, patience: &Patience) {
        self.patience = patience.clone();
        self.allowed.set(AT_REST);
        self.gave_up = None;
        self.at_rest = true;
        self.reach(ctx, self.cursor);
        self.at_rest = false;
        self.unfinished = patience.is_out();
    }

    fn is_spent(&self) -> bool {
        self.allowed.get() == 0 || self.patience.is_out()
    }

    fn spend(&self, effort: usize) {
        self.allowed.set(self.allowed.get().saturating_sub(effort));
    }

    pub fn move_to(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2) -> bool {
        self.cursor = p;
        self.patience = Patience::default();
        self.allowed.set(IN_HAND);
        self.rest_waits = false;
        let shown = self.reach(ctx, p);
        self.unfinished = self.is_spent() || self.rest_waits;
        shown
    }

    fn reach(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2) -> bool {
        if self.placing_via {
            return self.show(ctx, p, Aim::Vias) || self.show_vias_near(ctx, p);
        }
        if self.near_targets(p) && self.show(ctx, p, Aim::Targets) {
            return true;
        }
        let mut shown = self.show(ctx, p, Aim::Cursor);
        let short = |ribbon: &RibbonPlacer| f64::from(ribbon.current_end().x - p.x).hypot(f64::from(ribbon.current_end().y - p.y)) > FAR;
        if shown && short(self) && self.knots.len() == 1 {
            shown = self.show(ctx, p, Aim::Cursor) || shown;
        }
        if shown && short(self) {
            self.blocked = Some(RibbonBlocked::NoRoom);
        }
        shown
    }

    fn show(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2, aim: Aim) -> bool {
        let mut loom = self.loom.take();
        let solved = self.solve(ctx, &mut loom, p, aim);
        self.loom = loom;
        match solved {
            Ok(mut shown) => {
                let short = |end: V2| f64::from(end.x - p.x).hypot(f64::from(end.y - p.y));
                let farther = |before: &Shown| before.aim == Aim::Cursor && aim == Aim::Cursor && short(shown.end.origin) > short(before.end.origin).max(FAR);
                if self.shown.as_ref().is_some_and(farther) {
                    if let Some(top) = shown.top.take() {
                        drop_branch(ctx.world, top);
                    }
                    self.blocked = Some(RibbonBlocked::NoRoom);
                    return true;
                }
                self.drop_shown(ctx.world);
                self.shown = Some(shown);
                self.blocked = None;
                self.tie(ctx);
                true
            }
            Err(why) => {
                self.blocked = Some(why);
                false
            }
        }
    }

    pub fn finish(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> bool {
        self.patience = Patience::default();
        self.allowed.set(HOMEWARD_EFFORT);
        self.at_rest = true;
        let shown = self.show(ctx, self.cursor, Aim::Targets);
        self.at_rest = false;
        shown && self.fix_route(ctx)
    }

    fn with_heads(&self, world: &mut World<'_>, shown: &Shown) -> NodeId {
        let node = world.branch(shown.node);
        for head in &shown.heads {
            let mut line = head.clone();
            if line.ends_with_via() {
                let via = line.via().clone_item();
                line.remove_via();
                world.add_via(node, via);
            }
            world.add_line(node, &mut line, false);
        }
        node
    }

    pub fn fix_route(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> bool {
        let Some(shown) = self.shown.take() else { return false };
        self.untie_all(ctx.world);
        let node = self.with_heads(ctx.world, &shown);
        self.ghost_loom = None;
        for stop in &mut self.stops {
            if let From::Scattered(anchors) = &mut stop.from {
                *anchors = shown.order.iter().map(|&strand| anchors[strand]).collect();
            }
        }
        self.strands = shown.order.iter().map(|&strand| self.strands[strand].clone()).collect();
        let ends = shown.heads.iter().map(Line::clast_point);
        let from = match shown.aim {
            Aim::Vias => From::Scattered(ends.zip(&self.strands).map(|(end, strand)| (end, Reach::round(strand.size.via_diameter))).collect()),
            _ if shown.flush => From::Flush { frame: shown.end, ends: ends.collect() },
            _ => From::Scattered(ends.map(|end| (end, Reach::default())).collect()),
        };
        self.push_stop(ctx.world, node, from);
        (self.posture, self.placing_via) = (0, false);
        shown.aim == Aim::Targets && self.commit_placement(ctx)
    }

    pub fn unfix_route(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> Option<V2> {
        if self.stops.len() < 2 {
            return None;
        }
        self.drop_shown(ctx.world);
        self.untie_all(ctx.world);
        let undone = self.stops.pop()?;
        self.layer = self.stop().layer;
        self.loom = None;
        Some(match undone.from {
            From::Flush { frame, .. } => frame.origin,
            From::Scattered(ends) => ends[ends.len() / 2].0,
        })
    }

    pub fn commit_placement(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> bool {
        self.shown = None;
        self.untie_all(ctx.world);
        let placed = !std::mem::replace(&mut self.committed, true) && self.has_placed_anything();
        if placed {
            commit_routing(ctx.world, self.stop().node);
        }
        placed
    }

    pub fn abort_placement(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> bool {
        self.shown = None;
        self.untie_all(ctx.world);
        ctx.world.kill_children(World::ROOT);
        true
    }

    pub fn has_placed_anything(&self) -> bool {
        self.stops.len() > 1
    }

    pub fn toggle_via(&mut self, enabled: bool) -> bool {
        self.placing_via = enabled;
        true
    }

    pub fn is_placing_via(&self) -> bool {
        self.placing_via
    }

    pub fn set_layer(&mut self, layer: i32) -> bool {
        let from_pads = matches!(&self.stop().from, From::Scattered(_));
        let reaches = self.stops.len() > 1 || self.strands.iter().all(|strand| strand.layers.overlaps_layer(layer));
        if from_pads && reaches {
            self.layer = layer;
            self.loosen();
            self.stops.last_mut().expect("a ribbon starts at its pads").layer = layer;
        }
        from_pads && reaches
    }

    pub fn flip_posture(&mut self) {
        self.posture += 1;
    }

    pub fn traces(&self) -> ItemSet {
        let mut traces = ItemSet::new();
        self.shown.iter().flat_map(|shown| &shown.heads).for_each(|head| traces.add_line(head));
        traces
    }

    pub fn current_end(&self) -> V2 {
        self.shown.as_ref().map_or(self.cursor, |shown| shown.end.origin)
    }

    pub fn current_start(&self) -> V2 {
        match &self.stop().from {
            From::Flush { frame, .. } => frame.origin,
            From::Scattered(anchors) => anchors[anchors.len() / 2].0,
        }
    }

    pub fn current_nets(&self) -> Vec<NetHandle> {
        self.strands.iter().map(|strand| strand.net).collect()
    }

    pub fn current_layer(&self) -> i32 {
        self.layer
    }

    pub fn current_node(&self) -> NodeId {
        self.shown.as_ref().map_or_else(|| self.stop().node, |shown| shown.node)
    }
}
