use std::collections::{BTreeMap, BTreeSet};

mod flank;

use self::flank::flanks;
use super::beside::Surroundings;
use super::world::{DIRS, DOWN, Extra, LEFT, Pt, RIGHT, Rect, UP, World, add, back, dir_index, distance, sub, times};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NetKind {
    Signal,
    Ground,
    Supply,
}
#[derive(Debug, Clone)]
pub(super) struct Mark {
    pub path: Vec<Pt>,
    pub solids: Vec<Rect>,
    pub symbol: usize,
}

#[derive(Debug, Clone)]
pub(super) struct Net {
    pub kind: NetKind,
    pub tagged: bool,
    pub named: bool,
    pub negative: bool,
    pub driven: bool,
    pub marks: [Vec<Mark>; 4],
}

#[derive(Debug, Clone)]
pub(super) struct Shape {
    pub pins: Vec<(Pt, Pt)>,
    pub solids: Vec<Rect>,
    pub penalty: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Role {
    Chip,
    Port,
    Small,
}

#[derive(Debug, Clone)]
pub(super) struct Part {
    pub shapes: Vec<Shape>,
    pub nets: Vec<Option<usize>>,
    pub role: Role,
    pub input: bool,
    pub series: bool,
}

#[derive(Debug, Clone)]
pub(super) struct Placed {
    pub part: usize,
    pub shape: usize,
    pub at: Pt,
}

#[derive(Debug, Clone)]
pub(super) struct Marked {
    pub net: usize,
    pub at: Pt,
    pub outward: usize,
    pub mark: usize,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Drawing {
    pub parts: Vec<Placed>,
    pub marks: Vec<Marked>,
    pub wires: Vec<(usize, Pt, Pt)>,
    pub junctions: Vec<Pt>,
    pub bounds: Option<Rect>,
}

impl Drawing {
    pub(super) fn shift(&mut self, by: Pt) {
        for part in &mut self.parts {
            part.at = add(part.at, by);
        }
        for mark in &mut self.marks {
            mark.at = add(mark.at, by);
        }
        for wire in &mut self.wires {
            wire.1 = add(wire.1, by);
            wire.2 = add(wire.2, by);
        }
        for junction in &mut self.junctions {
            *junction = add(*junction, by);
        }
        self.bounds = self.bounds.map(|rect| rect.shift(by));
    }
}

struct Pin {
    part: usize,
    index: usize,
    at: Pt,
    outward: Pt,
    group: usize,
}

struct Trial {
    shape: usize,
    at: Pt,
    extra: Extra,
    marked: Vec<Marked>,
    spoken: Vec<(usize, Marked, Extra)>,
}

type Routes = Vec<(usize, usize, Vec<Pt>)>;
type Rows = Vec<(usize, usize, usize)>;

struct Island<'a> {
    parts: &'a [Part],
    nets: &'a [Net],
    world: World,
    placed: Vec<Placed>,
    done: BTreeSet<usize>,
    pins: BTreeMap<usize, Vec<Pin>>,
    marks: Vec<Marked>,
    groups: Vec<usize>,
    labelled: BTreeSet<(usize, usize)>,
    spoken: BTreeMap<usize, (Marked, Extra)>,
    crowded: BTreeSet<(usize, usize)>,
    drawn_edges: BTreeSet<(Pt, Pt)>,
    named_at: BTreeSet<Pt>,
    lost: BTreeSet<Pt>,
    drawn_junctions: BTreeSet<Pt>,
}

const REACH: i32 = 22;
const UNWIRED: i32 = 45;
const PORT_GAP: i32 = 6;

impl<'a> Island<'a> {
    fn new(parts: &'a [Part], nets: &'a [Net], labelled: BTreeSet<(usize, usize)>) -> Island<'a> {
        Island { parts, nets, world: World::default(), placed: Vec::new(), done: BTreeSet::new(), pins: BTreeMap::new(), marks: Vec::new(), groups: Vec::new(), labelled, spoken: BTreeMap::new(), crowded: BTreeSet::new(), drawn_edges: BTreeSet::new(), named_at: BTreeSet::new(), lost: BTreeSet::new(), drawn_junctions: BTreeSet::new() }
    }

    fn root(&self, mut group: usize) -> usize {
        while self.groups[group] != group {
            group = self.groups[group];
        }
        group
    }

    fn join(&mut self, one: usize, other: usize) {
        let (a, b) = (self.root(one), self.root(other));
        self.groups[a.max(b)] = a.min(b);
    }

    fn goals(&self, net: usize) -> BTreeMap<Pt, Option<Pt>> {
        let mut goals: BTreeMap<Pt, Option<Pt>> = self.world.wire_cells(net).into_iter().map(|cell| (cell, None)).collect();
        for pin in self.pins.get(&net).into_iter().flatten() {
            goals.insert(pin.at, Some(pin.outward));
        }
        goals
    }

    fn mark_extra(&self, net: usize, at: Pt, mark: &Mark) -> Option<Extra> {
        let solids: Vec<Rect> = mark.solids.iter().map(|rect| rect.shift(at)).collect();
        if !solids.iter().all(|rect| self.world.solid_fits(*rect, Some(net))) {
            return None;
        }
        let mut path = vec![at];
        path.extend(mark.path.iter().map(|point| add(at, *point)));
        for pair in path.windows(2) {
            let step = ((pair[1].0 - pair[0].0).signum(), (pair[1].1 - pair[0].1).signum());
            let mut cell = pair[0];
            while cell != pair[1] {
                cell = add(cell, step);
                if !self.world.pin_fits(cell, Some(net)) {
                    return None;
                }
            }
        }
        Some(Extra { solids, pins: Vec::new(), wires: if path.len() > 1 { vec![(net, path)] } else { Vec::new() } })
    }

