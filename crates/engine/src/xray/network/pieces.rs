use std::collections::BTreeMap;

use serde::{Serialize, Serializer};

use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::track::BoardTrack;

use super::{Factored, Network, Patch, element};

const ON_TRACK_IU: f64 = 1_000.0;
const SIDE_BY_SIDE_IU: f64 = 1.5e6;
const SHOWN_SHARE: f64 = 0.01;
const AT_SUPPLY_VOLTS: f64 = 1e-12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PieceKind {
    Track,
    Zone,
    Pad,
    Vias,
    Part,
    Other,
}

#[derive(Debug, Clone, Serialize)]
pub struct Piece {
    pub kind: PieceKind,
    pub layer: Option<String>,
    pub part: Option<String>,
    pub width_mm: Option<f64>,
    pub length_mm: f64,
    pub from: [i32; 2],
    pub to: [i32; 2],
    pub vias: usize,
    pub ohms: f64,
    pub millivolts: f64,
    pub share: f64,
    #[serde(skip_serializing_if = "Vec::is_empty", serialize_with = "as_text")]
    pub tracks: Vec<Kiid>,
}

fn as_text<S: Serializer>(ids: &[Kiid], serializer: S) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(ids.iter().map(ToString::to_string))
}

#[derive(Debug, Clone, Copy)]
pub(in crate::xray) struct Line {
    a: (f64, f64),
    b: (f64, f64),
    width: f64,
    id: Kiid,
}

impl Line {
    pub(super) fn id(&self) -> Kiid {
        self.id
    }

    fn along(&self, point: (f64, f64)) -> f64 {
        let (dx, dy) = (self.b.0 - self.a.0, self.b.1 - self.a.1);
        let length = dx * dx + dy * dy;
        if length > 0.0 { (((point.0 - self.a.0) * dx + (point.1 - self.a.1) * dy) / length).clamp(0.0, 1.0) } else { 0.0 }
    }

    fn at(&self, along: f64) -> (f64, f64) {
        (self.a.0 + (self.b.0 - self.a.0) * along, self.a.1 + (self.b.1 - self.a.1) * along)
    }

    fn off(&self, point: (f64, f64)) -> f64 {
        let near = self.at(self.along(point));
        (point.0 - near.0).hypot(point.1 - near.1)
    }

    fn length(&self) -> f64 {
        (self.b.0 - self.a.0).hypot(self.b.1 - self.a.1)
    }
}

pub(super) fn lines_of(board: &Board, patches: &[Patch]) -> (Vec<Vec<Line>>, Vec<bool>) {
    let point = |x: i32, y: i32| (f64::from(x), f64::from(y));
    patches
        .iter()
        .map(|patch| {
            let lines = board
                .tracks
                .iter()
                .filter_map(|item| match item {
                    BoardTrack::Track(track) if track.net == patch.net && track.layer == patch.layer => Some(track),
                    _ => None,
                })
                .flat_map(|track| {
                    let (start, end, width, id) = (point(track.start.x, track.start.y), point(track.end.x, track.end.y), f64::from(track.width), track.uuid);
                    match track.mid {
                        Some(mid) => vec![Line { a: start, b: point(mid.x, mid.y), width, id }, Line { a: point(mid.x, mid.y), b: end, width, id }],
                        None => vec![Line { a: start, b: end, width, id }],
                    }
                })
                .collect();
            let zoned = board.zones.iter().any(|zone| zone.net == patch.net && !zone.is_rule_area && zone.fill_poly_set(patch.layer).outline_count() > 0);
            (lines, zoned)
        })
        .unzip()
}

#[derive(Clone, Copy)]
enum Over {
    Copper { patch: usize, from: (f64, f64), to: (f64, f64) },
    Barrel { segment: usize },
    Link { number: usize },
    Tie,
}

