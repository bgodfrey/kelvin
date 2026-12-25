// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/openems/openems_fdtd_solver.cpp (BuildFdtdGrid).

use std::collections::HashSet;
use std::f64::consts::PI;
use std::ops::Range;

use rayon::prelude::*;

use super::settings::{BoundaryType, ExcitationType, GlobalSettings};
use super::{BoardEmModel, CopperPad, CopperPoly, CopperSegment, CopperVia, Point};
use crate::pcb::layer::{B_CU, F_CU, PcbLayerId};

const C0: f64 = 299792458.0;
const MU0: f64 = 4.0 * PI * 1e-7;
const EPS0: f64 = 1.0 / (MU0 * C0 * C0);
const ETA0: f64 = 376.730313668;
const PML_THICKNESS: usize = 8;

pub(super) struct Axis {
    pub count: usize,
    pub cell: Vec<f32>,
    pub inv: Vec<f32>,
    pub inv_dual: Vec<f32>,
    smallest: f64,
}

impl Axis {
    fn new(lines_mm: &[f64]) -> Axis {
        let count = lines_mm.len();
        let sizes: Vec<f64> = (0..count)
            .map(|index| index.min(count - 2))
            .map(|index| ((lines_mm[index + 1] - lines_mm[index]) * 1e-3).max(1e-6))
            .collect();
        let cell: Vec<f32> = sizes.iter().map(|size| *size as f32).collect();
        let inv_dual = (0..count)
            .map(|index| if index > 0 && index + 1 < count { 0.5 * f64::from(cell[index - 1] + cell[index]) } else { f64::from(cell[index]) })
            .map(|size| (1.0 / size) as f32)
            .collect();
        let inv = sizes.iter().map(|size| (1.0 / size) as f32).collect();
        Axis { count, cell, inv, inv_dual, smallest: sizes.iter().copied().fold(1e9, f64::min) }
    }

    pub fn dual(&self, index: usize) -> f64 {
        1.0 / f64::from(self.inv_dual[index])
    }

    fn mur(&self, time_step: f64) -> [f32; 2] {
        [self.cell[0], self.cell[self.count - 2]].map(|size| ((C0 * time_step - f64::from(size)) / (C0 * time_step + f64::from(size))) as f32)
    }

    fn pml_factor(&self, index: usize) -> f64 {
        let distance = index.min(self.count - 1 - index);
        if distance >= PML_THICKNESS {
            return 0.0;
        }
        let u = (PML_THICKNESS - distance) as f64 / PML_THICKNESS as f64;
        u * u * u
    }
}

pub(super) struct PortCells {
    pub i: (usize, usize),
    pub j: (usize, usize),
    pub k: (usize, usize),
    pub impedance_ohm: f32,
    pub area_m2: f32,
    pub inv_cell_count_xy: f32,
}

pub(super) struct Grid {
    pub x: Axis,
    pub y: Axis,
    pub z: Axis,
    pub dt: f32,
    pub field_slice_z_mm: f64,
    pub mur: Option<[[f32; 2]; 3]>,
    pub e_decay: [Vec<f32>; 3],
    pub e_gain: [Vec<f32>; 3],
    pub h_decay: Vec<f32>,
    pub h_gain: Vec<f32>,
    pub ports: Vec<PortCells>,
    pub source_wave: Vec<f32>,
}

impl Grid {
    pub fn total(&self) -> usize {
        self.x.count * self.y.count * self.z.count
    }

    pub fn index(&self, i: usize, j: usize, k: usize) -> usize {
        (k * self.y.count + j) * self.x.count + i
    }
}

fn nearest_index(lines: &[f64], at: f64) -> usize {
    match lines.partition_point(|line| *line < at) {
        0 => 0,
        after if after == lines.len() => after - 1,
        after if (lines[after] - at).abs() < (lines[after - 1] - at).abs() => after,
        after => after - 1,
    }
}

fn inner_span(lines: &[f64], min: f64, max: f64) -> Range<usize> {
    let from = lines.partition_point(|line| *line < min).max(1);
    from..lines.partition_point(|line| *line <= max).min(lines.len() - 1).max(from)
}