    fn keep(&mut self, extra: &Extra) {
        for rect in &extra.solids {
            self.world.add_solid(*rect);
        }
        for (at, net) in &extra.pins {
            self.world.pins.insert(*at, *net);
        }
        for (net, path) in &extra.wires {
            self.world.add_path(*net, path);
        }
    }
    fn choose_mark(&self, net: usize, at: Pt, outward: Pt, held: &Extra) -> Option<(usize, Extra)> {
        let marks = &self.nets[net].marks[dir_index(outward)];
        marks.iter().enumerate().find_map(|(index, mark)| {
            let extra = self.mark_extra(net, at, mark)?;
            let clear = extra.solids.iter().all(|rect| {
                !held.solids.iter().any(|other| other.overlaps(*rect))
                    && rect.cells().all(|cell| !held.pins.iter().any(|(pin, _)| *pin == cell) && !held.wires.iter().any(|(_, path)| on_path(path, cell)))
            }) && extra.wires.iter().all(|(_, path)| {
                cells_of(path).into_iter().skip(1).all(|cell| {
                    !held.solids.iter().any(|rect| rect.holds(times(cell, 2))) && !held.pins.iter().any(|(pin, _)| *pin == cell) && !held.wires.iter().any(|(other, path)| *other != net && on_path(path, cell))
                })
            });
            clear.then_some((index, extra))
        })
    }
    fn mark_cluster(&self, net: usize, outward: Pt, pins: &[Pt], extra: &mut Extra, marked: &mut Vec<Marked>) -> Option<()> {
        let mut anchor = pins[0];
        let mut facing = outward;
        let mut wires = Vec::new();
        if pins.len() > 1 {
            let natural = if self.nets[net].kind == NetKind::Supply { UP } else { DOWN };
            let bus: Vec<Pt> = pins.iter().map(|pin| add(*pin, times(outward, 2))).collect();
            for (pin, joint) in pins.iter().zip(&bus) {
                wires.push((net, vec![*pin, *joint]));
            }
            let (first, last) = (bus[0], bus[bus.len() - 1]);
            wires.push((net, vec![first, last]));
            let lower = if (last.1, last.0) > (first.1, first.0) { last } else { first };
            let upper = if lower == last { first } else { last };
            anchor = if natural == UP { upper } else { lower };
            facing = if outward.0 == 0 { outward } else { natural };
            if !bus.iter().all(|point| self.world.pin_fits(*point, Some(net))) {
                return None;
            }
        }
        let held = extra.wires.len();
        extra.wires.extend(wires);
        let Some((index, mark)) = self.choose_mark(net, anchor, facing, extra) else {
            extra.wires.truncate(held);
            return None;
        };
        extra.solids.extend(mark.solids);
        extra.wires.extend(mark.wires);
        marked.push(Marked { net, at: anchor, outward: dir_index(facing), mark: index });
        Some(())
    }
    fn trial(&self, part: usize, shape: usize, at: Pt) -> Option<Trial> {
        let held = &self.parts[part];
        let drawn = &held.shapes[shape];
        let solids: Vec<Rect> = drawn.solids.iter().map(|rect| rect.shift(at)).collect();
        for rect in &solids {
            if !self.world.solid_fits(*rect, None) {
                return None;
            }
        }
        let mut extra = Extra { solids, pins: Vec::new(), wires: Vec::new() };
        for ((offset, _), net) in drawn.pins.iter().zip(&held.nets) {
            let cell = add(at, *offset);
            if !self.world.pin_fits(cell, *net) {
                return None;
            }
            extra.pins.push((cell, net.unwrap_or(usize::MAX)));
        }
        let mut marked = Vec::new();
        for (net, outward, pins) in self.clusters(part, shape, at) {
            if self.mark_cluster(net, outward, &pins, &mut extra, &mut marked).is_none() {
                for pin in pins.chunks(1) {
                    self.mark_cluster(net, outward, pin, &mut extra, &mut marked)?;
                }
            }
        }
        let mut spoken = Vec::new();
        for (index, ((offset, outward), net)) in drawn.pins.iter().zip(&held.nets).enumerate() {
            let Some(net) = *net else { continue };
            if self.nets[net].tagged || !self.labelled.contains(&(part, index)) {
                continue;
            }
            let at = add(at, *offset);
            let (mark, room) = self.choose_mark(net, at, *outward, &extra)?;
            extra.solids.extend(room.solids.iter().copied());
            extra.wires.extend(room.wires.iter().cloned());
            spoken.push((index, Marked { net, at, outward: dir_index(*outward), mark }, room));
        }
        Some(Trial { shape, at, extra, marked, spoken })
    }
    fn clusters(&self, part: usize, shape: usize, at: Pt) -> Vec<(usize, Pt, Vec<Pt>)> {
        let held = &self.parts[part];
        let drawn = &held.shapes[shape];
        let mut pins: Vec<(Pt, i32, i32, usize, Pt)> = drawn
            .pins
            .iter()
            .zip(&held.nets)
            .filter_map(|((offset, outward), net)| {
                let net = (*net)?;
                let cell = add(at, *offset);
                let (across, along) = if outward.0 == 0 { (cell.1, cell.0) } else { (cell.0, cell.1) };
                Some((*outward, across, along, net, cell))
            })
            .collect();
        pins.sort_unstable();
        let mut clusters: Vec<(usize, Pt, Vec<Pt>)> = Vec::new();
        let mut last: Option<(Pt, i32, i32, usize)> = None;
        for (outward, across, along, net, cell) in pins {
            let joins = self.nets[net].kind != NetKind::Signal && last.is_some_and(|(side, line, place, held)| side == outward && line == across && held == net && along - place <= 4);
            last = Some((outward, across, along, net));
            if !self.nets[net].tagged {
                continue;
            }
            match clusters.last_mut() {
                Some((_, _, cells)) if joins => cells.push(cell),
                _ => clusters.push((net, outward, vec![cell])),
            }
        }
        clusters
    }