pub(super) struct Walker {
    around: Vec<Vec<(u32, u32)>>,
    jumps: BTreeMap<u32, Vec<(u32, f64, Over)>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Key {
    Track(usize, u64),
    Zone(usize),
    Pad(usize),
    Vias,
    Part(usize),
}

struct Run {
    key: Key,
    volts: f64,
    from: (f64, f64),
    to: (f64, f64),
    covered: BTreeMap<usize, (f64, f64)>,
    segment: usize,
}

impl Network {
    pub(super) fn walker(&self, factored: &Factored) -> Walker {
        let mut around = vec![Vec::new(); self.count as usize];
        for (number, patch) in self.patches.iter().enumerate() {
            for (triangle, corners) in patch.mesh.triangles.iter().enumerate() {
                for &corner in corners {
                    around[self.dof_of[(patch.first + corner) as usize] as usize].push((number as u32, triangle as u32));
                }
            }
        }
        let mut jumps: BTreeMap<u32, Vec<(u32, f64, Over)>> = BTreeMap::new();
        let mut join = |a: u32, b: u32, conductance: f64, over: Over| {
            jumps.entry(a).or_default().push((b, conductance, over));
            jumps.entry(b).or_default().push((a, conductance, over));
        };
        for (segment, found) in factored.segments.iter().enumerate() {
            join(found.a, found.b, found.conductance, Over::Barrel { segment });
        }
        for (number, &(_, a, b, conductance)) in factored.link_segments.iter().enumerate() {
            join(a, b, conductance, Over::Link { number });
        }
        for (_, a, b) in &self.links {
            for group in [a, b] {
                for &other in group.iter().skip(1) {
                    join(self.pin_dof(group[0]), self.pin_dof(other), 1e4, Over::Tie);
                }
            }
        }
        Walker { around, jumps }
    }

    fn step(&self, walker: &Walker, celsius: f64, volts: &[f64], node: u32) -> Option<(u32, Over)> {
        let here = volts[node as usize];
        let mut best: Option<(f64, f64, u32, Over)> = None;
        let mut offer = |other: u32, conductance: f64, over: Over| {
            let rise = volts[other as usize] - here;
            if rise > 0.0 {
                let found = (conductance.max(0.0) * rise, rise, other, over);
                if best.is_none_or(|best| (found.0, found.1) > (best.0, best.1)) {
                    best = Some(found);
                }
            }
        };
        for &(number, triangle) in &walker.around[node as usize] {
            let patch = &self.patches[number as usize];
            let corners = patch.mesh.triangles[triangle as usize];
            let (b, c, twice_area) = element(&patch.mesh.points, corners);
            if twice_area <= 0.0 {
                continue;
            }
            let sheet = self.sheet_at(&|_, _, _| celsius, patch, corners);
            let nodes = corners.map(|index| self.dof_of[(patch.first + index) as usize]);
            let Some(mine) = nodes.iter().position(|&other| other == node) else { continue };
            for other in (0..3).filter(|&other| nodes[other] != node) {
                let conductance = -sheet * (b[mine] * b[other] + c[mine] * c[other]) / (2.0 * twice_area);
                let (from, to) = (patch.mesh.points[corners[mine] as usize], patch.mesh.points[corners[other] as usize]);
                offer(nodes[other], conductance, Over::Copper { patch: number as usize, from, to });
            }
        }
        for &(other, conductance, over) in walker.jumps.get(&node).into_iter().flatten() {
            offer(other, conductance, over);
        }
        best.map(|(_, _, other, over)| (other, over))
    }

