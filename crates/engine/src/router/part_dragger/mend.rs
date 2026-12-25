use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;

use super::super::maze::{Crowd, Grid, Search, FREE, TAKEN};
use super::super::pns_algo_base::AlgoCtx;
use super::super::pns_item::{ItemId, ItemRef, ARC_T, HOLE_T, MK_LOCKED, SEGMENT_T, VIA_T};
use super::super::pns_line::Line;
use super::super::pns_link_holder::LinkHolder;
use super::super::pns_node::{NodeId, World};
use super::super::pns_segment::Segment;
use super::pieces::lift;
use super::PartDragger;

const OWN: u8 = TAKEN + 1;
const LIFT_TOLL: u32 = 90;
const VIA_PRICE: u8 = 4;
const EFFORT: usize = 90_000;
const LIFTS_PER_LINE: usize = 10;
const FEWEST_LIFTS: usize = 80;

struct Look {
    run_up: f64,
    margin: i32,
    cells_per_gap: i32,
}

const LOOKS: [Look; 3] = [
    Look { run_up: 2.5e6, margin: 2_500_000, cells_per_gap: 4 },
    Look { run_up: 6e6, margin: 4_000_000, cells_per_gap: 8 },
    Look { run_up: 20e6, margin: 6_000_000, cells_per_gap: 4 },
];

pub(super) struct Torn {
    pub(super) line: Line,
    pub(super) lifted: u8,
}

struct Way {
    line: Line,
    traces: BTreeSet<ItemId>,
    vias: BTreeSet<ItemId>,
}

pub(super) fn loose(world: &World<'_>, node: NodeId, item: ItemRef<'_>) -> Option<ItemId> {
    let id = item.id?;
    let id = if item.of_kind(HOLE_T) { ItemId(id.0 - 1) } else { id };
    let owner = world.item(id);
    if owner.base().marker & MK_LOCKED != 0 || owner.is_virtual() {
        return None;
    }
    let tied_to_traces = || world.find_joint_for(node, owner.anchor(0), &owner).is_some_and(|joint| joint.link_list().iter().all(|link| *link == id || world.item(*link).of_kind(SEGMENT_T | ARC_T)));
    (owner.of_kind(SEGMENT_T | ARC_T) || owner.of_kind(VIA_T) && tied_to_traces()).then_some(id)
}

fn torn_out(world: &mut World<'_>, node: NodeId, traces: &BTreeSet<ItemId>, mut gone: BTreeSet<ItemId>, price: impl Fn(&ItemId) -> u8) -> Option<Vec<Torn>> {
    let mut torn = Vec::new();
    for id in traces {
        let lifted = price(id);
        torn.extend(lift(world, node, *id, &mut gone)?.into_iter().map(|line| Torn { line, lifted }));
    }
    Some(torn)
}

impl PartDragger {
    pub(super) fn mend(&self, ctx: &mut AlgoCtx<'_, '_>, node: NodeId, waiting: Vec<Line>) -> bool {
        let mut lifts_left = FEWEST_LIFTS + LIFTS_PER_LINE * waiting.len();
        let mut lifted: BTreeMap<ItemId, u8> = BTreeMap::new();
        let mut torn: VecDeque<Torn> = waiting.into_iter().map(|line| Torn { line, lifted: 0 }).collect();
        while let Some(next) = torn.pop_front() {
            if next.line.cpoint(0) == next.line.clast_point() {
                continue;
            }
            let Some(way) = LOOKS.iter().find_map(|look| self.way_through(ctx.world, node, &next.line, &lifted, look)) else { return false };
            let Some(left) = lifts_left.checked_sub(way.traces.len() + way.vias.len()) else { return false };
            lifts_left = left;
            let price = |id: &ItemId| lifted.get(id).copied().unwrap_or(0).saturating_add(1);
            let mut plucked = Vec::new();
            for id in &way.vias {
                let Some(via) = self.pluck(ctx.world, node, *id) else { return false };
                plucked.push((via, price(id)));
            }
            let gone = plucked.iter().flat_map(|(via, _)| via.gone.iter().copied()).collect();
            let Some(lines) = torn_out(ctx.world, node, &way.traces, gone, price) else { return false };
            torn.extend(lines);
            let Some(laid) = self.lay(ctx, node, &next.line, way.line) else { return false };
            if next.lifted > 0 {
                lifted.extend(laid.links().iter().map(|link| (*link, next.lifted)));
            }
            for (via, price) in plucked {
                let Some((id, spot)) = self.replant(ctx.world, node, &via) else { return false };
                lifted.insert(id, price);
                torn.iter_mut().for_each(|torn| via.lead(&mut torn.line, spot));
                torn.extend(via.lines_to(spot).map(|line| Torn { line, lifted: price }));
                let pressed = self.collisions(ctx.world, node, ctx.world.item(id)).iter().filter_map(|hit| hit.item.stored()).collect();
                let Some(lines) = torn_out(ctx.world, node, &pressed, BTreeSet::new(), |id| lifted.get(id).copied().unwrap_or(0).saturating_add(1)) else { return false };
                torn.extend(lines);
            }
        }
        true
    }

