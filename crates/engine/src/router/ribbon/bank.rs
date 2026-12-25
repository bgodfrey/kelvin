use crate::geom::V2;

use super::frame::{fan, Anchor, Fan, Frame, Heading, Lanes};
use super::{Reach, TURN};

const LEAST_APART: f64 = 0.25;

#[derive(Clone, Debug)]
pub(super) struct Spacing {
    pub(super) gaps: Vec<i32>,
    pub(super) lanes: Lanes,
}

impl Spacing {
    fn new(gaps: Vec<i32>) -> Spacing {
        Spacing { lanes: Lanes::new(&gaps), gaps }
    }

    pub(super) fn half_width(&self) -> f64 {
        self.gaps.iter().map(|gap| f64::from(*gap)).sum::<f64>() / 2.0
    }
}

#[derive(Clone, Debug)]
pub(super) struct Exit {
    pub(super) frame: Frame,
    pub(super) order: Vec<usize>,
    pub(super) spacing: Spacing,
    pub(super) strands: Vec<Vec<V2>>,
    pub(super) bent: usize,
    anchors: Vec<Anchor>,
    depth: i64,
    aside: i64,
}

impl Exit {
    fn fanned(frame: Frame, order: Vec<usize>, anchors: Vec<Anchor>, spacing: Spacing) -> Exit {
        let to: Vec<i64> = (0..anchors.len()).map(|lane| spacing.lanes.aside(lane, frame.heading)).collect();
        let Fan { strands, depth } = fan(&frame, &anchors, &spacing.gaps, &to, None);
        let bent = strands.iter().map(|strand| strand.len().saturating_sub(2)).max().unwrap_or(0);
        Exit { frame, order, spacing, anchors, strands, bent, depth, aside: 0 }
    }

    pub(super) fn landing(frame: Frame, arriving: &[usize], ends: &[V2], gaps: &[i32]) -> Exit {
        let order = arriving.iter().rev().copied().collect();
        let gaps = gaps.iter().rev().copied().collect();
        Exit::fanned(frame, order, ends.iter().map(|end| Anchor::bare(*end)).collect(), Spacing::new(gaps))
    }

    fn swept(&self, front: i64, aside: i64, to: &[i64]) -> Exit {
        let Fan { strands, depth } = fan(&self.frame, &self.anchors, &self.spacing.gaps, to, Some(front));
        Exit { strands, depth, aside, ..self.clone() }
    }

    fn reached(&self, to: &[i64]) -> bool {
        self.strands.iter().zip(to).all(|(strand, aside)| self.frame.aside(strand[strand.len() - 1]) == *aside)
    }

    fn lanes_beside(&self, aside: i64) -> Vec<i64> {
        (0..self.anchors.len()).map(|lane| self.spacing.lanes.aside(lane, self.frame.heading) + aside).collect()
    }

    pub(super) fn towards(&self, to: V2) -> Option<Exit> {
        let (front, aside) = (self.frame.ahead(to), self.frame.aside(to));
        let least = self.anchors.iter().map(|anchor| self.frame.ahead(anchor.at) + anchor.straight / 2).max()?;
        (least < front && aside.abs() <= front - least).then(|| self.swept(front, aside, &self.lanes_beside(aside)))
    }

    pub(super) fn is_flush(&self) -> bool {
        self.reached(&self.lanes_beside(self.aside))
    }

    pub(super) fn reach(&self, lane: usize, from: i64) -> (i64, i64) {
        let anchor = &self.anchors[lane];
        let (aside, room) = (self.frame.aside(anchor.at) + anchor.jog - from, self.depth - self.frame.ahead(anchor.at) - anchor.straight.max(anchor.jog.abs()));
        (aside - room.max(0), aside + room.max(0))
    }

    pub(super) fn level_with(&self, front: V2) -> Exit {
        Exit { depth: self.frame.ahead(front), ..self.clone() }
    }

    pub(super) fn reaching(&self, slots: &[i64]) -> Option<Exit> {
        let swept = self.swept(self.depth, self.aside, slots);
        swept.reached(slots).then_some(swept)
    }