    pub(super) fn pieces(&self, walker: &Walker, factored: &Factored, celsius: f64, volts: &[f64], start: u32, high: f64) -> (Vec<Piece>, Option<usize>) {
        let held: BTreeMap<u32, usize> = self
            .supplies
            .iter()
            .enumerate()
            .filter(|(_, supply)| supply.supply.volts > 0.0)
            .flat_map(|(number, supply)| supply.pins.iter().map(move |&pin| (self.pin_dof(pin), number)))
            .collect();
        let mut runs: Vec<Run> = Vec::new();
        let mut node = start;
        while !held.contains_key(&node) && high - volts[node as usize] > AT_SUPPLY_VOLTS {
            let Some((next, over)) = self.step(walker, celsius, volts, node) else { break };
            let drop = volts[next as usize] - volts[node as usize];
            node = next;
            let (key, from, to, line, segment) = match over {
                Over::Copper { patch, from, to } => {
                    let middle = ((from.0 + to.0) / 2.0, (from.1 + to.1) / 2.0);
                    let found = self.lines[patch].iter().enumerate().find(|(_, line)| line.off(middle) <= line.width / 2.0 + ON_TRACK_IU);
                    match found {
                        Some((index, line)) => (Key::Track(patch, line.width as u64), from, to, Some((index, *line)), 0),
                        None if self.zoned[patch] => (Key::Zone(patch), from, to, None, 0),
                        None => (Key::Pad(patch), from, to, None, 0),
                    }
                }
                Over::Barrel { segment } => {
                    let at = (f64::from(factored.segments[segment].at.x), f64::from(factored.segments[segment].at.y));
                    (Key::Vias, at, at, None, segment)
                }
                Over::Link { number } => {
                    let at = runs.last().map_or((0.0, 0.0), |run| run.to);
                    (Key::Part(number), at, at, None, 0)
                }
                Over::Tie => {
                    if let Some(run) = runs.last_mut() {
                        run.volts += drop;
                    }
                    continue;
                }
            };
            if runs.last().is_none_or(|run| run.key != key) {
                runs.push(Run { key, volts: 0.0, from, to, covered: BTreeMap::new(), segment });
            }
            let run = runs.last_mut().expect("a run was just pushed");
            run.volts += drop;
            run.to = to;
            if let Some((index, line)) = line {
                let (a, b) = (line.along(from), line.along(to));
                let span = run.covered.entry(index).or_insert((a.min(b), a.max(b)));
                *span = (span.0.min(a).min(b), span.1.max(a).max(b));
                if run.covered.len() == 1 && run.from == from {
                    run.from = line.at(a);
                }
                run.to = line.at(b);
            }
        }
        let supply = held.get(&node).copied();
        let total = high - volts[start as usize];
        (self.listed(factored, runs, total), supply)
    }

    fn listed(&self, factored: &Factored, runs: Vec<Run>, total: f64) -> Vec<Piece> {
        let round = |(x, y): (f64, f64)| [x.round() as i32, y.round() as i32];
        let mut pieces = Vec::new();
        let mut shown = 0.0;
        for run in runs.iter().filter(|run| run.volts >= total * SHOWN_SHARE) {
            let straight = (run.to.0 - run.from.0).hypot(run.to.1 - run.from.1);
            let mut piece = Piece { kind: PieceKind::Other, layer: None, part: None, width_mm: None, length_mm: straight * 1e-6, from: round(run.from), to: round(run.to), vias: 0, ohms: run.volts, millivolts: 0.0, share: 0.0, tracks: Vec::new() };
            match run.key {
                Key::Track(patch, width) => {
                    piece.kind = PieceKind::Track;
                    piece.layer = Some(self.patches[patch].layer.name());
                    piece.width_mm = Some(width as f64 * 1e-6);
                    piece.tracks = run.covered.keys().map(|&index| self.lines[patch][index].id).collect();
                    piece.tracks.sort_unstable();
                    piece.tracks.dedup();
                    piece.length_mm = run.covered.iter().map(|(&index, &(low, high))| (high - low) * self.lines[patch][index].length()).sum::<f64>() * 1e-6;
                }
                Key::Zone(patch) | Key::Pad(patch) => {
                    piece.kind = if matches!(run.key, Key::Zone(_)) { PieceKind::Zone } else { PieceKind::Pad };
                    piece.layer = Some(self.patches[patch].layer.name());
                }
                Key::Vias => {
                    let used = &factored.segments[run.segment];
                    piece.kind = PieceKind::Vias;
                    piece.vias = self
                        .barrels
                        .iter()
                        .filter(|barrel| barrel.net == used.net && (f64::from(barrel.at.x - used.at.x)).hypot(f64::from(barrel.at.y - used.at.y)) <= SIDE_BY_SIDE_IU)
                        .count();
                    piece.length_mm = 0.0;
                }
                Key::Part(number) => {
                    piece.kind = PieceKind::Part;
                    piece.part = Some(factored.link_segments[number].0.clone());
                    piece.length_mm = 0.0;
                }
            }
            shown += run.volts;
            pieces.push(piece);
        }
        if total - shown > total * 1e-6 {
            pieces.push(Piece { kind: PieceKind::Other, layer: None, part: None, width_mm: None, length_mm: 0.0, from: [0, 0], to: [0, 0], vias: 0, ohms: total - shown, millivolts: 0.0, share: 0.0, tracks: Vec::new() });
        }
        for piece in &mut pieces {
            piece.share = if total > 0.0 { piece.ohms / total } else { 0.0 };
        }
        pieces.sort_by(|a, b| b.ohms.total_cmp(&a.ohms));
        pieces
    }
}