    fn settle(&mut self, part: usize, trial: Trial, routes: Routes) {
        let Trial { shape, at, mut extra, marked, spoken } = trial;
        let held = &self.parts[part];
        let drawn = &held.shapes[shape];
        extra.wires.retain(|wire| !spoken.iter().any(|(_, _, room)| room.wires.contains(wire)));
        self.keep(&extra);
        self.marks.extend(marked);
        let first = self.groups.len();
        for (index, ((offset, outward), net)) in drawn.pins.iter().zip(&held.nets).enumerate() {
            self.groups.push(first + index);
            if let Some(net) = net {
                self.pins.entry(*net).or_default().push(Pin { part, index, at: add(at, *offset), outward: *outward, group: first + index });
            }
        }
        for (index, mark, room) in spoken {
            for (net, path) in &room.wires {
                for cell in cells_of(path) {
                    self.world.reserve(cell, *net);
                }
            }
            self.spoken.insert(first + index, (mark, room));
        }
        for (net, pin, path) in routes {
            let end = path[path.len() - 1];
            let touched = self.pins.get(&net).into_iter().flatten().find(|other| other.group != first + pin && (other.at == end || self.group_has(net, other.group, end))).map(|other| other.group);
            self.world.add_path(net, &path);
            if let Some(touched) = touched {
                self.join(first + pin, touched);
            }
        }
        for ((offset, outward), net) in drawn.pins.iter().zip(&held.nets) {
            let Some(net) = net else { continue };
            if !self.nets[*net].tagged {
                let cell = add(at, *offset);
                if self.world.mask(cell, *net) == 0 {
                    self.world.reserve(add(cell, *outward), *net);
                    self.world.reserve(add(cell, times(*outward, 2)), *net);
                }
            }
        }
        self.done.insert(part);
        self.placed.push(Placed { part, shape, at });
    }
    fn group_has(&self, net: usize, group: usize, cell: Pt) -> bool {
        let root = self.root(group);
        let starts: Vec<Pt> = self.pins.get(&net).into_iter().flatten().filter(|pin| self.root(pin.group) == root).map(|pin| pin.at).collect();
        self.connected(net, &starts).contains(&cell)
    }

    fn connected(&self, net: usize, starts: &[Pt]) -> BTreeSet<Pt> {
        let mut seen: BTreeSet<Pt> = starts.iter().copied().collect();
        let mut open = starts.to_vec();
        while let Some(at) = open.pop() {
            let mask = self.world.mask(at, net);
            for (index, step) in DIRS.iter().enumerate() {
                if mask & (1 << index) != 0 && seen.insert(add(at, *step)) {
                    open.push(add(at, *step));
                }
            }
        }
        seen
    }

    fn orientation_cost(&self, part: usize, shape: usize, via: usize, from: Pt) -> i32 {
        let held = &self.parts[part];
        let drawn = &held.shapes[shape];
        let mut cost = drawn.penalty;
        if held.role == Role::Small && drawn.pins.len() == 2 {
            let other = 1 - via;
            let points = drawn.pins[other].1;
            let kind = held.nets[other].map(|net| self.nets[net].kind);
            cost += match kind {
                Some(NetKind::Ground) => 2 * turned(points, DOWN),
                Some(NetKind::Supply) if !held.series => 2 * turned(points, UP),
                _ => {
                    let level = points.1 == 0;
                    let facing = from.1 != 0 || drawn.pins[via].1 == back(from);
                    if !level { 8 } else if !facing { 10 } else { 0 }
                }
            };
        } else if drawn.pins[via].1 != back(from) {
            cost += 8;
        }
        cost
    }
    fn links(&self, part: usize) -> Vec<(usize, usize)> {
        self.parts[part].nets.iter().enumerate().filter_map(|(pin, net)| net.filter(|net| !self.nets[*net].tagged && self.pins.contains_key(net)).map(|net| (pin, net))).collect()
    }