    fn trouble(&self, world: &World<'_>, node: NodeId, line: &Line) -> Option<(f64, f64)> {
        let mut trouble: Option<(f64, f64)> = None;
        let mut passed = 0.0;
        for index in 0..line.line.segment_count() {
            let side = line.line.csegment(index);
            let length = f64::from(side.a.x - side.b.x).hypot(f64::from(side.a.y - side.b.y));
            let segment = Segment::from_line(world, line, side);
            for hit in self.collisions(world, node, ItemRef::from(&segment)).iter().filter_map(|hit| hit.item.stored()) {
                let area = world.item(hit).hull(0, 0, line.base.layers.start(), world.iface()).bbox(0);
                let (centre, reach) = (area.centre(), area.width().max(area.height()) as f64 / 2.0 * std::f64::consts::SQRT_2);
                let along = if length > 0.0 { (f64::from(centre.x - side.a.x) * f64::from(side.b.x - side.a.x) + f64::from(centre.y - side.a.y) * f64::from(side.b.y - side.a.y)) / length } else { 0.0 };
                let (from, to) = ((along - reach).clamp(0.0, length) + passed, (along + reach).clamp(0.0, length) + passed);
                trouble = Some(trouble.map_or((from, to), |(first, last)| (first.min(from), last.max(to))));
            }
            passed += length;
        }
        trouble
    }

    fn way_through(&self, world: &World<'_>, node: NodeId, line: &Line, lifted: &BTreeMap<ItemId, u8>, look: &Look) -> Option<Way> {
        let Some((first, last)) = self.trouble(world, node, line) else {
            return Some(Way { line: line.clone(), traces: BTreeSet::new(), vias: BTreeSet::new() });
        };
        let [before, course, after] = parted(line.line.cpoints(), first - look.run_up, last + look.run_up);
        let (from, to) = (course[0], course[course.len() - 1]);
        let mut probe = line.clone();
        probe.base.net = Default::default();
        let gap = world.get_clearance(ItemRef::from(line), ItemRef::from(&probe), false).max(0);
        let area = ShapeLineChain::from_points(&course, false).bbox(0).inflated_by(look.margin);
        let grid = Grid::over(area, (gap + line.width()) / look.cells_per_gap + 1, from)?;
        if !self.budget.takes_cells(grid.cells()) {
            return None;
        }
        let (mut sheet, mut crowded) = (vec![FREE; grid.cells()], vec![0u8; grid.cells()]);
        grid.each_hull(world, node, &probe, |obstacle, hull| {
            if obstacle.net() == line.base.net {
                grid.cover(&mut sheet, hull, OWN);
            } else if let Some(id) = loose(world, node, obstacle) {
                let price = lifted.get(&id).copied().unwrap_or(0).saturating_add(if world.item(id).of_kind(VIA_T) { VIA_PRICE } else { 1 });
                grid.inside(hull, |cells| crowded[cells].iter_mut().for_each(|cell| *cell = (*cell).max(price)));
            } else {
                grid.cover(&mut sheet, hull, TAKEN);
            }
        });
        let mut search = Search::new(&grid);
        search.allow(EFFORT, &self.budget.patience);
        let disputed = vec![0u16; grid.cells()];
        let crowd = Crowd { sheet: &sheet, crowded: &crowded, toll: LIFT_TOLL, disputed: &disputed };
        let path = search.path(&grid, &crowd, OWN, from, to, &course)?;
        let mut way = Way { line: line.clone(), traces: BTreeSet::new(), vias: BTreeSet::new() };
        way.line.set_shape(ShapeLineChain::from_points(&[before, path, after].concat(), false));
        way.line.line.simplify2(true);
        for hit in self.collisions(world, node, ItemRef::from(&way.line)) {
            let id = loose(world, node, hit.item.stored().map(|id| world.item(id))?)?;
            if world.item(id).of_kind(VIA_T) { way.vias.insert(id) } else { way.traces.insert(id) };
        }
        Some(way)
    }
}

fn parted(course: &[V2], from: f64, to: f64) -> [Vec<V2>; 3] {
    let mut parts = [vec![course[0]], Vec::new(), Vec::new()];
    let mut passed = 0.0;
    let mut now = 0;
    if from <= 0.0 {
        (now, parts[0]) = (1, Vec::new());
        parts[1].push(course[0]);
    }
    for side in course.windows(2) {
        let (dx, dy) = (f64::from(side[1].x - side[0].x), f64::from(side[1].y - side[0].y));
        let length = dx.hypot(dy);
        while now < 2 {
            let cut = if now == 0 { from } else { to };
            if cut >= passed + length {
                break;
            }
            let share = ((cut - passed) / length.max(1.0)).clamp(0.0, 1.0);
            let at = side[0] + V2::new((dx * share).round() as i32, (dy * share).round() as i32);
            parts[now].push(at);
            now += 1;
            parts[now].push(at);
        }
        parts[now].push(side[1]);
        passed += length;
    }
    parts.iter_mut().for_each(Vec::dedup);
    parts
}
