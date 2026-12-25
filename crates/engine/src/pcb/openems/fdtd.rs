// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/openems/openems_fdtd_solver.cpp (RunCpuFdtd).

use std::ops::Range;
use std::time::Instant;

use rayon::prelude::*;

use super::grid::{Grid, PortCells};
use super::settings::GlobalSettings;

const CHUNK_STEPS: usize = 200;

type Field = [Vec<f32>; 3];

pub(super) struct FdtdOutput {
    pub port_voltage: Vec<f32>,
    pub port_current: Vec<f32>,
    pub steps_executed: usize,
    pub elapsed_ms: f64,
    pub final_energy_db: f64,
}

#[inline(always)]
fn advance(field: &mut [f32], decay: &[f32], gain: &[f32], curl: [&[f32]; 4], first: impl Fn(usize) -> f32, second: impl Fn(usize) -> f32) {
    let n = field.len();
    let (decay, gain, [a, b, c, d]) = (&decay[..n], &gain[..n], curl.map(|part| &part[..n]));
    for i in 0..n {
        field[i] = decay[i] * field[i] + gain[i] * ((a[i] - b[i]) * first(i) - (c[i] - d[i]) * second(i));
    }
}

fn update_h(grid: &Grid, [ex, ey, ez]: &Field, [hx, hy, hz]: &mut Field) {
    let (nx, plane, n) = (grid.x.count, grid.x.count * grid.y.count, grid.x.count - 1);
    let ix = &grid.x.inv[..n];
    let planes = (hx.par_chunks_mut(plane), hy.par_chunks_mut(plane), hz.par_chunks_mut(plane));
    planes.into_par_iter().enumerate().take(grid.z.count - 1).for_each(|(k, (hx, hy, hz))| {
        let iz = grid.z.inv[k];
        for j in 0..grid.y.count - 1 {
            let (iy, row, at) = (grid.y.inv[j], j * nx..j * nx + n, k * plane + j * nx);
            let (decay, gain) = (&grid.h_decay[at..at + n], &grid.h_gain[at..at + n]);
            let (ex0, ey0, ez0) = (&ex[at..at + n], &ey[at..at + n], &ez[at..at + n]);
            advance(&mut hx[row.clone()], decay, gain, [&ez[at + nx..], ez0, &ey[at + plane..], ey0], |_| iy, |_| iz);
            advance(&mut hy[row.clone()], decay, gain, [&ex[at + plane..], ex0, &ez[at + 1..], ez0], |_| iz, |i| ix[i]);
            advance(&mut hz[row], decay, gain, [&ey[at + 1..], ey0, &ex[at + nx..], ex0], |i| ix[i], |_| iy);
        }
    });
}

struct Faces {
    stride: usize,
    rows: Range<usize>,
    nx: usize,
    coeff: [f32; 2],
}

impl Faces {
    fn save(&self, field: &[f32]) -> [Vec<f32>; 2] {
        [self.stride, field.len() - 2 * self.stride].map(|at| field[at..at + self.stride].to_vec())
    }

    fn apply(&self, field: &mut [f32], saved: &[Vec<f32>; 2]) {
        let last = field.len() - self.stride;
        let (near, inside) = field.split_at_mut(self.stride);
        self.absorb(near, inside, &saved[0], self.coeff[0]);
        let (inside, far) = field.split_at_mut(last);
        self.absorb(far, &inside[last - self.stride..], &saved[1], self.coeff[1]);
    }

    fn absorb(&self, face: &mut [f32], inner: &[f32], saved: &[f32], coeff: f32) {
        for row in self.rows.clone() {
            let row = row * self.nx + 1..(row + 1) * self.nx - 1;
            for ((face, inner), saved) in face[row.clone()].iter_mut().zip(&inner[row.clone()]).zip(&saved[row]) {
                *face = saved + coeff * (inner - *face);
            }
        }
    }
}