    fn candidates(&self, part: usize) -> Vec<(i32, usize, Pt)> {
        let held = &self.parts[part];
        let links = self.links(part);
        let mut best: BTreeMap<(usize, Pt), i32> = BTreeMap::new();
        for &(via, net) in &links {
            let targets = &self.pins[&net];
            for (shape, drawn) in held.shapes.iter().enumerate() {
                let (offset, _) = drawn.pins[via];
                for target in targets.iter().rev().take(4) {
                    let from = target.outward;
                    let side = (from.1.abs(), from.0.abs());
                    let turn = self.orientation_cost(part, shape, via, from);
                    for ahead in -4..=16i32 {
                        for aside in -10..=10i32 {
                            if aside % 2 != 0 && aside.abs() > 1 {
                                continue;
                            }
                            let end = add(target.at, add(times(from, ahead), times(side, aside)));
                            let at = sub(end, offset);
                            let mut cost = turn + distance(end, target.at) + if ahead != 0 && aside != 0 { 3 } else { 0 };
                            if ahead < 2 {
                                cost += 6 + 2 * (2 - ahead);
                            }
                            if held.role == Role::Port {
                                cost += 3 * (PORT_GAP - ahead).max(0);
                            }
                            let rail = (held.role == Role::Small && drawn.pins.len() == 2 && !held.series).then(|| held.nets[1 - via]).flatten().map(|other| self.nets[other].kind);
                            if (rail == Some(NetKind::Ground) && end.1 < target.at.1) || (rail == Some(NetKind::Supply) && end.1 > target.at.1) {
                                cost += 8;
                            }
                            if (2..4).contains(&ahead) {
                                cost += 4 - ahead;
                            }
                            for &(pin, other) in &links {
                                if pin != via {
                                    let cell = add(at, drawn.pins[pin].0);
                                    cost += self.pins[&other].iter().map(|one| distance(one.at, cell) + if one.at.0 != cell.0 && one.at.1 != cell.1 { 3 } else { 0 }).min().unwrap_or(0);
                                }
                            }
                            let slot = best.entry((shape, at)).or_insert(cost);
                            *slot = (*slot).min(cost);
                        }
                    }
                }
            }
        }
        let mut list: Vec<(i32, usize, Pt)> = best.into_iter().map(|((shape, at), cost)| (cost, shape, at)).collect();
        list.sort_unstable();
        list
    }

    fn place_linked(&mut self, part: usize) -> bool {
        let links = self.links(part);
        let mut found: Option<(i32, Trial, Routes)> = None;
        let mut tried = 0;
        for (estimate, shape, at) in self.candidates(part) {
            if found.as_ref().is_some_and(|best| estimate >= best.0 || tried > 150) || tried > 600 {
                break;
            }
            let Some(mut trial) = self.trial(part, shape, at) else { continue };
            tried += 1;
            let mut cost = estimate;
            let mut routes = Vec::new();
            let drawn = &self.parts[part].shapes[shape];
            for &(pin, net) in &links {
                let from = add(at, drawn.pins[pin].0);
                let goals = self.goals(net);
                let straight = goals.keys().map(|goal| distance(*goal, from)).min().unwrap_or(0);
                match self.world.route(net, from, drawn.pins[pin].1, &goals, &trial.extra, REACH) {
                    Some((path, price)) => {
                        cost += price - straight;
                        trial.extra.wires.push((net, path.clone()));
                        routes.push((net, pin, path));
                    }
                    None => cost += UNWIRED,
                }
            }
            if routes.is_empty() {
                continue;
            }
            trial.extra.wires.retain(|(net, path)| !routes.iter().any(|(held, _, other)| held == net && other == path));
            if found.as_ref().is_none_or(|best| cost < best.0) {
                found = Some((cost, trial, routes));
            }
        }
        match found {
            Some((_, trial, routes)) => {
                self.settle(part, trial, routes);
                true
            }
            None => false,
        }
    }

    fn bounds(&self) -> Option<Rect> {
        let wires = self.world.edges.keys().map(|(a, b)| Rect::point(*a).merge(Rect::point(*b)));
        let pins = self.world.pins.keys().map(|at| Rect::point(*at));
        self.world.solids.iter().copied().chain(wires).chain(pins).reduce(Rect::merge)
    }
    fn place_free(&mut self, part: usize) {
        let held = &self.parts[part];
        let shape = (0..held.shapes.len())
            .min_by_key(|&shape| {
                let drawn = &held.shapes[shape];
                let upright: i32 = drawn.pins.iter().zip(&held.nets).map(|((_, points), net)| match net.map(|net| self.nets[net].kind) {
                    Some(NetKind::Ground) => turned(*points, DOWN),
                    Some(NetKind::Supply) => turned(*points, UP),
                    _ if held.input => turned(*points, RIGHT).min(10),
                    _ => 0,
                }).sum();
                (drawn.penalty + upright, shape)
            })
            .unwrap_or(0);
        let own = held.shapes[shape].solids.iter().copied().reduce(Rect::merge).unwrap_or(Rect::point((0, 0)));
        let around = self.bounds().unwrap_or(Rect::point((0, 0)));
        let wide = around.x1 - around.x0 > 2 * 150;
        for gap in 0..400 {
            let at = if wide {
                (around.x0.div_euclid(2) - own.x0.div_euclid(2) + 6, around.y1.div_euclid(2) - own.y0.div_euclid(2) + 6 + gap)
            } else {
                (around.x1.div_euclid(2) - own.x0.div_euclid(2) + 8 + gap, around.y0.div_euclid(2) - own.y0.div_euclid(2) + 2)
            };
            if let Some(trial) = self.trial(part, shape, at) {
                self.settle(part, trial, Vec::new());
                return;
            }
        }
        let at = (around.x0.div_euclid(2), around.y1.div_euclid(2) - own.y0.div_euclid(2) + 410);
        let extra = Extra { solids: held.shapes[shape].solids.iter().map(|rect| rect.shift(at)).collect(), pins: held.shapes[shape].pins.iter().zip(&held.nets).map(|((offset, _), net)| (add(at, *offset), net.unwrap_or(usize::MAX))).collect(), wires: Vec::new() };
        let marked = self.clusters(part, shape, at).into_iter().flat_map(|(net, outward, pins)| pins.into_iter().map(move |at| Marked { net, at, outward: dir_index(outward), mark: 0 })).collect();
        self.settle(part, Trial { shape, at, extra, marked, spoken: Vec::new() }, Vec::new());
    }

