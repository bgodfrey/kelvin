use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Instant;

use rayon::prelude::*;
use serde::Serialize;

use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::vector2d::{V2, V2D};
use crate::pcb::board::Board;
use crate::pcb::board_stackup::board_stackup;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::setup::StackupItemType;
use crate::pcb::track::BoardTrack;

use super::{Stop, XrayError};
use super::copper::{Barrel, barrels_of, net_copper};
use super::mesh::{Mesh, corners_of, rounded, triangulate};
use super::setup::{Link, MeshOptions, PinRef, Setup, Supply, is_connector, PartThermal};

mod pieces;
mod solve;
mod unknowns;

pub use pieces::{Piece, PieceKind};
pub(super) use solve::{Factored, Shapes};
use unknowns::{Joined, PerUnknown, Unknown};

const DEFAULT_COPPER_MM: f64 = 0.035;
const PAD_TOLERANCE_IU: i32 = 1000;
const SEED_INSET_IU: f64 = 500.0;

#[derive(Debug, Clone, Serialize)]
pub struct LayerField {
    pub net: String,
    pub layer: String,
    #[serde(skip)]
    pub layer_id: PcbLayerId,
    pub points: Vec<[i32; 2]>,
    pub triangles: Vec<[u32; 3]>,
    pub volts: Vec<f64>,
    pub amps_per_mm2: Vec<f64>,
    pub watts: Vec<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ViaResult {
    pub net: String,
    pub at: [i32; 2],
    pub amps: f64,
    pub watts: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum PinRole {
    Supply,
    Load,
    Link,
    Reference,
}

#[derive(Debug, Clone, Serialize)]
pub struct PinResult {
    pub pin: PinRef,
    pub net: String,
    pub role: PinRole,
    pub at: [i32; 2],
    pub volts: Option<f64>,
    pub amps: f64,
    pub drop: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct DcResult {
    pub layers: Vec<LayerField>,
    pub vias: Vec<ViaResult>,
    pub pins: Vec<PinResult>,
    pub link_watts: Vec<(String, f64)>,
    pub notes: Vec<String>,
    pub unknowns: usize,
    pub triangles: usize,
}

type Celsius<'a> = dyn Fn(PcbLayerId, V2D) -> f64 + 'a;

struct Stack {
    layers: BTreeMap<PcbLayerId, (f64, f64)>,
}

fn stack_of(board: &Board, notes: &mut Vec<String>) -> Stack {
    let mut layers = BTreeMap::new();
    let mut depth = 0.0;
    for item in &board_stackup(board).items {
        let thickness: f64 = item.sublayers.iter().map(|sublayer| f64::from(sublayer.thickness) * 1e-6).sum();
        match item.item_type {
            StackupItemType::Copper => {
                let used = if thickness > 0.0 { thickness } else { DEFAULT_COPPER_MM };
                layers.insert(item.layer, (used, depth + used / 2.0));
                depth += used;
            }
            StackupItemType::Dielectric => depth += thickness,
            _ => {}
        }
    }
    if !board.design.has_stackup {
        notes.push("The board file has no layer stack, so 35 µm copper and even spacing are assumed.".to_string());
    }
    Stack { layers }
}

struct Terminal {
    pin: PinRef,
    net: i32,
    at: V2,
    pads: Vec<Pad>,
    unknown: Unknown,
}

struct Found<'a> {
    pin: &'a PinRef,
    net: i32,
    at: V2,
    pads: Vec<&'a Pad>,
}

fn find_terminal<'a>(board: &'a Board, pin: &'a PinRef) -> Result<Found<'a>, XrayError> {
    let mut pads: Vec<&Pad> = board
        .footprints
        .iter()
        .filter(|footprint| footprint.reference() == pin.reference)
        .flat_map(|footprint| footprint.pads.iter())
        .filter(|pad| pad.number == pin.pad)
        .collect();
    let first = pads.first().ok_or_else(|| XrayError::UnknownPin(pin.clone()))?;
    let (net, at) = (first.net, first.pos);
    if net <= 0 {
        return Err(XrayError::NotOnCopper(pin.clone()));
    }
    pads.retain(|pad| pad.net == net);
    Ok(Found { pin, net, at, pads })
}

struct Meshed {
    net: i32,
    layer: PcbLayerId,
    mesh: Mesh,
    key: u64,
    first: usize,
    by_x: Vec<(f64, usize)>,
}

impl Meshed {
    fn between(&self, low: f64, high: f64) -> impl Iterator<Item = (usize, V2D)> + '_ {
        let start = self.by_x.partition_point(|&(x, _)| x < low);
        self.by_x.iter().skip(start).take_while(move |&&(x, _)| x <= high).map(|&(_, index)| (self.first + index, self.mesh.points[index]))
    }
}

struct Patch {
    net: i32,
    layer: PcbLayerId,
    mesh: Mesh,
    key: u64,
    unknowns: Vec<Unknown>,
}

#[derive(Clone, Copy)]
struct Face {
    points: [V2D; 3],
    unknowns: [Unknown; 3],
}

impl Patch {
    fn face(&self, triangle: [u32; 3]) -> Face {
        Face { points: self.mesh.corners(triangle), unknowns: corners_of(&self.unknowns, triangle) }
    }

