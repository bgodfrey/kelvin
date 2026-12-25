use std::collections::HashSet;

use crate::geom::V2;

use super::cells::Cells;
use super::lattice::Block;
use super::outline::{Bounds, point_to_segment, segment_to_segment};
use super::problem::{Pin, Problem, SURFACE, Want, apart};

const NEIGHBOURS: usize = 2;
const ROWS: i32 = 6;
const FINE: i32 = 8;
const TRIES: usize = 2_000;
const SHORTEST_STUB: i32 = 50_000;

fn axis(mut values: Vec<i32>, near: i32) -> Vec<i32> {
    values.sort_unstable();
    values.dedup_by(|next, kept| *next - *kept <= near);
    let mids: Vec<i32> = values.windows(2).map(|pair| pair[0] + (pair[1] - pair[0]) / 2).collect();
    let outer = match values[..] {
        [first, second, .., before, last] => vec![first - (second - first) / 2, last + (last - before) / 2],
        _ => Vec::new(),
    };
    values.extend(mids.into_iter().chain(outer));
    values.sort_unstable();
    values.dedup();
    values
}

fn around(lines: &[i32], at: i32) -> &[i32] {
    let middle = lines.partition_point(|&line| line < at);
    &lines[middle.saturating_sub(NEIGHBOURS)..(middle + NEIGHBOURS + 1).min(lines.len())]
}

struct Ground<'a> {
    problem: &'a Problem,
    pads: Vec<Block>,
    xs: Vec<i32>,
    ys: Vec<i32>,
    middle: V2,
    perimeter: bool,
}

impl Ground<'_> {
    fn rows(&self, pin: &Pin) -> Vec<V2> {
        if !self.perimeter {
            return Vec::new();
        }
        let rules = &self.problem.rules;
        let Bounds { low, high } = pin.outline.bounds();
        let beside = rules.via / 2 + SHORTEST_STUB;
        let sides = [(1, 0, high.x - pin.at.x), (-1, 0, pin.at.x - low.x), (0, 1, high.y - pin.at.y), (0, -1, pin.at.y - low.y)];
        let shift = self.problem.pitch / 2;
        let places = sides.into_iter().flat_map(|(dx, dy, pad)| {
            (0..ROWS).flat_map(move |row| {
                let along = pad + beside + row * rules.via_step() / 2;
                [0, -shift, shift].map(|aside| V2::new(pin.at.x + dx * along + dy * aside, pin.at.y + dy * along + dx * aside))
            })
        });
        places.collect()
    }

    fn regular(&self, pin: &Pin) -> Vec<V2> {
        let array = around(&self.ys, pin.at.y).iter().flat_map(|&y| around(&self.xs, pin.at.x).iter().map(move |&x| V2::new(x, y)));
        array.chain(self.rows(pin)).collect()
    }

    fn fine(&self, pin: &Pin) -> Vec<V2> {
        let part = self.problem.pitch / FINE;
        let reach = -FINE - FINE / 2..=FINE + FINE / 2;
        reach.clone().flat_map(|y| reach.clone().map(move |x| V2::new(pin.at.x + x * part, pin.at.y + y * part))).collect()
    }

    fn choices(&self, pin: &Pin, places: impl Iterator<Item = V2>) -> Vec<V2> {
        let rules = &self.problem.rules;
        let area = self.problem.via_area();
        let ring = f64::from(rules.via / 2);
        let mut places: Vec<V2> = places.filter(|&at| area.holds(at)).collect();
        places.push(pin.at);
        let reach = Bounds::of(places.iter().copied()).expect("the pin itself is a place").grown(rules.via_step());
        let foreign = |block: &&Block| block.net != pin.net && block.outline.bounds().grown(block.gap.max(0)).meets(reach);
        let walls: Vec<(&Block, bool, bool)> = self.pads.iter().filter(foreign).map(|block| (block, true, true))
            .chain(self.problem.walls.iter().filter(|wall| foreign(&&wall.block)).map(|wall| (&wall.block, wall.layers >> SURFACE & 1 == 1, wall.vias)))
            .collect();
        let fits = |at: V2| {
            walls.iter().all(|(block, surface, vias)| {
                (!vias || block.outline.distance(at, at) >= ring + f64::from(block.gap.max(if *surface { rules.via_gap().max(pin.gap) } else { 0 })))
                    && (!surface || block.outline.distance(pin.at, at) >= f64::from(block.gap.max(pin.gap) + self.problem.widths[SURFACE] / 2))
            })
        };
        let outward = |at: V2| i64::from((at.x - pin.at.x).signum() * (pin.at.x - self.middle.x).signum() + (at.y - pin.at.y).signum() * (pin.at.y - self.middle.y).signum());
        let side = if self.perimeter && pin.want == Want::Plane { -1 } else { 1 };
        let mut found: Vec<(i64, V2)> = places.into_iter()
            .filter(|&at| pin.outline.distance(at, at) >= ring)
            .map(|at| (apart(at, pin.at) as i64 / i64::from(self.problem.pitch / 16) * 16 - side * outward(at), at))
            .collect();
        if pin.open {
            found.push((i64::MIN, pin.at));
        }
        found.sort_by_key(|&(cost, at)| (cost, at.y, at.x));
        found.into_iter().map(|(_, at)| at).filter(|&at| fits(at)).collect()
    }
}

