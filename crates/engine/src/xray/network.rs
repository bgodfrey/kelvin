use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::time::Instant;

use rayon::prelude::*;
use serde::Serialize;

use crate::geom::shape::ErrorLoc;
use crate::geom::shape_poly_set::ShapePolySet;
use crate::geom::vector2d::V2;
use crate::pcb::board::Board;
use crate::pcb::board_stackup::board_stackup;
use crate::pcb::item_polygons::pad_to_polygon;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::pad::{Pad, PadAttrib};
use crate::pcb::setup::StackupItemType;
use crate::pcb::track::BoardTrack;

use super::{Stop, XrayError};
use super::copper::{Barrel, barrels_of, net_copper};
use super::mesh::{Mesh, triangulate};
use super::setup::{Link, MeshOptions, PinRef, Setup, Supply, is_connector};

mod pieces;
mod solve;

pub use pieces::{Piece, PieceKind};
pub(super) use solve::Factored;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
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

struct Joined(Vec<u32>);

impl Joined {
    fn new(count: usize) -> Joined {
        Joined((0..count as u32).collect())
    }

    fn find(&mut self, mut item: u32) -> u32 {
        while self.0[item as usize] != item {
            let parent = self.0[item as usize];
            self.0[item as usize] = self.0[parent as usize];
            item = self.0[item as usize];
        }
        item
    }

    fn join(&mut self, a: u32, b: u32) {
        let (a, b) = (self.find(a), self.find(b));
        self.0[a.max(b) as usize] = a.min(b);
    }
}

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
}

fn find_terminal(board: &Board, pin: &PinRef) -> Result<Terminal, XrayError> {
    let pads: Vec<Pad> = board
        .footprints
        .iter()
        .filter(|footprint| footprint.reference() == pin.reference)
        .flat_map(|footprint| footprint.pads.iter())
        .filter(|pad| pad.number == pin.pad)
        .cloned()
        .collect();
    let first = pads.first().ok_or_else(|| XrayError::UnknownPin(pin.clone()))?;
    let (net, at) = (first.net, first.pos);
    if net <= 0 {
        return Err(XrayError::NotOnCopper(pin.clone()));
    }
    Ok(Terminal { pin: pin.clone(), net, at, pads: pads.into_iter().filter(|pad| pad.net == net).collect() })
}

struct Patch {
    net: i32,
    layer: PcbLayerId,
    mesh: Mesh,
    key: u64,
    first: u32,
    by_x: Vec<u32>,
}

impl Patch {
    fn between(&self, low: f64, high: f64) -> impl Iterator<Item = u32> + '_ {
        let start = self.by_x.partition_point(|&index| self.mesh.points[index as usize].0 < low);
        self.by_x[start..].iter().copied().take_while(move |&index| self.mesh.points[index as usize].0 <= high)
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
    pad_to_polygon(pad, &mut polygon, layer, 0, error, ErrorLoc::Inside, error);
    polygon
}

fn pulled(at: V2, centre: V2) -> V2 {
    let (dx, dy) = (f64::from(centre.x - at.x), f64::from(centre.y - at.y));
    let length = dx.hypot(dy);
    if length <= SEED_INSET_IU {
        return centre;
    }
    V2::new(at.x + (dx / length * SEED_INSET_IU).round() as i32, at.y + (dy / length * SEED_INSET_IU).round() as i32)
}

fn pad_seeds(pad: &Pad, layer: PcbLayerId, error: i32, seeds: &mut Vec<V2>) {
    let polygon = pad_outline(pad, layer, error);
    seeds.push(pad.pos);
    let size = pad.padstack.copper_layer(layer).shape.size;
    let spacing = (f64::from(size.x.min(size.y)) / 4.0).max(100_000.0);
    for outline in 0..polygon.outline_count() {
        let points = polygon.coutline(outline).cpoints();
        for (index, &from) in points.iter().enumerate() {
            let to = points[(index + 1) % points.len()];
            let steps = (f64::from(to.x - from.x).hypot(f64::from(to.y - from.y)) / spacing).ceil().max(1.0) as i32;
            for step in 0..steps {
                let t = f64::from(step) / f64::from(steps);
                let at = V2::new(
                    (f64::from(from.x) + f64::from(to.x - from.x) * t).round() as i32,
                    (f64::from(from.y) + f64::from(to.y - from.y) * t).round() as i32,
                );
                seeds.push(pulled(at, pad.pos));
            }
        }
    }
}

