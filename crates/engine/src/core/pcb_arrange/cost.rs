use super::model::{Edge, Near, Problem, Rect, Seat, turn};
use super::span::{Room, Spanning};

pub(super) const HARD: f64 = 60.0;
const SOFT: f64 = 5.0;
const EDGE: f64 = 6.0;
const NEAR: f64 = 4.0;
const CROSSING: f64 = 2.5;
const LONG_SIDE: f64 = 5.0;
const ON_COPPER: f64 = 15.0;
const FLUSH: f64 = 0.3;
pub(super) const SEAT_GRID: f64 = 0.5;
const ROUNDING: f64 = 1e-7;
const LARGE_NET: usize = 24;
const MOST_CROSSED: usize = 64;
const BACK_TO_BACK: f64 = 10.0;
const VIA_ROOM: f64 = 0.3;
pub(super) const TIE: f64 = 1e-6;

pub(super) struct Shape {
    pub rects: Vec<Rect>,
    pub body: Rect,
    pub hull: Rect,
    copper: Vec<Rect>,
    pub pads: Vec<[f64; 2]>,
    pub face: Option<u8>,
}

type Link = [[f64; 2]; 2];

#[derive(Debug, Clone, Default)]
struct Tree {
    links: Vec<Link>,
    boxes: Vec<Rect>,
    length: f64,
    hits: Vec<(usize, u32)>,
    spanning: Spanning,
}

#[derive(Debug, Clone)]
pub(super) struct State {
    pub seats: Vec<Seat>,
    hulls: Vec<Rect>,
    trees: Vec<Tree>,
    spans: Vec<Rect>,
}

struct Loose {
    at: [f64; 2],
    reach: f64,
    from: usize,
    pad: usize,
}

#[derive(Default)]
struct Scratch {
    loose: Vec<Loose>,
    points: Vec<[f64; 2]>,
    room: Room,
    nets: Vec<usize>,
    seats: Vec<Seat>,
    trees: Vec<Tree>,
    held: Vec<Tree>,
    spans: Vec<Rect>,
}

pub(super) struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    pub fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn below(&mut self, count: usize) -> usize {
        (self.next() % count as u64) as usize
    }
}

pub(super) struct Rest {
    net: usize,
    spanning: Spanning,
    pads: Vec<usize>,
}

pub(super) struct Work<'a> {
    pub random: Random,
    pub stop: &'a (dyn Fn() -> bool + Sync),
    scratch: Scratch,
}

impl<'a> Work<'a> {
    pub fn new(seed: u64, stop: &'a (dyn Fn() -> bool + Sync)) -> Work<'a> {
        Work { random: Random(seed), stop, scratch: Scratch::default() }
    }
}

pub(super) struct Table<'a> {
    pub problem: &'a Problem,
    pub shapes: Vec<[Shape; 4]>,
    pub nets: Vec<Vec<(usize, usize)>>,
    pub nets_of: Vec<Vec<usize>>,
    near_of: Vec<Vec<usize>>,
    pub bounds: Rect,
    boxy: bool,
    pub short_sides: bool,
}

pub(super) fn length([a, b]: Link) -> f64 {
    let (x, y) = ((a[0] - b[0]).abs(), (a[1] - b[1]).abs());
    x.max(y) + 0.414 * x.min(y)
}

fn crosses(a: Link, b: Link) -> bool {
    let side = |[p, q]: Link, r: [f64; 2]| (q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0]);
    side(a, b[0]) * side(a, b[1]) < 0.0 && side(b, a[0]) * side(b, a[1]) < 0.0
}

fn touch(a: &Rect, b: &Rect) -> bool {
    (a.x1 <= b.x2) & (b.x1 <= a.x2) & (a.y1 <= b.y2) & (b.y1 <= a.y2)
}

const NOWHERE: Rect = Rect { x1: f64::MAX, y1: f64::MAX, x2: f64::MIN, y2: f64::MIN };

fn union(a: Rect, b: Rect) -> Rect {
    Rect { x1: a.x1.min(b.x1), y1: a.y1.min(b.y1), x2: a.x2.max(b.x2), y2: a.y2.max(b.y2) }
}

