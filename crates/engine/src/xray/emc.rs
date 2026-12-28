use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use serde::Serialize;

use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::vector2d::{V2, V2D};
use crate::pcb::board::Board;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::pad::PadAttrib;
use crate::pcb::track::{BoardTrack, Track, Via};

use super::grid::Grid;
use super::guess::{is_ground, supply_name};

const CELL_IU: f64 = 0.25e6;
const MOST_CELLS: f64 = 4e6;
const STEP_IU: f64 = 0.25e6;
const SHORTEST_GAP_IU: f64 = 1e6;
const HOLE_CLEARANCE_IU: f64 = 0.6e6;
const NEARBY_IU: f64 = 1e6;
const STITCH_IU: f64 = 2e6;
const SAME_PLACE_IU: f64 = 0.5e6;
const SHOWN: usize = 5;

pub const EMC_BASIS: &str = "Geometry only: no frequencies or edge speeds are known, so this says where to look, not how much is emitted. A signal's return path is taken to be the filled ground and power zones on the copper layers next to it. Gaps under 1 mm, ground on the signal's own layer and capacitors between planes are not considered, and large current loops are not measured.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EmcKind {
    Gap,
    Split,
    LayerChange,
}

#[derive(Debug, Clone, Serialize)]
pub struct EmcFinding {
    pub kind: EmcKind,
    pub net: String,
    pub layer: String,
    pub at: [i32; 2],
    pub length_mm: f64,
    pub said: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Emc {
    pub findings: Vec<EmcFinding>,
    pub nets_checked: usize,
    pub not_checked: Vec<String>,
    pub basis: &'static str,
}

impl Emc {
    pub(super) fn say(&self, out: &mut String) {
        let _ = match (self.nets_checked, self.findings.len()) {
            (0, _) => writeln!(out, "\nReturn paths (EMC): not checked."),
            (nets, 0) => writeln!(out, "\nReturn paths (EMC): nothing found on {nets} signal nets. That is not an EMC pass."),
            (nets, found) => writeln!(out, "\nReturn paths (EMC): {found} places to look at, on {nets} signal nets checked:"),
        };
        for finding in self.findings.iter().take(SHOWN) {
            let _ = writeln!(out, "  {} at {:.1}, {:.1} mm.", finding.said, f64::from(finding.at[0]) * 1e-6, f64::from(finding.at[1]) * 1e-6);
        }
        if self.findings.len() > SHOWN {
            let _ = writeln!(out, "  ({} more with --json.)", self.findings.len() - SHOWN);
        }
        for why in &self.not_checked {
            let _ = writeln!(out, "  {why}");
        }
        let _ = writeln!(out, "  {}", self.basis);
    }
}

type Refs = BTreeSet<(usize, i32)>;

struct Planes<'a> {
    board: &'a Board,
    stack: Vec<PcbLayerId>,
    grid: Grid,
    covered: Vec<BTreeMap<i32, Vec<bool>>>,
}

fn edges(from: f64, to: f64, step: f64) -> Vec<f64> {
    let count = ((to - from) / step).ceil().max(1.0) as usize;
    (0..=count).map(|at| from + at as f64 * step).collect()
}

fn plane_net(board: &Board, net: i32) -> bool {
    usize::try_from(net).ok().and_then(|net| board.nets.get(net)).is_some_and(|name| is_ground(name) || supply_name(name))
}

