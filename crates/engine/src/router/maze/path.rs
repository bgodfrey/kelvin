use crate::geom::V2;

use super::grid::{Grid, FREE, TAKEN};
use super::patience::Patience;
use super::queue::Queue;

pub(super) const AHEAD: [(i32, i32); 8] = [(1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0), (-1, -1), (0, -1), (1, -1)];
pub(in crate::router) const LENGTH: [u32; 2] = [40, 57];
const OFF_COURSE: [u32; 2] = [4, 6];
const PULL: [u32; 2] = [10, 14];
pub(super) const TURNED: [u32; 5] = [0, 60, 240, u32::MAX, u32::MAX];
const UNSEEN: u32 = u32::MAX;
const NOWHERE: u8 = 8;
const BY_AN_END: i32 = 2;
const DISPUTED: u32 = 20;
const POCKET: usize = 1_500;

pub(in crate::router) struct Search {
    reached: Vec<u32>,
    heading: Vec<u8>,
    touched: Vec<u32>,
    effort: usize,
    patience: Patience,
    waiting: Queue,
    pocket: Vec<u32>,
}

pub(in crate::router) struct Crowd<'a> {
    pub(in crate::router) sheet: &'a [u8],
    pub(in crate::router) crowded: &'a [u8],
    pub(in crate::router) toll: u32,
    pub(in crate::router) disputed: &'a [u16],
}

impl Search {
    pub(in crate::router) fn new(grid: &Grid) -> Search {
        Search { reached: vec![UNSEEN; grid.cells()], heading: vec![NOWHERE; grid.cells()], touched: Vec::new(), effort: 0, patience: Patience::default(), waiting: Queue::default(), pocket: Vec::new() }
    }

    pub(in crate::router) fn allow(&mut self, effort: usize, patience: &Patience) {
        (self.effort, self.patience) = (effort, patience.clone());
    }

    pub(in crate::router) fn unspent(&self) -> usize {
        self.effort
    }

    pub(in crate::router) fn path(&mut self, grid: &Grid, crowd: &Crowd<'_>, owner: u8, from: V2, to: V2, course: &[V2]) -> Option<Vec<V2>> {
        let (start, goal) = (grid.cell(from)?, grid.cell(to)?);
        let (ends, sheet) = ([grid.split(start), grid.split(goal)], crowd.sheet);
        let by_an_end = |x: i32, y: i32| ends.iter().any(|end| (x - end.0).abs() <= BY_AN_END && (y - end.1).abs() <= BY_AN_END);
        let open = |cell: usize, x: i32, y: i32| sheet[cell] == FREE || sheet[cell] == owner || sheet[cell] != TAKEN && by_an_end(x, y);
        for cell in self.touched.drain(..) {
            self.reached[cell as usize] = UNSEEN;
            self.heading[cell as usize] = NOWHERE;
        }
        let mut on_course = vec![false; grid.cells()];
        grid.on(course).into_iter().for_each(|cell| on_course[cell] = true);
        let (goal_x, goal_y) = grid.split(goal);
        let left = |x: i32, y: i32| {
            let (dx, dy) = ((x - goal_x).unsigned_abs(), (y - goal_y).unsigned_abs());
            (LENGTH[0] + PULL[0]) * dx.abs_diff(dy) + (LENGTH[1] + PULL[1]) * dx.min(dy)
        };
        if self.is_sealed(grid, start, goal, open) {
            return None;
        }
        self.waiting.clear();
        let (x, y) = grid.split(start);
        self.reached[start] = 0;
        self.touched.push(start as u32);
        self.waiting.push(left(x, y), 0, start as u32);
        while let Some((reached, cell)) = self.waiting.pop() {
            let cell = cell as usize;
            if reached != self.reached[cell] {
                continue;
            }
            if cell == goal {
                return Some(self.walk_back(grid, start, goal, from, to));
            }
            self.effort = self.effort.checked_sub(1)?;
            if self.effort % 1024 == 0 && self.patience.is_out() {
                return None;
            }
            let (x, y) = grid.split(cell);
            let came = self.heading[cell];
            for (heading, (step_x, step_y)) in AHEAD.iter().enumerate() {
                let turn = if came == NOWHERE { 0 } else { let turn = (heading as u8).abs_diff(came); TURNED[turn.min(8 - turn) as usize] };
                let (x, y) = (x + step_x, y + step_y);
                if turn == u32::MAX || !(0..grid.wide).contains(&x) || !(0..grid.high).contains(&y) {
                    continue;
                }
                let next = y as usize * grid.wide as usize + x as usize;
                if !open(next, x, y) && next != goal {
                    continue;
                }
                let next_reached = reached + LENGTH[heading % 2] + turn + u32::from(crowd.crowded[next]) * crowd.toll + u32::from(crowd.disputed[next]) * DISPUTED + if on_course[next] { 0 } else { OFF_COURSE[heading % 2] };
                if next_reached < self.reached[next] {
                    if self.reached[next] == UNSEEN {
                        self.touched.push(next as u32);
                    }
                    self.reached[next] = next_reached;
                    self.heading[next] = heading as u8;
                    self.waiting.push(next_reached + left(x, y), next_reached, next as u32);
                }
            }
        }
        None
    }

