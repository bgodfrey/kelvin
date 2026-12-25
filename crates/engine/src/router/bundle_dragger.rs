use std::collections::BTreeSet;

use crate::geom::seg::Seg;
use crate::geom::shape_line_chain::ShapeLineChain;
use crate::geom::V2;

use super::pns_algo_base::AlgoCtx;
use super::pns_item::{ItemRef, NetHandle, ANY_T, SEGMENT_T, SOLID_T};
use super::pns_itemset::ItemSet;
use super::pns_line::Line;
use super::pns_link_holder::LinkHolder;
use super::pns_node::{NodeId, World};
use super::pns_router::commit_routing;
use super::pns_routing_settings::PnsMode;
use super::ribbon::Heading;
use super::room::{drop_branch, shoved_aside, Room};

const TURN: f64 = std::f64::consts::SQRT_2 - 1.0;
const HALVINGS: usize = 8;
const OFF_ANGLE: i64 = 1_000;

#[derive(Clone)]
struct Track {
    line: Line,
    points: Vec<V2>,
    side: usize,
}

struct Laid {
    top: NodeId,
    node: NodeId,
    lines: Vec<Line>,
    steps: i64,
}

pub struct BundleDragger {
    base: NodeId,
    tracks: Vec<Track>,
    heading: Heading,
    start: V2,
    laid: Option<Laid>,
    blocked: bool,
    unfinished: Option<i64>,
}

struct Turnout {
    anchor: usize,
    along: f64,
    across: f64,
}

fn dot(a: V2, (x, y): (i64, i64)) -> i64 {
    i64::from(a.x) * x + i64::from(a.y) * y
}

fn way_of(from: V2, to: V2) -> Option<Heading> {
    let heading = Heading::nearest(from, to);
    let (along, off) = (dot(to - from, heading.step()), dot(to - from, heading.turned(2).step()).abs());
    (off <= OFF_ANGLE && off * 100 <= along).then_some(heading)
}

fn step(heading: Heading) -> V2 {
    let (x, y) = heading.step();
    V2::new(x as i32, y as i32)
}

fn crossing(from: V2, to: V2, at: V2, heading: Heading) -> Option<V2> {
    Seg::new(from, to).intersect_lines(&Seg::new(at, at + step(heading)))
}

fn reversed(tracks: &[Track]) -> Vec<Track> {
    let turn = |track: &Track| Track { line: track.line.clone(), points: track.points.iter().rev().copied().collect(), side: track.points.len() - 2 - track.side };
    tracks.iter().map(turn).collect()
}

fn leading_to(tracks: &[Track], heading: Heading, offset: V2) -> Option<Vec<Vec<V2>>> {
    let length = heading.step_length();
    let (ahead, beside) = (heading.step(), heading.turned(2).step());
    let mut found: Vec<Result<Vec<V2>, Turnout>> = Vec::new();
    for Track { points, side, .. } in tracks {
        let moved = points[*side] + offset;
        let mut lead = None;
        for before in (0..*side).rev() {
            let (from, to) = (points[before], points[before + 1]);
            let along = to - from;
            let lies_along = way_of(from, to).is_some_and(|way| way == heading || way == heading.turned(4));
            let corner = (!lies_along).then(|| crossing(from, to, moved, heading)).flatten();
            if lies_along {
                lead = Some(Err(before + 1));
            } else if let Some(corner) = corner.filter(|corner| dot(*corner - from, (along.x.into(), along.y.into())) > 0) {
                if dot(along, ahead) < 0 {
                    return None;
                }
                lead = Some(Ok(points[..=before].iter().copied().chain([corner]).collect()));
            }
            if lead.is_some() {
                break;
            }
        }
        found.push(lead.unwrap_or(Err(0)).map_err(|anchor| {
            let at = points[anchor];
            Turnout { anchor, along: dot(at, ahead) as f64 / length, across: dot(at, beside) as f64 / length }
        }));
    }
    let turnouts = || found.iter().filter_map(|lead| lead.as_ref().err());
    let first = turnouts().map(|turnout| turnout.along).fold(f64::MIN, f64::max);
    let up = dot(offset, beside) > 0;
    let outer = turnouts().map(|turnout| turnout.across).reduce(|a, b| if up { a.max(b) } else { a.min(b) }).unwrap_or(0.0);
    let leaving = heading.turned(if up { 1 } else { -1 });
    let whole = |(lead, track): (Result<Vec<V2>, Turnout>, &Track)| {
        let turnout = match lead {
            Ok(lead) => return Some(lead),
            Err(turnout) => turnout,
        };
        let (at, moved) = (track.points[turnout.anchor], track.points[track.side] + offset);
        let mut lead = track.points[..=turnout.anchor].to_vec();
        let away = dot(moved - at, beside);
        if away != 0 {
            let leaving = if (away > 0) == up { leaving } else { heading.turned(if up { -1 } else { 1 }) };
            let wait = ((first + TURN * (outer - turnout.across).abs() - turnout.along) / length).ceil() as i32;
            let from = at + V2::new(step(heading).x * wait, step(heading).y * wait);
            lead.extend([from, crossing(from, from + step(leaving), moved, heading)?]);
        }
        Some(lead)
    };
    found.into_iter().zip(tracks).map(whole).collect()
}

