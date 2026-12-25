use std::f64::consts::{PI, TAU};

use faer::Mat;
use faer::linalg::solvers::Solve;

use super::{Line, Shape};

const EPSILON_0: f64 = 8.854_187_812_8e-12;
const MU_0: f64 = 4e-7 * PI;
const COPPER_OHM_M: f64 = 1.72e-8;
const ACROSS: usize = 24;
const UP: usize = 6;
const OUTWARD: usize = 72;
const REACH_HEIGHTS: f64 = 20.0;
const REACH_WIDTHS: f64 = 10.0;
const FINEST: f64 = 1.0 / 60.0;

type Point = [f64; 2];

#[derive(Clone, Copy, PartialEq)]
enum Face {
    Air(usize),
    Slab(usize),
    Interface,
}

#[derive(Clone, Copy)]
struct Panel {
    from: Point,
    along: Point,
    length: f64,
    face: Face,
}

impl Panel {
    fn new(from: Point, to: Point, face: Face) -> Panel {
        let run = [to[0] - from[0], to[1] - from[1]];
        let length = run[0].hypot(run[1]);
        Panel { from, along: [run[0] / length, run[1] / length], length, face }
    }

    fn middle(&self) -> Point {
        [self.from[0] + self.along[0] * self.length / 2.0, self.from[1] + self.along[1] * self.length / 2.0]
    }

    fn mirrored(&self) -> Panel {
        Panel { from: [self.from[0], -self.from[1]], along: [self.along[0], -self.along[1]], ..*self }
    }

    fn seen_from(&self, at: Point) -> Point {
        let away = [at[0] - self.from[0], at[1] - self.from[1]];
        [away[0] * self.along[0] + away[1] * self.along[1], away[1] * self.along[0] - away[0] * self.along[1]]
    }

    fn potential(&self, at: Point) -> f64 {
        let [x, y] = self.seen_from(at);
        let to = |x: f64| {
            let square = x * x + y * y;
            if square == 0.0 { 0.0 } else { 0.5 * x * square.ln() - x + y.abs() * x.atan2(y.abs()) }
        };
        (to(x - self.length) - to(x)) / TAU
    }

    fn upward_field(&self, at: Point) -> f64 {
        let [x, y] = self.seen_from(at);
        if y.abs() < 1e-9 * self.length && self.along[1] == 0.0 {
            return 0.0;
        }
        let along = 0.5 * ((x * x + y * y) / ((x - self.length).powi(2) + y * y)).ln();
        let across = y.signum() * (x.atan2(y.abs()) - (x - self.length).atan2(y.abs()));
        (along * self.along[1] + across * self.along[0]) / TAU
    }
}

fn closer_at_ends(from: Point, to: Point, count: usize) -> Vec<Point> {
    (0..=count).map(|at| {
        let share = (1.0 - (PI * at as f64 / count as f64).cos()) / 2.0;
        [from[0] + (to[0] - from[0]) * share, from[1] + (to[1] - from[1]) * share]
    }).collect()
}

fn panels(points: &[Point], face: Face) -> impl Iterator<Item = Panel> {
    points.windows(2).map(move |pair| Panel::new(pair[0], pair[1], face))
}

fn section(shape: &Shape, slab: bool) -> Vec<Panel> {
    let Shape { width_nm: [first, second], gap_nm: gap, copper_nm: copper, height_nm: height, .. } = *shape;
    let mut out = Vec::new();
    for (trace, left, width) in [(0, -gap / 2.0 - first, first), (1, gap / 2.0, second)] {
        let right = left + width;
        out.extend(panels(&closer_at_ends([left, height], [right, height], ACROSS), if slab { Face::Slab(trace) } else { Face::Air(trace) }));
        out.extend(panels(&closer_at_ends([left, height + copper], [right, height + copper], ACROSS), Face::Air(trace)));
        for x in [left, right] {
            out.extend(panels(&closer_at_ends([x, height], [x, height + copper], UP), Face::Air(trace)));
        }
    }
    if slab {
        out.extend(panels(&closer_at_ends([-gap / 2.0, height], [gap / 2.0, height], ACROSS), Face::Interface));
        let finest = FINEST * first.min(second).min(height).min(copper);
        let growth = ((REACH_HEIGHTS * height + REACH_WIDTHS * (first + second + gap)) / finest).powf(1.0 / (OUTWARD - 1) as f64);
        for (edge, side) in [(-gap / 2.0 - first, -1.0), (gap / 2.0 + second, 1.0)] {
            let points: Vec<Point> = std::iter::once(0.0).chain((0..OUTWARD as i32).map(|at| finest * growth.powi(at))).map(|out| [edge + side * out, height]).collect();
            out.extend(panels(&points, Face::Interface));
        }
    }
    out
}

fn capacitance(shape: &Shape, epsilon_r: f64) -> [[f64; 2]; 2] {
    let panels = section(shape, epsilon_r != 1.0);
    let images: Vec<Panel> = panels.iter().map(Panel::mirrored).collect();
    let matrix = Mat::from_fn(panels.len(), panels.len(), |row, column| {
        let at = panels[row].middle();
        match panels[row].face {
            Face::Interface => {
                let own = if row == column { (1.0 + epsilon_r) / 2.0 } else { 0.0 };
                own + (1.0 - epsilon_r) * (panels[column].upward_field(at) - images[column].upward_field(at))
            }
            _ => panels[column].potential(at) - images[column].potential(at),
        }
    });
    let held = |panel: &Panel, trace: usize| matches!(panel.face, Face::Air(own) | Face::Slab(own) if own == trace);
    let volts = Mat::from_fn(panels.len(), 2, |row, trace| f64::from(held(&panels[row], trace)));
    let charge = matrix.partial_piv_lu().solve(&volts);
    [0, 1].map(|trace| [0, 1].map(|driven| {
        EPSILON_0 * panels.iter().enumerate().filter(|(_, panel)| held(panel, trace)).map(|(row, panel)| {
            let free = if matches!(panel.face, Face::Slab(_)) { epsilon_r } else { 1.0 };
            free * charge[(row, driven)] * panel.length
        }).sum::<f64>()
    }))
}

pub(super) fn line(shape: &Shape) -> Line {
    let filled = capacitance(shape, shape.epsilon_r);
    let empty = capacitance(shape, 1.0);
    let mutual = |of: &[[f64; 2]; 2]| (of[0][1] + of[1][0]) / 2.0;
    let scale = MU_0 * EPSILON_0 / (empty[0][0] * empty[1][1] - mutual(&empty).powi(2));
    Line {
        ohm_per_m: shape.width_nm.map(|width| COPPER_OHM_M / (width * 1e-9 * shape.copper_nm * 1e-9)),
        henry_per_m: [scale * empty[1][1], scale * empty[0][0]],
        mutual_henry_per_m: -scale * mutual(&empty),
        farad_per_m: [filled[0][0] + mutual(&filled), filled[1][1] + mutual(&filled)],
        mutual_farad_per_m: -mutual(&filled),
    }
}
