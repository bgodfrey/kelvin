use std::collections::BTreeSet;

use kelvin_engine::geom::V2;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::layer::PcbLayerId;
use kelvin_engine::pcb::track::{BoardTrack, Track};

pub(super) struct Line {
    pub(super) net: i32,
    pub(super) layer: PcbLayerId,
    pub(super) width: f64,
    pub(super) points: Vec<(f64, f64)>,
    pub(super) ends: [V2; 2],
}

pub(super) fn apart(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

pub(super) fn exact(at: V2) -> (f64, f64) {
    (f64::from(at.x), f64::from(at.y))
}

fn centre(a: (f64, f64), b: (f64, f64), c: (f64, f64)) -> Option<(f64, f64)> {
    let (bx, by, cx, cy) = (b.0 - a.0, b.1 - a.1, c.0 - a.0, c.1 - a.1);
    let twice_area = 2.0 * (bx * cy - by * cx);
    let (b2, c2) = (bx * bx + by * by, cx * cx + cy * cy);
    (twice_area.abs() > 1.0).then(|| (a.0 + (cy * b2 - by * c2) / twice_area, a.1 + (bx * c2 - cx * b2) / twice_area))
}

fn points(track: &Track) -> Vec<(f64, f64)> {
    let (from, to) = (exact(track.start), exact(track.end));
    let Some((mid, middle)) = track.mid.and_then(|mid| Some((exact(mid), centre(from, exact(mid), to)?))) else { return vec![from, to] };
    let angle = |at: (f64, f64)| (at.1 - middle.1).atan2(at.0 - middle.0);
    let turn = |a: f64, b: f64| {
        let turn = b - a;
        turn - (turn / std::f64::consts::TAU).round() * std::f64::consts::TAU
    };
    let start = angle(from);
    let sweep = turn(start, angle(mid)) + turn(angle(mid), angle(to));
    let steps = (sweep.abs().to_degrees() / 5.0).ceil().max(1.0) as usize;
    let radius = apart(from, middle);
    let mut points: Vec<(f64, f64)> = (0..steps).map(|step| start + sweep * step as f64 / steps as f64).map(|angle| (middle.0 + radius * angle.cos(), middle.1 + radius * angle.sin())).collect();
    points.push(to);
    points
}

pub(super) fn of(board: &Board, nets: &BTreeSet<i32>) -> Vec<Line> {
    board.tracks.iter().filter_map(|track| match track {
        BoardTrack::Track(track) if nets.contains(&track.net) && track.start != track.end => {
            Some(Line { net: track.net, layer: track.layer, width: f64::from(track.width), points: points(track), ends: [track.start, track.end] })
        }
        _ => None,
    }).collect()
}

impl Line {
    pub(super) fn length(&self) -> f64 {
        self.points.windows(2).map(|pair| apart(pair[0], pair[1])).sum()
    }

    pub(super) fn straight(&self) -> bool {
        self.points.len() == 2
    }

    pub(super) fn away_from(&self, end: usize) -> (f64, f64) {
        let (from, to) = if end == 0 { (self.points[0], self.points[1]) } else { (self.points[self.points.len() - 1], self.points[self.points.len() - 2]) };
        (to.0 - from.0, to.1 - from.1)
    }

    pub(super) fn samples(&self, step: f64) -> Vec<((f64, f64), f64)> {
        let mut samples = Vec::new();
        for pair in self.points.windows(2) {
            let length = apart(pair[0], pair[1]);
            let parts = (length / step).ceil().max(1.0) as usize;
            for part in 0..parts {
                let along = (part as f64 + 0.5) / parts as f64;
                samples.push(((pair[0].0 + (pair[1].0 - pair[0].0) * along, pair[0].1 + (pair[1].1 - pair[0].1) * along), length / parts as f64));
            }
        }
        samples
    }
}

pub(super) struct Groups(Vec<usize>);

impl Groups {
    pub(super) fn new(count: usize) -> Groups {
        Groups((0..count).collect())
    }

    pub(super) fn home(&mut self, mut at: usize) -> usize {
        while self.0[at] != at {
            self.0[at] = self.0[self.0[at]];
            at = self.0[at];
        }
        at
    }

    pub(super) fn join(&mut self, a: usize, b: usize) {
        let (a, b) = (self.home(a), self.home(b));
        self.0[a.max(b)] = a.min(b);
    }
}