type Stamp = (u32, u32, f64);

fn resistor(stamps: &mut Vec<Stamp>, a: u32, b: u32, conductance: f64) {
    if a != b {
        stamps.push((a, a, conductance));
        stamps.push((b, b, conductance));
        stamps.push((a.max(b), a.min(b), -conductance));
    }
}

fn element(points: &[(f64, f64)], corners: [u32; 3]) -> ([f64; 3], [f64; 3], f64) {
    let [p, q, r] = corners.map(|index| points[index as usize]);
    let b = [q.1 - r.1, r.1 - p.1, p.1 - q.1];
    let c = [r.0 - q.0, p.0 - r.0, q.0 - p.0];
    let twice_area = (b[0] * c[1] - b[1] * c[0]).abs();
    (b, c, twice_area)
}

struct Segment {
    net: i32,
    at: V2,
    a: u32,
    b: u32,
    conductance: f64,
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
    nodes: Vec<(u32, f64)>,
    layers: Vec<PcbLayerId>,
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
    dof_of: Vec<u32>,
    pin_base: u32,
    count: u32,
    barrels: Vec<Barrelled>,
    tracks: Vec<TrackAt>,
    lines: Vec<Vec<pieces::Line>>,
    zoned: Vec<bool>,
    pub(crate) mesh_seconds: f64,
    pub(crate) join_seconds: f64,
    pub(super) reused_meshes: usize,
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
    corners: [u32; 3],
    width: f64,
    at: V2,
}

fn track_places(board: &Board, patches: &[Patch]) -> Vec<TrackAt> {
    let mut found = Vec::new();
    for (number, patch) in patches.iter().enumerate() {
        let mut middles: Vec<(f64, f64, f64)> = board
            .tracks
            .iter()
            .filter_map(|item| match item {
                BoardTrack::Track(track) if track.net == patch.net && track.layer == patch.layer => {
                    let at = track.mid.map_or_else(
                        || ((f64::from(track.start.x) + f64::from(track.end.x)) / 2.0, (f64::from(track.start.y) + f64::from(track.end.y)) / 2.0),
                        |mid| (f64::from(mid.x), f64::from(mid.y)),
                    );
                    Some((at.0, at.1, f64::from(track.width)))
                }
                _ => None,
            })
            .collect();
        middles.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        let mut placed = vec![false; middles.len()];
        for &corners in &patch.mesh.triangles {
            let [a, b, c] = corners.map(|index| patch.mesh.points[index as usize]);
            let (low, high) = (a.0.min(b.0).min(c.0), a.0.max(b.0).max(c.0));
            let start = middles.partition_point(|middle| middle.0 < low);
            for (index, &(x, y, width)) in middles.iter().enumerate().skip(start).take_while(|(_, middle)| middle.0 <= high) {
                let side = |p: (f64, f64), q: (f64, f64)| (q.0 - p.0) * (y - p.1) - (q.1 - p.1) * (x - p.0);
                let sides = [side(a, b), side(b, c), side(c, a)];
                if !placed[index] && (sides.iter().all(|&side| side >= 0.0) || sides.iter().all(|&side| side <= 0.0)) {
                    placed[index] = true;
                    found.push(TrackAt { patch: number, corners, width, at: V2::new(x as i32, y as i32) });
                }
            }
        }
    }
    found
}

pub fn solve_dc(board: &Board, setup: &Setup) -> Result<DcResult, XrayError> {
    let celsius = setup.copper.temperature_c;
    let stop = Stop::default();
    Network::build(board, setup, &stop, None)?.solve(&|_, _, _| celsius, &stop)
}

