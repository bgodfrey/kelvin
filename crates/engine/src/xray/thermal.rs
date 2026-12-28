use faer::linalg::solvers::Solve;
use faer::sparse::linalg::solvers::Llt;
use faer::sparse::{SparseColMat, Triplet};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::geom::vector2d::{V2, V2D};
use crate::pcb::board::Board;
use crate::pcb::board_outline::board_polygon_outlines;
use crate::pcb::item_bbox::footprint_bbox;
use crate::pcb::layer::{B_CU, PcbLayerId};
use crate::pcb::pad::PadAttrib;
use crate::pcb::track::BoardTrack;

use super::copper::all_copper;
use super::grid::{Grid, graded_edges};
use super::mesh::corners_of;
use super::network::{DcResult, Network, PadPlace, Shapes};
use super::setup::Setup;
use super::{Stop, XrayError};

const COPPER_W_PER_MK: f64 = 390.0;
const FR4_W_PER_MK: f64 = 0.49;
const EMISSIVITY: f64 = 0.9;
const STEFAN_BOLTZMANN: f64 = 5.67e-8;
const KELVIN_AT_ZERO: f64 = 273.15;
const VERTICAL_FACE: f64 = 1.42;
const FACE_UP: f64 = 1.32;
const FACE_DOWN: f64 = 0.59;
const AIR_W_PER_MK: f64 = 0.02551;
const AIR_VISCOSITY_M2_PER_S: f64 = 1.562e-5;
const AIR_PRANDTL: f64 = 0.7296;
const TURBULENT_REYNOLDS: f64 = 5e5;
const SETTLED_KELVIN: f64 = 0.01;
const ROUNDS: usize = 25;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThermalOptions {
    pub cell_mm: f64,
    pub far_cell_mm: f64,
    pub ambient_c: f64,
    pub board_w_per_mk: f64,
    pub sublayers: usize,
    pub most_cells: usize,
    pub lying_flat: bool,
    pub part_heat: bool,
}

