use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};

#[derive(Debug, Clone, Default)]
pub(super) struct Cells(u64);

impl Hasher for Cells {
    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.write_u32(u32::from(byte));
        }
    }

    fn write_u32(&mut self, value: u32) {
        self.0 = (self.0.rotate_left(5) ^ u64::from(value)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }

    fn write_i32(&mut self, value: i32) {
        self.write_u32(value.cast_unsigned());
    }

    fn finish(&self) -> u64 {
        self.0.rotate_left(26)
    }
}

type CellMap<V> = HashMap<Pt, V, BuildHasherDefault<Cells>>;

pub(super) type Pt = (i32, i32);

pub(super) const RIGHT: Pt = (1, 0);
pub(super) const DOWN: Pt = (0, 1);
pub(super) const LEFT: Pt = (-1, 0);
pub(super) const UP: Pt = (0, -1);
pub(super) const DIRS: [Pt; 4] = [RIGHT, DOWN, LEFT, UP];

pub(super) fn add(a: Pt, b: Pt) -> Pt {
    (a.0 + b.0, a.1 + b.1)
}

pub(super) fn sub(a: Pt, b: Pt) -> Pt {
    (a.0 - b.0, a.1 - b.1)
}

pub(super) fn times(a: Pt, by: i32) -> Pt {
    (a.0 * by, a.1 * by)
}

pub(super) fn back(a: Pt) -> Pt {
    (-a.0, -a.1)
}

pub(super) fn distance(a: Pt, b: Pt) -> i32 {
    (a.0 - b.0).abs() + (a.1 - b.1).abs()
}

