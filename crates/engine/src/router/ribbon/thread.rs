use crate::geom::V2;

use super::super::maze::{tidied, Crowd, TAKEN};
use super::super::pns_algo_base::AlgoCtx;
use super::super::pns_item::ANY_T;
use super::super::pns_line::Line;
use super::super::pns_link_holder::LinkHolder;
use super::super::pns_node::World;
use super::super::pns_segment::Segment;
use super::loom::{owner, Loom};
use super::{Aim, Plan, RibbonPlacer, Shown};

const HELD: i32 = 1_000;
const ROUNDS: usize = 14;
const FIRST_TOLL: u32 = 20;

fn crossings(a: &[V2], b: &[V2], pitch: i32) -> usize {
    let nudge = (f64::from(pitch) * 0.37, f64::from(pitch) * 0.21);
    let exact = |p: V2| (f64::from(p.x), f64::from(p.y));
    let nudged = |p: V2| (f64::from(p.x) + nudge.0, f64::from(p.y) + nudge.1);
    let side = |a: (f64, f64), b: (f64, f64), p: (f64, f64)| (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0) > 0.0;
    let meet = |a: &[V2], b: &[V2]| {
        let (from, to, start, end) = (exact(a[0]), exact(a[1]), nudged(b[0]), nudged(b[1]));
        side(from, to, start) != side(from, to, end) && side(start, end, from) != side(start, end, to)
    };
    a.windows(2).map(|side| b.windows(2).filter(|other| meet(side, other)).count()).sum()
}

fn uncrossed(paths: &[&[V2]], pitch: i32) -> Vec<usize> {
    let count = paths.len();
    let mut odd: Vec<Vec<bool>> = (0..count).map(|a| (0..count).map(|b| a < b && crossings(paths[a], paths[b], pitch) % 2 == 1).collect()).collect();
    let mut order: Vec<usize> = (0..count).collect();
    for _ in 0..count {
        for lane in 1..count {
            let (a, b) = (order[lane - 1], order[lane]);
            if a < b && odd[a][b] {
                odd[a][b] = false;
                order.swap(lane - 1, lane);
            }
        }
    }
    order
}

impl RibbonPlacer {
    pub(super) fn threaded(&self, ctx: &mut AlgoCtx<'_, '_>, loom: &mut Loom, plan: &Plan) -> Option<Shown> {
        let mut plan = plan.clone();
        loom.search.allow(self.allowed.get(), &self.patience);
        let paths = self.thread(ctx.world, loom, &mut plan);
        self.allowed.set(loom.search.unspent());
        let paths = paths?;
        let threaded = Plan { paths: self.tidied(ctx, &plan, &paths), ..plan };
        let heads = self.clear(ctx.world, self.stop().node, &threaded, ANY_T)?;
        Some(Shown::new(threaded, None, self.stop().node, heads))
    }

    fn zone(&self, world: &World<'_>, plan: &Plan, lane: usize, path: &[V2]) -> Vec<Vec<V2>> {
        let line = self.line(plan.order[lane], path);
        let beside = plan.order[if lane == 0 { 1 } else { lane - 1 }];
        let clearance = self.gap(world, plan.order[lane], beside) - (line.width() + self.strands[beside].size.width) / 2;
        let sides = (0..line.line.segment_count()).map(|index| Segment::from_line(world, &line, line.line.csegment(index)));
        sides.map(|side| side.hull(clearance, self.strands[beside].size.width).cpoints().to_vec()).collect()
    }

    fn ahead_of(&self, world: &World<'_>, loom: &Loom, plan: &Plan) -> Vec<V2> {
        let front = &plan.end;
        let asides = || plan.paths.iter().map(|path| front.aside(path[path.len() - 1]));
        let widest = plan.order.iter().map(|&strand| self.gap(world, strand, strand)).max().unwrap_or(0);
        let beside = front.steps_for(f64::from(widest));
        let (first, last) = (asides().min().unwrap_or(0) - beside, asides().max().unwrap_or(0) + beside);
        let (near, far) = (i64::from(loom.grid.pitch()), loom.grid.across());
        vec![front.point(near, first), front.point(near, last), front.point(far, last), front.point(far, first)]
    }