impl Default for ThermalOptions {
    fn default() -> ThermalOptions {
        ThermalOptions { cell_mm: 0.25, far_cell_mm: 2.0, ambient_c: 25.0, board_w_per_mk: FR4_W_PER_MK, sublayers: 4, most_cells: 30_000, lying_flat: false, part_heat: true }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ThermalLayer {
    pub layer: String,
    pub celsius: Vec<Option<f32>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct HotSpot {
    pub celsius: f64,
    pub layer: String,
    pub at: [i32; 2],
}

#[derive(Debug, Clone, Serialize)]
pub struct ThermalResult {
    pub x_edges: Vec<i32>,
    pub y_edges: Vec<i32>,
    pub layers: Vec<ThermalLayer>,
    pub peak: HotSpot,
    pub heat_watts: f64,
    pub part_watts: f64,
    pub heated_parts: Vec<String>,
    pub cooled_watts: f64,
    pub rounds: usize,
    pub airflow_m_per_s: f64,
    pub heatsinks: Vec<String>,
    pub dc: DcResult,
}

struct Plate {
    grid: Grid,
    areas: Vec<f64>,
    layers: Vec<PcbLayerId>,
    active: Vec<bool>,
    sheet: Vec<Vec<f64>>,
    down: Vec<Vec<f64>>,
    span_m: f64,
    side_m: f64,
    per_gap: usize,
    planes: usize,
    lying_flat: bool,
    forced: f64,
    sinks: Vec<(usize, f64)>,
}

fn forced_convection(speed: f64, length_m: f64) -> f64 {
    let reynolds = speed * length_m / AIR_VISCOSITY_M2_PER_S;
    let nusselt = if reynolds <= TURBULENT_REYNOLDS { 0.664 * reynolds.sqrt() } else { 0.037 * reynolds.powf(0.8) - 871.0 };
    nusselt * AIR_PRANDTL.cbrt() * AIR_W_PER_MK / length_m
}

fn heatsinks(board: &Board, setup: &Setup, grid: &Grid, areas: &[f64], planes: usize) -> Vec<(usize, f64)> {
    let mut sinks = Vec::new();
    for thermal in &setup.parts {
        let Some(resistance) = thermal.heatsink_k_per_w else { continue };
        let Some(footprint) = board.footprints.iter().find(|footprint| footprint.reference() == thermal.part) else { continue };
        let Some(bounds) = footprint_bbox(board, footprint, false) else { continue };
        let inside = |cell: &usize| {
            let at = grid.centre(*cell);
            (f64::from(bounds.left())..=f64::from(bounds.right())).contains(&at.x) && (f64::from(bounds.top())..=f64::from(bounds.bottom())).contains(&at.y)
        };
        let mut under: Vec<usize> = (0..grid.cells()).filter(inside).collect();
        if under.is_empty() {
            under.push(grid.cell_at(footprint.pos.to_v2d()));
        }
        let covered: f64 = under.iter().map(|&cell| areas[cell]).sum();
        let plane = if footprint.layer == B_CU { planes - 1 } else { 0 };
        sinks.extend(under.into_iter().map(|cell| (plane * grid.cells() + cell, areas[cell] / covered / resistance)));
    }
    sinks
}

const HOT_SHARE: f64 = 0.95;
const HOT_MARGIN_IU: f64 = 3e6;

fn to_point([x, y]: [i32; 2]) -> V2D {
    V2::new(x, y).to_v2d()
}

fn hot_bands(dc: &DcResult) -> (Vec<(f64, f64)>, Vec<(f64, f64)>) {
    let mut found = Vec::new();
    for field in &dc.layers {
        for (corners, &watts) in field.triangles.iter().zip(&field.watts) {
            let [a, b, c] = corners_of(&field.points, *corners).map(to_point);
            let area = (b - a).cross(c - a).abs();
            if watts > 0.0 && area > 0.0 {
                let span = |a: f64, b: f64, c: f64| (a.min(b).min(c) - HOT_MARGIN_IU, a.max(b).max(c) + HOT_MARGIN_IU);
                found.push((watts / area, watts, span(a.x, b.x, c.x), span(a.y, b.y, c.y)));
            }
        }
    }
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    let wanted = HOT_SHARE * found.iter().map(|spot| spot.1).sum::<f64>();
    let mut taken = 0.0;
    let (mut xs, mut ys) = (Vec::new(), Vec::new());
    for (_, watts, x, y) in found {
        if taken >= wanted {
            break;
        }
        taken += watts;
        xs.push(x);
        ys.push(y);
    }
    (merged(xs), merged(ys))
}

fn merged(mut spans: Vec<(f64, f64)>) -> Vec<(f64, f64)> {
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f64, f64)> = Vec::new();
    for span in spans {
        match out.last_mut() {
            Some(last) if span.0 <= last.1 => last.1 = last.1.max(span.1),
            _ => out.push(span),
        }
    }
    out
}

fn plate(board: &Board, setup: &Setup, options: &ThermalOptions, dc: &DcResult) -> Plate {
    let error = 20_000;
    let layers = board.enabled_layers.cu_stack();
    let copper: Vec<_> = layers.par_iter().with_min_len(layers.len().div_ceil(4)).map(|&layer| all_copper(board, layer, error)).collect();
    let (_, outline) = board_polygon_outlines(board, true);
    let bounds = if outline.outline_count() > 0 {
        outline.bbox(0)
    } else {
        let mut all = crate::geom::shape_poly_set::ShapePolySet::new();
        copper.iter().for_each(|layer| all.append_set(layer));
        all.bbox(0)
    };
    let (width, height) = (bounds.width() as f64, bounds.height() as f64);
    let (hot_x, hot_y) = hot_bands(dc);
    let mut fine = options.cell_mm * 1e6;
    let grid = loop {
        let coarse = (options.far_cell_mm * 1e6).max(fine);
        let grid = Grid {
            xs: graded_edges(f64::from(bounds.left()), f64::from(bounds.left()) + width, fine, coarse, &hot_x),
            ys: graded_edges(f64::from(bounds.top()), f64::from(bounds.top()) + height, fine, coarse, &hot_y),
        };
        if grid.cells() <= options.most_cells.max(16) {
            break grid;
        }
        fine *= (grid.cells() as f64 / options.most_cells.max(16) as f64).sqrt().max(1.05);
    };
    let active = if outline.outline_count() > 0 {
        grid.coverage(&outline).into_iter().map(|share| share >= 0.5).collect()
    } else {
        vec![true; grid.cells()]
    };

    let stackup = crate::pcb::board_stackup::board_stackup(board);
    let thickness = |item: &crate::pcb::setup::StackupItem| item.sublayers.iter().map(|part| f64::from(part.thickness) * 1e-9).sum::<f64>();
    let mut copper_m = Vec::new();
    let mut gaps = Vec::new();
    let mut pending = 0.0;
    for item in &stackup.items {
        match item.item_type {
            crate::pcb::setup::StackupItemType::Copper => {
                if !copper_m.is_empty() {
                    gaps.push(f64::max(pending, 1e-6));
                }
                pending = 0.0;
                copper_m.push(if thickness(item) > 0.0 { thickness(item) } else { 35e-6 });
            }
            crate::pcb::setup::StackupItemType::Dielectric => pending += thickness(item),
            _ => {}
        }
    }
    copper_m.resize(layers.len(), 35e-6);
    gaps.resize(layers.len().saturating_sub(1), 1.5e-3 / layers.len().max(1) as f64);

    let per_gap = options.sublayers.div_ceil(layers.len().saturating_sub(1).max(1)).max(1);
    let planes = (layers.len().saturating_sub(1)) * per_gap + 1;
    let slab = |plane: usize| gaps.get(plane / per_gap).map_or(0.0, |gap| gap / per_gap as f64);
    let sheet = (0..planes)
        .map(|plane| {
            let above = plane.checked_sub(1).map_or(0.0, |index| slab(index) / 2.0);
            let below = if plane + 1 < planes { slab(plane) / 2.0 } else { 0.0 };
            let board_part = options.board_w_per_mk * (above + below);
            if plane % per_gap != 0 {
                return vec![board_part; grid.cells()];
            }
            let layer = plane / per_gap;
            grid.coverage(&copper[layer]).into_iter().map(|share| COPPER_W_PER_MK * copper_m[layer] * share + board_part).collect()
        })
        .collect();

    let areas: Vec<f64> = (0..grid.cells())
        .map(|cell| {
            let size = grid.size(cell);
            (size.x * 1e-9) * (size.y * 1e-9)
        })
        .collect();
    let mut down: Vec<Vec<f64>> = (0..planes - 1).map(|plane| areas.iter().map(|area| options.board_w_per_mk * area / slab(plane)).collect()).collect();
    let plating = setup.copper.via_plating_mm * 1e-3;
    let depth = |layer| layers.iter().position(|&other| other == layer);
    let mut barrel = |at: V2, drill: i32, first: usize, last: usize| {
        let cell = grid.cell_at(at.to_v2d());
        let section = std::f64::consts::PI * plating * (f64::from(drill) * 1e-9 + plating);
        for (plane, down) in down.iter_mut().enumerate().take(last * per_gap).skip(first * per_gap) {
            down[cell] += COPPER_W_PER_MK * section / slab(plane);
        }
    };
    for item in &board.tracks {
        let BoardTrack::Via(via) = item else { continue };
        if let (Some(a), Some(b)) = (depth(via.padstack.drill.start), depth(via.padstack.drill.end)) {
            barrel(via.pos, via.padstack.drill.size.x, a.min(b), a.max(b));
        }
    }
    for pad in board.footprints.iter().flat_map(|footprint| footprint.pads.iter()) {
        if pad.attribute == PadAttrib::Pth && pad.padstack.drill.size.x > 0 {
            barrel(pad.pos, pad.padstack.drill.size.x, 0, layers.len() - 1);
        }
    }
    let speed = setup.cooling.airflow_m_per_s;
    let forced = if speed > 0.0 { forced_convection(speed, width.max(height) * 1e-9) } else { 0.0 };
    let sinks = heatsinks(board, setup, &grid, &areas, planes);
    Plate { forced, sinks, grid, areas, layers, active, sheet, down, span_m: width.min(height) * 1e-9, side_m: (width + height) / 2.0 * 1e-9, per_gap, planes, lying_flat: options.lying_flat }
}

impl Plate {
    fn node(&self, layer: usize, cell: usize) -> usize {
        layer * self.per_gap * self.grid.cells() + cell
    }

    fn layer_of<'a, T>(&self, nodes: &'a mut [T], layer: usize) -> &'a mut [T] {
        let start = self.node(layer, 0);
        &mut nodes[start..start + self.grid.cells()]
    }