fn point_to_segment_distance_sq((px, py): Point, (x0, y0): Point, (x1, y1): Point) -> f64 {
    let (vx, vy, wx, wy) = (x1 - x0, y1 - y0, px - x0, py - y0);
    let c1 = vx * wx + vy * wy;
    if c1 <= 0.0 {
        return wx * wx + wy * wy;
    }
    let c2 = vx * vx + vy * vy;
    let (dx, dy) = if c2 <= c1 { (px - x1, py - y1) } else { (px - (x0 + c1 / c2 * vx), py - (y0 + c1 / c2 * vy)) };
    dx * dx + dy * dy
}

fn polygon_crossings(y: f64, vertices: &[Point]) -> Vec<f64> {
    let previous = vertices.iter().cycle().skip(vertices.len() - 1);
    let mut crossings: Vec<f64> = vertices
        .iter()
        .zip(previous)
        .filter(|((_, yi), (_, yj))| (*yi > y) != (*yj > y))
        .map(|((xi, yi), (xj, yj))| (xj - xi) * (y - yi) / (yj - yi + 1e-18) + xi)
        .collect();
    crossings.sort_by(f64::total_cmp);
    crossings
}

struct Raster<'m> {
    model: &'m BoardEmModel,
    x: &'m [f64],
    y: &'m [f64],
    z: &'m [f64],
    eps_xy: Vec<f32>,
    eps_z: Vec<f32>,
    sig_xy: Vec<f32>,
    sig_z: Vec<f32>,
    pec: [Vec<bool>; 3],
    copper: HashSet<PcbLayerId>,
}