    fn stubbed(&self, world: &World<'_>, loom: &Loom, plan: &Plan) -> (Vec<u8>, Vec<V2>) {
        let mut sheet = loom.sheet.clone();
        if plan.aim == Aim::Cursor {
            loom.grid.cover(&mut sheet, &self.ahead_of(world, loom, plan), TAKEN);
        }
        let (step_x, step_y) = plan.end.heading.step();
        let back = V2::new(step_x as i32 * loom.back, step_y as i32 * loom.back);
        let stubs = plan.paths.iter().enumerate().map(|(lane, path)| {
            let end = path[path.len() - 1];
            let stub = Some(end - back).filter(|stub| plan.aim == Aim::Cursor && self.is_free(world, plan.order[lane], &[end, *stub]));
            for outline in self.zone(world, plan, lane, &[end, stub.unwrap_or(end + V2::new(HELD, 0))]) {
                loom.grid.cover(&mut sheet, &outline, owner(plan.order[lane]));
            }
            stub.unwrap_or(end)
        });
        let stubs = stubs.collect();
        (sheet, stubs)
    }

    fn thread(&self, world: &World<'_>, loom: &mut Loom, plan: &mut Plan) -> Option<Vec<Vec<V2>>> {
        let count = plan.order.len();
        let any_order = plan.aim == Aim::Cursor && self.stops.len() == 1;
        let (mut sheet, mut stubs) = self.stubbed(world, loom, plan);
        let (mut crowded, mut disputed) = (vec![0u8; sheet.len()], vec![0u16; sheet.len()]);
        let mut laid: Vec<(Vec<V2>, Vec<usize>)> = vec![Default::default(); count];
        let mut toll = FIRST_TOLL;
        for round in 0..ROUNDS {
            let mut crossed = false;
            for lane in 0..count {
                let (path, zone) = &laid[lane];
                if !path.is_empty() && !loom.grid.on(path).iter().any(|cell| crowded[*cell] > 1) {
                    continue;
                }
                zone.iter().for_each(|cell| crowded[*cell] -= 1);
                let course = &plan.paths[lane];
                let crowd = Crowd { sheet: &sheet, crowded: &crowded, toll, disputed: &disputed };
                let mut path = loom.search.path(&loom.grid, &crowd, owner(plan.order[lane]), course[0], stubs[lane], course)?;
                let mut zone = Vec::new();
                self.zone(world, plan, lane, &path).iter().for_each(|outline| loom.grid.inside(outline, |cells| zone.extend(cells)));
                zone.sort_unstable();
                zone.dedup();
                for cell in loom.grid.on(&path).into_iter().filter(|cell| crowded[*cell] > 0) {
                    disputed[cell] += 1;
                    crossed = true;
                }
                zone.iter().for_each(|cell| crowded[*cell] += 1);
                path.push(course[course.len() - 1]);
                laid[lane] = (path, zone);
            }
            if !crossed {
                return Some(laid.into_iter().map(|(path, _)| path).collect());
            }
            toll = toll * 3 / 2;
            if any_order && round + 1 < ROUNDS {
                let moved = uncrossed(&laid.iter().map(|(path, _)| path.as_slice()).collect::<Vec<_>>(), loom.grid.pitch());
                if moved.is_sorted() {
                    continue;
                }
                let ends: Vec<V2> = plan.paths.iter().map(|path| path[path.len() - 1]).collect();
                plan.order = moved.iter().map(|&lane| plan.order[lane]).collect();
                plan.paths = moved.iter().zip(ends).map(|(&lane, end)| {
                    let course = &plan.paths[lane];
                    course[..course.len() - 1].iter().copied().chain([end]).collect()
                }).collect();
                laid = moved.iter().enumerate().map(|(lane, &from)| {
                    if lane == from {
                        return std::mem::take(&mut laid[from]);
                    }
                    laid[from].1.iter().for_each(|cell| crowded[*cell] -= 1);
                    Default::default()
                }).collect();
                (sheet, stubs) = self.stubbed(world, loom, plan);
            }
        }
        None
    }

    fn tidied(&self, ctx: &mut AlgoCtx<'_, '_>, plan: &Plan, paths: &[Vec<V2>]) -> Vec<Vec<V2>> {
        let node = ctx.world.branch(self.stop().node);
        let mut laid: Vec<Line> = paths.iter().enumerate().map(|(lane, path)| self.line(plan.order[lane], path)).collect();
        laid.iter_mut().for_each(|line| ctx.world.add_line(node, line, false));
        for line in &mut laid {
            ctx.world.remove_line(node, line);
            line.clear_links();
            *line = tidied(ctx, node, std::mem::take(line));
            ctx.world.add_line(node, line, false);
        }
        ctx.world.delete_node(node);
        laid.iter().map(|line| line.line.cpoints().to_vec()).collect()
    }
}