    fn deposit(&self, network: &Network, setup: &Setup, dc: &DcResult, parts: &[(String, f64, Vec<PadPlace>)]) -> Vec<f64> {
        let mut heat = vec![0.0; self.planes * self.grid.cells()];
        let depth = |layer: PcbLayerId| self.layers.iter().position(|&other| other == layer).unwrap_or(0);
        for field in &dc.layers {
            let layer = depth(field.layer_id);
            for (corners, &watts) in field.triangles.iter().zip(&field.watts) {
                self.spread(self.layer_of(&mut heat, layer), corners_of(&field.points, *corners).map(to_point), watts);
            }
        }
        for via in &dc.vias {
            let cell = self.grid.cell_at(to_point(via.at));
            for layer in 0..self.layers.len() {
                heat[self.node(layer, cell)] += via.watts / self.layers.len() as f64;
            }
        }
        let links = network.link_places();
        let stated = |part: &str| setup.parts.iter().any(|thermal| thermal.part == part && thermal.watts.is_some());
        let series = links.iter().zip(&dc.link_watts).filter(|((part, _), _)| !stated(part)).map(|((_, places), (_, watts))| (places, *watts));
        for (places, watts) in series.chain(parts.iter().map(|(_, watts, places)| (places, *watts))) {
            for place in places {
                let side = f64::from(place.size.x.min(place.size.y)) / 2.0;
                let under = self.layer_of(&mut heat, depth(place.layer));
                for (dx, dy) in [(-side, -side), (side, -side), (-side, side), (side, side)] {
                    under[self.grid.cell_at(place.at.to_v2d() + V2D::new(dx, dy) / 2.0)] += watts / places.len() as f64 / 4.0;
                }
            }
        }
        heat
    }