fn update_e(grid: &Grid, [hx, hy, hz]: &Field, [ex, ey, ez]: &mut Field) {
    let (nx, ny, plane, n) = (grid.x.count, grid.y.count, grid.x.count * grid.y.count, grid.x.count - 1);
    let ix = &grid.x.inv_dual[1..n];
    let ends = grid.mur.map(|[_, _, coeff]| {
        let faces = Faces { stride: plane, rows: 1..ny - 1, nx, coeff };
        let saved = [faces.save(ex), faces.save(ey)];
        (faces, saved)
    });
    let planes = (ex.par_chunks_mut(plane), ey.par_chunks_mut(plane), ez.par_chunks_mut(plane));
    planes.into_par_iter().enumerate().take(grid.z.count - 1).for_each(|(k, (ex, ey, ez))| {
        let iz = grid.z.inv_dual[k];
        let mur = grid.mur.filter(|_| k > 0);
        let sides = mur.map(|[_, coeff, _]| {
            let faces = Faces { stride: nx, rows: 0..1, nx, coeff };
            let saved = [faces.save(ex), faces.save(ez)];
            (faces, saved)
        });
        for j in 0..ny - 1 {
            let (iy, start, at) = (grid.y.inv_dual[j], j * nx, k * plane + j * nx);
            let columns = [start + 1, start + nx - 2];
            let before = columns.map(|column| [ey[column], ez[column]]);
            if j > 0 && k > 0 {
                let curl = [&hz[at..], &hz[at - nx..], &hy[at..], &hy[at - plane..]];
                advance(&mut ex[start..start + n], &grid.e_decay[0][at..], &grid.e_gain[0][at..], curl, |_| iy, |_| iz);
            }
            let at = at + 1;
            if k > 0 {
                let curl = [&hx[at..], &hx[at - plane..], &hz[at..], &hz[at - 1..]];
                advance(&mut ey[start + 1..start + n], &grid.e_decay[1][at..], &grid.e_gain[1][at..], curl, |_| iz, |i| ix[i]);
            }
            if j > 0 {
                let curl = [&hy[at..], &hy[at - 1..], &hx[at..], &hx[at - nx..]];
                advance(&mut ez[start + 1..start + n], &grid.e_decay[2][at..], &grid.e_gain[2][at..], curl, |i| ix[i], |_| iy);
            }
            if let Some([coeff, _, _]) = mur
                && j > 0
            {
                for (((face, inner), before), coeff) in [start, start + nx - 1].into_iter().zip(columns).zip(before).zip(coeff) {
                    ey[face] = before[0] + coeff * (ey[inner] - ey[face]);
                    ez[face] = before[1] + coeff * (ez[inner] - ez[face]);
                }
            }
        }
        if let Some((faces, saved)) = sides {
            faces.apply(ex, &saved[0]);
            faces.apply(ez, &saved[1]);
        }
    });
    if let Some((faces, saved)) = ends {
        faces.apply(ex, &saved[0]);
        faces.apply(ey, &saved[1]);
    }
}

fn drive(grid: &Grid, port: &PortCells, source: f32, ez: &mut [f32]) {
    let density = source / (port.impedance_ohm * port.area_m2);
    for k in port.k.0..port.k.1 {
        for j in port.j.0..=port.j.1 {
            for at in grid.index(port.i.0, j, k)..=grid.index(port.i.1, j, k) {
                ez[at] -= grid.e_gain[2][at] * density;
            }
        }
    }
}

fn voltage(grid: &Grid, port: &PortCells, ez: &[f32]) -> f32 {
    let mut sum = 0.0;
    for j in port.j.0..=port.j.1 {
        for i in port.i.0..=port.i.1 {
            sum += (port.k.0..port.k.1).fold(0.0, |column, k| column - ez[grid.index(i, j, k)] * grid.z.cell[k]);
        }
    }
    sum * port.inv_cell_count_xy
}

fn current(grid: &Grid, port: &PortCells, [hx, hy, _]: &Field) -> f32 {
    let k = usize::midpoint(port.k.0, port.k.1);
    let (before_j, last_j) = (port.j.0 - 1, port.j.1.min(grid.y.count - 2));
    let (before_i, last_i) = (port.i.0 - 1, port.i.1.min(grid.x.count - 2));
    let mut sum = 0.0;
    for i in port.i.0..=port.i.1 {
        let width = 1.0 / grid.x.inv_dual[i];
        sum += hx[grid.index(i, before_j, k)] * width;
        sum -= hx[grid.index(i, last_j, k)] * width;
    }
    for j in port.j.0..=port.j.1 {
        let width = 1.0 / grid.y.inv_dual[j];
        sum += hy[grid.index(last_i, j, k)] * width;
        sum -= hy[grid.index(before_i, j, k)] * width;
    }
    sum
}

fn energy([ex, ey, ez]: &Field) -> f64 {
    let square = |value: &f32| f64::from(*value) * f64::from(*value);
    ex.iter().zip(ey).zip(ez).fold(0.0, |sum, ((x, y), z)| sum + (square(x) + square(y) + square(z)))
}

pub(super) fn run_cpu_fdtd(grid: &Grid, settings: &GlobalSettings, driven: usize) -> FdtdOutput {
    let started = Instant::now();
    let max_steps = grid.source_wave.len();
    let (mut e, mut h): (Field, Field) = (std::array::from_fn(|_| vec![0.0; grid.total()]), std::array::from_fn(|_| vec![0.0; grid.total()]));
    let mut out = FdtdOutput { port_voltage: Vec::new(), port_current: Vec::new(), steps_executed: 0, elapsed_ms: 0.0, final_energy_db: 0.0 };
    let mut peak = 0.0;
    for (step, &source) in grid.source_wave.iter().enumerate() {
        update_h(grid, &e, &mut h);
        update_e(grid, &h, &mut e);
        for (index, port) in grid.ports.iter().enumerate() {
            if index == driven && source != 0.0 {
                drive(grid, port, source, &mut e[2]);
            }
            out.port_voltage.push(voltage(grid, port, &e[2]));
            out.port_current.push(current(grid, port, &h));
        }
        out.steps_executed = step + 1;
        if out.steps_executed % CHUNK_STEPS == 0 || out.steps_executed == max_steps {
            let energy = energy(&e);
            peak = energy.max(peak);
            let energy_db = if peak > 1e-30 && energy > 1e-30 { 10.0 * (energy / peak).log10() } else { 0.0 };
            out.final_energy_db = f64::from(energy_db as f32);
            if out.steps_executed >= (max_steps / 2).min(600) && peak > 1e-20 && energy_db <= settings.end_criteria_db {
                break;
            }
        }
    }
    out.elapsed_ms = started.elapsed().as_secs_f64() * 1e3;
    out
}