impl<'a> Planes<'a> {
    fn of(board: &'a Board) -> Option<Planes<'a>> {
        let stack = board.enabled_layers.cu_stack();
        let mut polygons: Vec<BTreeMap<i32, ShapePolySet>> = vec![BTreeMap::new(); stack.len()];
        for zone in board.zones.iter().filter(|zone| !zone.is_rule_area && zone.is_filled && plane_net(board, zone.net)) {
            for (depth, &layer) in stack.iter().enumerate() {
                let fill = zone.fill_poly_set(layer);
                if fill.outline_count() > 0 {
                    polygons[depth].entry(zone.net).or_default().append_set(&fill);
                }
            }
        }
        let mut all = ShapePolySet::new();
        polygons.iter().flat_map(BTreeMap::values).for_each(|set| all.append_set(set));
        if all.outline_count() == 0 {
            return None;
        }
        let bounds = all.bbox(0);
        let (width, height) = ((bounds.width() as f64).max(1.0), (bounds.height() as f64).max(1.0));
        let step = CELL_IU.max((width * height / MOST_CELLS).sqrt());
        let grid = Grid { xs: edges(f64::from(bounds.left()), f64::from(bounds.right()).max(f64::from(bounds.left()) + 1.0), step), ys: edges(f64::from(bounds.top()), f64::from(bounds.bottom()).max(f64::from(bounds.top()) + 1.0), step) };
        let covered = polygons.into_iter().map(|nets| nets.into_iter().map(|(net, set)| (net, grid.coverage(&set).into_iter().map(|share| share >= 0.5).collect())).collect()).collect();
        Some(Planes { board, stack, grid, covered })
    }

    fn depth(&self, layer: PcbLayerId) -> Option<usize> {
        self.stack.iter().position(|&other| other == layer)
    }

    fn neighbours(&self, depth: usize) -> impl Iterator<Item = usize> + '_ {
        [depth.checked_sub(1), Some(depth + 1)].into_iter().flatten().filter(|&at| self.covered.get(at).is_some_and(|nets| !nets.is_empty()))
    }

    fn under(&self, depth: usize, at: V2D) -> Refs {
        let inside = |edges: &[f64], value: f64| value >= edges[0] && value <= edges[edges.len() - 1];
        if !inside(&self.grid.xs, at.x) || !inside(&self.grid.ys, at.y) {
            return Refs::new();
        }
        let cell = self.grid.cell_at(at);
        self.neighbours(depth).flat_map(|other| self.covered[other].iter().filter(move |(_, covered)| covered[cell]).map(move |(&net, _)| (other, net))).collect()
    }

    fn around(&self, depth: usize, at: V2D) -> Refs {
        (0..8).flat_map(|turn| {
            let angle = f64::from(turn) * std::f64::consts::FRAC_PI_4;
            self.under(depth, at + V2D::new(angle.cos(), angle.sin()) * NEARBY_IU)
        }).collect()
    }

    fn name(&self, net: i32) -> &str {
        self.board.nets.get(net as usize).map_or("", String::as_str)
    }

    fn names(&self, refs: &Refs) -> String {
        let names: BTreeSet<&str> = refs.iter().map(|&(_, net)| self.name(net)).collect();
        names.into_iter().collect::<Vec<_>>().join(" and ")
    }

    fn stitches(&self) -> BTreeMap<i32, Vec<V2D>> {
        let mut found: BTreeMap<i32, Vec<V2D>> = BTreeMap::new();
        for item in &self.board.tracks {
            if let BoardTrack::Via(via) = item {
                found.entry(via.net).or_default().push(via.pos.to_v2d());
            }
        }
        for pad in self.board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.attribute == PadAttrib::Pth) {
            found.entry(pad.net).or_default().push(pad.pos.to_v2d());
        }
        found
    }

    fn holes(&self, net: i32) -> Vec<(V2D, f64)> {
        let vias = self.board.tracks.iter().filter_map(|item| match item {
            BoardTrack::Via(via) if via.net == net => Some((via.pos.to_v2d(), f64::from(via.padstack.drill.size.x) / 2.0 + HOLE_CLEARANCE_IU)),
            _ => None,
        });
        let pads = self.board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(|pad| pad.net == net && pad.attribute == PadAttrib::Pth);
        vias.chain(pads.map(|pad| (pad.pos.to_v2d(), f64::from(pad.padstack.drill.size.x.max(pad.padstack.drill.size.y)) / 2.0 + HOLE_CLEARANCE_IU))).collect()
    }
}

fn along(track: &Track) -> Vec<V2D> {
    let mut corners = vec![track.start.to_v2d()];
    corners.extend(track.mid.map(V2::to_v2d));
    corners.push(track.end.to_v2d());
    let mut points = Vec::new();
    for pair in corners.windows(2) {
        let way = pair[1] - pair[0];
        let steps = (way.x.hypot(way.y) / STEP_IU).ceil().max(1.0) as usize;
        points.extend((0..steps).map(|step| pair[0] + way * ((step as f64 + 0.5) / steps as f64)));
    }
    points
}