    fn rank(&self, part: usize) -> (u8, usize, usize) {
        let held = &self.parts[part];
        let links = self.links(part).len();
        let class = match held.role {
            Role::Small if links >= 2 => 0,
            Role::Small if held.nets.iter().flatten().any(|net| self.nets[*net].kind == NetKind::Signal && !self.pins.contains_key(net) && !self.nets[*net].tagged) => 1,
            Role::Small => 2,
            Role::Chip => 3,
            Role::Port => 4,
        };
        let order = self.links(part).iter().filter_map(|(_, net)| self.pins.get(net).and_then(|pins| pins.first()).and_then(|pin| self.placed.iter().position(|placed| placed.part == pin.part))).min().unwrap_or(usize::MAX);
        (class, order, part)
    }

    fn grow(&mut self, members: &[usize]) {
        let pins = |part: usize| self.parts[part].nets.len();
        let start = members
            .iter()
            .copied()
            .filter(|&part| self.parts[part].role == Role::Chip)
            .max_by_key(|&part| (pins(part), std::cmp::Reverse(part)))
            .or_else(|| members.iter().copied().find(|&part| self.parts[part].input))
            .or_else(|| members.iter().copied().find(|&part| self.parts[part].role == Role::Port))
            .unwrap_or(members[0]);
        self.place_free(start);
        let mut failed: BTreeMap<usize, usize> = BTreeMap::new();
        while members.iter().any(|part| !self.done.contains(part)) {
            let mut waiting: Vec<usize> = members.iter().copied().filter(|part| !self.done.contains(part)).collect();
            waiting.sort_by_cached_key(|&part| (self.links(part).is_empty(), self.rank(part)));
            let next = waiting.iter().copied().find(|&part| {
                let targets: usize = self.links(part).iter().map(|(_, net)| self.pins[net].len()).sum();
                if targets == 0 || failed.get(&part) == Some(&targets) {
                    return false;
                }
                let placed = self.place_linked(part);
                if !placed {
                    failed.insert(part, targets);
                }
                placed
            });
            if next.is_none() {
                self.place_free(waiting[0]);
            }
        }
    }
    fn row(&mut self, row: &[(usize, usize, usize)], below: Option<usize>) {
        let members: Vec<usize> = row.iter().map(|&(_, _, part)| part).collect();
        if members.is_empty() {
            return;
        }
        let around = self.bounds().unwrap_or(Rect::point((0, 0)));
        let left = below.and_then(|part| self.placed.iter().find(|placed| placed.part == part)).map_or(around.x0.div_euclid(2), |placed| placed.at.0 - 6);
        let upright = |&(upper, _, part): &(usize, usize, usize), parts: &[Part]| {
            (0..parts[part].shapes.len())
                .min_by_key(|&shape| {
                    let drawn = &parts[part].shapes[shape];
                    let cost: i32 = drawn.pins.iter().zip(&parts[part].nets).map(|((_, points), net)| turned(*points, if *net == Some(upper) { UP } else { DOWN })).sum();
                    (cost + drawn.penalty, shape)
                })
                .unwrap_or(0)
        };
        let shapes: Vec<usize> = row.iter().map(|held| upright(held, self.parts)).collect();
        let boxes: Vec<Rect> = members.iter().zip(&shapes).map(|(&part, &shape)| self.parts[part].shapes[shape].solids.iter().copied().reduce(Rect::merge).unwrap_or(Rect::point((0, 0)))).collect();
        let pitch = boxes.iter().map(|rect| (rect.x1 - rect.x0 + 1) / 2 + 3).max().unwrap_or(8).max(8);
        let pitch = pitch + pitch % 2;
        let top = around.y1.div_euclid(2) + 8 - boxes.iter().map(|rect| rect.y0.div_euclid(2)).min().unwrap_or(0);
        let mut rails: BTreeMap<(usize, Pt), Vec<Pt>> = BTreeMap::new();
        for (index, (&part, &shape)) in members.iter().zip(&shapes).enumerate() {
            let held = &self.parts[part];
            let at = (left + pitch * index as i32, top);
            let drawn = &held.shapes[shape];
            let extra = Extra { solids: drawn.solids.iter().map(|rect| rect.shift(at)).collect(), pins: drawn.pins.iter().zip(&held.nets).map(|((offset, _), net)| (add(at, *offset), net.unwrap_or(usize::MAX))).collect(), wires: Vec::new() };
            self.keep(&extra);
            for ((offset, outward), net) in drawn.pins.iter().zip(&held.nets) {
                if let Some(net) = net {
                    rails.entry((*net, *outward)).or_default().push(add(at, *offset));
                }
            }
            self.done.insert(part);
            self.placed.push(Placed { part, shape, at });
        }
        for ((net, outward), pins) in rails {
            let line = if outward == UP { pins.iter().map(|at| at.1).min().unwrap_or(0) - 1 } else { pins.iter().map(|at| at.1).max().unwrap_or(0) + 1 };
            for at in &pins {
                self.world.add_path(net, &[*at, (at.0, line)]);
            }
            let (first, last) = (pins[0].0, pins[pins.len() - 1].0);
            if first != last {
                self.world.add_path(net, &[(first, line), (last, line)]);
            }
            let found = pins.iter().find_map(|at| {
                let anchor = (at.0, line);
                self.choose_mark(net, anchor, outward, &Extra::default()).map(|(index, extra)| (anchor, index, extra))
            });
            let (anchor, index) = match found {
                Some((anchor, index, extra)) => {
                    self.keep(&extra);
                    (anchor, index)
                }
                None => ((first, line), 0),
            };
            self.marks.push(Marked { net, at: anchor, outward: dir_index(outward), mark: index });
        }
    }
    fn name_groups(&mut self) {
        let nets: Vec<usize> = self.pins.keys().copied().filter(|&net| !self.nets[net].tagged).collect();
        for net in nets {
            let mut groups: BTreeMap<usize, Vec<(Pt, Pt)>> = BTreeMap::new();
            for pin in &self.pins[&net] {
                groups.entry(self.root(pin.group)).or_default().push((pin.at, pin.outward));
            }
            let lost = !self.lost.is_empty();
            if groups.len() < 2 && !self.nets[net].named && !lost {
                continue;
            }
            for (root, pins) in &groups {
                if !self.wants_name(net, *root, pins) {
                    continue;
                }
                let room = self.spoken.iter().find(|(group, _)| self.root(**group) == *root).map(|(_, held)| held.clone());
                if let Some((mark, room)) = room {
                    for (net, path) in &room.wires {
                        self.world.add_path(*net, path);
                    }
                    self.marks.push(mark);
                    continue;
                }
                let starts: Vec<Pt> = pins.iter().map(|(at, _)| *at).collect();
                let cells = self.connected(net, &starts);
                let wire_points = cells.iter().filter(|cell| !starts.contains(cell)).flat_map(|&cell| {
                    let mask = self.world.mask(cell, net);
                    let out: Vec<Pt> = match mask {
                        0b0101 => vec![RIGHT, LEFT],
                        0b0001 | 0b0100 => vec![if mask == 0b0001 { LEFT } else { RIGHT }],
                        0b0010 | 0b1000 => vec![if mask == 0b0010 { UP } else { DOWN }],
                        _ => DIRS.iter().enumerate().filter(|(index, _)| mask & (1 << index) == 0).map(|(_, dir)| *dir).filter(|dir| dir.1 == 0).collect(),
                    };
                    out.into_iter().map(move |dir| (cell, dir))
                });
                let spots: Vec<(Pt, Pt)> = pins.iter().copied().filter(|(_, outward)| outward.1 == 0).chain(wire_points).chain(pins.iter().copied().filter(|(_, outward)| outward.1 != 0)).collect();
                let found = (0..self.nets[net].marks[0].len().max(self.nets[net].marks[2].len()).max(1)).find_map(|round| {
                    spots.iter().find_map(|&(at, outward)| {
                        let mark = self.nets[net].marks[dir_index(outward)].get(round)?;
                        let mut extra = self.mark_extra(net, at, mark)?;
                        extra.wires.retain(|(_, path)| path.len() > 1);
                        Some((at, outward, round, extra))
                    })
                });
                match found {
                    Some((at, outward, index, extra)) => {
                        self.keep(&extra);
                        self.marks.push(Marked { net, at, outward: dir_index(outward), mark: index });
                    }
                    None => {
                        let (at, outward) = pins.iter().copied().find(|(_, outward)| outward.1 == 0).unwrap_or(pins[0]);
                        let outward = if outward.1 == 0 { outward } else { LEFT };
                        self.marks.push(Marked { net, at, outward: dir_index(outward), mark: 0 });
                        let crowded: Vec<(usize, usize)> = self.pins[&net].iter().filter(|pin| self.root(pin.group) == *root).map(|pin| (pin.part, pin.index)).collect();
                        self.crowded.extend(crowded);
                    }
                }
            }
        }
    }