    pub(super) fn flush(frame: Frame, ends: &[V2], gap: impl Fn(usize, usize) -> i32) -> Exit {
        let spacing = Spacing::new((1..ends.len()).map(|lane| gap(lane - 1, lane)).collect());
        Exit { frame, order: (0..ends.len()).collect(), spacing, strands: ends.iter().map(|end| vec![*end]).collect(), anchors: Vec::new(), bent: 0, depth: 0, aside: 0 }
    }

    pub(super) fn mouth(&self) -> V2 {
        self.frame.point(self.depth, self.aside)
    }

    pub(super) fn depth_length(&self) -> f64 {
        (self.depth as f64 + 0.42 * self.aside.abs() as f64) * self.frame.heading.step_length()
    }
}

fn channelled(flat: &Frame, points: &[(V2, Reach)], widest: i32, second_side: i8) -> Option<Vec<(usize, Anchor)>> {
    let heading = flat.heading;
    let apart = flat.steps_for(f64::from(widest) * LEAST_APART);
    let straight = |index: usize| points[index].1.past(heading, widest / 2);
    let mut sorted: Vec<usize> = (0..points.len()).collect();
    sorted.sort_by_key(|&index| (flat.aside(points[index].0), index));
    let mut order = Vec::new();
    for column in sorted.chunk_by(|&a, &b| flat.aside(points[b].0) - flat.aside(points[a].0) < apart) {
        let mut column = column.to_vec();
        column.sort_by_key(|&index| std::cmp::Reverse(flat.ahead(points[index].0)));
        let front = column[0];
        let past_front = flat.ahead(points[front].0) + straight(front);
        let behind = |index: usize, side: i8| {
            let jog = points[front].1.past(heading.turned(2 * side), widest) * i64::from(side) + flat.aside(points[front].0) - flat.aside(points[index].0);
            (index, Anchor { at: points[index].0, jog, straight: past_front - flat.ahead(points[index].0) })
        };
        let first = (front, Anchor { at: points[front].0, jog: 0, straight: straight(front) });
        match column[1..] {
            [] => order.push(first),
            [second] if second_side > 0 => order.extend([first, behind(second, 1)]),
            [second] => order.extend([behind(second, -1), first]),
            [second, third] => {
                let (above, below) = if second_side > 0 { (third, second) } else { (second, third) };
                order.extend([behind(above, -1), first, behind(below, 1)]);
            }
            _ => return None,
        }
    }
    Some(order)
}

fn run_past_neighbours(flat: &Frame, anchors: &mut [Anchor], reach: impl Fn(usize) -> i64) {
    let lane = |anchor: &Anchor| flat.aside(anchor.at) + anchor.jog;
    let ends: Vec<(i64, i64)> = anchors.iter().map(|anchor| (lane(anchor), flat.ahead(anchor.at) + anchor.straight)).collect();
    for (index, anchor) in anchors.iter_mut().enumerate() {
        let ahead = flat.ahead(anchor.at);
        let near = [index.checked_sub(1), Some(index + 1)].into_iter().flatten().filter(|other| ends.get(*other).is_some_and(|end| (end.0 - ends[index].0).abs() < 2 * reach(*other)));
        anchor.straight = near.map(|other| ends[other].1 - ahead).fold(anchor.straight, i64::max);
    }
}