fn length_of(track: &Track) -> f64 {
    let mut corners = vec![track.start.to_v2d()];
    corners.extend(track.mid.map(V2::to_v2d));
    corners.push(track.end.to_v2d());
    corners.windows(2).map(|pair| (pair[1] - pair[0]).x.hypot((pair[1] - pair[0]).y)).sum()
}

struct Run {
    net: i32,
    depth: usize,
    ends: [V2D; 2],
    samples: Vec<V2D>,
    length: f64,
    before: Refs,
    after: Refs,
}

fn apart(a: V2D, b: V2D) -> f64 {
    (a - b).x.hypot((a - b).y)
}

fn joined(mut runs: Vec<Run>) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    while let Some(mut run) = runs.pop() {
        while let Some(at) = runs.iter().position(|other| {
            other.net == run.net && other.depth == run.depth && run.ends.iter().any(|&a| other.ends.iter().any(|&b| apart(a, b) <= SAME_PLACE_IU))
        }) {
            let other = runs.swap_remove(at);
            let pairs = [(0, 0), (0, 1), (1, 0), (1, 1)];
            let (mine, theirs) = pairs.into_iter().min_by(|a, b| apart(run.ends[a.0], other.ends[a.1]).total_cmp(&apart(run.ends[b.0], other.ends[b.1]))).unwrap_or((0, 0));
            run.ends = [run.ends[1 - mine], other.ends[1 - theirs]];
            if other.length > run.length {
                run.samples = other.samples;
            }
            run.length += other.length;
            run.before.extend(other.before);
            run.after.extend(other.after);
        }
        out.push(run);
    }
    out
}

fn gaps(planes: &Planes, tracks: &[&Track]) -> (Vec<Run>, Vec<Run>) {
    let (mut gaps, mut changes) = (Vec::new(), Vec::new());
    let mut holes: BTreeMap<i32, Vec<(V2D, f64)>> = BTreeMap::new();
    for track in tracks {
        let Some(depth) = planes.depth(track.layer) else { continue };
        if planes.neighbours(depth).next().is_none() {
            continue;
        }
        let holes = holes.entry(track.net).or_insert_with(|| planes.holes(track.net));
        let points = along(track);
        let each = length_of(track) / points.len() as f64;
        let mut open: Option<Run> = None;
        let mut last: Refs = Refs::new();
        for &point in &points {
            let refs = planes.under(depth, point);
            let excused = holes.iter().any(|&(at, radius)| apart(at, point) <= radius);
            if refs.is_empty() && !excused {
                let run = open.get_or_insert_with(|| Run { net: track.net, depth, ends: [point, point], samples: Vec::new(), length: 0.0, before: last.clone(), after: Refs::new() });
                run.ends[1] = point;
                run.samples.push(point);
                run.length += each;
                continue;
            }
            if let Some(mut run) = open.take() {
                run.after = refs.clone();
                gaps.push(run);
            } else if !last.is_empty() && !refs.is_empty() && !last.iter().any(|(_, net)| refs.iter().any(|(_, other)| other == net)) {
                changes.push(Run { net: track.net, depth, ends: [point, point], samples: vec![point], length: 0.0, before: last.clone(), after: refs.clone() });
            }
            if !refs.is_empty() {
                last = refs;
            }
        }
        gaps.extend(open);
    }
    (gaps, changes)
}

fn layer_changes(planes: &Planes, tracks: &[&Track], stitches: &BTreeMap<i32, Vec<V2D>>, via: &Via) -> Option<String> {
    let at = via.pos.to_v2d();
    let reach = f64::from(via.padstack.drill.size.x.max(via.padstack.copper_layer(via.padstack.drill.start).shape.size.x)) / 2.0;
    let joined: BTreeSet<usize> = tracks
        .iter()
        .filter(|track| apart(track.start.to_v2d(), at) <= reach || apart(track.end.to_v2d(), at) <= reach)
        .filter_map(|track| planes.depth(track.layer))
        .collect();
    let joined: Vec<usize> = joined.into_iter().collect();
    for pair in joined.windows(2) {
        let (from, to) = (planes.around(pair[0], at), planes.around(pair[1], at));
        if from.is_empty() || to.is_empty() || !from.is_disjoint(&to) {
            continue;
        }
        let layers = format!("{} to {}", planes.stack[pair[0]].name(), planes.stack[pair[1]].name());
        let shared = from.iter().map(|&(_, net)| net).find(|net| to.iter().any(|(_, other)| other == net));
        let Some(shared) = shared else {
            return Some(format!("{} changes layer ({layers}) and its return moves from {} to {}", planes.name(via.net), planes.names(&from), planes.names(&to)));
        };
        let stitched = stitches.get(&shared).is_some_and(|points| points.iter().any(|&point| apart(point, at) <= STITCH_IU));
        if !stitched {
            return Some(format!("{} changes layer ({layers}) with no {} via within {} mm to carry the return current across", planes.name(via.net), planes.name(shared), STITCH_IU * 1e-6));
        }
    }
    None
}