    fn wants_name(&self, net: usize, root: usize, pins: &[(Pt, Pt)]) -> bool {
        let starts: Vec<Pt> = pins.iter().map(|(at, _)| *at).collect();
        let cells = self.connected(net, &starts);
        if cells.iter().any(|cell| self.named_at.contains(cell)) {
            return false;
        }
        cells.iter().any(|cell| self.lost.contains(cell)) || self.pins[&net].iter().any(|pin| pin.part != usize::MAX && self.root(pin.group) == root)
    }

    fn drawing(&self) -> Drawing {
        let mut stops: BTreeSet<Pt> = self.world.pins.keys().copied().collect();
        stops.extend(self.marks.iter().map(|mark| add(mark.at, *self.nets[mark.net].marks[mark.outward][mark.mark].path.last().unwrap_or(&(0, 0)))));
        let mut wires = Vec::new();
        let mut junctions = Vec::new();
        let mut used = self.drawn_edges.clone();
        let edges = &self.world.edges;
        let ours = |key: (Pt, Pt), net: usize| edges.get(&key) == Some(&net) && !self.drawn_edges.contains(&key);
        for (&(a, b), &net) in edges {
            if used.contains(&(a, b)) {
                continue;
            }
            let step = sub(b, a);
            let straight = |at: Pt| self.world.mask(at, net) == 1 << dir_index(step) | 1 << dir_index(back(step)) && !stops.contains(&at);
            let mut start = a;
            while straight(start) && ours((sub(start, step), start), net) {
                start = sub(start, step);
            }
            let mut end = add(start, step);
            used.insert((start, end));
            while straight(end) && ours((end, add(end, step)), net) {
                used.insert((end, add(end, step)));
                end = add(end, step);
            }
            wires.push((net, start, end));
        }
        let ends: BTreeSet<(Pt, usize)> = wires.iter().flat_map(|&(net, a, b)| [(a, net), (b, net)]).collect();
        for (at, net) in ends {
            let count = self.world.mask(at, net).count_ones() as usize;
            if count + usize::from(self.world.pins.contains_key(&at)) > 2 && !self.drawn_junctions.contains(&at) {
                junctions.push(at);
            }
        }
        Drawing { parts: self.placed.clone(), marks: self.marks.clone(), wires, junctions, bounds: self.bounds() }
    }
}