impl Network {
    pub(super) fn build(board: &Board, setup: &Setup, stop: &Stop, earlier: Option<&Network>) -> Result<Network, XrayError> {
    if setup.supplies.is_empty() {
        return Err(XrayError::NoSupply);
    }
    let mut notes = Vec::new();
    let mut terminals: Vec<Terminal> = Vec::new();
    let mut known: BTreeMap<PinRef, usize> = BTreeMap::new();
    let mut terminal = |pin: &PinRef| -> Result<usize, XrayError> {
        if let Some(&index) = known.get(pin) {
            return Ok(index);
        }
        terminals.push(find_terminal(board, pin)?);
        known.insert(pin.clone(), terminals.len() - 1);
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
    let mut patches: Vec<Patch> = Vec::new();
    let mut barrels: Vec<(i32, Barrel)> = Vec::new();
    let mut vertices = 0u32;
    let layers: Vec<PcbLayerId> = stack.layers.keys().copied().collect();
    let drilled: Vec<Vec<Barrel>> = nets.iter().map(|&net| barrels_of(board, net, setup.copper.via_plating_mm)).collect();
    let jobs: Vec<(i32, &Vec<Barrel>, PcbLayerId)> = nets.iter().zip(&drilled).flat_map(|(&net, found)| layers.iter().map(move |&layer| (net, found, layer))).collect();
    let kept: HashMap<u64, &Mesh> = earlier.into_iter().flat_map(|network| network.patches.iter().map(|patch| (patch.key, &patch.mesh))).collect();
    let meshed: Vec<Result<Option<(i32, PcbLayerId, u64, bool, Mesh)>, XrayError>> = jobs
        .into_par_iter()
        .map(|(net, found, layer)| {
            stop.check()?;
            let copper = net_copper(board, net, layer, found, error);
            if copper.outline_count() == 0 {
                return Ok(None);
            }
            let mut seeds = Vec::new();
            for pad in terminals.iter().filter(|terminal| terminal.net == net).flat_map(|terminal| &terminal.pads) {
                if pad.is_on_layer(layer) {
                    pad_seeds(pad, layer, error, &mut seeds);
                }
            }
            let key = mesh_key(&copper, &seeds, &setup.mesh);
            if let Some(&mesh) = kept.get(&key) {
                return Ok(Some((net, layer, key, true, mesh.clone())));
            }
            let mesh = triangulate(&copper, &seeds, &setup.mesh)
                .map_err(|reason| XrayError::Mesh { net: net_name(net), layer: layer.name(), reason })?;
            Ok(Some((net, layer, key, false, mesh)))
        })
        .collect();
    let mut reused_meshes = 0;
    for made in meshed {
        let Some((net, layer, key, reused, mesh)) = made? else { continue };
        reused_meshes += usize::from(reused);
        let mut by_x: Vec<u32> = (0..mesh.points.len() as u32).collect();
        by_x.sort_by(|&a, &b| mesh.points[a as usize].0.total_cmp(&mesh.points[b as usize].0).then(a.cmp(&b)));
        let count = mesh.points.len() as u32;
        patches.push(Patch { net, layer, mesh, key, first: vertices, by_x });
        vertices += count;
    }
    barrels.extend(nets.iter().zip(drilled).flat_map(|(&net, found)| found.into_iter().map(move |barrel| (net, barrel))));

    let mesh_seconds = started.elapsed().as_secs_f64();
    let started = Instant::now();
    let pin_base = vertices;
    let barrel_base = pin_base + terminals.len() as u32;
    let layer_count = stack.layers.len() as u32;
    let raw = barrel_base + barrels.len() as u32 * layer_count;
    let mut joined = Joined::new(raw as usize);
    let order: Vec<PcbLayerId> = board.enabled_layers.cu_stack();
    let mut wall = vec![false; raw as usize];
    let tolerance = f64::from(error + PAD_TOLERANCE_IU);
    for (number, (net, barrel)) in barrels.iter().enumerate() {
        let reach = f64::from(barrel.radius) + tolerance;
        let (low, high) = (f64::from(barrel.ends.0.x.min(barrel.ends.1.x)) - reach, f64::from(barrel.ends.0.x.max(barrel.ends.1.x)) + reach);
        for patch in patches.iter().filter(|patch| patch.net == *net && barrel.layers.contains(&patch.layer)) {
            let Some(depth) = order.iter().position(|&layer| layer == patch.layer) else { continue };
            let node = barrel_base + number as u32 * layer_count + depth as u32;
            for index in patch.between(low, high) {
                let (x, y) = patch.mesh.points[index as usize];
                if barrel.wall_distance(x, y) <= tolerance {
                    joined.join(node, patch.first + index);
                    wall[node as usize] = true;
                }
            }
        }
    }
    let mut touched = vec![false; terminals.len()];
    for (number, terminal) in terminals.iter().enumerate() {
        let node = pin_base + number as u32;
        for pad in &terminal.pads {
            for patch in patches.iter().filter(|patch| patch.net == terminal.net && pad.is_on_layer(patch.layer)) {
                let polygon = pad_outline(pad, patch.layer, error);
                let bounds = polygon.bbox(0);
                let (low, high) = (f64::from(bounds.left()), f64::from(bounds.right()));
                for index in patch.between(low - tolerance, high + tolerance) {
                    let (x, y) = patch.mesh.points[index as usize];
                    let at = V2::new(x.round() as i32, y.round() as i32);
                    if polygon.contains(at, -1, PAD_TOLERANCE_IU, false) {
                        joined.join(node, patch.first + index);
                        touched[number] = true;
                    }
                }
            }
            for (index, (net, barrel)) in barrels.iter().enumerate() {
                if *net == terminal.net && barrel.at == pad.pos && pad.attribute == PadAttrib::Pth && pad.padstack.drill.size.x > 0 {
                    for depth in 0..layer_count {
                        let hole = barrel_base + index as u32 * layer_count + depth;
                        if wall[hole as usize] {
                            joined.join(node, hole);
                            touched[number] = true;
                        }
                    }
                }
            }
        }
        if !touched[number] {
            return Err(XrayError::NotOnCopper(terminal.pin.clone()));
        }
    }

    let mut dof_of = vec![u32::MAX; raw as usize];
    let mut count = 0u32;
    let mut used = vec![false; raw as usize];
    for patch in &patches {
        used[patch.first as usize..patch.first as usize + patch.mesh.points.len()].fill(true);
    }
    for node in pin_base..raw {
        used[node as usize] = node < barrel_base || wall[node as usize];
    }
    for node in 0..raw {
        if used[node as usize] {
            let root = joined.find(node);
            if dof_of[root as usize] == u32::MAX {
                dof_of[root as usize] = count;
                count += 1;
            }
            dof_of[node as usize] = dof_of[root as usize];
        }
    }
    let barrels = barrels
        .iter()
        .enumerate()
        .map(|(number, (net, barrel))| {
            let mut nodes = Vec::new();
            let mut layers = Vec::new();
            for (depth, layer) in order.iter().enumerate() {
                let node = barrel_base + number as u32 * layer_count + depth as u32;
                if wall[node as usize] {
                    nodes.push((dof_of[node as usize], stack.layers[layer].1));
                    layers.push(*layer);
                }
            }
            Barrelled { net: *net, at: barrel.at, perimeter_mm: barrel.perimeter_mm, nodes, layers }
        })
        .collect();
    let names = nets.iter().map(|&net| (net, net_name(net))).collect();
    let tracks = track_places(board, &patches);
    let (lines, zoned) = pieces::lines_of(board, &patches);
    Ok(Network { setup: setup.clone(), stack, notes, terminals, supplies, loads, links, patches, names, dof_of, pin_base, count, barrels, tracks, lines, zoned, mesh_seconds, join_seconds: started.elapsed().as_secs_f64(), reused_meshes })
    }

    pub(super) fn solve(&self, celsius: &dyn Fn(PcbLayerId, f64, f64) -> f64, stop: &Stop) -> Result<DcResult, XrayError> {
        let factored = self.factor(celsius, stop, None)?;
        self.result(&factored, celsius)
    }

    fn fields(&self, celsius: &dyn Fn(PcbLayerId, f64, f64) -> f64, volts: &[f64]) -> Vec<LayerField> {
    let mut layers = Vec::new();
    for patch in &self.patches {
        let values: Vec<f64> = (0..patch.mesh.points.len() as u32).map(|index| volts[self.dof_of[(patch.first + index) as usize] as usize]).collect();
        let mut density = Vec::with_capacity(patch.mesh.triangles.len());
        let mut watts = Vec::with_capacity(patch.mesh.triangles.len());
        for &corners in &patch.mesh.triangles {
            let (b, c, twice_area) = element(&patch.mesh.points, corners);
            let at = corners.map(|index| values[index as usize]);
            let slope = |w: [f64; 3]| (w[0] * at[0] + w[1] * at[1] + w[2] * at[2]) / twice_area;
            let gradient = slope(b).hypot(slope(c));
            let solved = gradient.is_finite();
            let sheet = self.sheet_at(celsius, patch, corners);
            density.push(if solved { sheet / (self.stack.layers[&patch.layer].0 * 1e-3) * gradient * 1e3 } else { 0.0 });
            watts.push(if solved { sheet * gradient * gradient * twice_area / 2.0 } else { 0.0 });
        }
        layers.push(LayerField {
            net: self.names[&patch.net].clone(),
            layer: patch.layer.name(),
            layer_id: patch.layer,
            points: patch.mesh.points.iter().map(|&(x, y)| [x.round() as i32, y.round() as i32]).collect(),
            triangles: patch.mesh.triangles.clone(),
            volts: values,
            amps_per_mm2: density,
            watts,
        });
    }
    layers
    }

    pub(super) fn field(&self, factored: &Factored, celsius: &dyn Fn(PcbLayerId, f64, f64) -> f64, loads: &[(usize, f64)]) -> Vec<LayerField> {
        let mut injected = vec![0.0; self.count as usize];
        for &(terminal, amps) in loads {
            injected[self.pin_dof(terminal) as usize] -= amps;
        }
        let mut solved = self.volts(factored, std::slice::from_ref(&injected), &mut Vec::new());
        self.fields(celsius, &solved.volts.swap_remove(0))
    }

    pub(super) fn set_loads(&mut self, loads: Vec<super::setup::Load>) -> Result<(), XrayError> {
        let found = loads
            .iter()
            .map(|load| self.terminal_of(&load.pin).map(|terminal| (terminal, load.amps)).ok_or_else(|| XrayError::NewPin(load.pin.clone())))
            .collect::<Result<Vec<_>, _>>()?;
        self.loads = found;
        self.setup.loads = loads;
        Ok(())
    }

    pub(super) fn result(&self, factored: &Factored, celsius: &dyn Fn(PcbLayerId, f64, f64) -> f64) -> Result<DcResult, XrayError> {
    let loads = &self.loads;
    let Network { terminals, supplies, links, names, dof_of, .. } = self;
    let mut notes = self.notes.clone();
    let pin_base = self.pin_base;
    let dof = |node: u32| dof_of[node as usize];
    let pin_dof = |terminal: usize| dof(pin_base + terminal as u32);
    let net_name = |net: i32| names[&net].clone();
    let count = self.count as usize;
    let mut injected = vec![0.0; count];
    for &(terminal, amps) in loads {
        injected[pin_dof(terminal) as usize] -= amps;
    }
    let mut solved = self.volts(factored, std::slice::from_ref(&injected), &mut notes);
    let volts = solved.volts.swap_remove(0);
    let (component, reference) = (&factored.component, solved.reference.swap_remove(0));
    let Factored { stamps, segments, link_segments, triangles, .. } = factored;
    let mut flow = vec![0.0; count];
    for &(i, j, value) in stamps {
        let (vi, vj) = (volts[i as usize], volts[j as usize]);
        if vi.is_finite() && vj.is_finite() {
            flow[i as usize] += value * vj;
            if i != j {
                flow[j as usize] += value * vi;
            }
        }
    }

    let mut pins = Vec::new();
    let mut listed = BTreeSet::new();
    let mut report = |terminal: usize, role: PinRole, amps: f64, pins: &mut Vec<PinResult>| {
        if !listed.insert((terminal, role as u8)) {
            return;
        }
        let entry = &terminals[terminal];
        let node = pin_dof(terminal);
        let value = Some(volts[node as usize]).filter(|volts| volts.is_finite());
        let drop = value.zip(reference.get(&component[node as usize])).map(|(value, &(low, high))| if amps < 0.0 { low - value } else { high - value });
        pins.push(PinResult { pin: entry.pin.clone(), net: net_name(entry.net), role, at: [entry.at.x, entry.at.y], volts: value, amps, drop });
    };
    for &(terminal, amps) in loads {
        report(terminal, PinRole::Load, amps, &mut pins);
    }
    for entry in supplies {
        for &pin in &entry.pins {
            report(pin, PinRole::Supply, -flow[pin_dof(pin) as usize] + injected[pin_dof(pin) as usize], &mut pins);
        }
        for &back in &entry.returns {
            report(back, PinRole::Reference, 0.0, &mut pins);
        }
    }
    for (_, a, b) in links {
        for &pin in a.iter().chain(b) {
            report(pin, PinRole::Link, 0.0, &mut pins);
        }
    }
    for pin in &pins {
        if pin.volts.is_none() && pin.role == PinRole::Load {
            notes.push(format!("{} has no copper path to a supply.", pin.pin));
        }
    }

    let layers = self.fields(celsius, &volts);

    let mut vias: Vec<ViaResult> = Vec::new();
    for segment in segments {
        let across = volts[segment.a as usize] - volts[segment.b as usize];
        if !across.is_finite() {
            continue;
        }
        let (amps, watts) = ((across * segment.conductance).abs(), across * across * segment.conductance);
        let at = [segment.at.x, segment.at.y];
        let net = net_name(segment.net);
        match vias.last_mut().filter(|via| via.at == at && via.net == net) {
            Some(via) => {
                via.amps = via.amps.max(amps);
                via.watts += watts;
            }
            None => vias.push(ViaResult { net, at, amps, watts }),
        }
    }
    let link_watts = link_segments
        .iter()
        .map(|(part, a, b, conductance)| {
            let across = volts[*a as usize] - volts[*b as usize];
            (part.clone(), if across.is_finite() { across * across * conductance } else { 0.0 })
        })
        .collect();
    Ok(DcResult { layers, vias, pins, link_watts, notes, unknowns: count, triangles: *triangles })
    }

    fn pin_dof(&self, terminal: usize) -> u32 {
        self.dof_of[(self.pin_base + terminal as u32) as usize]
    }

    fn sheet_at(&self, celsius: &dyn Fn(PcbLayerId, f64, f64) -> f64, patch: &Patch, corners: [u32; 3]) -> f64 {
        let [x, y] = [0, 1].map(|axis| {
            corners.iter().map(|&index| if axis == 0 { patch.mesh.points[index as usize].0 } else { patch.mesh.points[index as usize].1 }).sum::<f64>() / 3.0
        });
        self.stack.layers[&patch.layer].0 * 1e-3 / self.setup.copper.resistivity(celsius(patch.layer, x, y))
    }

    pub(super) fn probe(&self, factored: &Factored, celsius: &dyn Fn(PcbLayerId, f64, f64) -> f64, injections: &[Vec<(usize, f64)>]) -> Vec<Probe> {
        if injections.is_empty() {
            return Vec::new();
        }
        let link_segments = &factored.link_segments;
        let injected: Vec<Vec<f64>> = injections
            .iter()
            .map(|loads| {
                let mut injected = vec![0.0; self.count as usize];
                for &(terminal, amps) in loads {
                    injected[self.pin_dof(terminal) as usize] -= amps;
                }
                injected
            })
            .collect();
        let solved = self.volts(factored, &injected, &mut Vec::new());
        let walker = self.walker(factored);
        let at = self.setup.copper.temperature_c;
        injections
            .iter()
            .zip(&solved.volts)
            .zip(&solved.reference)
            .map(|((loads, volts), reference)| {
                let total: f64 = loads.iter().map(|load| load.1).sum();
                let drop = (0..self.terminals.len())
                    .map(|terminal| {
                        let node = self.pin_dof(terminal) as usize;
                        reference.get(&factored.component[node]).map(|&(_, high)| high - volts[node]).filter(|drop| drop.is_finite())
                    })
                    .collect::<Vec<Option<f64>>>();
                let link_amps = link_segments
                    .iter()
                    .map(|(part, a, b, conductance)| (part.clone(), ((volts[*a as usize] - volts[*b as usize]) * conductance).abs()))
                    .collect();
                let narrowest = self
                    .tracks
                    .iter()
                    .filter(|track| {
                        let patch = &self.patches[track.patch];
                        let (b, c, twice_area) = element(&patch.mesh.points, track.corners);
                        let at = track.corners.map(|index| volts[self.dof_of[(patch.first + index) as usize] as usize]);
                        let slope = |w: [f64; 3]| (w[0] * at[0] + w[1] * at[1] + w[2] * at[2]) / twice_area;
                        self.sheet_at(celsius, patch, track.corners) * slope(b).hypot(slope(c)) * track.width >= total / 2.0
                    })
                    .min_by(|a, b| a.width.total_cmp(&b.width))
                    .map(|track| Narrow { width_mm: track.width * 1e-6, layer: self.patches[track.patch].layer.name(), at: [track.at.x, track.at.y] });
                let farthest = loads
                    .iter()
                    .filter_map(|&(terminal, _)| drop.get(terminal).copied().flatten().map(|drop: f64| (terminal, drop)))
                    .max_by(|a, b| a.1.total_cmp(&b.1));
                let (pieces, supply) = farthest.map_or((Vec::new(), None), |(terminal, _)| {
                    let node = self.pin_dof(terminal);
                    let high = reference.get(&factored.component[node as usize]).map_or(0.0, |&(_, high)| high);
                    self.pieces(&walker, factored, at, volts, node, high)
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