pub(super) fn exits(points: &[(V2, Reach)], gap: impl Fn(usize, usize) -> i32) -> Vec<Exit> {
    let widest = (0..points.len()).map(|index| gap(index, index)).max().unwrap_or(0);
    let leaving = |(heading, second_side): (Heading, i8)| {
        let flat = Frame { origin: points[0].0, heading };
        let (order, mut anchors): (Vec<usize>, Vec<Anchor>) = channelled(&flat, points, widest, second_side)?.into_iter().unzip();
        run_past_neighbours(&flat, &mut anchors, |lane| points[order[lane]].1.past(heading.turned(2), widest));
        let gaps: Vec<i32> = order.windows(2).map(|pair| gap(pair[0], pair[1])).collect();
        let lane = |anchor: &Anchor| flat.aside(anchor.at) + anchor.jog;
        let in_order = anchors.windows(2).all(|pair| lane(&pair[1]) - lane(&pair[0]) >= flat.steps_for(f64::from(widest) * LEAST_APART));
        in_order.then(|| {
            let middle = (lane(&anchors[0]) + lane(&anchors[anchors.len() - 1])) / 2;
            Exit::fanned(Frame { origin: flat.point(0, middle), heading }, order, anchors, Spacing::new(gaps))
        })
    };
    let mut exits: Vec<Exit> = Heading::all().flat_map(|heading| [(heading, 1), (heading, -1)]).filter_map(leaving).collect();
    exits.dedup_by(|a, b| a.frame == b.frame && a.order == b.order);
    exits
}

pub(super) struct ViaSpacing {
    pub(super) beside_lane: i32,
    pub(super) between_vias: i32,
}

pub(super) fn via_bank(at: V2, arriving: Heading, count: usize, gap: impl Fn(usize, usize) -> i32, vias: impl Fn(usize, usize) -> ViaSpacing) -> Option<Exit> {
    let frame = Frame { origin: at, heading: arriving.turned(4) };
    let order: Vec<usize> = (0..count).rev().collect();
    let gaps: Vec<i32> = order.windows(2).map(|pair| gap(pair[0], pair[1])).collect();
    let needs: Vec<ViaSpacing> = order.windows(2).map(|pair| vias(pair[0], pair[1])).collect();
    let mut aside = vec![0i64];
    for (need, gap) in needs.iter().zip(&gaps) {
        aside.push(aside[aside.len() - 1] + frame.steps_for(f64::from(need.beside_lane.max(*gap))));
    }
    let middle = aside[aside.len() - 1] / 2;
    let length = frame.heading.step_length();
    let back = |need: &ViaSpacing, apart: i64| (f64::from(need.between_vias).powi(2) - (apart as f64 * length).powi(2)).max(0.0).sqrt();
    let row = frame.steps_for(needs.iter().zip(aside.windows(2)).map(|(need, pair)| back(need, pair[1] - pair[0])).fold(0.0, f64::max));
    let past_front = |lane: usize| {
        let beside = [lane.checked_sub(1), Some(lane)].into_iter().flatten().filter_map(|pair| needs.get(pair)).map(|need| need.beside_lane).max().unwrap_or(0);
        row + frame.steps_for(f64::from(beside) * TURN)
    };
    let anchor = |lane: usize, aside: i64| {
        let back = lane % 2 == 1 && row > 0;
        Anchor { at: frame.point(if back { -row } else { 0 }, aside - middle), jog: 0, straight: if back { past_front(lane) } else { 0 } }
    };
    let anchors: Vec<Anchor> = aside.iter().enumerate().map(|(lane, aside)| anchor(lane, *aside)).collect();
    let apart = |a: usize, b: usize| f64::from(anchors[a].at.x - anchors[b].at.x).hypot(f64::from(anchors[a].at.y - anchors[b].at.y)) + 1.0 >= f64::from(vias(order[a], order[b]).between_vias);
    let legal = (0..count).all(|a| (a + 1..count.min(a + 5)).all(|b| apart(a, b)));
    legal.then(|| Exit::fanned(frame, order, anchors, Spacing::new(gaps)))
}

pub(super) fn swapped(order: &[usize], wanted: &[usize]) -> usize {
    let mut place = vec![0; wanted.len()];
    wanted.iter().enumerate().for_each(|(at, strand)| place[*strand] = at);
    let mut longest: Vec<usize> = Vec::new();
    for at in order.iter().map(|strand| place[*strand]) {
        let slot = longest.partition_point(|last| *last < at);
        match longest.get_mut(slot) {
            Some(last) => *last = at,
            None => longest.push(at),
        }
    }
    order.len() - longest.len()
}