    fn faces(&self) -> impl Iterator<Item = Face> + '_ {
        self.mesh.triangles.iter().map(|&triangle| self.face(triangle))
    }
}

impl Face {
    fn element(&self) -> Element {
        let [p, q, r] = self.points;
        let b = [q.y - r.y, r.y - p.y, p.y - q.y];
        let c = [r.x - q.x, p.x - r.x, q.x - p.x];
        let twice_area = (b[0] * c[1] - b[1] * c[0]).abs();
        Element { b, c, twice_area }
    }

    fn volts(&self, volts: &PerUnknown<f64>) -> [f64; 3] {
        self.unknowns.map(|unknown| volts[unknown])
    }

    fn centre(&self) -> V2D {
        let mean = |axis: fn(&V2D) -> f64| self.points.iter().map(axis).sum::<f64>() / 3.0;
        V2D::new(mean(|at| at.x), mean(|at| at.y))
    }
}

struct Element {
    b: [f64; 3],
    c: [f64; 3],
    twice_area: f64,
}

impl Element {
    fn gradient(&self, [p, q, r]: [f64; 3]) -> f64 {
        let slope = |[wp, wq, wr]: [f64; 3]| (wp * p + wq * q + wr * r) / self.twice_area;
        slope(self.b).hypot(slope(self.c))
    }
}

fn mesh_key(copper: &ShapePolySet, seeds: &[V2], options: &MeshOptions) -> u64 {
    let mut hasher = DefaultHasher::new();
    let mut add = |points: &[V2]| {
        points.len().hash(&mut hasher);
        points.iter().for_each(|point| (point.x, point.y).hash(&mut hasher));
    };
    for outline in 0..copper.outline_count() {
        add(copper.coutline(outline).cpoints());
        (0..copper.hole_count(outline)).for_each(|hole| add(copper.chole(outline, hole).cpoints()));
    }
    add(seeds);
    [options.max_edge_mm, options.min_angle_deg].map(f64::to_bits).hash(&mut hasher);
    hasher.finish()
}

fn pad_outline(pad: &Pad, layer: PcbLayerId, error: i32) -> ShapePolySet {
    let mut polygon = ShapePolySet::new();
    pad.transform_shape_to_polygon(&mut polygon, layer, 0, error, ErrorLoc::Inside, error);
    polygon
}

fn pulled(at: V2, centre: V2) -> V2 {
    let inward = (centre - at).to_v2d();
    let length = inward.x.hypot(inward.y);
    if length <= SEED_INSET_IU {
        return centre;
    }
    at + rounded(inward / length * SEED_INSET_IU)
}

fn pad_seeds(pad: &Pad, layer: PcbLayerId, error: i32, seeds: &mut Vec<V2>) {
    let polygon = pad_outline(pad, layer, error);
    seeds.push(pad.pos);
    let size = pad.padstack.copper_layer(layer).shape.size;
    let spacing = (f64::from(size.x.min(size.y)) / 4.0).max(100_000.0);
    for outline in 0..polygon.outline_count() {
        let points = polygon.coutline(outline).cpoints();
        for (&from, &to) in points.iter().zip(points.iter().cycle().skip(1)) {
            let side = (to - from).to_v2d();
            let steps = (side.x.hypot(side.y) / spacing).ceil().max(1.0) as i32;
            seeds.extend((0..steps).map(|step| {
                let t = f64::from(step) / f64::from(steps);
                pulled(rounded(from.to_v2d() + side * t), pad.pos)
            }));
        }
    }
}

type Stamp = (Unknown, Unknown, f64);

fn resistor(stamps: &mut Vec<Stamp>, a: Unknown, b: Unknown, conductance: f64) {
    if a != b {
        stamps.extend([(a, a, conductance), (b, b, conductance), (a.max(b), a.min(b), -conductance)]);
    }
}