    fn spread(&self, heat: &mut [f64], at: [V2D; 3], watts: f64) {
        let [a, b, c] = at;
        let longest = [a - b, b - c, c - a].iter().map(|side| side.x.hypot(side.y)).fold(0.0, f64::max);
        let cell = self.grid.cell_at((a + b + c) / 3.0);
        let size = self.grid.size(cell);
        if longest <= size.x.min(size.y) {
            heat[cell] += watts;
            return;
        }
        let (ab, bc, ca) = ((a + b) / 2.0, (b + c) / 2.0, (c + a) / 2.0);
        for part in [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]] {
            self.spread(heat, part, watts / 4.0);
        }
    }

    fn radiation(&self, rise: f64, ambient_c: f64) -> f64 {
        let hot = ambient_c + rise + KELVIN_AT_ZERO;
        let cold = ambient_c + KELVIN_AT_ZERO;
        EMISSIVITY * STEFAN_BOLTZMANN * (hot * hot + cold * cold) * (hot + cold)
    }

    fn convection(&self, rise: &[f64], plane: usize, top: bool) -> f64 {
        let cells = self.grid.cells();
        let (sum, area) = rise
            .iter()
            .skip(plane * cells)
            .zip(self.areas.iter().zip(&self.active))
            .filter(|(_, (_, active))| **active)
            .fold((0.0, 0.0), |(sum, area), (rise, (cell_area, _))| (sum + rise * cell_area, area + cell_area));
        let mean = (sum / f64::max(area, 1e-12)).max(0.1);
        let (factor, length) = match (self.lying_flat, top) {
            (false, _) => (VERTICAL_FACE, self.span_m),
            (true, true) => (FACE_UP, self.side_m),
            (true, false) => (FACE_DOWN, self.side_m),
        };
        let natural = factor * (mean / length).powf(0.25);
        (natural.powi(3) + self.forced.powi(3)).cbrt()
    }

    fn settle(&self, heat: &[f64], rise: &[f64], ambient_c: f64, first: &mut Option<Cooling>) -> Result<(Vec<f64>, f64), XrayError> {
        let cells = self.grid.cells();
        let columns = self.grid.columns();
        let mut active = self.active.clone();
        for plane in heat.chunks_exact(cells) {
            active.iter_mut().zip(plane).for_each(|(active, &heat)| *active |= heat > 0.0);
        }
        let mut sunk = vec![0.0; self.planes * cells];
        for &(node, conductance) in &self.sinks {
            sunk[node] += conductance;
            active[node % cells] = true;
        }
        let mut size = 0;
        let row_of: Vec<Option<usize>> = std::iter::repeat_n(&active, self.planes)
            .flatten()
            .map(|active| {
                let row = active.then_some(size);
                size += usize::from(*active);
                row
            })
            .collect();
        let mut entries = Vec::new();
        let mut right = Vec::with_capacity(size);
        let mut air = Vec::with_capacity(size);
        let join = |entries: &mut Vec<Triplet<usize, usize, f64>>, a: usize, b: usize, conductance: f64| {
            entries.push(Triplet::new(a, a, conductance));
            entries.push(Triplet::new(b, b, conductance));
            entries.push(Triplet::new(a.max(b), a.min(b), -conductance));
        };
        let faces = [(0, true), (self.planes - 1, false)].map(|(plane, top)| (plane, self.convection(rise, plane, top)));
        for (plane, (rows, sheet)) in row_of.chunks_exact(cells).zip(&self.sheet).enumerate() {
            for (cell, &row) in rows.iter().enumerate() {
                let Some(here) = row else { continue };
                let node = plane * cells + cell;
                right.push(heat[node]);
                let V2D { x: width, y: height } = self.grid.size(cell);
                let right_of = (cell % columns + 1 < columns).then(|| (cell + 1, true));
                let under = (cell + columns < cells).then(|| (cell + columns, false));
                for (other, sideways) in [right_of, under].into_iter().flatten() {
                    if let Some(there) = rows[other] {
                        let V2D { x: next_width, y: next_height } = self.grid.size(other);
                        let (along, next_along, across) = if sideways { (width, next_width, height) } else { (height, next_height, width) };
                        let (a, b) = (sheet[cell], sheet[other]);
                        join(&mut entries, here, there, across / (along / (2.0 * a) + next_along / (2.0 * b)));
                    }
                }
                if let (Some(down), Some(&Some(below))) = (self.down.get(plane), row_of.get(node + cells)) {
                    join(&mut entries, here, below, down[cell]);
                }
                let mut cooling = sunk[node];
                for (_, convection) in faces.iter().filter(|(face, _)| *face == plane) {
                    cooling += (convection + self.radiation(rise[node], ambient_c)) * self.areas[cell];
                }
                entries.push(Triplet::new(here, here, cooling));
                air.push(cooling);
            }
        }
        let start = row_of.iter().zip(rise).filter(|(row, _)| row.is_some()).map(|(_, &rise)| rise).collect();
        let solution = match first.as_ref().filter(|first| first.size == size).and_then(|first| refined(&first.factor, &entries, &right, start)) {
            Some(solution) => solution,
            None => {
                let matrix = SparseColMat::<usize, f64>::try_new_from_triplets(size, size, &entries).map_err(|error| XrayError::Solve(format!("{error:?}")))?;
                let factor = matrix.sp_cholesky(faer::Side::Lower).map_err(|error| XrayError::Solve(format!("{error:?}")))?;
                let solution = preconditioned(&factor, &right);
                *first = Some(Cooling { size, factor });
                solution
            }
        };
        let cooled = air.iter().zip(&solution).fold(0.0, |cooled, (air, rise)| cooled + air * rise);
        Ok((row_of.iter().map(|row| row.map_or(0.0, |row| solution[row])).collect(), cooled))
    }
}