impl Raster<'_> {
    fn index(&self, i: usize, j: usize, k: usize) -> usize {
        (k * self.y.len() + j) * self.x.len() + i
    }

    fn layer_index(&self, layer: PcbLayerId) -> usize {
        nearest_index(self.z, self.model.copper_layer_z_mid_mm(layer))
    }

    fn metal(&mut self, i: usize, j: usize, k: usize) {
        if (1..self.z.len() - 1).contains(&k) {
            let at = self.index(i, j, k);
            self.pec[0][at] = true;
            self.pec[1][at] = true;
        }
    }

    fn dielectrics(&mut self, center_hz: f64) {
        let (model, min, max) = (self.model, self.model.min_mm, self.model.max_mm);
        let within = |lines: &[f64], min: f64, max: f64| lines.partition_point(|line| *line < min - 0.5)..lines.partition_point(|line| *line <= max + 0.5);
        let (columns, rows) = (within(self.x, min.0, max.0), within(self.y, min.1, max.1));
        for layer in model.dielectrics() {
            let epsilon = layer.epsilon_r.max(1.0) as f32;
            let kappa = (2.0 * PI * center_hz * EPS0 * layer.epsilon_r * layer.loss_tangent) as f32;
            for k in 0..self.z.len() {
                let node = self.z[k];
                let middle = self.z.get(k + 1).map_or(node, |next| 0.5 * (node + next));
                let in_xy = node >= layer.z_bottom_mm - 1e-4 && node <= layer.z_top_mm + 1e-4;
                let in_z = middle >= layer.z_bottom_mm && middle <= layer.z_top_mm;
                let on_boundary = (node - layer.z_bottom_mm).abs() < 0.04 || (node - layer.z_top_mm).abs() < 0.04;
                let (epsilon_xy, sigma_xy) = if on_boundary { (0.5 * (1.0 + epsilon), 0.5 * kappa) } else { (epsilon, kappa) };
                for j in rows.clone() {
                    let row = self.index(columns.start, j, k)..self.index(columns.end, j, k);
                    if in_xy {
                        self.eps_xy[row.clone()].iter_mut().for_each(|value| *value = value.max(epsilon_xy));
                        self.sig_xy[row.clone()].iter_mut().for_each(|value| *value = value.max(sigma_xy));
                    }
                    if in_z {
                        self.eps_z[row.clone()].fill(epsilon);
                        self.sig_z[row].fill(kappa);
                    }
                }
            }
        }
    }

    fn segment(&mut self, segment: &CopperSegment) {
        self.copper.insert(segment.layer);
        let (start, end, half) = (segment.start, segment.end, segment.width_mm * 0.5);
        let k = self.layer_index(segment.layer);
        let columns = inner_span(self.x, start.0.min(end.0) - half - 0.5, start.0.max(end.0) + half + 0.5);
        for j in inner_span(self.y, start.1.min(end.1) - half - 0.5, start.1.max(end.1) + half + 0.5) {
            for i in columns.clone() {
                let (x, y) = (0.5 * (self.x[i] + self.x[i + 1]), 0.5 * (self.y[j] + self.y[j + 1]));
                let at = self.index(i, j, k);
                self.pec[0][at] |= point_to_segment_distance_sq((x, self.y[j]), start, end) <= half * half;
                self.pec[1][at] |= point_to_segment_distance_sq((self.x[i], y), start, end) <= half * half;
            }
        }
    }

    fn pad(&mut self, pad: &CopperPad) {
        self.copper.insert(pad.layer);
        let ((x, y), (half_x, half_y)) = (pad.pos, (pad.size_mm.0 * 0.5, pad.size_mm.1 * 0.5));
        let radius = half_x.max(half_y);
        let k = self.layer_index(pad.layer);
        let columns = inner_span(self.x, x - radius - 1.0, x + radius + 1.0);
        for j in inner_span(self.y, y - radius - 1.0, y + radius + 1.0) {
            for i in columns.clone() {
                let (dx, dy) = (self.x[i] - x, self.y[j] - y);
                if if pad.is_round { dx * dx + dy * dy <= radius * radius } else { dx.abs() <= half_x && dy.abs() <= half_y } {
                    self.metal(i, j, k);
                }
            }
        }
        if pad.is_through {
            self.barrel(nearest_index(self.x, x), nearest_index(self.y, y), self.layer_index(B_CU), self.layer_index(F_CU));
        }
    }

    fn barrel(&mut self, i: usize, j: usize, from: usize, to: usize) {
        for k in from.min(to)..from.max(to) {
            let at = self.index(i, j, k);
            self.pec[2][at] = true;
        }
    }

    fn polygon(&mut self, poly: &CopperPoly) {
        self.copper.insert(poly.layer);
        let k = self.layer_index(poly.layer);
        let range = |pick: fn(&Point) -> f64| {
            let values = poly.vertices_mm.iter().map(pick);
            values.fold((1e9, -1e9), |(min, max): (f64, f64), value| (min.min(value), max.max(value)))
        };
        let ((min_x, max_x), (min_y, max_y)) = (range(|vertex| vertex.0), range(|vertex| vertex.1));
        let columns = inner_span(self.x, min_x - 0.1, max_x + 0.1);
        for j in inner_span(self.y, min_y - 0.1, max_y + 0.1) {
            let crossings = polygon_crossings(self.y[j], &poly.vertices_mm);
            for i in columns.clone() {
                let left = crossings.partition_point(|crossing| *crossing <= self.x[i]);
                if (crossings.len() - left) % 2 == 1 {
                    self.metal(i, j, k);
                }
            }
        }
    }

    fn via(&mut self, via: &CopperVia) {
        let (bottom, top) = (self.layer_index(via.bottom_layer), self.layer_index(via.top_layer));
        let ((x, y), radius) = (via.pos, 0.5 * via.diameter_mm);
        let columns = inner_span(self.x, x - radius - 1.0, x + radius + 1.0);
        for j in inner_span(self.y, y - radius - 1.0, y + radius + 1.0) {
            for i in columns.clone() {
                let (dx, dy) = (self.x[i] - x, self.y[j] - y);
                if dx * dx + dy * dy <= radius * radius {
                    self.metal(i, j, bottom);
                    self.metal(i, j, top);
                    self.barrel(i, j, bottom, top);
                }
            }
        }
    }

    fn reference_planes(&mut self) {
        let model = self.model;
        for port in &model.ports {
            if !self.copper.insert(port.reference_layer) {
                continue;
            }
            let k = self.layer_index(port.reference_layer);
            let columns = inner_span(self.x, model.min_mm.0 - 0.5, model.max_mm.0 + 0.5);
            for j in inner_span(self.y, model.min_mm.1 - 0.5, model.max_mm.1 + 0.5) {
                columns.clone().for_each(|i| self.metal(i, j, k));
            }
        }
    }

    fn ports(&mut self, x: &Axis, y: &Axis, z: &Axis) -> Vec<PortCells> {
        let model = self.model;
        let mut cells = Vec::new();
        for port in &model.ports {
            let span = |lines: &[f64], center: f64, size: f64| {
                let (from, to) = (nearest_index(lines, center - 0.5 * size), nearest_index(lines, center + 0.5 * size));
                (from.clamp(2, lines.len() - 3), from.max(to).clamp(2, lines.len() - 3))
            };
            let (i, j) = (span(self.x, port.x_mm, port.width_mm), span(self.y, port.y_mm, port.length_mm));
            let (signal, reference) = (self.layer_index(port.signal_layer), self.layer_index(port.reference_layer));
            let bottom = signal.min(reference).clamp(1, z.count - 3);
            let k = (bottom, signal.max(reference).max(bottom + 1).clamp(2, z.count - 2));
            let width: f64 = (i.0..=i.1).map(|i| x.dual(i)).sum();
            let length: f64 = (j.0..=j.1).map(|j| y.dual(j)).sum();
            let height: f64 = z.cell[k.0..k.1].iter().map(|size| f64::from(*size)).sum();
            let area = (width * length).max(1e-12);
            let impedance = port.impedance_ohm.max(1.0);
            let sigma = (height / (impedance * area)) as f32;
            for j in j.0..=j.1 {
                for i in i.0..=i.1 {
                    for k in k.0..k.1 {
                        let at = self.index(i, j, k);
                        self.pec[2][at] = false;
                        self.sig_z[at] += sigma;
                    }
                    self.metal(i, j, k.0);
                    self.metal(i, j, k.1);
                }
            }
            let count = (i.1 - i.0 + 1) * (j.1 - j.0 + 1);
            cells.push(PortCells { i, j, k, impedance_ohm: impedance as f32, area_m2: area as f32, inv_cell_count_xy: 1.0 / count as f32 });
        }
        cells
    }

    fn field_slice(&self, ports: &[PortCells]) -> usize {
        let active = self.model.ports.iter().zip(ports).filter(|(port, _)| port.active).last();
        let index = active.map_or_else(|| self.layer_index(F_CU), |(port, cells)| cells.k.0.max(self.layer_index(port.signal_layer).saturating_sub(1)));
        index.clamp(1, self.z.len() - 2)
    }
}

