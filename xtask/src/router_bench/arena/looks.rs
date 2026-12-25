use std::collections::{BTreeMap, BTreeSet};

use kelvin_engine::geom::V2;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::layer::{F_CU, PcbLayerId};
use kelvin_engine::pcb::track::BoardTrack;
use serde::Serialize;

use super::lines::{self, Groups, Line, apart, exact};

const OFF_AXIS_DEGREES: f64 = 0.5;
const STRAIGHT_ON_DEGREES: f64 = 1.0;
const ACUTE_BELOW_DEGREES: f64 = 89.0;
const JOG_WIDTHS: f64 = 4.0;

#[derive(Serialize)]
pub(super) struct Looks {
    length_mm: f64,
    on_45_grid_share: f64,
    arc_share: f64,
    straight_runs: usize,
    corners: usize,
    jogs: usize,
    acute_joints: usize,
}

fn cross(a: (f64, f64), b: (f64, f64)) -> f64 {
    a.0 * b.1 - a.1 * b.0
}

fn between(a: (f64, f64), b: (f64, f64)) -> f64 {
    cross(a, b).atan2(a.0 * b.0 + a.1 * b.1).abs().to_degrees()
}

fn on_45_grid(line: &Line) -> bool {
    let (x, y) = line.away_from(0);
    let off = y.atan2(x).to_degrees().rem_euclid(45.0);
    line.straight() && off.min(45.0 - off) <= OFF_AXIS_DEGREES
}

struct Covers<'a> {
    board: &'a Board,
    vias: BTreeMap<i32, Vec<(V2, f64)>>,
}

impl<'a> Covers<'a> {
    fn of(board: &'a Board) -> Covers<'a> {
        let mut vias: BTreeMap<i32, Vec<(V2, f64)>> = BTreeMap::new();
        for track in &board.tracks {
            if let BoardTrack::Via(via) = track {
                vias.entry(via.net).or_default().push((via.pos, f64::from(via.padstack.copper_layer(F_CU).shape.size.x) / 2.0));
            }
        }
        Covers { board, vias }
    }

    fn hide(&self, net: i32, layer: PcbLayerId, at: V2) -> bool {
        self.vias.get(&net).into_iter().flatten().any(|(centre, radius)| apart(exact(*centre), exact(at)) < *radius)
            || self.board.footprints.iter().flat_map(|footprint| &footprint.pads).any(|pad| pad.net == net && pad.is_on_layer(layer) && pad.hit_test(at, 0, self.board.design.max_error))
    }
}

pub(super) fn of(board: &Board, nets: &BTreeSet<i32>) -> Looks {
    let lines = lines::of(board, nets);
    let covers = Covers::of(board);
    let mut nodes: BTreeMap<(i32, PcbLayerId, i32, i32), Vec<(usize, usize)>> = BTreeMap::new();
    for (at, line) in lines.iter().enumerate() {
        for (end, point) in line.ends.iter().enumerate() {
            nodes.entry((line.net, line.layer, point.x, point.y)).or_default().push((at, end));
        }
    }
    let mut runs = Groups::new(lines.len());
    let mut turns: Vec<(usize, (f64, f64))> = Vec::new();
    let (mut corners, mut acute_joints) = (0, 0);
    for (&(net, layer, x, y), ends) in &nodes {
        let out: Vec<(f64, f64)> = ends.iter().map(|&(line, end)| lines[line].away_from(end)).collect();
        let sharpest = (0..out.len()).flat_map(|a| (a + 1..out.len()).map(move |b| (a, b))).map(|(a, b)| between(out[a], out[b])).filter(|angle| *angle > STRAIGHT_ON_DEGREES).fold(180.0, f64::min);
        if ends.len() == 2 && sharpest >= 180.0 - STRAIGHT_ON_DEGREES {
            if lines[ends[0].0].straight() && lines[ends[1].0].straight() {
                runs.join(ends[0].0, ends[1].0);
            }
            continue;
        }
        if ends.len() < 2 || (ends.len() > 2 && sharpest >= ACUTE_BELOW_DEGREES) || covers.hide(net, layer, V2::new(x, y)) {
            continue;
        }
        acute_joints += usize::from(sharpest < ACUTE_BELOW_DEGREES);
        if ends.len() == 2 {
            corners += 1;
            turns.push((ends[0].0, out[1]));
            turns.push((ends[1].0, out[0]));
        }
    }
    let mut lengths: BTreeMap<usize, f64> = BTreeMap::new();
    let mut bends: BTreeMap<usize, Vec<f64>> = BTreeMap::new();
    let (mut total, mut on_grid, mut arcs) = (0.0, 0.0, 0.0);
    for (at, line) in lines.iter().enumerate() {
        let length = line.length();
        total += length;
        if on_45_grid(line) {
            on_grid += length;
        }
        if line.straight() {
            *lengths.entry(runs.home(at)).or_default() += length;
        } else {
            arcs += length;
        }
    }
    for (line, neighbour) in turns {
        let run = runs.home(line);
        bends.entry(run).or_default().push(cross(lines[run].away_from(0), neighbour));
    }
    let jogs = bends.iter().filter(|(run, sides)| sides.len() == 2 && sides[0] * sides[1] < 0.0 && lengths.get(*run).is_some_and(|length| *length < JOG_WIDTHS * lines[**run].width)).count();
    let share = |part: f64, whole: f64| if whole > 0.0 { part / whole } else { 0.0 };
    Looks {
        length_mm: total / 1e6,
        on_45_grid_share: share(on_grid, total - arcs),
        arc_share: share(arcs, total),
        straight_runs: lengths.len(),
        corners,
        jogs,
        acute_joints,
    }
}
