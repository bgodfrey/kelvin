use faer::linalg::solvers::Solve;
use faer::sparse::linalg::solvers::Llt;
use faer::sparse::{SparseColMat, Triplet};
use serde::{Deserialize, Serialize};

use crate::pcb::board::Board;
use crate::pcb::board_outline::board_polygon_outlines;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::pad::PadAttrib;
use crate::pcb::track::BoardTrack;

use super::copper::all_copper;
use super::grid::{Grid, graded_edges};
use super::network::{DcResult, Network, PadPlace};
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
}

const HOT_SHARE: f64 = 0.95;
const HOT_MARGIN_IU: f64 = 3e6;

fn hot_bands(dc: &DcResult) -> (Vec<(f64, f64)>, Vec<(f64, f64)>) {
    let mut found = Vec::new();
    for field in &dc.layers {
        for (corners, &watts) in field.triangles.iter().zip(&field.watts) {
            let [a, b, c] = corners.map(|index| field.points[index as usize].map(f64::from));
            let area = ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])).abs();
            if watts > 0.0 && area > 0.0 {
                let span = |axis: usize| (a[axis].min(b[axis]).min(c[axis]) - HOT_MARGIN_IU, a[axis].max(b[axis]).max(c[axis]) + HOT_MARGIN_IU);
                found.push((watts / area, watts, span(0), span(1)));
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
    let copper: Vec<_> = layers.iter().map(|&layer| all_copper(board, layer, error)).collect();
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
            let (width, height) = grid.size(cell);
            (width * 1e-9) * (height * 1e-9)
        })
        .collect();
    let mut down: Vec<Vec<f64>> = (0..planes - 1).map(|plane| areas.iter().map(|area| options.board_w_per_mk * area / slab(plane)).collect()).collect();
    let plating = setup.copper.via_plating_mm * 1e-3;
    let depth = |layer| layers.iter().position(|&other| other == layer);
    let mut barrel = |at: (i32, i32), drill: i32, first: usize, last: usize| {
        let index = grid.cell_at(f64::from(at.0), f64::from(at.1));
        let section = std::f64::consts::PI * plating * (f64::from(drill) * 1e-9 + plating);
        for pair in first * per_gap..last * per_gap {
            down[pair][index] += COPPER_W_PER_MK * section / slab(pair);
        }
    };
    for item in board.tracks.iter() {
        let BoardTrack::Via(via) = item else { continue };
        if let (Some(a), Some(b)) = (depth(via.padstack.drill.start), depth(via.padstack.drill.end)) {
            barrel((via.pos.x, via.pos.y), via.padstack.drill.size.x, a.min(b), a.max(b));
        }
    }
    for pad in board.footprints.iter().flat_map(|footprint| footprint.pads.iter()) {
        if pad.attribute == PadAttrib::Pth && pad.padstack.drill.size.x > 0 {
            barrel((pad.pos.x, pad.pos.y), pad.padstack.drill.size.x, 0, layers.len() - 1);
        }
    }
    Plate { grid, areas, layers, active, sheet, down, span_m: width.min(height) * 1e-9, side_m: (width + height) / 2.0 * 1e-9, per_gap, planes, lying_flat: options.lying_flat }
}

impl Plate {
    fn node(&self, layer: usize, cell: usize) -> usize {
        layer * self.per_gap * self.grid.cells() + cell
    }