fn source_wave(settings: &GlobalSettings, dt: f64) -> Vec<f32> {
    let (start, stop) = (settings.f_start_ghz * 1e9, settings.f_stop_ghz * 1e9);
    let center = 0.5 * (start + stop);
    let half_band = (0.5 * (stop - start)).max(0.1e9);
    let bell = |step: i32, delay: f64, tau: f64| {
        let argument = (f64::from(step) * dt - delay) / tau;
        (-argument * argument).exp()
    };
    let value = |step: i32| {
        let t = f64::from(step) * dt;
        match settings.excitation() {
            ExcitationType::GaussianPulse => {
                let baseband = start <= 0.15 * stop;
                let tau = if baseband { 0.42 / stop } else { 0.85 / (PI * half_band) };
                let envelope = bell(step, 3.5 * tau, tau);
                if baseband { envelope } else { envelope * (2.0 * PI * center * (t - 3.5 * tau)).cos() }
            }
            ExcitationType::Sinusoidal => (t / (2.0 / center.max(1e8))).min(1.0) * (2.0 * PI * center * t).sin(),
            ExcitationType::Dirac => {
                let tau = 0.25 / stop.max(1e9);
                bell(step, 4.0 * tau, tau)
            }
        }
    };
    (0..settings.max_timesteps).map(|step| value(step) as f32).collect()
}

fn collect<const N: usize>(total: usize, value: impl Fn(usize) -> [f32; N] + Sync + Send) -> [Vec<f32>; N] {
    let mut out: [Vec<f32>; N] = std::array::from_fn(|_| Vec::new());
    let values: Vec<[f32; N]> = (0..total).into_par_iter().map(value).collect();
    out.iter_mut().enumerate().for_each(|(part, out)| *out = values.par_iter().map(|value| value[part]).collect());
    out
}

