// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/openems/openems_fdtd_solver.cpp (RunFdtdSimulation,
// AccumulateDriveColumnDFT).

use std::f64::consts::PI;

use rayon::prelude::*;

use super::BoardEmModel;
use super::fdtd::{FdtdOutput, run_cpu_fdtd};
use super::grid::{Grid, build_fdtd_grid};
use super::settings::{ComputeBackend, GlobalSettings};

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Complex {
    pub re: f64,
    pub im: f64,
}

impl Complex {
    pub fn abs(self) -> f64 {
        self.re.hypot(self.im)
    }

    pub fn arg(self) -> f64 {
        self.im.atan2(self.re)
    }

    fn plus_scaled(self, other: Complex, factor: f64) -> Complex {
        Complex { re: self.re + factor * other.re, im: self.im + factor * other.im }
    }

    fn times(self, other: Complex) -> Complex {
        Complex { re: self.re * other.re - self.im * other.im, im: self.re * other.im + self.im * other.re }
    }

    pub fn over(self, other: Complex) -> Complex {
        let Complex { re: a, im: b } = self;
        let Complex { re: c, im: d } = other;
        if c.abs() < d.abs() {
            let ratio = c / d;
            let denominator = c * ratio + d;
            Complex { re: (a * ratio + b) / denominator, im: (b * ratio - a) / denominator }
        } else {
            let ratio = d / c;
            let denominator = d * ratio + c;
            Complex { re: (b * ratio + a) / denominator, im: (b - a * ratio) / denominator }
        }
    }
}

pub struct SimulationResult {
    pub used_fallback: bool,
    pub threads_used: usize,
    pub cells: (usize, usize, usize),
    pub steps_executed: usize,
    pub dt_sec: f64,
    pub elapsed_ms: f64,
    pub final_energy_db: f64,
    pub field_slice_z_mm: f64,
    pub z0_ohm: f64,
    pub freqs_ghz: Vec<f64>,
    pub s_matrix: Vec<Vec<Complex>>,
}

impl SimulationResult {
    pub fn total_cells(&self) -> usize {
        self.cells.0 * self.cells.1 * self.cells.2
    }

    pub fn m_samples_per_sec(&self) -> f64 {
        if self.elapsed_ms > 1e-6 { self.total_cells() as f64 * self.steps_executed as f64 / (self.elapsed_ms * 1e3) } else { 0.0 }
    }
}

fn drive_column(grid: &Grid, raw: &FdtdOutput, driven: usize, freq_ghz: f64) -> Vec<Complex> {
    let ports = grid.ports.len();
    let omega = 2.0 * PI * (freq_ghz * 1e9).max(1e6);
    let angle = -omega * f64::from(grid.dt);
    let turn = Complex { re: angle.cos(), im: angle.sin() };
    let mut phase = Complex { re: 1.0, im: 0.0 };
    let (mut voltages, mut currents, mut source) = (vec![Complex::default(); ports], vec![Complex::default(); ports], Complex::default());
    let mut previous: Option<&[f32]> = None;
    let steps = raw.port_voltage.chunks_exact(ports).zip(raw.port_current.chunks_exact(ports));
    for ((voltage, current), wave) in steps.zip(&grid.source_wave) {
        source = source.plus_scaled(phase, f64::from(*wave));
        for port in 0..ports {
            let now = f64::from(current[port]);
            let middle = previous.map_or(0.5 * now, |previous| 0.5 * (now + f64::from(previous[port])));
            voltages[port] = voltages[port].plus_scaled(phase, f64::from(voltage[port]));
            currents[port] = currents[port].plus_scaled(phase, middle);
        }
        phase = phase.times(turn);
        previous = Some(current);
    }
    let impedance = |port: usize| f64::from(grid.ports[port].impedance_ohm);
    let wave = |port: usize, sign: f64| {
        let sum = voltages[port].plus_scaled(currents[port], sign * impedance(port));
        let scale = 2.0 * impedance(port).sqrt();
        Complex { re: sum.re / scale, im: sum.im / scale }
    };
    let mut incident = wave(driven, 1.0);
    if incident.abs() < 1e-12 {
        let scale = 2.0 * impedance(driven).sqrt();
        incident = Complex { re: source.re / scale, im: source.im / scale };
    }
    if incident.abs() < 1e-12 {
        incident = Complex { re: 1e-12, im: 0.0 };
    }
    (0..ports).map(|port| wave(port, -1.0).over(incident)).collect()
}

pub fn run_fdtd_simulation(model: &BoardEmModel, settings: &GlobalSettings) -> Result<SimulationResult, String> {
    let wants_gpu = settings.backend() == ComputeBackend::GpuOpencl;
    if wants_gpu && !settings.gpu_auto_fallback {
        return Err("GPU execution failed: Kelvin solves on the CPU only. Select the auto or cpu backend.".to_owned());
    }
    let threads_used = if settings.backend() == ComputeBackend::CpuSingle { 1 } else { settings.effective_cpu_threads() };
    let (nx, ny, nz) = (model.mesh.x_lines_mm.len(), model.mesh.y_lines_mm.len(), model.mesh.z_lines_mm.len());
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(threads_used.min(nz - 1))
        .thread_name(|index| format!("kelvin-openems-{index}"))
        .build()
        .map_err(|error| error.to_string())?;
    pool.install(|| {
        let grid = build_fdtd_grid(model, settings);
        let ports = grid.ports.len();
        let points = settings.freq_points;
        let freqs_ghz: Vec<f64> = (0..points)
            .map(|index| settings.f_start_ghz + f64::from(index) / f64::from(points - 1) * (settings.f_stop_ghz - settings.f_start_ghz))
            .collect();
        let mut result = SimulationResult {
            used_fallback: wants_gpu,
            threads_used,
            cells: (nx, ny, nz),
            steps_executed: 0,
            dt_sec: f64::from(grid.dt),
            elapsed_ms: 0.0,
            final_energy_db: 0.0,
            field_slice_z_mm: grid.field_slice_z_mm,
            z0_ohm: f64::from(grid.ports[0].impedance_ohm),
            s_matrix: vec![vec![Complex::default(); ports * ports]; freqs_ghz.len()],
            freqs_ghz,
        };
        for driven in 0..ports {
            let raw = run_cpu_fdtd(&grid, settings, driven);
            result.steps_executed += raw.steps_executed;
            result.elapsed_ms += raw.elapsed_ms;
            if driven == 0 {
                result.final_energy_db = raw.final_energy_db;
            }
            result.s_matrix.par_iter_mut().zip(&result.freqs_ghz).for_each(|(matrix, freq)| {
                for (port, value) in drive_column(&grid, &raw, driven, *freq).into_iter().enumerate() {
                    matrix[port * ports + driven] = value;
                }
            });
        }
        Ok(result)
    })
}