pub fn solve_thermal(board: &Board, setup: &Setup, options: &ThermalOptions) -> Result<ThermalResult, XrayError> {
    let stop = Stop::default();
    heat_on(&Network::build(board, setup, &stop, None)?, board, options, &stop, None, &mut Shapes::default())
}

struct Cooling {
    size: usize,
    factor: Llt<usize, f64>,
}

const RESIDUAL: f64 = 1e-7;
const REFINEMENTS: usize = 40;

fn preconditioned(factor: &Llt<usize, f64>, right: &[f64]) -> Vec<f64> {
    let mut solution = faer::Mat::from_fn(right.len(), 1, |row, _| right[row]);
    factor.solve_in_place(&mut solution);
    (0..right.len()).map(|row| solution[(row, 0)]).collect()
}

fn refined(factor: &Llt<usize, f64>, entries: &[Triplet<usize, usize, f64>], right: &[f64], mut solution: Vec<f64>) -> Option<Vec<f64>> {
    let times = |vector: &[f64]| {
        let mut out = vec![0.0; vector.len()];
        for entry in entries {
            out[entry.row] += entry.val * vector[entry.col];
            if entry.row != entry.col {
                out[entry.col] += entry.val * vector[entry.row];
            }
        }
        out
    };
    let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
    let enough = RESIDUAL * RESIDUAL * dot(right, right);
    let mut residual: Vec<f64> = right.iter().zip(times(&solution)).map(|(right, made)| right - made).collect();
    let mut direction = preconditioned(factor, &residual);
    let mut slope = dot(&residual, &direction);
    for _ in 0..REFINEMENTS {
        if dot(&residual, &residual) <= enough {
            return Some(solution);
        }
        let made = times(&direction);
        let step = slope / dot(&direction, &made);
        for ((solution, residual), (direction, made)) in solution.iter_mut().zip(&mut residual).zip(direction.iter().zip(&made)) {
            *solution += step * direction;
            *residual -= step * made;
        }
        let better = preconditioned(factor, &residual);
        let next = dot(&residual, &better);
        direction = better.iter().zip(&direction).map(|(better, old)| better + next / slope * old).collect();
        slope = next;
    }
    None
}