    fn is_sealed(&mut self, grid: &Grid, start: usize, goal: usize, open: impl Fn(usize, i32, i32) -> bool) -> bool {
        const SEEN: u8 = NOWHERE + 1;
        self.pocket.clear();
        self.pocket.push(goal as u32);
        self.heading[goal] = SEEN;
        let (mut next, mut met) = (0, false);
        while next < self.pocket.len() && self.pocket.len() < POCKET && !met {
            let (x, y) = grid.split(self.pocket[next] as usize);
            next += 1;
            for (x, y) in AHEAD.map(|(step_x, step_y)| (x + step_x, y + step_y)) {
                if !(0..grid.wide).contains(&x) || !(0..grid.high).contains(&y) {
                    continue;
                }
                let cell = y as usize * grid.wide as usize + x as usize;
                met |= cell == start;
                if self.heading[cell] != SEEN && open(cell, x, y) {
                    self.heading[cell] = SEEN;
                    self.pocket.push(cell as u32);
                }
            }
        }
        let sealed = !met && next == self.pocket.len();
        self.pocket.iter().for_each(|cell| self.heading[*cell as usize] = NOWHERE);
        sealed
    }

    fn walk_back(&self, grid: &Grid, start: usize, goal: usize, from: V2, to: V2) -> Vec<V2> {
        let mut corners = vec![goal];
        let mut cell = goal;
        while cell != start {
            let heading = self.heading[cell];
            let (step_x, step_y) = AHEAD[heading as usize];
            let (x, y) = grid.split(cell);
            cell = (y - step_y) as usize * grid.wide as usize + (x - step_x) as usize;
            if cell == start || self.heading[cell] != heading {
                corners.push(cell);
            }
        }
        corners.reverse();
        joined(&corners.into_iter().map(|cell| grid.point(cell)).collect::<Vec<_>>(), from, to)
    }
}

impl Grid {
    pub(in crate::router) fn on(&self, course: &[V2]) -> Vec<usize> {
        let mut cells = Vec::new();
        for side in course.windows(2) {
            let (dx, dy) = (f64::from(side[1].x - side[0].x), f64::from(side[1].y - side[0].y));
            let steps = (dx.abs().max(dy.abs()) / f64::from(self.pitch())).ceil().max(1.0) as i32;
            let along = |step: i32| side[0] + V2::new((dx * f64::from(step) / f64::from(steps)) as i32, (dy * f64::from(step) / f64::from(steps)) as i32);
            cells.extend((0..=steps).filter_map(|step| self.cell(along(step))));
        }
        cells.dedup();
        cells
    }
}

fn unit(from: V2, to: V2) -> (i64, i64) {
    (i64::from((to.x - from.x).signum()), i64::from((to.y - from.y).signum()))
}

fn crossing(a: V2, (ax, ay): (i64, i64), b: V2, (bx, by): (i64, i64)) -> Option<V2> {
    let across = ax * by - ay * bx;
    let (dx, dy) = (i64::from(b.x) - i64::from(a.x), i64::from(b.y) - i64::from(a.y));
    let along = (dx * by - dy * bx).checked_div(across)?;
    Some(a + V2::new((ax * along) as i32, (ay * along) as i32))
}

pub(in crate::router) fn bent(from: V2, to: V2, straight_first: bool) -> Vec<V2> {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let diagonal = dx.abs().min(dy.abs());
    let slant = V2::new(dx.signum() * diagonal, dy.signum() * diagonal);
    let middle = if straight_first { to - slant } else { from + slant };
    let mut points = vec![from, middle, to];
    points.dedup();
    points
}

pub(super) fn joined(corners: &[V2], from: V2, to: V2) -> Vec<V2> {
    let headings: Vec<(i64, i64)> = corners.windows(2).map(|pair| unit(pair[0], pair[1])).collect();
    let count = headings.len();
    if count < 2 {
        return bent(from, to, false);
    }
    let mut points = corners.to_vec();
    (points[0], points[count]) = (from, to);
    let shifted = crossing(from, headings[0], points[if count == 2 { 2 } else { 1 }], headings[1]);
    points[1] = shifted.unwrap_or(points[1]);
    if count > 2 {
        points[count - 1] = crossing(to, headings[count - 1], points[count - 2], headings[count - 2]).unwrap_or(points[count - 1]);
    }
    points
}