    fn deposit(&self, network: &Network, dc: &DcResult, parts: &[(String, f64, Vec<PadPlace>)]) -> Vec<f64> {
        let mut heat = vec![0.0; self.planes * self.grid.cells()];
        let depth = |layer: PcbLayerId| self.layers.iter().position(|&other| other == layer).unwrap_or(0);
        for field in &dc.layers {
            let layer = depth(field.layer_id);
            for (corners, &watts) in field.triangles.iter().zip(&field.watts) {
                let at = corners.map(|index| {
                    let [x, y] = field.points[index as usize];
                    (f64::from(x), f64::from(y))
                });
                self.spread(&mut heat[self.node(layer, 0)..][..self.grid.cells()], at, watts);
            }
        }
        for via in &dc.vias {
            let cell = self.grid.cell_at(f64::from(via.at[0]), f64::from(via.at[1]));
            for layer in 0..self.layers.len() {
                heat[self.node(layer, cell)] += via.watts / self.layers.len() as f64;
            }
        }
        let links = network.link_places();
        let series = links.iter().zip(&dc.link_watts).map(|((_, places), (_, watts))| (places, *watts));
        for (places, watts) in series.chain(parts.iter().map(|(_, watts, places)| (places, *watts))) {
            for place in places {
                let side = f64::from(place.size.x.min(place.size.y)) / 2.0;
                let (x, y) = (f64::from(place.at.x), f64::from(place.at.y));
                let under = &mut heat[self.node(depth(place.layer), 0)..][..self.grid.cells()];
                for (dx, dy) in [(-side, -side), (side, -side), (-side, side), (side, side)] {
                    under[self.grid.cell_at(x + dx / 2.0, y + dy / 2.0)] += watts / places.len() as f64 / 4.0;
                }
            }
        }
        heat
    }

    fn spread(&self, heat: &mut [f64], at: [(f64, f64); 3], watts: f64) {
        let [a, b, c] = at;
        let longest = [(a, b), (b, c), (c, a)].iter().map(|(p, q)| (p.0 - q.0).hypot(p.1 - q.1)).fold(0.0, f64::max);
        let (width, height) = self.grid.size(self.grid.cell_at((a.0 + b.0 + c.0) / 3.0, (a.1 + b.1 + c.1) / 3.0));
        if longest <= width.min(height) {
            heat[self.grid.cell_at((a.0 + b.0 + c.0) / 3.0, (a.1 + b.1 + c.1) / 3.0)] += watts;
            return;
        }
        let middle = |p: (f64, f64), q: (f64, f64)| ((p.0 + q.0) / 2.0, (p.1 + q.1) / 2.0);
        let (ab, bc, ca) = (middle(a, b), middle(b, c), middle(c, a));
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
        let (sum, area) = (0..cells)
            .filter(|&cell| self.active[cell])
            .fold((0.0, 0.0), |(sum, area), cell| (sum + rise[plane * cells + cell] * self.areas[cell], area + self.areas[cell]));
        let mean = (sum / f64::max(area, 1e-12)).max(0.1);
        let (factor, length) = match (self.lying_flat, top) {
            (false, _) => (VERTICAL_FACE, self.span_m),
            (true, true) => (FACE_UP, self.side_m),
            (true, false) => (FACE_DOWN, self.side_m),
        };
        factor * (mean / length).powf(0.25)
    }

    fn settle(&self, heat: &[f64], rise: &[f64], ambient_c: f64, first: &mut Option<Cooling>) -> Result<(Vec<f64>, f64), XrayError> {
        let cells = self.grid.cells();
        let count = self.planes * cells;
        let columns = self.grid.columns();
        let heated = |cell: usize| (0..self.planes).any(|plane| heat[plane * cells + cell] > 0.0);
        let active: Vec<bool> = (0..cells).map(|cell| self.active[cell] || heated(cell)).collect();
        let mut local = vec![usize::MAX; count];
        let mut size = 0;
        for (node, slot) in local.iter_mut().enumerate() {
            if active[node % cells] {
                *slot = size;
                size += 1;
            }
        }
        let mut entries = Vec::new();
        let mut right = vec![0.0; size];
        let mut air = vec![0.0; count];
        let join = |entries: &mut Vec<Triplet<usize, usize, f64>>, a: usize, b: usize, conductance: f64| {
            entries.push(Triplet::new(a, a, conductance));
            entries.push(Triplet::new(b, b, conductance));
            entries.push(Triplet::new(a.max(b), a.min(b), -conductance));
        };
        let faces = [(0, true), (self.planes - 1, false)].map(|(plane, top)| (plane, self.convection(rise, plane, top)));
        for layer in 0..self.planes {
            for cell in 0..cells {
                let node = layer * cells + cell;
                let here = local[node];
                if here == usize::MAX {
                    continue;
                }
                right[here] = heat[node];
                let (width, height) = self.grid.size(cell);
                let right_of = (cell % columns + 1 < columns).then(|| (cell + 1, true));
                let under = (cell + columns < cells).then(|| (cell + columns, false));
                for (other, sideways) in [right_of, under].into_iter().flatten() {
                    let there = local[layer * cells + other];
                    if there != usize::MAX {
                        let (next_width, next_height) = self.grid.size(other);
                        let (along, next_along, across) = if sideways { (width, next_width, height) } else { (height, next_height, width) };
                        let (a, b) = (self.sheet[layer][cell], self.sheet[layer][other]);
                        join(&mut entries, here, there, across / (along / (2.0 * a) + next_along / (2.0 * b)));
                    }
                }
                if layer + 1 < self.planes {
                    join(&mut entries, here, local[node + cells], self.down[layer][cell]);
                }
                for &(face, convection) in &faces {
                    if face == layer {
                        air[node] += (convection + self.radiation(rise[node], ambient_c)) * self.areas[cell];
                    }
                }
                entries.push(Triplet::new(here, here, air[node]));
            }
        }
        let start = (0..count).filter(|&node| local[node] != usize::MAX).map(|node| rise[node]).collect();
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
        let mut out = vec![0.0; count];
        let mut cooled = 0.0;
        for node in 0..count {
            if local[node] != usize::MAX {
                out[node] = solution[local[node]];
                cooled += air[node] * out[node];
            }
        }
        Ok((out, cooled))
    }
}