struct Segment {
    net: i32,
    at: V2,
    a: Unknown,
    b: Unknown,
    conductance: f64,
}

impl Segment {
    fn across(&self, volts: &PerUnknown<f64>) -> f64 {
        volts[self.a] - volts[self.b]
    }
}

struct LinkSegment {
    part: String,
    a: Unknown,
    b: Unknown,
    conductance: f64,
}

impl LinkSegment {
    fn across(&self, volts: &PerUnknown<f64>) -> f64 {
        volts[self.a] - volts[self.b]
    }
}

struct SupplyNodes {
    supply: Supply,
    pins: Vec<usize>,
    returns: Vec<usize>,
    sense: Option<usize>,
}

struct Barrelled {
    net: i32,
    at: V2,
    perimeter_mm: f64,
    walls: Vec<Wall>,
}

struct Wall {
    unknown: Unknown,
    layer: PcbLayerId,
    depth_mm: f64,
}

pub(super) struct Network {
    pub(super) setup: Setup,
    stack: Stack,
    notes: Vec<String>,
    terminals: Vec<Terminal>,
    supplies: Vec<SupplyNodes>,
    loads: Vec<(usize, f64)>,
    links: Vec<(Link, Vec<usize>, Vec<usize>)>,
    patches: Vec<Patch>,
    names: BTreeMap<i32, String>,
    count: usize,
    barrels: Vec<Barrelled>,
    tracks: Vec<TrackAt>,
    lines: Vec<Vec<pieces::Line>>,
    zoned: Vec<bool>,
    pub(crate) mesh_seconds: f64,
    pub(crate) join_seconds: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Narrow {
    pub width_mm: f64,
    pub layer: String,
    pub at: [i32; 2],
}

pub(crate) struct PadPlace {
    pub layer: PcbLayerId,
    pub at: V2,
    pub size: V2,
}

pub(crate) struct Probe {
    pub drop: Vec<Option<f64>>,
    pub link_amps: Vec<(String, f64)>,
    pub narrowest: Option<Narrow>,
    pub pieces: Vec<Piece>,
    pub supply_volts: Option<f64>,
}

struct TrackAt {
    patch: usize,
    face: Face,
    width: f64,
    at: V2,
}

fn track_places(board: &Board, patches: &[Patch]) -> Vec<TrackAt> {
    let mut found = Vec::new();
    for (number, patch) in patches.iter().enumerate() {
        let mut middles: Vec<(V2D, f64)> = board
            .tracks
            .iter()
            .filter_map(|item| match item {
                BoardTrack::Track(track) if track.net == patch.net && track.layer == patch.layer => {
                    let at = track.mid.map_or_else(|| (track.start.to_v2d() + track.end.to_v2d()) / 2.0, V2::to_v2d);
                    Some((at, f64::from(track.width)))
                }
                _ => None,
            })
            .collect();
        middles.sort_by(|(a, _), (b, _)| a.x.total_cmp(&b.x).then(a.y.total_cmp(&b.y)));
        let mut waiting: Vec<_> = middles.into_iter().map(Some).collect();
        let starts: Vec<f64> = waiting.iter().flatten().map(|(at, _)| at.x).collect();
        for face in patch.faces() {
            let [a, b, c] = face.points;
            let (low, high) = (a.x.min(b.x).min(c.x), a.x.max(b.x).max(c.x));
            let near = starts.partition_point(|&x| x < low)..starts.partition_point(|&x| x <= high);
            for slot in &mut waiting[near] {
                let Some((middle, width)) = *slot else { continue };
                let side = |p: V2D, q: V2D| (q - p).cross(middle - p);
                let sides = [side(a, b), side(b, c), side(c, a)];
                if sides.iter().all(|&side| side >= 0.0) || sides.iter().all(|&side| side <= 0.0) {
                    *slot = None;
                    found.push(TrackAt { patch: number, face, width, at: middle.to_v2() });
                }
            }
        }
    }
    found
}

pub fn solve_dc(board: &Board, setup: &Setup) -> Result<DcResult, XrayError> {
    let celsius = setup.copper.temperature_c;
    let stop = Stop::default();
    Network::build(board, setup, &stop, None)?.solve(&|_, _| celsius, &stop, &mut Shapes::default())
}

impl Network {
    pub(super) fn build(board: &Board, setup: &Setup, stop: &Stop, earlier: Option<&Network>) -> Result<Network, XrayError> {
    if setup.supplies.is_empty() {
        return Err(XrayError::NoSupply);
    }
    setup.check(board).map_err(XrayError::Setup)?;
    let mut notes = Vec::new();
    let mut terminals: Vec<Found> = Vec::new();
    let mut known: BTreeMap<&PinRef, usize> = BTreeMap::new();
    let mut terminal = |pin| -> Result<usize, XrayError> {
        if let Some(&index) = known.get(pin) {
            return Ok(index);
        }
        terminals.push(find_terminal(board, pin)?);
        known.insert(pin, terminals.len() - 1);
        Ok(terminals.len() - 1)
    };
    let mut supplies = Vec::new();
    for supply in &setup.supplies {
        supplies.push(SupplyNodes {
            supply: supply.clone(),
            pins: supply.pins.iter().map(&mut terminal).collect::<Result<_, _>>()?,
            returns: supply.return_pins.iter().map(&mut terminal).collect::<Result<_, _>>()?,
            sense: supply.sense.as_ref().map(&mut terminal).transpose()?,
        });
    }
    let loads = setup.loads.iter().map(|load| Ok((terminal(&load.pin)?, load.amps))).collect::<Result<Vec<_>, XrayError>>()?;
    let mut links = Vec::new();
    for link in &setup.links {
        let a = link.a.iter().map(&mut terminal).collect::<Result<Vec<_>, _>>()?;
        let b = link.b.iter().map(&mut terminal).collect::<Result<Vec<_>, _>>()?;
        links.push((link.clone(), a, b));
    }

    let stack = stack_of(board, &mut notes);
    let error = (setup.mesh.arc_error_mm * 1e6).round() as i32;
    let nets: BTreeSet<i32> = terminals.iter().map(|terminal| terminal.net).collect();
    let net_name = |net: i32| board.nets.get(net as usize).cloned().unwrap_or_default();

    let started = Instant::now();
    let mut patches: Vec<Meshed> = Vec::new();
    let mut vertices = 0;
    let layers: Vec<PcbLayerId> = stack.layers.keys().copied().collect();
    let drilled: Vec<Vec<Barrel>> = nets.iter().map(|&net| barrels_of(board, net, setup.copper.via_plating_mm)).collect();
    let jobs: Vec<(i32, &Vec<Barrel>, PcbLayerId)> = nets.iter().zip(&drilled).flat_map(|(&net, found)| layers.iter().map(move |&layer| (net, found, layer))).collect();
    let kept: HashMap<u64, &Mesh> = earlier.into_iter().flat_map(|network| network.patches.iter().map(|patch| (patch.key, &patch.mesh))).collect();
    let meshed: Vec<Result<Option<(i32, PcbLayerId, u64, Mesh)>, XrayError>> = jobs
        .into_par_iter()
        .map(|(net, found, layer)| {
            stop.check()?;
            let copper = net_copper(board, net, layer, found, error);
            if copper.outline_count() == 0 {
                return Ok(None);
            }
            let mut seeds = Vec::new();
            for pad in terminals.iter().filter(|terminal| terminal.net == net).flat_map(|terminal| terminal.pads.iter().copied()) {
                if pad.is_on_layer(layer) {
                    pad_seeds(pad, layer, error, &mut seeds);
                }
            }
            let key = mesh_key(&copper, &seeds, &setup.mesh);
            if let Some(&mesh) = kept.get(&key) {
                return Ok(Some((net, layer, key, mesh.clone())));
            }
            let mesh = triangulate(&copper, &seeds, &setup.mesh)
                .map_err(|reason| XrayError::Mesh { net: net_name(net), layer: layer.name(), reason })?;
            Ok(Some((net, layer, key, mesh)))
        })
        .collect();
    for made in meshed {
        let Some((net, layer, key, mesh)) = made? else { continue };
        let mut by_x: Vec<(f64, usize)> = mesh.points.iter().enumerate().map(|(index, at)| (at.x, index)).collect();
        by_x.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let count = mesh.points.len();
        patches.push(Meshed { net, layer, mesh, key, first: vertices, by_x });
        vertices += count;
    }
    let barrels: Vec<(i32, Barrel)> = nets.iter().zip(drilled).flat_map(|(&net, found)| found.into_iter().map(move |barrel| (net, barrel))).collect();

    let mesh_seconds = started.elapsed().as_secs_f64();
    let started = Instant::now();
    let pin_base = vertices;
    let barrel_base = pin_base + terminals.len();
    let layer_count = stack.layers.len();
    let wall_node = |barrel: usize, depth: usize| barrel_base + barrel * layer_count + depth;
    let raw = wall_node(barrels.len(), 0);
    let mut joined = Joined::new(raw);
    let order: Vec<PcbLayerId> = board.enabled_layers.cu_stack();
    let mut used = vec![true; barrel_base];
    used.resize(raw, false);
    let tolerance = f64::from(error + PAD_TOLERANCE_IU);
    for (number, (net, barrel)) in barrels.iter().enumerate() {
        let reach = f64::from(barrel.radius) + tolerance;
        let (from, to) = barrel.ends;
        let (low, high) = (f64::from(from.x.min(to.x)) - reach, f64::from(from.x.max(to.x)) + reach);
        for patch in patches.iter().filter(|patch| patch.net == *net && barrel.layers.contains(&patch.layer)) {
            let Some(depth) = order.iter().position(|&layer| layer == patch.layer) else { continue };
            let node = wall_node(number, depth);
            for (vertex, at) in patch.between(low, high) {
                if barrel.wall_distance(at) <= tolerance {
                    joined.join(node, vertex);
                    used[node] = true;
                }
            }
        }
    }
    for (number, terminal) in terminals.iter().enumerate() {
        let node = pin_base + number;
        let mut touched = false;
        for pad in &terminal.pads {
            for patch in patches.iter().filter(|patch| patch.net == terminal.net && pad.is_on_layer(patch.layer)) {
                let polygon = pad_outline(pad, patch.layer, error);
                let bounds = polygon.bbox(0);
                let (low, high) = (f64::from(bounds.left()), f64::from(bounds.right()));
                for (vertex, at) in patch.between(low - tolerance, high + tolerance) {
                    if polygon.contains(rounded(at), -1, PAD_TOLERANCE_IU, false) {
                        joined.join(node, vertex);
                        touched = true;
                    }
                }
            }
            if pad.attribute != PadAttrib::Pth || pad.padstack.drill.size.x <= 0 {
                continue;
            }
            for (index, _) in barrels.iter().enumerate().filter(|(_, (net, barrel))| *net == terminal.net && barrel.at == pad.pos) {
                for hole in (0..layer_count).map(|depth| wall_node(index, depth)).filter(|&hole| used[hole]) {
                    joined.join(node, hole);
                    touched = true;
                }
            }
        }
        if !touched {
            return Err(XrayError::NotOnCopper(terminal.pin.clone()));
        }
    }

    let mut unknown_of: Vec<Option<Unknown>> = vec![None; raw];
    let mut count = 0;
    for node in (0..raw).filter(|&node| used[node]) {
        let root = joined.find(node);
        let unknown = *unknown_of[root].get_or_insert_with(|| {
            count += 1;
            Unknown::nth(count - 1)
        });
        unknown_of[node] = Some(unknown);
    }
    let mut unknowns = unknown_of.into_iter();
    let patches: Vec<Patch> = patches
        .into_iter()
        .map(|Meshed { net, layer, mesh, key, .. }| {
            let unknowns = unknowns.by_ref().take(mesh.points.len()).flatten().collect();
            Patch { net, layer, mesh, key, unknowns }
        })
        .collect();
    let terminals = terminals
        .into_iter()
        .zip(unknowns.by_ref().flatten())
        .map(|(Found { pin, net, at, pads }, unknown)| Terminal { pin: pin.clone(), net, at, pads: pads.into_iter().cloned().collect(), unknown })
        .collect();
    let walls: Vec<Option<Unknown>> = unknowns.collect();
    let barrels = barrels
        .iter()
        .zip(walls.chunks(layer_count.max(1)))
        .map(|((net, barrel), walls)| {
            let walls = walls.iter().zip(&order).filter_map(|(unknown, &layer)| Some(Wall { unknown: (*unknown)?, layer, depth_mm: stack.layers[&layer].1 })).collect();
            Barrelled { net: *net, at: barrel.at, perimeter_mm: barrel.perimeter_mm, walls }
        })
        .collect();
    let names = nets.iter().map(|&net| (net, net_name(net))).collect();
    let tracks = track_places(board, &patches);
    let (lines, zoned) = pieces::lines_of(board, &patches);
    Ok(Network { setup: setup.clone(), stack, notes, terminals, supplies, loads, links, patches, names, count, barrels, tracks, lines, zoned, mesh_seconds, join_seconds: started.elapsed().as_secs_f64() })
    }

