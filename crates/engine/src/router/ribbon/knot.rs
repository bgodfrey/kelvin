use crate::geom::V2;

use super::super::pns_algo_base::AlgoCtx;
use super::super::pns_line::Line;
use super::super::pns_node::World;
use super::frame::Heading;
use super::loom::Loom;
use super::{Aim, From, Reach, RibbonPlacer, Shown, Stop, Strand, Way};

const MOST: usize = 6;
const LEAST_APART: f64 = 1_500_000.0;
const WOVEN_FROM: usize = 2;
const WAYS_FROM_EACH: usize = 12;

pub(super) struct Knot {
    strands: Vec<Strand>,
    stop: Stop,
    loom: Option<Loom>,
    order: Vec<usize>,
    heads: Vec<Line>,
    at: V2,
    heading: Heading,
    pub(super) cost: f64,
}

fn apart(a: V2, b: V2) -> f64 {
    (f64::from(a.x) - f64::from(b.x)).hypot(f64::from(a.y) - f64::from(b.y))
}

impl RibbonPlacer {
    pub(super) fn cost_of(&self, world: &World<'_>, heads: &[Line]) -> f64 {
        let length = heads.iter().map(|head| head.line.length() as f64).sum::<f64>() / heads.len() as f64;
        length + self.corner(world) * heads[heads.len() / 2].point_count() as f64
    }

    pub(super) fn tie(&mut self, ctx: &mut AlgoCtx<'_, '_>) {
        let Some(shown) = self.shown.take_if(|shown| shown.aim == Aim::Cursor && shown.top.is_none()) else { return };
        self.loose.drain(..).for_each(|knot| knot.untie(ctx.world));
        let cost = self.cost_of(ctx.world, &shown.heads);
        while let Some(ahead) = self.knots.pop_if(|knot| knot.cost > cost) {
            ahead.untie(ctx.world);
        }
        if self.knots.iter().all(|knot| apart(knot.at, shown.end.origin) > LEAST_APART) {
            if self.knots.len() == MOST {
                self.knots.remove(1).untie(ctx.world);
            }
            let node = self.with_heads(ctx.world, &shown);
            let strands = shown.order.iter().map(|&strand| self.strands[strand].clone()).collect();
            let from = From::Scattered(shown.heads.iter().map(|head| (head.clast_point(), Reach::default())).collect());
            let stop = Stop { node, open: ctx.world.branch(node), layer: self.layer, from };
            let (order, heads) = (shown.order.clone(), shown.heads.clone());
            self.knots.push(Knot { strands, stop, loom: None, order, heads, at: shown.end.origin, heading: shown.end.heading, cost });
        }
        self.shown = Some(shown);
    }

    pub(super) fn untie_all(&mut self, world: &mut World<'_>) {
        self.knots.drain(..).chain(self.loose.drain(..)).for_each(|knot| knot.untie(world));
    }

    pub(super) fn from_knot<T>(&mut self, index: usize, work: impl FnOnce(&mut RibbonPlacer, &mut Option<Loom>) -> T) -> T {
        let mut knots = std::mem::take(&mut self.knots);
        let knot = &mut knots[index];
        std::mem::swap(&mut self.strands, &mut knot.strands);
        self.stops.push(Stop { node: knot.stop.node, open: knot.stop.open, layer: knot.stop.layer, from: knot.stop.from.clone() });
        let done = work(self, &mut knot.loom);
        self.stops.pop();
        std::mem::swap(&mut self.strands, &mut knot.strands);
        self.knots = knots;
        done
    }

    pub(super) fn ways_from_knots(&mut self, world: &World<'_>, to: V2, aim: Aim) -> Vec<(Option<usize>, Way)> {
        let mut found = Vec::new();
        for index in 0..self.knots.len() {
            let (heading, cost) = (self.knots[index].heading, self.knots[index].cost);
            let ways = self.from_knot(index, |ribbon, _| ribbon.ways(world, to, aim)).unwrap_or_default();
            let ahead = |way: &Way| (0..=1).any(|turn| way.exit.frame.heading == heading.turned(turn) || way.exit.frame.heading == heading.turned(-turn));
            found.extend(ways.into_iter().filter(ahead).take(WAYS_FROM_EACH).map(|way| (Some(index), Way { cost: way.cost + cost, ..way })));
        }
        found
    }

    pub(super) fn onwards(&self, index: usize, further: Shown) -> Option<Shown> {
        let knot = &self.knots[index];
        let heads = further.order.iter().zip(&further.heads).map(|(&strand, on)| {
            let mut points = knot.heads[strand].line.cpoints().to_vec();
            points.extend_from_slice(on.line.cpoints());
            points.dedup();
            let mut line = self.line(knot.order[strand], &points);
            if on.ends_with_via() {
                line.append_via(on.via());
            }
            (!line.has_loops()).then_some(line)
        });
        let heads = heads.collect::<Option<Vec<Line>>>()?;
        Some(Shown { order: further.order.iter().map(|&strand| knot.order[strand]).collect(), node: self.stop().node, heads, ..further })
    }

    pub(super) fn woven_from_knots(&mut self, ctx: &mut AlgoCtx<'_, '_>, to: V2, aim: Aim) -> Option<Shown> {
        let mut nearest: Vec<usize> = (0..self.knots.len()).collect();
        nearest.sort_by(|&a, &b| (self.knots[a].cost + apart(self.knots[a].at, to)).total_cmp(&(self.knots[b].cost + apart(self.knots[b].at, to))).then(b.cmp(&a)));
        nearest.truncate(WOVEN_FROM);
        nearest.into_iter().find_map(|index| {
            let found = self.from_knot(index, |ribbon, loom| {
                let found = ribbon.ways(ctx.world, to, aim).unwrap_or_default();
                ribbon.woven(ctx, loom, to, aim, &found).ok()
            });
            found.and_then(|further| self.onwards(index, further))
        })
    }
}

impl Knot {
    fn untie(self, world: &mut World<'_>) {
        world.kill_children(self.stop.node);
        world.delete_node(self.stop.node);
    }
}