pub fn solve_thermal(board: &Board, setup: &Setup, options: &ThermalOptions) -> Result<ThermalResult, XrayError> {
    let stop = Stop::default();
    heat_on(&Network::build(board, setup, &stop, None)?, board, options, &stop)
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
        for row in 0..solution.len() {
            solution[row] += step * direction[row];
            residual[row] -= step * made[row];
        }
        let better = preconditioned(factor, &residual);
        let next = dot(&residual, &better);
        direction = better.iter().zip(&direction).map(|(better, old)| better + next / slope * old).collect();
        slope = next;
    }
    None
}

pub(super) fn heat_on(network: &Network, board: &Board, options: &ThermalOptions, stop: &Stop) -> Result<ThermalResult, XrayError> {
    let setup = &network.setup;
    let cold = network.solve(&|_, _, _| options.ambient_c, stop)?;
    let plate = plate(board, setup, options, &cold);
    let cells = plate.grid.cells();
    let mut rise = vec![0.0; plate.planes * cells];
    let mut rounds = 0;
    let mut first = None;
    loop {
        stop.check()?;
        rounds += 1;
        let at = |layer: PcbLayerId, x: f64, y: f64| {
            let depth = plate.layers.iter().position(|&other| other == layer).unwrap_or(0);
            options.ambient_c + rise[plate.node(depth, plate.grid.cell_at(x, y))]
        };
        let dc = network.solve(&at, stop)?;
        let parts = if options.part_heat { network.part_heat(&dc) } else { Vec::new() };
        let heat = plate.deposit(network, &dc, &parts);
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
        let (x, y) = plate.grid.centre(peak.0 % cells);
        let layers = plate
            .layers
            .iter()
            .enumerate()
            .map(|(depth, layer)| ThermalLayer {
                layer: layer.name(),
                celsius: (0..cells).map(|cell| plate.active[cell].then(|| (options.ambient_c + rise[plate.node(depth, cell)]) as f32)).collect(),
            })
            .collect();
        return Ok(ThermalResult {
            x_edges: plate.grid.xs.iter().map(|&x| x as i32).collect(),
            y_edges: plate.grid.ys.iter().map(|&y| y as i32).collect(),
            layers,
            peak: HotSpot { celsius: options.ambient_c + peak.1, layer: plate.layers[peak.0 / cells].name(), at: [x as i32, y as i32] },
            heat_watts: heat.iter().sum(),
            part_watts: parts.iter().map(|(_, watts, _)| watts).sum(),
            heated_parts: parts.into_iter().map(|(part, _, _)| part).collect(),
            cooled_watts: cooled,
            rounds,
            dc,
        });
    }
}