    pub(super) fn solve(&self, celsius: &Celsius, stop: &Stop, shapes: &mut Shapes) -> Result<DcResult, XrayError> {
        let factored = self.factor(celsius, stop, None, shapes)?;
        self.result(&factored, celsius)
    }

    fn fields(&self, celsius: &Celsius, volts: &PerUnknown<f64>) -> Vec<LayerField> {
    let mut layers = Vec::new();
    for patch in &self.patches {
        let copper_m = self.stack.layers[&patch.layer].0 * 1e-3;
        let (density, watts) = patch
            .faces()
            .map(|face| {
                let element = face.element();
                let gradient = element.gradient(face.volts(volts));
                if !gradient.is_finite() {
                    return (0.0, 0.0);
                }
                let sheet = self.sheet_at(celsius, patch, &face);
                (sheet / copper_m * gradient * 1e3, sheet * gradient * gradient * element.twice_area / 2.0)
            })
            .unzip();
        layers.push(LayerField {
            net: self.names[&patch.net].clone(),
            layer: patch.layer.name(),
            layer_id: patch.layer,
            points: patch.mesh.points.iter().map(|&at| rounded(at)).map(|at| [at.x, at.y]).collect(),
            triangles: patch.mesh.triangles.clone(),
            volts: patch.unknowns.iter().map(|&unknown| volts[unknown]).collect(),
            amps_per_mm2: density,
            watts,
        });
    }
    layers
    }