fn cells_of(path: &[Pt]) -> Vec<Pt> {
    let mut cells = vec![path[0]];
    for pair in path.windows(2) {
        let step = ((pair[1].0 - pair[0].0).signum(), (pair[1].1 - pair[0].1).signum());
        let mut at = pair[0];
        while at != pair[1] {
            at = add(at, step);
            cells.push(at);
        }
    }
    cells
}

fn on_path(path: &[Pt], cell: Pt) -> bool {
    path.windows(2).any(|pair| cell.0 >= pair[0].0.min(pair[1].0) && cell.0 <= pair[0].0.max(pair[1].0) && cell.1 >= pair[0].1.min(pair[1].1) && cell.1 <= pair[0].1.max(pair[1].1))
}

fn turned(points: Pt, wanted: Pt) -> i32 {
    if points == wanted { 0 } else if points == back(wanted) { 40 } else { 12 }
}

fn rails_only(part: &Part, nets: &[Net]) -> Option<(usize, usize)> {
    if part.role != Role::Small || part.nets.len() != 2 {
        return None;
    }
    let (a, b) = (part.nets[0]?, part.nets[1]?);
    match (nets[a].kind, nets[b].kind) {
        (NetKind::Supply, NetKind::Ground) => Some((a, b)),
        (NetKind::Ground, NetKind::Supply) => Some((b, a)),
        (NetKind::Ground, NetKind::Ground) if a != b => Some(if nets[a].negative { (b, a) } else { (a, b) }),
        _ => None,
    }
}
pub(super) fn beside(parts: &[Part], nets: &[Net], around: &Surroundings) -> Option<Drawing> {
    let mut labelled = BTreeSet::new();
    let mut tries = 0;
    loop {
        let mut drawn = Island::new(parts, nets, labelled.clone());
        drawn.surround(around);
        if !drawn.fill(around) {
            return None;
        }
        drawn.name_groups();
        tries += 1;
        if tries > 8 || drawn.crowded.iter().all(|pin| labelled.contains(pin)) {
            return Some(drawn.drawing());
        }
        labelled.extend(drawn.crowded.iter().copied());
    }
}

pub(super) fn draw(parts: &[Part], nets: &[Net]) -> Vec<Drawing> {
    let mut island: Vec<usize> = (0..parts.len()).collect();
    fn root(island: &[usize], mut at: usize) -> usize {
        while island[at] != at {
            at = island[at];
        }
        at
    }
    let mut owner: BTreeMap<usize, usize> = BTreeMap::new();
    for (index, part) in parts.iter().enumerate() {
        for net in part.nets.iter().flatten().filter(|net| !nets[**net].tagged) {
            match owner.get(net) {
                Some(&first) => {
                    let (a, b) = (root(&island, first), root(&island, index));
                    island[a.max(b)] = a.min(b);
                }
                None => {
                    owner.insert(*net, index);
                }
            }
        }
    }
    let mut taken: BTreeMap<usize, usize> = BTreeMap::new();
    let mut rows: BTreeMap<usize, Rows> = BTreeMap::new();
    let mut loose: BTreeMap<(usize, usize), Rows> = BTreeMap::new();
    for (index, part) in parts.iter().enumerate() {
        let Some((supply, ground)) = rails_only(part, nets) else { continue };
        let rail = if nets[supply].kind == NetKind::Supply { supply } else { ground };
        let chips: Vec<usize> = parts
            .iter()
            .enumerate()
            .filter(|(_, chip)| chip.role == Role::Chip)
            .flat_map(|(chip, held)| held.nets.iter().filter(|net| **net == Some(rail)).map(move |_| chip))
            .collect();
        if chips.is_empty() {
            loose.entry((supply, ground)).or_default().push((supply, ground, index));
        } else {
            let turn = taken.entry(rail).or_default();
            let chip = chips[*turn % chips.len()];
            *turn += 1;
            rows.entry(chip).or_default().push((supply, ground, index));
        }
    }
    for row in rows.values_mut() {
        row.sort_unstable();
    }
    let beside_chips = flanks(parts, nets, &mut rows);
    let in_rows: BTreeSet<usize> = rows.values().chain(loose.values()).flatten().map(|&(_, _, part)| part).chain(beside_chips.values().flatten().copied()).collect();
    let mut members: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for index in 0..parts.len() {
        if !in_rows.contains(&index) {
            members.entry(root(&island, index)).or_default().push(index);
        }
    }
    let mut islands: Vec<(Vec<usize>, Island)> = members
        .into_values()
        .map(|members| {
            let mut labelled = BTreeSet::new();
            let mut tries = 0;
            loop {
                let mut drawn = Island::new(parts, nets, labelled.clone());
                drawn.grow(&members);
                for (chip, row) in &rows {
                    if members.contains(chip) {
                        drawn.row(row, Some(*chip));
                    }
                }
                for (&(chip, rightward), held) in &beside_chips {
                    if members.contains(&chip) {
                        drawn.flank(chip, held, rightward);
                    }
                }
                drawn.name_groups();
                tries += 1;
                if tries > 8 || drawn.crowded.iter().all(|pin| labelled.contains(pin)) {
                    return (members, drawn);
                }
                labelled.extend(drawn.crowded.iter().copied());
            }
        })
        .collect();
    for row in loose.values() {
        let mut drawn = Island::new(parts, nets, BTreeSet::new());
        drawn.row(row, None);
        drawn.name_groups();
        islands.push((row.iter().map(|&(_, _, part)| part).collect(), drawn));
    }
    islands.sort_by_key(|(members, _)| {
        let power_only = members.iter().all(|&part| parts[part].nets.iter().flatten().all(|net| nets[*net].tagged && nets[*net].kind != NetKind::Signal));
        let chips = members.iter().any(|&part| parts[part].role == Role::Chip);
        (power_only && !chips, !members.iter().any(|&part| parts[part].input), members.iter().min().copied())
    });
    islands
        .into_iter()
        .map(|(_, island)| island.drawing())
        .collect()
}