pub(super) fn heat_on(network: &Network, board: &Board, options: &ThermalOptions, stop: &Stop, cold: Option<DcResult>, shapes: &mut Shapes) -> Result<ThermalResult, XrayError> {
    let setup = &network.setup;
    let cold = match cold {
        Some(cold) => cold,
        None => network.solve(&|_, _| options.ambient_c, stop, shapes)?,
    };
    let plate = plate(board, setup, options, &cold);
    let cells = plate.grid.cells();
    let mut rise = vec![0.0; plate.planes * cells];
    let mut rounds = 0;
    let mut first = None;
    let mut cold = Some(cold);
    loop {
        stop.check()?;
        rounds += 1;
        let at = |layer: PcbLayerId, at: V2D| {
            let depth = plate.layers.iter().position(|&other| other == layer).unwrap_or(0);
            options.ambient_c + rise[plate.node(depth, plate.grid.cell_at(at))]
        };
        let dc = match cold.take() {
            Some(cold) => cold,
            None => network.solve(&at, stop, shapes)?,
        };
        let parts = network.heat_sources(board, &dc, options.part_heat);
        let heat = plate.deposit(network, setup, &dc, &parts);
        let (next, cooled) = plate.settle(&heat, &rise, options.ambient_c, &mut first)?;
        let moved = next.iter().zip(&rise).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max);
        rise = next;
        if moved >= SETTLED_KELVIN && rounds < ROUNDS {
            continue;
        }
        let mut peak = (0, 0.0);
        for depth in 0..plate.layers.len() {
            for cell in 0..cells {
                let value = rise[plate.node(depth, cell)];
                if value > peak.1 {
                    peak = (depth * cells + cell, value);
                }
            }
        }
        let hottest = plate.grid.centre(peak.0 % cells).to_v2();
        let layers = plate
            .layers
            .iter()
            .enumerate()
            .map(|(depth, layer)| ThermalLayer {
                layer: layer.name(),
                celsius: rise.iter().skip(plate.node(depth, 0)).zip(&plate.active).map(|(rise, active)| active.then_some((options.ambient_c + rise) as f32)).collect(),
            })
            .collect();
        return Ok(ThermalResult {
            x_edges: plate.grid.xs.iter().map(|&x| x as i32).collect(),
            y_edges: plate.grid.ys.iter().map(|&y| y as i32).collect(),
            layers,
            peak: HotSpot { celsius: options.ambient_c + peak.1, layer: plate.layers[peak.0 / cells].name(), at: [hottest.x, hottest.y] },
            heat_watts: heat.iter().sum(),
            part_watts: parts.iter().map(|(_, watts, _)| watts).sum(),
            heated_parts: parts.into_iter().map(|(part, _, _)| part).collect(),
            cooled_watts: cooled,
            rounds,
            airflow_m_per_s: setup.cooling.airflow_m_per_s,
            heatsinks: setup.parts.iter().filter(|thermal| thermal.heatsink_k_per_w.is_some()).map(|thermal| thermal.part.clone()).collect(),
            dc,
        });
    }
}