    pub(super) fn field(&self, factored: &Factored, celsius: &Celsius, loads: &[(usize, f64)]) -> Vec<LayerField> {
        let (volts, _) = self.volts_of(factored, &self.injected(loads), &mut Vec::new());
        self.fields(celsius, &volts)
    }

    pub(super) fn result(&self, factored: &Factored, celsius: &Celsius) -> Result<DcResult, XrayError> {
        self.result_of(factored, celsius, &self.loads)
    }

    pub(super) fn at_peaks(&self, factored: &Factored, celsius: &Celsius) -> Result<Option<(f64, DcResult)>, XrayError> {
        if self.setup.loads.iter().all(|load| load.peak_amps.is_none()) {
            return Ok(None);
        }
        let sum = |part: &str, peaks: bool| -> f64 {
            let own = self.setup.loads.iter().filter(|load| load.pin.reference == part && load.amps >= 0.0);
            own.map(|load| if peaks { load.peak_amps.unwrap_or(load.amps) } else { load.amps }).sum()
        };
        let loads: Vec<(usize, f64)> = self
            .loads
            .iter()
            .zip(&self.setup.loads)
            .map(|(&(terminal, amps), load)| {
                let steady = sum(&load.pin.reference, false);
                let peak = match load.peak_amps {
                    Some(peak) => peak,
                    None if amps < 0.0 && steady > 0.0 => amps * sum(&load.pin.reference, true) / steady,
                    None => amps,
                };
                (terminal, peak)
            })
            .collect();
        let total = loads.iter().map(|load| load.1.max(0.0)).sum();
        Ok(Some((total, self.result_of(factored, celsius, &loads)?)))
    }