impl BundleDragger {
    pub(super) fn new(world: &mut World<'_>, start: V2, items: &ItemSet) -> Option<BundleDragger> {
        let mut tracks: Vec<Track> = Vec::new();
        let mut heading: Option<Heading> = None;
        for id in items.items.iter().filter_map(|entry| entry.stored()) {
            let item = world.item(id);
            let seg = *item.of_kind(SEGMENT_T).then(|| item.as_segment()).flatten()?.seg();
            if tracks.iter().any(|track| track.line.contains_link(id) || ItemRef::from(&track.line).layer() != item.layer()) {
                return None;
            }
            let line = world.assemble_line(World::ROOT, id);
            let mut chain = line.line.clone();
            chain.simplify2(true);
            let mut points = chain.cpoints().to_vec();
            let middle = seg.a + (seg.b - seg.a) / 2.0;
            let mut side = points.windows(2).enumerate().min_by_key(|(_, ends)| Seg::new(ends[0], ends[1]).squared_distance(middle)).map(|(side, _)| side)?;
            let mut way = way_of(points[side], points[side + 1])?;
            if heading.is_some_and(|heading| heading == way.turned(4)) {
                points.reverse();
                side = points.len() - 2 - side;
                way = way.turned(4);
            }
            if line.line.arc_count() > 0 || *heading.get_or_insert(way) != way {
                return None;
            }
            tracks.push(Track { line, points, side });
        }
        let nets: BTreeSet<NetHandle> = tracks.iter().map(|track| track.line.base.net).collect();
        if tracks.len() < 2 || nets.len() < tracks.len() {
            return None;
        }
        let base = world.branch(World::ROOT);
        tracks.iter_mut().for_each(|track| world.remove_line(base, &mut track.line));
        Some(BundleDragger { base, tracks, heading: heading?, start, laid: None, blocked: false, unfinished: None })
    }

    fn lines_at(&self, steps: i64) -> Option<Vec<Line>> {
        let beside = step(self.heading.turned(2));
        let offset = V2::new(beside.x * steps as i32, beside.y * steps as i32);
        let first = leading_to(&self.tracks, self.heading, offset)?;
        let last = leading_to(&reversed(&self.tracks), self.heading.turned(4), offset)?;
        let whole = |((track, first), last): ((&Track, Vec<V2>), Vec<V2>)| {
            let (from, to) = (first[first.len() - 1], last[last.len() - 1]);
            if dot(to - from, self.heading.step()) <= 0 {
                return None;
            }
            let points: Vec<V2> = first.into_iter().chain(last.into_iter().rev()).collect();
            let mut line = track.line.clone();
            line.clear_links();
            line.remove_via();
            let mut chain = ShapeLineChain::from_points(&points, false);
            chain.simplify2(true);
            line.set_shape(chain);
            (!line.has_loops()).then_some(line)
        };
        self.tracks.iter().zip(first).zip(last).map(whole).collect()
    }

