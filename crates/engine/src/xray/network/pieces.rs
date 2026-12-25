use std::collections::BTreeMap;

use serde::{Serialize, Serializer};

use crate::geom::vector2d::{V2, V2D};
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::track::BoardTrack;
use crate::xray::mesh::rounded;

use super::{Element, Factored, Network, Patch, PerUnknown, Unknown};
use super::solve::TIED;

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
    a: V2D,
    b: V2D,
    width: f64,
    id: Kiid,
}

impl Line {
    pub(super) fn id(&self) -> Kiid {
        self.id
    }

    fn along(&self, point: V2D) -> f64 {
        let line = self.b - self.a;
        let length = line.dot(line);
        if length > 0.0 { ((point - self.a).dot(line) / length).clamp(0.0, 1.0) } else { 0.0 }
    }

    fn at(&self, along: f64) -> V2D {
        self.a + (self.b - self.a) * along
    }

    fn off(&self, point: V2D) -> f64 {
        between(self.at(self.along(point)), point)
    }

    fn length(&self) -> f64 {
        between(self.a, self.b)
    }
}

fn between(from: V2D, to: V2D) -> f64 {
    (to.x - from.x).hypot(to.y - from.y)
}

pub(super) fn lines_of(board: &Board, patches: &[Patch]) -> (Vec<Vec<Line>>, Vec<bool>) {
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
                    let line = |a: V2, b: V2| Line { a: a.to_v2d(), b: b.to_v2d(), width: f64::from(track.width), id: track.uuid };
                    let (first, second) = match track.mid {
                        Some(mid) => (line(track.start, mid), Some(line(mid, track.end))),
                        None => (line(track.start, track.end), None),
                    };
                    std::iter::once(first).chain(second)
                })
                .collect();
            let zoned = board.zones.iter().any(|zone| zone.net == patch.net && !zone.is_rule_area && zone.fill_poly_set(patch.layer).outline_count() > 0);
            (lines, zoned)
        })
        .unzip()
}

#[derive(Clone, Copy)]
enum Over {
    Copper { patch: usize, from: V2D, to: V2D },
    Barrel { segment: usize },
    Link { number: usize },
    Tie,
}

pub(super) struct Walker {
    around: PerUnknown<Vec<(usize, [u32; 3])>>,
    jumps: BTreeMap<Unknown, Vec<(Unknown, f64, Over)>>,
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
    from: V2D,
    to: V2D,
    covered: BTreeMap<usize, (f64, f64)>,
    segment: usize,
}

impl Network {
    pub(super) fn walker(&self, factored: &Factored) -> Walker {
        let mut around = PerUnknown::filled(self.count, Vec::new());
        for (number, patch) in self.patches.iter().enumerate() {
            for &triangle in &patch.mesh.triangles {
                for unknown in patch.face(triangle).unknowns {
                    around[unknown].push((number, triangle));
                }
            }
        }
        let mut jumps: BTreeMap<Unknown, Vec<(Unknown, f64, Over)>> = BTreeMap::new();
        let mut join = |a: Unknown, b: Unknown, conductance: f64, over: Over| {
            jumps.entry(a).or_default().push((b, conductance, over));
            jumps.entry(b).or_default().push((a, conductance, over));
        };
        for (segment, found) in factored.segments.iter().enumerate() {
            join(found.a, found.b, found.conductance, Over::Barrel { segment });
        }
        for (number, link) in factored.link_segments.iter().enumerate() {
            join(link.a, link.b, link.conductance, Over::Link { number });
        }
        for (first, other) in self.tied_pins() {
            join(first, other, TIED, Over::Tie);
        }
        Walker { around, jumps }
    }