    fn result_of(&self, factored: &Factored, celsius: &Celsius, loads: &[(usize, f64)]) -> Result<DcResult, XrayError> {
    let mut notes = self.notes.clone();
    let injected = self.injected(loads);
    let (volts, reference) = self.volts_of(factored, &injected, &mut notes);
    let mut flow = PerUnknown::filled(self.count, 0.0);
    for &(i, j, value) in &factored.stamps {
        let (vi, vj) = (volts[i], volts[j]);
        if vi.is_finite() && vj.is_finite() {
            flow[i] += value * vj;
            if i != j {
                flow[j] += value * vi;
            }
        }
    }

    let mut pins = Vec::new();
    let mut listed = BTreeSet::new();
    let mut report = |terminal: usize, role: PinRole, amps: f64| {
        if !listed.insert((terminal, role)) {
            return;
        }
        let Terminal { pin, net, at, unknown, .. } = &self.terminals[terminal];
        let value = Some(volts[*unknown]).filter(|volts| volts.is_finite());
        let drop = value.zip(reference.get(&factored.component[*unknown])).map(|(value, &(low, high))| if amps < 0.0 { low - value } else { high - value });
        pins.push(PinResult { pin: pin.clone(), net: self.names[net].clone(), role, at: [at.x, at.y], volts: value, amps, drop });
    };
    for &(terminal, amps) in loads {
        report(terminal, PinRole::Load, amps);
    }
    for entry in &self.supplies {
        for &pin in &entry.pins {
            let unknown = self.unknown_of(pin);
            report(pin, PinRole::Supply, -flow[unknown] + injected[unknown]);
        }
        for &back in &entry.returns {
            report(back, PinRole::Reference, 0.0);
        }
    }
    for (_, a, b) in &self.links {
        for &pin in a.iter().chain(b) {
            report(pin, PinRole::Link, 0.0);
        }
    }
    for pin in &pins {
        if pin.volts.is_none() && pin.role == PinRole::Load {
            notes.push(format!("{} has no copper path to a supply.", pin.pin));
        }
    }

    let layers = self.fields(celsius, &volts);

    let mut vias: Vec<ViaResult> = Vec::new();
    for segment in &factored.segments {
        let across = segment.across(&volts);
        if !across.is_finite() {
            continue;
        }
        let (amps, watts) = ((across * segment.conductance).abs(), across * across * segment.conductance);
        let at = [segment.at.x, segment.at.y];
        let net = &self.names[&segment.net];
        match vias.last_mut().filter(|via| via.at == at && via.net == *net) {
            Some(via) => {
                via.amps = via.amps.max(amps);
                via.watts += watts;
            }
            None => vias.push(ViaResult { net: net.clone(), at, amps, watts }),
        }
    }
    let link_watts = factored
        .link_segments
        .iter()
        .map(|link| {
            let across = link.across(&volts);
            (link.part.clone(), if across.is_finite() { across * across * link.conductance } else { 0.0 })
        })
        .collect();
    Ok(DcResult { layers, vias, pins, link_watts, notes, unknowns: self.count, triangles: factored.triangles })
    }