pub(super) fn build_fdtd_grid(model: &BoardEmModel, settings: &GlobalSettings) -> Grid {
    let mesh = &model.mesh;
    let [x, y, z] = [&mesh.x_lines_mm, &mesh.y_lines_mm, &mesh.z_lines_mm].map(|lines| Axis::new(lines));
    let total = mesh.total_cells();
    let inverse_square = |axis: &Axis| 1.0 / (axis.smallest * axis.smallest);
    let stable = 0.95 / (C0 * (inverse_square(&x) + inverse_square(&y) + inverse_square(&z)).sqrt());
    let mut raster = Raster {
        model,
        x: &mesh.x_lines_mm,
        y: &mesh.y_lines_mm,
        z: &mesh.z_lines_mm,
        eps_xy: vec![1.0; total],
        eps_z: vec![1.0; total],
        sig_xy: vec![0.0; total],
        sig_z: vec![0.0; total],
        pec: std::array::from_fn(|_| vec![false; total]),
        copper: HashSet::new(),
    };
    raster.dielectrics(0.5 * (settings.f_start_ghz + settings.f_stop_ghz) * 1e9);
    model.segments.iter().for_each(|segment| raster.segment(segment));
    model.pads.iter().for_each(|pad| raster.pad(pad));
    model.polygons.iter().for_each(|poly| raster.polygon(poly));
    model.vias.iter().for_each(|via| raster.via(via));
    raster.reference_planes();
    let ports = raster.ports(&x, &y, &z);
    let field_slice_z_mm = mesh.z_lines_mm[raster.field_slice(&ports)];

    let boundary = settings.boundary();
    let average = (x.smallest + y.smallest + z.smallest) / 3.0;
    let max_sigma = 2.6 / (ETA0 * average.max(1e-4) * PML_THICKNESS as f64);
    let dt = f64::from(stable as f32);
    let place = |at: usize| {
        let (i, j, k) = (at % x.count, at / x.count % y.count, at / x.count / y.count);
        let outer = [(i, &x), (j, &y), (k, &z)].iter().any(|(index, axis)| *index == 0 || *index == axis.count - 1);
        let sigma = if boundary == BoundaryType::Pml8 { max_sigma * (x.pml_factor(i) + y.pml_factor(j) + z.pml_factor(k)).min(1.5) } else { 0.0 };
        (outer, sigma)
    };
    let electric = |epsilon: &[f32], conductivity: &[f32], metal: &[bool]| {
        collect(total, |at| {
            let (outer, pml_sigma) = place(at);
            if metal[at] || (outer && boundary == BoundaryType::Pec) {
                return [0.0, 0.0];
            }
            let epsilon_rel = f64::from(epsilon[at]);
            let eps = EPS0 * epsilon_rel;
            let alpha = ((f64::from(conductivity[at]) + pml_sigma * epsilon_rel) * dt) / (2.0 * eps);
            [((1.0 - alpha) / (1.0 + alpha)) as f32, ((dt / eps) / (1.0 + alpha)) as f32]
        })
    };
    let [decay_x, gain_x] = electric(&raster.eps_xy, &raster.sig_xy, &raster.pec[0]);
    let [decay_y, gain_y] = electric(&raster.eps_xy, &raster.sig_xy, &raster.pec[1]);
    let [decay_z, gain_z] = electric(&raster.eps_z, &raster.sig_z, &raster.pec[2]);
    let [h_decay, h_gain] = collect(total, |at| {
        let (outer, pml_sigma) = place(at);
        if outer && boundary == BoundaryType::Pmc {
            return [0.0, 0.0];
        }
        let alpha = (pml_sigma * (MU0 / EPS0) * dt) / (2.0 * MU0);
        [((1.0 - alpha) / (1.0 + alpha)) as f32, -((dt / MU0) / (1.0 + alpha)) as f32]
    });
    let mur = matches!(boundary, BoundaryType::Mur | BoundaryType::Pml8).then(|| [x.mur(stable), y.mur(stable), z.mur(stable)]);
    let source_wave = source_wave(settings, dt);
    Grid { x, y, z, dt: stable as f32, field_slice_z_mm, mur, e_decay: [decay_x, decay_y, decay_z], e_gain: [gain_x, gain_y, gain_z], h_decay, h_gain, ports, source_wave }
}