fn past_the(area: &Rect, rect: &Rect) -> f64 {
    (area.x1 - rect.x1).max(0.0) + (area.y1 - rect.y1).max(0.0) + (rect.x2 - area.x2).max(0.0) + (rect.y2 - area.y2).max(0.0)
}

fn inside(outline: &[Vec<[f64; 2]>], [x, y]: [f64; 2]) -> bool {
    outline.iter().flat_map(|ring| ring.iter().zip(ring.iter().cycle().skip(1))).fold(false, |odd, (a, b)| odd != ((a[1] > y) != (b[1] > y) && x < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0]))
}

impl<'a> Table<'a> {
    pub fn new(problem: &'a Problem, favour_short_sides: bool) -> Table<'a> {
        let shapes = problem
            .blocks
            .iter()
            .map(|block| {
                [0, 1, 2, 3].map(|turns| {
                    let rects: Vec<Rect> = block.rects.iter().map(|rect| rect.turned(turns)).collect();
                    let copper: Vec<Rect> = block.copper.iter().map(|pad| pad.turned(turns)).collect();
                    Shape {
                        hull: rects.iter().chain(&copper).copied().fold(NOWHERE, union),
                        copper,
                        rects,
                        body: block.body.turned(turns),
                        pads: block.pads.iter().map(|(_, at)| turn(*at, turns)).collect(),
                        face: if let Edge::Faces(side) = block.edge { Some((side + turns) % 4) } else { None },
                    }
                })
            })
            .collect();
        let mut nets = vec![Vec::new(); problem.weights.len()];
        let mut nets_of = vec![Vec::new(); problem.blocks.len()];
        for (index, block) in problem.blocks.iter().enumerate() {
            for (pad, (net, _)) in block.pads.iter().enumerate() {
                nets[*net].push((index, pad));
                if !nets_of[index].contains(net) {
                    nets_of[index].push(*net);
                }
            }
        }
        for nets in &mut nets_of {
            nets.retain(|net| problem.weights[*net] > 0.0);
        }
        let mut near_of = vec![Vec::new(); problem.blocks.len()];
        for (index, near) in problem.near.iter().enumerate() {
            near_of[near.block].push(index);
            near_of[near.host].push(index);
        }
        let bounds = problem.outline.iter().flatten().map(|&[x, y]| Rect { x1: x, y1: y, x2: x, y2: y }).fold(NOWHERE, union);
        let area: f64 = problem.outline.iter().map(|ring| ring.iter().zip(ring.iter().cycle().skip(1)).map(|(a, b)| a[0] * b[1] - b[0] * a[1]).sum::<f64>().abs() / 2.0).sum();
        let boxy = problem.outline.len() == 1 && area > 0.93 * (bounds.x2 - bounds.x1) * (bounds.y2 - bounds.y1);
        let edged: f64 = problem.blocks.iter().filter(|block| block.edge != Edge::None).map(|block| (block.body.x2 - block.body.x1).max(block.body.y2 - block.body.y1)).sum();
        let short_sides = favour_short_sides && edged <= (bounds.x2 - bounds.x1).min(bounds.y2 - bounds.y1);
        Table { problem, shapes, nets, nets_of, near_of, bounds, boxy, short_sides }
    }

    pub fn shape(&self, index: usize, seat: Seat) -> &Shape {
        &self.shapes[index][usize::from(seat.turns)]
    }

    pub fn pad(&self, seats: &[Seat], (block, pad): (usize, usize)) -> [f64; 2] {
        let seat = seats[block];
        let [x, y] = self.shape(block, seat).pads[pad];
        [x + seat.at[0], y + seat.at[1]]
    }

    fn gather(&self, seats: &[Seat], net: usize, points: &mut Vec<[f64; 2]>) {
        points.clear();
        points.extend(self.nets[net].iter().map(|&pad| self.pad(seats, pad)));
    }

    fn grow(points: &[[f64; 2]], loose: &mut Vec<Loose>, tree: &mut Tree) {
        tree.links.clear();
        tree.boxes.clear();
        tree.spanning.clear();
        loose.clear();
        loose.extend(points.iter().enumerate().skip(1).map(|(pad, &at)| Loose { at, reach: f64::INFINITY, from: 0, pad }));
        let mut last = 0;
        while !loose.is_empty() {
            let from_point = points[last];
            let (mut next, mut least, mut first) = (0, f64::INFINITY, usize::MAX);
            for (slot, point) in loose.iter_mut().enumerate() {
                let reach = length([from_point, point.at]);
                if reach < point.reach {
                    point.reach = reach;
                    point.from = last;
                }
                if point.reach < least || (point.reach == least && point.pad < first) {
                    (next, least, first) = (slot, point.reach, point.pad);
                }
            }
            let taken = loose.swap_remove(next);
            let (a, b) = (points[taken.from], taken.at);
            tree.links.push([a, b]);
            tree.spanning.join(taken.from, taken.pad);
            tree.boxes.push(Rect { x1: a[0].min(b[0]), y1: a[1].min(b[1]), x2: a[0].max(b[0]), y2: a[1].max(b[1]) });
            last = taken.pad;
        }
        tree.length = tree.links.iter().map(|link| length(*link)).sum();
    }

    fn spanned(&self, net: usize) -> bool {
        !self.counted(net) && self.nets[net].len() > LARGE_NET
    }

    fn plant(&self, seats: &[Seat], net: usize, scratch: &mut Scratch, tree: &mut Tree) {
        self.gather(seats, net, &mut scratch.points);
        Table::grow(&scratch.points, &mut scratch.loose, tree);
        if self.spanned(net) {
            tree.spanning.place(&scratch.points);
            tree.links.clear();
            tree.boxes.clear();
        }
    }

    fn regrow(&self, seats: &[Seat], net: usize, held: &Tree, scratch: &mut Scratch, tree: &mut Tree) {
        if !self.spanned(net) {
            self.plant(seats, net, scratch, tree);
            return;
        }
        self.gather(seats, net, &mut scratch.points);
        tree.links.clear();
        tree.boxes.clear();
        tree.spanning.moved_from(&held.spanning, &scratch.points, &mut scratch.room);
        tree.length = tree.spanning.length();
    }

    pub fn rests(&self, state: &State, index: usize) -> Vec<Rest> {
        let mut room = Room::default();
        self.nets_of[index]
            .iter()
            .filter(|&&net| self.spanned(net))
            .map(|&net| {
                let pads: Vec<usize> = self.nets[net].iter().enumerate().filter(|(_, pad)| pad.0 == index).map(|(at, _)| at).collect();
                let mut spanning = Spanning::default();
                spanning.without(&state.trees[net].spanning, pads.iter().copied(), &mut room);
                Rest { net, spanning, pads }
            })
            .collect()
    }

    pub fn rejoined_length(&self, seats: &[Seat], net: usize, rests: &[Rest], work: &mut Work) -> f64 {
        let Some(rest) = rests.iter().find(|rest| rest.net == net) else { return self.tree_length(seats, net, work) };
        let mut tree = work.scratch.trees.pop().unwrap_or_default();
        self.gather(seats, net, &mut work.scratch.points);
        tree.spanning.with(&rest.spanning, &work.scratch.points, rest.pads.iter().copied(), &mut work.scratch.room);
        let total = tree.spanning.length();
        work.scratch.trees.push(tree);
        total
    }

    pub fn tree_length(&self, seats: &[Seat], net: usize, work: &mut Work) -> f64 {
        let mut tree = work.scratch.trees.pop().unwrap_or_default();
        self.plant(seats, net, &mut work.scratch, &mut tree);
        let total = tree.length;
        work.scratch.trees.push(tree);
        total
    }

    fn counted(&self, net: usize) -> bool {
        net < self.problem.connections && self.problem.weights[net] >= 0.5 && (!self.problem.thorough || self.nets[net].len() <= MOST_CROSSED)
    }

    fn cross(&self, trees: &[Tree], spans: &[Rect], net: usize, hits: &mut Vec<(usize, u32)>) {
        hits.clear();
        if !self.counted(net) {
            return;
        }
        let (mine, span) = (&trees[net], spans[net]);
        for (other, theirs) in spans.iter().enumerate() {
            if !touch(&span, theirs) || other == net || !self.counted(other) {
                continue;
            }
            let their = &trees[other];
            let mut count = 0;
            for (link, around) in mine.links.iter().zip(&mine.boxes) {
                if touch(around, theirs) {
                    for (held, within) in their.links.iter().zip(&their.boxes) {
                        count += u32::from(touch(around, within) && crosses(*link, *held));
                    }
                }
            }
            if count > 0 {
                hits.push((other, count));
            }
        }
    }

    pub fn state(&self, seats: Vec<Seat>, work: &mut Work) -> State {
        let hulls = seats.iter().enumerate().map(|(index, seat)| self.shape(index, *seat).hull.at(seat.at)).collect();
        let mut trees = vec![Tree::default(); self.nets.len()];
        for (net, tree) in trees.iter_mut().enumerate().filter(|(net, _)| self.problem.weights[*net] > 0.0) {
            self.plant(&seats, net, &mut work.scratch, tree);
        }
        let spans: Vec<Rect> = trees.iter().map(|tree| tree.boxes.iter().copied().fold(NOWHERE, union)).collect();
        for net in 0..trees.len() {
            let mut hits = Vec::new();
            self.cross(&trees, &spans, net, &mut hits);
            trees[net].hits = hits;
        }
        State { seats, hulls, trees, spans }
    }

    pub fn put(&self, state: &mut State, index: usize, seat: Seat) {
        state.seats[index] = seat;
        state.hulls[index] = self.shape(index, seat).hull.at(seat.at);
    }

    fn inset(&self) -> f64 {
        self.problem.margin.min(FLUSH)
    }

    pub fn outside(&self, index: usize, seat: Seat) -> f64 {
        let shape = self.shape(index, seat);
        let (rect, margin) = match self.problem.blocks[index].edge {
            Edge::None => (shape.rects.first().map_or(shape.body, |rect| *rect), self.problem.margin),
            _ => (shape.body, self.inset()),
        };
        let (rect, bounds) = (rect.at(seat.at), self.bounds);
        let past = self.problem.blocks[index].area.map_or(0.0, |area| past_the(&area, &rect)) + (bounds.x1 + margin - rect.x1).max(0.0) + (bounds.y1 + margin - rect.y1).max(0.0) + (rect.x2 - bounds.x2 + margin).max(0.0) + (rect.y2 - bounds.y2 + margin).max(0.0);
        if self.boxy || past > 0.0 {
            return past;
        }
        let (mx, my) = ((rect.x1 + rect.x2) / 2.0, (rect.y1 + rect.y2) / 2.0);
        let points = [[rect.x1, rect.y1], [mx, rect.y1], [rect.x2, rect.y1], [rect.x1, my], [rect.x2, my], [rect.x1, rect.y2], [mx, rect.y2], [rect.x2, rect.y2]];
        points.iter().filter(|point| !inside(&self.problem.outline, **point)).count() as f64 * 0.5
    }

    fn edge(&self, index: usize, seat: Seat) -> f64 {
        let body = self.shape(index, seat).body.at(seat.at);
        let inset = self.inset();
        let from = |side: u8| (body.side(side) - self.bounds.side(side)) * if side < 2 { 1.0 } else { -1.0 } - inset;
        let (wide, high) = (self.bounds.x2 - self.bounds.x1, self.bounds.y2 - self.bounds.y1);
        let long = |side: u8| if self.short_sides && ((side.is_multiple_of(2) && wide > high * 1.1) || (!side.is_multiple_of(2) && high > wide * 1.1)) { LONG_SIDE } else { 0.0 };
        match self.shape(index, seat).face {
            Some(face) => EDGE * from(face).abs() + long(face),
            None => [0, 1, 2, 3].map(|side| EDGE / 3.0 * from(side).abs() + long(side)).into_iter().fold(f64::MAX, f64::min),
        }
    }

    pub fn facing(&self, index: usize, turns: u8, against: usize) -> &[Rect] {
        let shape = &self.shapes[index][usize::from(turns)];
        if self.problem.blocks[against].printed { &shape.copper } else { &shape.rects }
    }

    pub fn rects<'s>(&'s self, state: &'s State, index: usize, against: usize) -> impl Iterator<Item = Rect> + 's {
        let seat = state.seats[index];
        self.facing(index, seat.turns, against).iter().map(move |rect| rect.at(seat.at))
    }

    pub fn around<'s>(&'s self, state: &'s State, index: usize, room: f64) -> impl Iterator<Item = usize> + 's {
        let (block, hull) = (&self.problem.blocks[index], state.hulls[index]);
        let reach = room + ROUNDING;
        let wide = Rect { x1: hull.x1 - reach, y1: hull.y1 - reach, x2: hull.x2 + reach, y2: hull.y2 + reach };
        state.hulls.iter().enumerate().filter_map(move |(other, around)| {
            let sides = || self.problem.blocks[other].sides;
            (touch(&wide, around) && other != index && (block.sides[0] & sides()[0] | block.sides[1] & sides()[1])).then_some(other)
        })
    }

    pub fn clashes(&self, state: &State, index: usize, gap: f64, mut found: impl FnMut(f64, f64) -> bool) {
        let busy = self.problem.blocks[index].busy;
        for other in self.around(state, index, gap.max(0.0) * 1.5) {
            let printed = self.problem.blocks[other].printed;
            let room = if printed { 0.0 } else if gap > 0.0 && (busy || self.problem.blocks[other].busy) { gap * 1.5 } else { gap };
            for a in self.rects(state, index, other) {
                for b in self.rects(state, other, index) {
                    let soft = a.overlap(&b, room);
                    if soft > 0.0 && !found(a.overlap(&b, 0.0), soft) {
                        return;
                    }
                }
            }
        }
    }

    pub fn violates(&self, state: &State, index: usize) -> bool {
        let mut sum = self.outside(index, state.seats[index]);
        if sum <= 1e-6 {
            self.clashes(state, index, 0.0, |depth, _| {
                sum += depth;
                sum <= 1e-6
            });
        }
        sum > 1e-6
    }

    pub fn seat_cost(&self, state: &State, index: usize, hard: f64) -> f64 {
        let (block, seat) = (&self.problem.blocks[index], state.seats[index]);
        let mut cost = 0.0;
        self.clashes(state, index, self.problem.gap, |deep, soft| {
            cost += hard * (deep + if deep > 0.0 { 0.2 } else { 0.0 }) + SOFT * soft * soft;
            true
        });
        if self.problem.thorough {
            cost += BACK_TO_BACK * self.stacked(state, index);
        }
        cost += hard * self.outside(index, seat);
        if let (Some(copper), Some(rect)) = (&self.problem.copper, self.shape(index, seat).rects.first()) {
            cost += ON_COPPER * copper.under(&rect.at(seat.at), block.sides);
        }
        if block.edge != Edge::None {
            cost += self.edge(index, seat);
        }
        cost
    }

    fn stacked(&self, state: &State, index: usize) -> f64 {
        let (block, seat, hull) = (&self.problem.blocks[index], state.seats[index], state.hulls[index]);
        if block.sides[0] == block.sides[1] {
            return 0.0;
        }
        let across = state.hulls.iter().zip(&self.problem.blocks).zip(&state.seats).enumerate().filter(|(_, ((around, other), _))| touch(&hull, around) && other.sides[0] != other.sides[1] && other.sides != block.sides);
        across.map(|(other, (_, held))| {
            let pads = &self.shape(other, *held).copper;
            self.shape(index, seat).copper.iter().map(|a| a.at(seat.at)).map(|a| pads.iter().map(|b| a.overlap(&b.at(held.at), VIA_ROOM)).sum::<f64>()).sum::<f64>()
        }).sum()
    }

    pub fn floor_cost(&self, state: &State, index: usize) -> f64 {
        let edge = if self.problem.blocks[index].edge == Edge::None { 0.0 } else { self.edge(index, state.seats[index]) };
        edge + self.near_cost(&state.seats, index)
    }

    pub fn near_cost(&self, seats: &[Seat], index: usize) -> f64 {
        self.near_of[index]
            .iter()
            .map(|&near| {
                let Near { block, pad, host, host_pad } = self.problem.near[near];
                NEAR * length([self.pad(seats, (block, pad)), self.pad(seats, (host, host_pad))])
            })
            .sum()
    }

    fn wire_cost(&self, tree: &Tree, net: usize, skip: impl Fn(usize) -> bool) -> f64 {
        tree.hits.iter().filter(|(other, _)| !skip(*other)).fold(self.problem.weights[net] * tree.length, |cost, (_, count)| cost + CROSSING * f64::from(*count))
    }

    pub fn step(&self, state: &mut State, changes: &[(usize, Seat)], heat: f64, hard: f64, work: &mut Work) -> f64 {
        let mut nets = std::mem::take(&mut work.scratch.nets);
        nets.clear();
        nets.extend(changes.iter().flat_map(|(index, _)| self.nets_of[*index].iter().copied()));
        nets.sort_unstable();
        nets.dedup();
        let local = |state: &State| changes.iter().map(|(index, _)| self.seat_cost(state, *index, hard) + self.near_cost(&state.seats, *index)).sum::<f64>();
        let near = local(state);
        let before = near + nets.iter().enumerate().map(|(at, &net)| self.wire_cost(&state.trees[net], net, |other| nets[..at].contains(&other))).sum::<f64>();
        let mut drawn = None;
        let mut hopeless = |bound: f64, random: &mut Random| bound > ROUNDING && (heat <= 0.0 || bound > -heat * f64::ln(*drawn.get_or_insert_with(|| random.unit())) + ROUNDING);
        let mut old = std::mem::take(&mut work.scratch.seats);
        old.clear();
        work.scratch.spans.clear();
        for &(index, seat) in changes {
            old.push(state.seats[index]);
            self.put(state, index, seat);
        }
        let after = local(state);
        let mut wires = 0.0;
        let mut rejected = hopeless(after - before, &mut work.random);
        if !rejected {
            let mut lengths = 0.0;
            for &net in &nets {
                let mut tree = work.scratch.trees.pop().unwrap_or_default();
                self.regrow(&state.seats, net, &state.trees[net], &mut work.scratch, &mut tree);
                lengths += self.problem.weights[net] * tree.length;
                work.scratch.spans.push(state.spans[net]);
                state.spans[net] = tree.boxes.iter().copied().fold(NOWHERE, union);
                std::mem::swap(&mut state.trees[net], &mut tree);
                work.scratch.held.push(tree);
                rejected = hopeless(after + lengths - before, &mut work.random);
                if rejected {
                    break;
                }
            }
            let mut rest = lengths;
            for (at, &net) in nets.iter().enumerate() {
                if rejected {
                    break;
                }
                let mut hits = std::mem::take(&mut state.trees[net].hits);
                self.cross(&state.trees, &state.spans, net, &mut hits);
                state.trees[net].hits = hits;
                let cost = self.wire_cost(&state.trees[net], net, |other| nets[..at].contains(&other));
                wires += cost;
                rest -= self.problem.weights[net] * state.trees[net].length;
                rejected = hopeless(after + wires + rest - before, &mut work.random);
            }
        }
        let mut gain = after + wires - before;
        if !rejected && gain.abs() <= TIE && nets.iter().any(|&net| self.spanned(net)) {
            gain = after + self.exact(state, &nets, &mut work.scratch) - (near + self.exact_held(&nets, &mut work.scratch));
        }
        let accepted = !rejected && (gain <= 0.0 || (heat > 0.0 && drawn.unwrap_or_else(|| work.random.unit()) < (-gain / heat).exp()));
        if accepted {
            for (&net, held) in nets.iter().zip(&work.scratch.held) {
                self.settle_hits(&mut state.trees, &nets, net, &held.hits);
            }
        } else {
            for ((&net, held), &span) in nets.iter().zip(&mut work.scratch.held).zip(&work.scratch.spans) {
                std::mem::swap(&mut state.trees[net], held);
                state.spans[net] = span;
            }
            for (&(index, _), &seat) in changes.iter().zip(&old) {
                self.put(state, index, seat);
            }
            gain = 0.0;
        }
        work.scratch.trees.append(&mut work.scratch.held);
        work.scratch.seats = old;
        work.scratch.nets = nets;
        gain
    }

    fn exact(&self, state: &mut State, nets: &[usize], scratch: &mut Scratch) -> f64 {
        let mut spare = scratch.trees.pop().unwrap_or_default();
        let sum = nets.iter().enumerate().map(|(at, &net)| {
            if self.spanned(net) {
                self.gather(&state.seats, net, &mut scratch.points);
                Table::grow(&scratch.points, &mut scratch.loose, &mut spare);
                state.trees[net].length = spare.length;
            }
            self.wire_cost(&state.trees[net], net, |other| nets[..at].contains(&other))
        }).sum();
        scratch.trees.push(spare);
        sum
    }

    fn exact_held(&self, nets: &[usize], scratch: &mut Scratch) -> f64 {
        let mut spare = scratch.trees.pop().unwrap_or_default();
        let sum = nets.iter().zip(&mut scratch.held).enumerate().map(|(at, (&net, held))| {
            if self.spanned(net) {
                Table::grow(held.spanning.points(), &mut scratch.loose, &mut spare);
                held.length = spare.length;
            }
            self.wire_cost(held, net, |other| nets[..at].contains(&other))
        }).sum();
        scratch.trees.push(spare);
        sum
    }

    fn settle_hits(&self, trees: &mut [Tree], changed: &[usize], net: usize, old: &[(usize, u32)]) {
        let new = std::mem::take(&mut trees[net].hits);
        for &(other, _) in old {
            if !changed.contains(&other) && new.binary_search_by_key(&other, |hit| hit.0).is_err() && let Ok(at) = trees[other].hits.binary_search_by_key(&net, |hit| hit.0) {
                trees[other].hits.remove(at);
            }
        }
        for &(other, count) in &new {
            if !changed.contains(&other) {
                let theirs = &mut trees[other].hits;
                match theirs.binary_search_by_key(&net, |hit| hit.0) {
                    Ok(at) => theirs[at].1 = count,
                    Err(at) => theirs.insert(at, (net, count)),
                }
            }
        }
        trees[net].hits = new;
    }

    pub fn total(&self, state: &State, hard: f64) -> f64 {
        let blocks: f64 = (0..self.problem.blocks.len()).filter(|&index| self.problem.blocks[index].movable).map(|index| self.seat_cost(state, index, hard) + self.near_cost(&state.seats, index) / 2.0).sum();
        blocks + (0..self.nets.len()).map(|net| self.wire_cost(&state.trees[net], net, |other| other < net)).sum::<f64>()
    }

    pub fn measure(&self, state: &State) -> (f64, usize) {
        let counted = || state.trees.iter().enumerate().filter(|(net, _)| self.counted(*net));
        let wire = counted().flat_map(|(_, tree)| &tree.links).map(|link| length(*link)).sum();
        let crossings = counted().map(|(net, tree)| tree.hits.iter().filter(|(other, _)| *other < net).map(|(_, count)| *count as usize).sum::<usize>()).sum();
        (wire, crossings)
    }

    pub fn snapped(&self, value: f64) -> f64 {
        (value / SEAT_GRID).round() * SEAT_GRID
    }

    pub fn to_edge(&self, index: usize, along: f64, side: u8, turns: u8) -> Seat {
        let body = self.shapes[index][usize::from(turns)].body;
        let inset = self.inset();
        let bounds = self.bounds;
        let spread = |low: f64, high: f64| self.snapped(low + along * (high - low).max(0.0));
        let (x, y) = (spread(bounds.x1 - body.x1, bounds.x2 - body.x2), spread(bounds.y1 - body.y1, bounds.y2 - body.y2));
        let at = match side {
            0 => [x, bounds.y1 + inset - body.y1],
            1 => [bounds.x1 + inset - body.x1, y],
            2 => [x, bounds.y2 - inset - body.y2],
            _ => [bounds.x2 - inset - body.x2, y],
        };
        Seat { at, turns }
    }
}