    fn unknown_of(&self, terminal: usize) -> Unknown {
        self.terminals[terminal].unknown
    }

    fn injected(&self, loads: &[(usize, f64)]) -> PerUnknown<f64> {
        let mut injected = PerUnknown::filled(self.count, 0.0);
        for &(terminal, amps) in loads {
            injected[self.unknown_of(terminal)] -= amps;
        }
        injected
    }

    fn sheet_at(&self, celsius: &Celsius, patch: &Patch, face: &Face) -> f64 {
        self.stack.layers[&patch.layer].0 * 1e-3 / self.setup.copper.resistivity(celsius(patch.layer, face.centre()))
    }

    pub(super) fn probe(&self, factored: &Factored, celsius: &Celsius, injections: &[Vec<(usize, f64)>]) -> Vec<Probe> {
        if injections.is_empty() {
            return Vec::new();
        }
        let injected: Vec<PerUnknown<f64>> = injections.iter().map(|loads| self.injected(loads)).collect();
        let solved = self.volts(factored, &injected, &mut Vec::new());
        let walker = self.walker(factored);
        let at = self.setup.copper.temperature_c;
        injections
            .iter()
            .zip(&solved)
            .map(|(loads, (volts, reference))| {
                let total: f64 = loads.iter().map(|load| load.1).sum();
                let drop: Vec<Option<f64>> = self
                    .terminals
                    .iter()
                    .map(|terminal| {
                        let (_, high) = reference.get(&factored.component[terminal.unknown])?;
                        Some(high - volts[terminal.unknown]).filter(|drop| drop.is_finite())
                    })
                    .collect();
                let link_amps = factored.link_segments.iter().map(|link| (link.part.clone(), (link.across(volts) * link.conductance).abs())).collect();
                let narrowest = self
                    .tracks
                    .iter()
                    .filter(|track| {
                        let gradient = track.face.element().gradient(track.face.volts(volts));
                        self.sheet_at(celsius, &self.patches[track.patch], &track.face) * gradient * track.width >= total / 2.0
                    })
                    .min_by(|a, b| a.width.total_cmp(&b.width))
                    .map(|track| Narrow { width_mm: track.width * 1e-6, layer: self.patches[track.patch].layer.name(), at: [track.at.x, track.at.y] });
                let farthest = loads
                    .iter()
                    .filter_map(|&(terminal, _)| drop.get(terminal).copied().flatten().map(|drop: f64| (terminal, drop)))
                    .max_by(|a, b| a.1.total_cmp(&b.1));
                let (pieces, supply) = farthest.map_or((Vec::new(), None), |(terminal, _)| {
                    let start = self.unknown_of(terminal);
                    let high = reference.get(&factored.component[start]).map_or(0.0, |&(_, high)| high);
                    self.pieces(&walker, factored, at, volts, start, high)
                });
                let supply_volts = supply.and_then(|number: usize| self.supplies[number].supply.stated_volts());
                Probe { drop, link_amps, narrowest, pieces, supply_volts }
            })
            .collect()
    }