pub fn return_paths(board: &Board) -> Emc {
    let empty = |why: &str| Emc { not_checked: vec![why.to_string()], basis: EMC_BASIS, ..Emc::default() };
    let tracks: Vec<&Track> = board
        .tracks
        .iter()
        .filter_map(|item| match item {
            BoardTrack::Track(track) if track.net > 0 && !plane_net(board, track.net) => Some(track),
            _ => None,
        })
        .collect();
    if tracks.is_empty() {
        return empty("No signal track is routed, so there is no return path to check.");
    }
    let Some(planes) = Planes::of(board) else {
        return empty("This board has no filled ground or power zone, so return paths cannot be checked.");
    };
    let mut nets = BTreeSet::new();
    let mut blind = BTreeSet::new();
    for track in &tracks {
        match planes.depth(track.layer) {
            Some(depth) if planes.neighbours(depth).next().is_some() => {
                nets.insert(track.net);
            }
            _ => {
                blind.insert(track.layer.name());
            }
        }
    }
    let (open, changes) = gaps(&planes, &tracks);
    let mut findings = Vec::new();
    let found = |kind, run: &Run, said: String| {
        let at = run.samples[run.samples.len() / 2];
        EmcFinding { kind, net: planes.name(run.net).to_string(), layer: planes.stack[run.depth].name(), at: [at.x as i32, at.y as i32], length_mm: run.length * 1e-6, said }
    };
    let mut open = joined(open);
    open.retain(|run| run.length >= SHORTEST_GAP_IU);
    open.sort_by(|a, b| b.length.total_cmp(&a.length).then_with(|| a.net.cmp(&b.net)));
    for run in &open {
        let (net, layer, length) = (planes.name(run.net), planes.stack[run.depth].name(), run.length * 1e-6);
        let split = !run.before.is_empty() && !run.after.is_empty() && !run.before.iter().any(|(_, net)| run.after.iter().any(|(_, other)| other == net));
        let said = if split {
            format!("{net} on {layer} crosses a split, {} on one side and {} on the other, with about {length:.1} mm over neither", planes.names(&run.before), planes.names(&run.after))
        } else {
            format!("{net} on {layer} runs about {length:.1} mm with no ground or power copper next to it")
        };
        findings.push(found(if split { EmcKind::Split } else { EmcKind::Gap }, run, said));
    }
    for run in &changes {
        let said = format!("{} on {}: the plane next to it changes from {} to {}", planes.name(run.net), planes.stack[run.depth].name(), planes.names(&run.before), planes.names(&run.after));
        findings.push(found(EmcKind::Split, run, said));
    }
    let mut by_net: BTreeMap<i32, Vec<&Track>> = BTreeMap::new();
    for &track in &tracks {
        by_net.entry(track.net).or_default().push(track);
    }
    let stitches = planes.stitches();
    for item in &board.tracks {
        let BoardTrack::Via(via) = item else { continue };
        let Some(own) = by_net.get(&via.net).filter(|_| nets.contains(&via.net)) else { continue };
        if let Some(said) = layer_changes(&planes, own, &stitches, via) {
            let depth = planes.depth(via.padstack.drill.start).unwrap_or(0);
            findings.push(EmcFinding { kind: EmcKind::LayerChange, net: planes.name(via.net).to_string(), layer: planes.stack[depth].name(), at: [via.pos.x, via.pos.y], length_mm: 0.0, said });
        }
    }
    let not_checked = blind.into_iter().map(|layer| format!("Tracks on {layer} are not checked: no filled ground or power zone is on a layer next to it.")).collect();
    Emc { findings, nets_checked: nets.len(), not_checked, basis: EMC_BASIS }
}