    fn apart(&self, world: &World<'_>, lines: &[Line]) -> bool {
        let clear = |a: usize, b: usize| !ItemRef::from(&lines[a]).collide(ItemRef::from(&lines[b]), world, self.base, ItemRef::from(&lines[a]).layer());
        (0..lines.len()).all(|a| (a + 1..lines.len()).all(|b| clear(a, b)))
    }

    fn try_at(&self, ctx: &mut AlgoCtx<'_, '_>, steps: i64, shove: bool) -> Option<Laid> {
        let mut lines = self.lines_at(steps).filter(|lines| self.apart(ctx.world, lines))?;
        let hits = |world: &World<'_>, kinds: i32| lines.iter().any(|line| world.check_colliding(self.base, ItemRef::from(line), kinds).is_some());
        let room = if !hits(ctx.world, ANY_T) {
            let top = ctx.world.branch(self.base);
            Room { top, node: top }
        } else if shove && !hits(ctx.world, SOLID_T) {
            shoved_aside(ctx, self.base, &lines)?
        } else {
            return None;
        };
        let node = ctx.world.branch(room.node);
        lines.iter_mut().for_each(|line| ctx.world.add_line(node, line, false));
        Some(Laid { top: room.top, node, lines, steps })
    }

    pub(super) fn drag(&mut self, ctx: &mut AlgoCtx<'_, '_>, p: V2) -> bool {
        let beside = self.heading.turned(2).step();
        let wanted = dot(p - self.start, beside) / (beside.0 * beside.0 + beside.1 * beside.1);
        let mut found = self.try_at(ctx, wanted, false);
        self.blocked = found.is_none();
        self.unfinished = (self.blocked && ctx.settings.mode() == PnsMode::Shove).then_some(wanted);
        if self.blocked {
            let (mut near, mut far) = (self.laid.as_ref().map_or(0, |laid| laid.steps), wanted);
            for _ in 0..HALVINGS {
                let middle = near + (far - near) / 2;
                match self.try_at(ctx, middle, false) {
                    Some(nearer) => {
                        found.replace(nearer).into_iter().for_each(|laid| drop_branch(ctx.world, laid.top));
                        near = middle;
                    }
                    None => far = middle,
                }
            }
        }
        self.show(ctx.world, found);
        !self.blocked
    }

    fn show(&mut self, world: &mut World<'_>, found: Option<Laid>) {
        if let Some(found) = found {
            self.laid.replace(found).into_iter().for_each(|laid| drop_branch(world, laid.top));
        }
    }

    pub(super) fn settle(&mut self, ctx: &mut AlgoCtx<'_, '_>) {
        let Some(wanted) = self.unfinished.take() else { return };
        let found = self.try_at(ctx, wanted, true);
        self.blocked = found.is_none();
        self.show(ctx.world, found);
    }

    pub(super) fn is_unfinished(&self) -> bool {
        self.unfinished.is_some()
    }

    pub(super) fn fix_route(&mut self, ctx: &mut AlgoCtx<'_, '_>) -> bool {
        let Some(laid) = self.laid.take() else { return false };
        commit_routing(ctx.world, laid.node);
        true
    }

    pub(super) fn is_blocked(&self) -> bool {
        self.blocked && self.unfinished.is_none()
    }

    pub(super) fn current_node(&self) -> NodeId {
        self.laid.as_ref().map_or(World::ROOT, |laid| laid.node)
    }

    pub(super) fn current_nets(&self) -> Vec<NetHandle> {
        self.tracks.iter().map(|track| track.line.base.net).collect()
    }

    pub(super) fn current_layer(&self) -> i32 {
        ItemRef::from(&self.tracks[0].line).layer()
    }

    pub(super) fn traces(&self) -> ItemSet {
        let mut traces = ItemSet::new();
        self.laid.iter().flat_map(|laid| &laid.lines).for_each(|line| traces.add_line(line));
        traces
    }
}