    pub(super) fn net_of(&self, terminal: usize) -> &str {
        &self.names[&self.terminals[terminal].net]
    }

    pub(super) fn terminal_of(&self, pin: &PinRef) -> Option<usize> {
        self.terminals.iter().position(|terminal| &terminal.pin == pin)
    }

    pub(super) fn link_places(&self) -> Vec<(String, Vec<PadPlace>)> {
        let layer = |pad: &Pad| self.stack.layers.keys().copied().find(|&layer| pad.is_on_layer(layer));
        self.links
            .iter()
            .map(|(link, a, b)| {
                let pads = a.iter().chain(b).flat_map(|&pin| &self.terminals[pin].pads);
                let places = pads
                    .filter(|pad| self.terminals.iter().any(|terminal| terminal.pin.reference == link.part && terminal.at == pad.pos))
                    .filter_map(|pad| Some(PadPlace { layer: layer(pad)?, at: pad.pos, size: pad.padstack.copper_layer(layer(pad)?).shape.size }))
                    .collect();
                (link.part.clone(), places)
            })
            .collect()
    }

    pub(super) fn heat_sources(&self, board: &Board, dc: &DcResult, estimate: bool) -> Vec<(String, f64, Vec<PadPlace>)> {
        let stated: Vec<&PartThermal> = self.setup.parts.iter().filter(|thermal| thermal.watts.is_some()).collect();
        let mut sources = if estimate { self.part_heat(dc) } else { Vec::new() };
        sources.retain(|(part, _, _)| stated.iter().all(|thermal| &thermal.part != part));
        for thermal in stated {
            sources.push((thermal.part.clone(), thermal.watts.unwrap_or_default(), self.pads_of(board, &thermal.part)));
        }
        sources
    }

    fn pads_of(&self, board: &Board, part: &str) -> Vec<PadPlace> {
        let layers: Vec<PcbLayerId> = self.stack.layers.keys().copied().collect();
        board
            .footprints
            .iter()
            .filter(|footprint| footprint.reference() == part)
            .flat_map(|footprint| {
                let layers = &layers;
                footprint.pads.iter().filter(|pad| pad.attribute != PadAttrib::Npth).filter_map(move |pad| {
                    let on = |layer: &PcbLayerId| pad.is_on_layer(*layer);
                    let layer = Some(footprint.layer).filter(|layer| on(layer)).or_else(|| layers.iter().copied().find(on))?;
                    Some(PadPlace { layer, at: pad.pos, size: pad.padstack.copper_layer(layer).shape.size })
                })
            })
            .collect()
    }

    pub(super) fn part_heat(&self, dc: &DcResult) -> Vec<(String, f64, Vec<PadPlace>)> {
        let layer = |pad: &Pad| self.stack.layers.keys().copied().find(|&layer| pad.is_on_layer(layer));
        let measured = self.setup.loads.iter().all(|load| load.guessed.is_none()) && self.setup.links.iter().all(|link| link.guessed.is_none());
        let mut watts: BTreeMap<&str, f64> = BTreeMap::new();
        for pin in &dc.pins {
            if let Some(volts) = pin.volts {
                *watts.entry(pin.pin.reference.as_str()).or_default() += volts * pin.amps;
            }
        }
        let makes_a_supply = |part: &str| self.setup.supplies.iter().any(|supply| supply.volts > 0.0 && supply.pins.iter().any(|pin| pin.reference == part));
        watts
            .into_iter()
            .filter(|&(part, watts)| {
                let mut loads = self.setup.loads.iter().filter(|load| load.pin.reference == part && load.amps > 0.0).peekable();
                watts > 0.0 && !is_connector(part) && loads.peek().is_some() && loads.all(|load| load.guessed.is_none()) && (measured || !makes_a_supply(part))
            })
            .map(|(part, watts)| {
                let places = self
                    .terminals
                    .iter()
                    .filter(|terminal| terminal.pin.reference == part)
                    .flat_map(|terminal| &terminal.pads)
                    .filter_map(|pad| Some(PadPlace { layer: layer(pad)?, at: pad.pos, size: pad.padstack.copper_layer(layer(pad)?).shape.size }))
                    .collect();
                (part.to_string(), watts, places)
            })
            .collect()
    }
}