impl Island<'_> {
    fn surround(&mut self, around: &Surroundings) {
        self.world.frame = around.frame;
        for rect in &around.solids {
            self.world.add_solid(*rect);
        }
        self.world.pins.extend(around.taken.iter().copied());
        for &(net, from, to) in &around.wires {
            self.world.add_path(net, &[from, to]);
        }
        self.drawn_edges = self.world.edges.keys().copied().collect();
        self.drawn_junctions = around.junctions.clone();
        self.named_at = around.named.clone();
        self.lost = around.lost.clone();
        for pin in &around.pins {
            let group = self.groups.len();
            self.groups.push(group);
            let reached = self.connected(pin.net, &[pin.at]);
            let held = self.pins.get(&pin.net).into_iter().flatten().find(|other| reached.contains(&other.at)).map(|other| other.group);
            self.pins.entry(pin.net).or_default().push(Pin { part: usize::MAX, index: group, at: pin.at, outward: pin.outward, group });
            if let Some(held) = held {
                self.join(group, held);
            }
        }
    }

    fn fill(&mut self, around: &Surroundings) -> bool {
        loop {
            let mut waiting: Vec<usize> = (0..self.parts.len()).filter(|part| !self.done.contains(part)).collect();
            if waiting.is_empty() {
                return true;
            }
            waiting.sort_by_key(|&part| (self.links(part).is_empty(), self.rank(part)));
            let linked = waiting.iter().copied().find(|&part| !self.links(part).is_empty() && self.place_linked(part));
            if linked.is_none() && !self.place_near(waiting[0], around) {
                return false;
            }
        }
    }

    fn anchor(&self, part: usize, around: &Surroundings) -> Pt {
        let mut nets: Vec<usize> = self.parts[part].nets.iter().flatten().copied().collect();
        nets.sort_by_key(|&net| (self.nets[net].kind == NetKind::Ground, self.nets[net].kind == NetKind::Signal, net));
        let near = nets.iter().find_map(|net| self.pins.get(net).and_then(|pins| pins.first()).map(|pin| pin.at).or_else(|| around.anchors.get(net).and_then(|held| held.first().copied())));
        near.or_else(|| self.bounds().map(|held| ((held.x0 + held.x1) / 4, (held.y0 + held.y1) / 4))).unwrap_or((0, 0))
    }

    fn place_near(&mut self, part: usize, around: &Surroundings) -> bool {
        let anchor = self.anchor(part, around);
        let held = &self.parts[part];
        let costs: Vec<i32> = held
            .shapes
            .iter()
            .map(|drawn| {
                let upright: i32 = drawn.pins.iter().zip(&held.nets).map(|((_, points), net)| match net.map(|net| self.nets[net].kind) {
                    Some(NetKind::Ground) => turned(*points, DOWN),
                    Some(NetKind::Supply) => turned(*points, UP),
                    _ => 0,
                }).sum();
                drawn.penalty + upright
            })
            .collect();
        let Some(frame) = around.frame else { return false };
        let mut spots: Vec<(i32, i32, i32, usize)> = Vec::new();
        for y in (frame.y0 / 2..=frame.y1 / 2).filter(|y| y % 2 == 0) {
            for x in (frame.x0 / 2..=frame.x1 / 2).filter(|x| x % 2 == 0) {
                spots.extend(costs.iter().enumerate().map(|(shape, cost)| (distance((x, y), anchor) + 3 * cost, y, x, shape)));
            }
        }
        spots.sort_unstable();
        for room in [4, 1] {
            for &(_, y, x, shape) in &spots {
                let at = (x, y);
                let clear = self.parts[part].shapes[shape].solids.iter().all(|rect| {
                    let wide = Rect { x0: rect.x0 - room, y0: rect.y0 - room, x1: rect.x1 + room, y1: rect.y1 + room }.shift(at);
                    !self.world.solids.iter().any(|other| other.overlaps(wide))
                });
                if clear && let Some(trial) = self.trial(part, shape, at) {
                    self.settle(part, trial, Vec::new());
                    return true;
                }
            }
        }
        false
    }
}