    fn step(&self, walker: &Walker, celsius: f64, volts: &PerUnknown<f64>, node: Unknown) -> Option<(Unknown, Over)> {
        let here = volts[node];
        let mut best: Option<(f64, f64, Unknown, Over)> = None;
        let mut offer = |other: Unknown, conductance: f64, over: Over| {
            let rise = volts[other] - here;
            if rise > 0.0 {
                let found = (conductance.max(0.0) * rise, rise, other, over);
                if best.is_none_or(|best| (found.0, found.1) > (best.0, best.1)) {
                    best = Some(found);
                }
            }
        };
        for &(number, triangle) in &walker.around[node] {
            let patch = &self.patches[number];
            let face = patch.face(triangle);
            let Element { b, c, twice_area } = face.element();
            if twice_area <= 0.0 {
                continue;
            }
            let sheet = self.sheet_at(&|_, _| celsius, patch, &face);
            let corners = || face.unknowns.into_iter().zip(face.points).zip(b.iter().zip(&c));
            let Some(((_, from), (b_mine, c_mine))) = corners().find(|((unknown, _), _)| *unknown == node) else { continue };
            for ((other, to), (b, c)) in corners().filter(|((unknown, _), _)| *unknown != node) {
                offer(other, -sheet * (b_mine * b + c_mine * c) / (2.0 * twice_area), Over::Copper { patch: number, from, to });
            }
        }
        for &(other, conductance, over) in walker.jumps.get(&node).into_iter().flatten() {
            offer(other, conductance, over);
        }
        best.map(|(_, _, other, over)| (other, over))
    }

    pub(super) fn pieces(&self, walker: &Walker, factored: &Factored, celsius: f64, volts: &PerUnknown<f64>, start: Unknown, high: f64) -> (Vec<Piece>, Option<usize>) {
        let held: BTreeMap<Unknown, usize> = self
            .supplies
            .iter()
            .enumerate()
            .filter(|(_, supply)| supply.supply.volts > 0.0)
            .flat_map(|(number, supply)| supply.pins.iter().map(move |&pin| (self.unknown_of(pin), number)))
            .collect();
        let mut runs: Vec<Run> = Vec::new();
        let mut node = start;
        while !held.contains_key(&node) && high - volts[node] > AT_SUPPLY_VOLTS {
            let Some((next, over)) = self.step(walker, celsius, volts, node) else { break };
            let drop = volts[next] - volts[node];
            node = next;
            let (key, from, to, line, segment) = match over {
                Over::Copper { patch, from, to } => {
                    let middle = (from + to) / 2.0;
                    let found = self.lines[patch].iter().enumerate().find(|(_, line)| line.off(middle) <= line.width / 2.0 + ON_TRACK_IU);
                    match found {
                        Some((index, line)) => (Key::Track(patch, line.width as u64), from, to, Some((index, *line)), 0),
                        None if self.zoned[patch] => (Key::Zone(patch), from, to, None, 0),
                        None => (Key::Pad(patch), from, to, None, 0),
                    }
                }
                Over::Barrel { segment } => {
                    let at = factored.segments[segment].at.to_v2d();
                    (Key::Vias, at, at, None, segment)
                }
                Over::Link { number } => {
                    let at = runs.last().map_or(V2D::new(0.0, 0.0), |run| run.to);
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
        let total = high - volts[start];
        (self.listed(factored, runs, total), supply)
    }

    fn listed(&self, factored: &Factored, runs: Vec<Run>, total: f64) -> Vec<Piece> {
        let round = |at: V2D| {
            let V2 { x, y } = rounded(at);
            [x, y]
        };
        let mut pieces = Vec::new();
        let mut shown = 0.0;
        for run in runs.iter().filter(|run| run.volts >= total * SHOWN_SHARE) {
            let straight = between(run.from, run.to);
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
                        .filter(|barrel| barrel.net == used.net && between(used.at.to_v2d(), barrel.at.to_v2d()) <= SIDE_BY_SIDE_IU)
                        .count();
                    piece.length_mm = 0.0;
                }
                Key::Part(number) => {
                    piece.kind = PieceKind::Part;
                    piece.part = Some(factored.link_segments[number].part.clone());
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