struct Taken<'a> {
    problem: &'a Problem,
    cells: Cells,
    seats: Vec<Option<V2>>,
}

impl Taken<'_> {
    fn area(&self, pin: usize, at: V2) -> Bounds {
        Bounds::of([self.problem.pins[pin].at, at]).expect("two points").grown(self.problem.rules.via_step())
    }

    fn put(&mut self, pin: usize, at: V2) {
        self.cells.put(self.area(pin, at), pin as u32);
        self.seats[pin] = Some(at);
    }

    fn take(&mut self, pin: usize) -> V2 {
        let at = self.seats[pin].take().expect("the pin has a seat");
        self.cells.take(self.area(pin, at), pin as u32);
        at
    }

    fn clash(&self, (pin, at): (usize, V2), (other, there): (usize, V2)) -> bool {
        let rules = &self.problem.rules;
        let (a, b) = (&self.problem.pins[pin], &self.problem.pins[other]);
        if a.net == b.net {
            return apart(at, there) < f64::from(rules.drill + rules.hole_gap);
        }
        let gap = self.problem.gap(a).max(b.gap);
        let ring = f64::from(rules.via / 2 + gap.max(rules.via_gap()) + self.problem.widths[SURFACE] / 2);
        apart(at, there) < f64::from(rules.via_step().max(rules.via + gap))
            || point_to_segment(at, b.at, there) < ring
            || point_to_segment(there, a.at, at) < ring
            || segment_to_segment(a.at, at, b.at, there) < f64::from(self.problem.widths[SURFACE] + gap)
    }

    fn rivals(&self, pin: usize, at: V2) -> Vec<usize> {
        let mut near: Vec<u32> = self.cells.near(self.area(pin, at)).collect();
        near.sort_unstable();
        near.dedup();
        near.into_iter().map(|other| other as usize).filter(|&other| other != pin && self.seats[other].is_some_and(|there| self.clash((pin, at), (other, there)))).collect()
    }
}

fn seat(pin: usize, choices: &[Vec<V2>], taken: &mut Taken, tried: &mut HashSet<(usize, i32, i32)>) -> bool {
    for &at in &choices[pin] {
        if tried.len() == TRIES {
            return false;
        }
        if !tried.insert((pin, at.x, at.y)) {
            continue;
        }
        let rivals = taken.rivals(pin, at);
        let [rival] = rivals[..] else {
            if rivals.is_empty() {
                taken.put(pin, at);
                return true;
            }
            continue;
        };
        let held = taken.take(rival);
        taken.put(pin, at);
        if seat(rival, choices, taken, tried) {
            return true;
        }
        taken.take(pin);
        taken.put(rival, held);
    }
    false
}

pub(crate) fn is_crowded(problem: &Problem, seats: &[Option<V2>]) -> bool {
    let wanting = problem.pins.iter().filter(|pin| pin.want != Want::Nothing).count();
    let missing = problem.pins.iter().zip(seats).filter(|(pin, seat)| pin.want != Want::Nothing && seat.is_none()).count();
    3 * missing > wanting
}

pub(crate) fn assign(problem: &Problem) -> Vec<Option<V2>> {
    let near = problem.pitch / 10;
    let ground = Ground {
        problem,
        pads: problem.pins.iter().map(|pin| problem.pad_block(pin)).collect(),
        xs: axis(problem.pins.iter().map(|pin| pin.at.x).collect(), near),
        ys: axis(problem.pins.iter().map(|pin| pin.at.y).collect(), near),
        middle: problem.middle(),
        perimeter: !problem.is_array(),
    };
    let choose = |pin: &Pin| if pin.want == Want::Nothing { Vec::new() } else { ground.choices(pin, ground.regular(pin).into_iter()) };
    let mut choices: Vec<Vec<V2>> = problem.pins.iter().map(choose).collect();
    let mut taken = Taken { problem, cells: Cells::new(problem.pitch), seats: vec![None; choices.len()] };
    for pin in 0..choices.len() {
        seat(pin, &choices, &mut taken, &mut HashSet::new());
    }
    let bare: Vec<usize> = (0..choices.len()).filter(|&pin| taken.seats[pin].is_none() && problem.pins[pin].want != Want::Nothing).collect();
    if !ground.perimeter && is_crowded(problem, &taken.seats) {
        return taken.seats;
    }
    for pin in bare {
        choices[pin] = ground.choices(&problem.pins[pin], ground.fine(&problem.pins[pin]).into_iter());
        seat(pin, &choices, &mut taken, &mut HashSet::new());
    }
    taken.seats
}