pub(super) fn dir_index(dir: Pt) -> usize {
    DIRS.iter().position(|one| *one == dir).unwrap_or(0)
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Rect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl Rect {
    pub(super) fn shift(self, by: Pt) -> Rect {
        Rect { x0: self.x0 + 2 * by.0, y0: self.y0 + 2 * by.1, x1: self.x1 + 2 * by.0, y1: self.y1 + 2 * by.1 }
    }

    pub(super) fn overlaps(self, other: Rect) -> bool {
        self.x0 < other.x1 && other.x0 < self.x1 && self.y0 < other.y1 && other.y0 < self.y1
    }

    pub(super) fn holds(self, half: Pt) -> bool {
        half.0 > self.x0 && half.0 < self.x1 && half.1 > self.y0 && half.1 < self.y1
    }

    pub(super) fn holds_all(self, other: Rect) -> bool {
        other.x0 >= self.x0 && other.y0 >= self.y0 && other.x1 <= self.x1 && other.y1 <= self.y1
    }

    pub(super) fn cells(self) -> impl Iterator<Item = Pt> {
        let (x0, x1) = (self.x0.div_euclid(2) + 1, (self.x1 - 1).div_euclid(2));
        let (y0, y1) = (self.y0.div_euclid(2) + 1, (self.y1 - 1).div_euclid(2));
        (y0..=y1).flat_map(move |y| (x0..=x1).map(move |x| (x, y)))
    }

    pub(super) fn merge(self, other: Rect) -> Rect {
        Rect { x0: self.x0.min(other.x0), y0: self.y0.min(other.y0), x1: self.x1.max(other.x1), y1: self.y1.max(other.y1) }
    }

    pub(super) fn point(at: Pt) -> Rect {
        Rect { x0: 2 * at.0, y0: 2 * at.1, x1: 2 * at.0, y1: 2 * at.1 }
    }
}
#[derive(Debug, Clone, Default)]
pub(super) struct Extra {
    pub solids: Vec<Rect>,
    pub pins: Vec<(Pt, usize)>,
    pub wires: Vec<(usize, Vec<Pt>)>,
}

fn buckets(rect: Rect) -> impl Iterator<Item = Pt> {
    let span = |from: i32, to: i32| from.div_euclid(32)..=to.div_euclid(32);
    span(rect.y0, rect.y1).flat_map(move |y| span(rect.x0, rect.x1).map(move |x| (x, y)))
}

#[derive(Debug, Clone, Default)]
pub(super) struct World {
    pub solids: Vec<Rect>,
    near: CellMap<Vec<Rect>>,
    blocked: HashSet<Pt, BuildHasherDefault<Cells>>,
    pub pins: CellMap<usize>,
    wires: CellMap<Vec<(usize, u8)>>,
    pub edges: BTreeMap<(Pt, Pt), usize>,
    reserved: CellMap<usize>,
    pub frame: Option<Rect>,
}

const CROSS: i32 = 8;
const BEND: i32 = 3;
const NEAREST: usize = 10;

impl World {
    pub(super) fn add_solid(&mut self, rect: Rect) {
        for y in rect.y0 + 1..rect.y1 {
            for x in rect.x0 + 1..rect.x1 {
                self.blocked.insert((x, y));
            }
        }
        self.solids.push(rect);
        for bucket in buckets(rect) {
            self.near.entry(bucket).or_default().push(rect);
        }
    }

    pub(super) fn reserve(&mut self, at: Pt, net: usize) {
        self.reserved.entry(at).or_insert(net);
    }

    pub(super) fn add_path(&mut self, net: usize, path: &[Pt]) {
        for pair in path.windows(2) {
            let step = ((pair[1].0 - pair[0].0).signum(), (pair[1].1 - pair[0].1).signum());
            let mut at = pair[0];
            while at != pair[1] {
                let next = add(at, step);
                let key = if at <= next { (at, next) } else { (next, at) };
                if self.edges.insert(key, net).is_none() {
                    self.touch(at, net, step);
                    self.touch(next, net, back(step));
                }
                at = next;
            }
        }
    }

    fn touch(&mut self, at: Pt, net: usize, toward: Pt) {
        let bit = 1u8 << dir_index(toward);
        let list = self.wires.entry(at).or_default();
        match list.iter_mut().find(|(held, _)| *held == net) {
            Some((_, mask)) => *mask |= bit,
            None => list.push((net, bit)),
        }
    }

    pub(super) fn cut_path(&mut self, net: usize, path: &[Pt]) {
        for pair in path.windows(2) {
            let (at, next) = (pair[0], pair[1]);
            self.edges.remove(&(at.min(next), at.max(next)));
            for (cell, toward) in [(at, sub(next, at)), (next, sub(at, next))] {
                if let Some(list) = self.wires.get_mut(&cell) {
                    for (_, mask) in list.iter_mut().filter(|(held, _)| *held == net) {
                        *mask &= !(1u8 << dir_index(toward));
                    }
                    list.retain(|(_, mask)| *mask != 0);
                    if list.is_empty() {
                        self.wires.remove(&cell);
                    }
                }
            }
        }
    }

    pub(super) fn nets_at(&self, at: Pt) -> Vec<usize> {
        self.wires.get(&at).into_iter().flatten().map(|(net, _)| *net).collect()
    }

    pub(super) fn wire_cells(&self, net: usize) -> Vec<Pt> {
        let mut cells: Vec<Pt> = self.wires.iter().filter(|(_, list)| list.iter().any(|(held, _)| *held == net)).map(|(at, _)| *at).collect();
        cells.sort_unstable();
        cells
    }

    pub(super) fn mask(&self, at: Pt, net: usize) -> u8 {
        self.wires.get(&at).and_then(|list| list.iter().find(|(held, _)| *held == net)).map_or(0, |(_, mask)| *mask)
    }

    pub(super) fn solid_at(&self, half: Pt) -> bool {
        self.blocked.contains(&half)
    }

    pub(super) fn open_to(&self, at: Pt, net: usize) -> bool {
        self.wires.get(&at).is_none_or(|list| list.iter().all(|(held, _)| *held == net)) && self.reserved.get(&at).is_none_or(|held| *held == net)
    }

    pub(super) fn text_fits(&self, rect: Rect, net: usize) -> bool {
        !buckets(rect).any(|bucket| self.near.get(&bucket).is_some_and(|held| held.iter().any(|held| held.overlaps(rect)))) && rect.cells().all(|cell| self.open_to(cell, net) && !self.pins.contains_key(&cell))
    }

    fn has_wire(&self, at: Pt) -> bool {
        self.wires.contains_key(&at)
    }

    pub(super) fn solid_fits(&self, rect: Rect, net: Option<usize>) -> bool {
        let touched = Rect { x0: rect.x0 - 1, y0: rect.y0 - 1, x1: rect.x1 + 1, y1: rect.y1 + 1 };
        let crowds = self.frame.is_some() && touched.cells().any(|cell| self.wires.get(&cell).is_some_and(|list| list.iter().any(|(held, _)| Some(*held) != net)));
        !crowds
            && self.frame.is_none_or(|frame| frame.holds_all(rect))
            && !buckets(rect).any(|bucket| self.near.get(&bucket).is_some_and(|held| held.iter().any(|held| held.overlaps(rect))))
            && rect.cells().all(|cell| !self.has_wire(cell) && !self.pins.contains_key(&cell) && self.reserved.get(&cell).is_none_or(|held| Some(*held) == net))
    }

    pub(super) fn pin_fits(&self, at: Pt, net: Option<usize>) -> bool {
        !self.blocked.contains(&times(at, 2)) && !self.pins.contains_key(&at) && !self.has_wire(at) && self.reserved.get(&at).is_none_or(|held| Some(*held) == net)
    }
    pub(super) fn route(&self, net: usize, from: Pt, outward: Pt, goals: &BTreeMap<Pt, Option<Pt>>, extra: &Extra, limit: i32) -> Option<(Vec<Pt>, i32)> {
        let mut near: Vec<(i32, Pt)> = goals.keys().filter(|goal| **goal != from).map(|goal| (distance(from, *goal), *goal)).filter(|(length, _)| *length <= limit).collect();
        near.sort_unstable();
        let mut best: Option<(i32, Vec<Pt>)> = None;
        for (length, goal) in near.into_iter().take(NEAREST) {
            if best.as_ref().is_some_and(|(price, _)| length >= *price) {
                break;
            }
            for corners in shapes(from, outward, goal, goals[&goal]) {
                let Some((path, price)) = self.walk(net, &corners, outward, goals, extra) else { continue };
                if price <= limit + BEND * 2 && best.as_ref().is_none_or(|(held, _)| price < *held) {
                    best = Some((price, path));
                }
            }
        }
        best.map(|(price, path)| (path, price))
    }

    fn walk(&self, net: usize, corners: &[Pt], outward: Pt, goals: &BTreeMap<Pt, Option<Pt>>, extra: &Extra) -> Option<(Vec<Pt>, i32)> {
        let mut path = vec![corners[0]];
        let (mut price, mut crossings, mut came) = (0, 0, None::<Pt>);
        let goal_at = corners[corners.len() - 1];
        for pair in corners.windows(2) {
            let step = ((pair[1].0 - pair[0].0).signum(), (pair[1].1 - pair[0].1).signum());
            let mut at = pair[0];
            while at != pair[1] {
                let next = add(at, step);
                let turn = came.is_some_and(|came| came != step);
                if came == Some(back(step)) || (came.is_none() && step == back(outward)) {
                    return None;
                }
                price += 1 + if turn { BEND } else { 0 } + if came.is_none() && step != outward { 2 } else { 0 };
                let goal = if next == goal_at { goals.get(&next) } else { None };
                if goal.is_none() && goals.contains_key(&next) {
                    return None;
                }
                if let Some(Some(points)) = goal {
                    if step == *points {
                        return None;
                    }
                    if step != back(*points) {
                        price += 2;
                    }
                }
                let half = add(times(at, 2), step);
                let end = times(next, 2);
                if self.frame.is_some_and(|frame| !frame.holds(end)) || self.blocked.contains(&half) || extra.solids.iter().any(|rect| rect.holds(half)) {
                    return None;
                }
                if goal.is_none() && (self.blocked.contains(&end) || extra.solids.iter().any(|rect| rect.holds(end)) || self.pins.contains_key(&next) || extra.pins.iter().any(|(pin, _)| *pin == next) || self.reserved.get(&next).is_some_and(|held| *held != net)) {
                    return None;
                }
                if turn && self.wires.get(&at).is_some_and(|list| list.iter().any(|(held, _)| *held != net)) {
                    return None;
                }
                let across = 0b1111 & !(1u8 << dir_index(step) | 1u8 << dir_index(back(step)));
                for mask in self.wires.get(&next).into_iter().flatten().filter(|(held, _)| *held != net).map(|(_, mask)| *mask).chain(extra_masks(extra, net, next)) {
                    if mask != across || goal.is_some() {
                        return None;
                    }
                    crossings += 1;
                    price += CROSS;
                }
                if crossings > 1 {
                    return None;
                }
                came = Some(step);
                at = next;
                path.push(at);
            }
        }
        Some((path, price))
    }
}

fn shapes(from: Pt, outward: Pt, goal: Pt, facing: Option<Pt>) -> Vec<Vec<Pt>> {
    if from.0 == goal.0 || from.1 == goal.1 {
        return vec![vec![from, goal]];
    }
    let mut list = vec![vec![from, (goal.0, from.1), goal], vec![from, (from.0, goal.1), goal]];
    let level = outward.1 == 0;
    let (start, end) = if level { (from.0, goal.0) } else { (from.1, goal.1) };
    let mut middles = vec![(start + end) / 2, start + 2 * (outward.0 + outward.1)];
    if let Some(points) = facing {
        middles.push(end + 2 * (points.0 + points.1));
    }
    for middle in middles {
        if level {
            list.push(vec![from, (middle, from.1), (middle, goal.1), goal]);
        } else {
            list.push(vec![from, (from.0, middle), (goal.0, middle), goal]);
        }
    }
    list
}

fn extra_masks(extra: &Extra, net: usize, at: Pt) -> impl Iterator<Item = u8> {
    extra.wires.iter().filter(move |(held, _)| *held != net).filter_map(move |(_, path)| {
        let mut mask = 0u8;
        for pair in path.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let step = ((b.0 - a.0).signum(), (b.1 - a.1).signum());
            let on = |p: Pt| p.0 >= a.0.min(b.0) && p.0 <= a.0.max(b.0) && p.1 >= a.1.min(b.1) && p.1 <= a.1.max(b.1);
            if on(at) {
                if at != b {
                    mask |= 1 << dir_index(step);
                }
                if at != a {
                    mask |= 1 << dir_index(back(step));
                }
            }
        }
        (mask != 0).then_some(mask)
    })
}
