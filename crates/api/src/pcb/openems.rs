// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/api/api_pcb_openems.cpp.

use std::path::{Path, PathBuf};
use std::time::Instant;

use kelvin_engine::core::Engine;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::layer::{B_CU, F_CU, PcbLayerId};
use kelvin_engine::pcb::openems::export::{generate_csxcad_xml, touchstone};
use kelvin_engine::pcb::openems::settings::{
    BoundaryType, ComputeBackend, ExcitationType, GlobalSettings, MeshDensity, PortConfig, PortType, ProjectSetup, SIDECAR_EXTENSION, hardware_threads,
};
use kelvin_engine::pcb::openems::solver::{Complex, SimulationResult, run_fdtd_simulation};
use kelvin_engine::pcb::openems::{BoardEmModel, extract_board_em_model};

use super::info::validate_document;
use super::{PcbHandler, board};
use crate::kiapi::backplane::openems as ems;
use crate::kiapi::common::types as ct;
use crate::kiapi::common::{ApiRequest, ApiResponseStatus, ApiStatusCode};
use crate::server::{ApiResult, bad_request, run, status};

const BOUNDARIES: [(&str, BoundaryType); 4] = [("pml_8", BoundaryType::Pml8), ("mur", BoundaryType::Mur), ("pec", BoundaryType::Pec), ("pmc", BoundaryType::Pmc)];
const EXCITATIONS: [(&str, ExcitationType); 3] =
    [("gaussian", ExcitationType::GaussianPulse), ("sinusoidal", ExcitationType::Sinusoidal), ("dirac", ExcitationType::Dirac)];
const DENSITIES: [(&str, MeshDensity); 4] =
    [("coarse", MeshDensity::Coarse), ("medium", MeshDensity::Medium), ("fine", MeshDensity::Fine), ("custom", MeshDensity::Custom)];
const MAX_PORTS: usize = 64;
const MAX_SAMPLES: usize = 1_000_000;
const MAX_DRIVEN_STEPS: usize = 8_000_000;
const MAX_CELLS: usize = 16_000_000;
const MAX_MM: f64 = 2200.0;

type Checked<T> = Result<T, String>;

fn option<T: Copy>(choices: &[(&str, T)], asked: &str) -> Checked<T> {
    choices.iter().find(|(name, _)| *name == asked).map(|(_, value)| *value).ok_or_else(|| format!("Unknown openEMS option: {asked}"))
}

fn name<T: PartialEq>(choices: &[(&'static str, T)], value: &T) -> Option<String> {
    choices.iter().find(|(_, choice)| choice == value).map(|(name, _)| (*name).to_owned())
}

fn pack_port(port: &PortConfig) -> ems::Port {
    ems::Port {
        name: port.name.clone(),
        x_mm: port.x_mm,
        y_mm: port.y_mm,
        width_mm: Some(port.width_mm),
        length_mm: Some(port.length_mm),
        z0_ohm: Some(port.impedance_ohm),
        signal_layer: Some(port.signal_layer.0),
        reference_layer: Some(port.reference_layer.0),
        active: Some(port.active),
        microstrip: port.port_type == PortType::Microstrip,
        net: port.net_name.clone(),
        source_uuid: port.source_uuid.clone(),
    }
}

fn unpack_port(port: &ems::Port, id: i32) -> PortConfig {
    PortConfig {
        id,
        name: if port.name.is_empty() { format!("Port {id}") } else { port.name.clone() },
        port_type: if port.microstrip { PortType::Microstrip } else { PortType::Lumped },
        x_mm: port.x_mm,
        y_mm: port.y_mm,
        width_mm: port.width_mm.unwrap_or(0.5),
        length_mm: port.length_mm.unwrap_or(0.5),
        signal_layer: port.signal_layer.map_or(F_CU, PcbLayerId),
        reference_layer: port.reference_layer.map_or(B_CU, PcbLayerId),
        impedance_ohm: port.z0_ohm.unwrap_or(50.0),
        active: port.active.unwrap_or(id == 1),
        net_name: port.net.clone(),
        source_uuid: port.source_uuid.clone(),
    }
}

fn is_valid_port(port: &PortConfig) -> bool {
    let size = |size: f64| size > 0.0 && size <= MAX_MM;
    port.x_mm.abs() <= MAX_MM
        && port.y_mm.abs() <= MAX_MM
        && size(port.width_mm)
        && size(port.length_mm)
        && port.impedance_ohm > 0.0
        && port.impedance_ohm <= 1e9
        && port.signal_layer != port.reference_layer
        && port.signal_layer.is_copper()
        && port.reference_layer.is_copper()
}

fn set<T: Copy>(into: &mut T, asked: Option<T>) {
    if let Some(value) = asked {
        *into = value;
    }
}

fn apply_solver(solver: &mut GlobalSettings, patch: &ems::Settings) -> Checked<()> {
    if let Some(backend) = &patch.backend {
        solver.backend = option(&[("auto", ComputeBackend::GpuOpencl), ("cpu", ComputeBackend::CpuMulti), ("gpu", ComputeBackend::GpuOpencl)], backend)? as i32;
        solver.gpu_auto_fallback = backend == "auto";
    }
    if patch.gpu_name.is_some() {
        return Err("Unknown OpenCL device".to_owned());
    }
    if patch.gpu_index.is_some() || solver.gpu_device_index < 0 {
        return Err("Invalid OpenCL device selection".to_owned());
    }
    set(&mut solver.cpu_threads, patch.cpu_threads);
    if patch.cpu_threads.is_none() && solver.backend() == ComputeBackend::CpuSingle {
        solver.cpu_threads = 1;
    }
    if matches!(solver.backend(), ComputeBackend::CpuSingle | ComputeBackend::CpuMulti) {
        solver.backend = if solver.cpu_threads == 1 { ComputeBackend::CpuSingle } else { ComputeBackend::CpuMulti } as i32;
    }
    set(&mut solver.f_start_ghz, patch.start_ghz);
    set(&mut solver.f_stop_ghz, patch.stop_ghz);
    set(&mut solver.freq_points, patch.points);
    if let Some(cell) = patch.cell_mm {
        solver.custom_cell_mm = cell;
        solver.mesh_density = MeshDensity::Custom as i32;
    }
    set(&mut solver.airbox_padding_mm, patch.padding_mm);
    set(&mut solver.graded_mesh_ratio, patch.graded_ratio);
    set(&mut solver.max_timesteps, patch.max_timesteps);
    set(&mut solver.end_criteria_db, patch.end_criteria_db);
    if let Some(boundary) = &patch.boundary {
        solver.boundary_type = option(&BOUNDARIES, boundary)? as i32;
    }
    if let Some(excitation) = &patch.excitation {
        solver.excitation_type = option(&EXCITATIONS, excitation)? as i32;
    }
    if let Some(density) = &patch.density {
        solver.mesh_density = option(&DENSITIES, density)? as i32;
    }
    let numbers = [solver.f_start_ghz, solver.f_stop_ghz, solver.custom_cell_mm, solver.airbox_padding_mm, solver.graded_mesh_ratio, solver.end_criteria_db];
    if numbers.iter().any(|number| !number.is_finite()) {
        return Err("Non-finite solver setting".to_owned());
    }
    solver.validate()?;
    if usize::try_from(solver.cpu_threads).map_or(true, |threads| threads > hardware_threads().max(MAX_PORTS)) {
        return Err("Invalid CPU thread count".to_owned());
    }
    Ok(())
}

fn apply_settings(setup: &mut ProjectSetup, patch: &ems::Settings) -> Checked<()> {
    apply_solver(&mut setup.solver, patch)?;
    let automatic = patch.auto_ports.unwrap_or_default();
    if automatic && !patch.ports.is_empty() {
        return Err("Choose automatic or explicit ports".to_owned());
    }
    if automatic || !patch.ports.is_empty() {
        setup.ports = (1..).zip(&patch.ports).map(|(id, port)| unpack_port(port, id)).collect();
    }
    if patch.auto_ports == Some(false) && setup.ports.is_empty() {
        return Err("Manual mode requires ports".to_owned());
    }
    if setup.ports.len() > MAX_PORTS {
        return Err("Maximum of 64 ports".to_owned());
    }
    if !setup.ports.iter().all(is_valid_port) {
        return Err("Invalid port coordinates, dimensions, impedance or copper layers".to_owned());
    }
    Ok(())
}

fn describe(setup: &ProjectSetup, out: &mut ems::OpenEmsResponse) {
    let solver = &setup.solver;
    let backend = match solver.backend() {
        ComputeBackend::GpuOpencl if solver.gpu_auto_fallback => "auto",
        ComputeBackend::GpuOpencl => "gpu",
        ComputeBackend::ExternalOpenems => "external",
        _ => "cpu",
    };
    out.settings = Some(ems::Settings {
        backend: Some(backend.to_owned()),
        gpu_index: Some(solver.gpu_device_index),
        gpu_name: None,
        cpu_threads: Some(solver.cpu_threads),
        start_ghz: Some(solver.f_start_ghz),
        stop_ghz: Some(solver.f_stop_ghz),
        points: Some(solver.freq_points),
        cell_mm: Some(solver.custom_cell_mm),
        padding_mm: Some(solver.airbox_padding_mm),
        graded_ratio: Some(solver.graded_mesh_ratio),
        max_timesteps: Some(solver.max_timesteps),
        end_criteria_db: Some(solver.end_criteria_db),
        boundary: name(&BOUNDARIES, &solver.boundary()),
        excitation: name(&EXCITATIONS, &solver.excitation()),
        density: name(&DENSITIES, &solver.mesh_density()),
        auto_ports: Some(setup.ports.is_empty()),
        ports: setup.ports.iter().map(pack_port).collect(),
    });
    out.devices = vec![ems::Device {
        backend: "cpu".to_owned(),
        name: "CPU".to_owned(),
        compute_units: hardware_threads() as u32,
        selected: backend != "gpu",
        ..ems::Device::default()
    }];
}

fn check_extension(path: &str, extension: &str, message: &str) -> Checked<()> {
    if path.is_empty() || Path::new(path).extension().is_some_and(|found| found == extension) { Ok(()) } else { Err(message.to_owned()) }
}

fn input_impedance(reflection: Complex, z0_ohm: f64) -> ems::Impedance {
    let gap = Complex { re: 1.0 - reflection.re, im: -reflection.im };
    if gap.abs() < 1e-12 {
        return ems::Impedance { singular: true, ..ems::Impedance::default() };
    }
    let impedance = Complex { re: z0_ohm * (1.0 + reflection.re), im: z0_ohm * reflection.im }.over(gap);
    ems::Impedance { real_ohm: impedance.re, imag_ohm: impedance.im, singular: false }
}

fn pack_result(result: &SimulationResult, model: &BoardEmModel, field_dump: bool, out: &mut ems::OpenEmsResponse) -> Checked<()> {
    let (nx, ny, nz) = result.cells;
    out.backend = "cpu".to_owned();
    out.device_name = match result.threads_used {
        1 => "Host CPU (1 thread)".to_owned(),
        threads => format!("Host CPU ({threads} threads)"),
    };
    out.fallback = result.used_fallback;
    out.cell_count = result.total_cells() as u64;
    out.timesteps = result.steps_executed as i32;
    out.elapsed_ms = result.elapsed_ms;
    out.dt_seconds = result.dt_sec;
    out.final_energy_db = result.final_energy_db;
    out.field_drive_port = field_dump.then_some(0);
    out.msamples_per_sec = result.m_samples_per_sec();
    (out.nx, out.ny, out.nz) = (nx as i32, ny as i32, nz as i32);
    out.field_z_mm = result.field_slice_z_mm;
    out.field_samples = if field_dump { (nx * ny) as u64 } else { 0 };
    out.threads_used = result.threads_used as i32;
    out.frequency_ghz.clone_from(&result.freqs_ghz);
    for matrix in &result.s_matrix {
        for value in matrix {
            let magnitude = value.abs();
            if !magnitude.is_finite() {
                return Err("Non-finite FDTD output".to_owned());
            }
            out.s.push(ems::Sample { real: value.re, imag: value.im, db: 20.0 * magnitude.max(1e-15).log10(), phase_deg: value.arg() * 180.0 / std::f64::consts::PI });
        }
        let reflections = matrix.iter().step_by(model.ports.len() + 1);
        out.zin.extend(model.ports.iter().zip(reflections).map(|(port, reflection)| input_impedance(*reflection, port.impedance_ohm)));
    }
    Ok(())
}

struct Outputs<'r> {
    solve: bool,
    xml: &'r str,
    touchstone: &'r str,
}

fn simulate(board: &Board, path: &Path, setup: &ProjectSetup, outputs: &Outputs<'_>, out: &mut ems::OpenEmsResponse) -> Checked<()> {
    let started = Instant::now();
    let solver = &setup.solver;
    let model = extract_board_em_model(board, path.to_string_lossy().into_owned(), setup, solver);
    out.ports = model.ports.iter().map(pack_port).collect();
    let ports = model.ports.len();
    check_extension(outputs.xml, "xml", "Expected .xml output")?;
    check_extension(outputs.touchstone, &format!("s{ports}p"), "Touchstone extension must match the port count")?;
    if !outputs.touchstone.is_empty() && model.ports.iter().any(|port| port.impedance_ohm != model.ports[0].impedance_ohm) {
        return Err("Touchstone 1.x requires a common reference impedance".to_owned());
    }
    if outputs.solve || !outputs.touchstone.is_empty() {
        let (points, steps) = (solver.freq_points as usize, solver.max_timesteps as usize);
        if ports == 0 || ports > MAX_PORTS || ports * ports * points > MAX_SAMPLES || ports * steps > MAX_DRIVEN_STEPS {
            return Err("Missing ports or excessive port/sweep dimensions".to_owned());
        }
        if solver.backend() == ComputeBackend::ExternalOpenems {
            return Err("Select a native backend (auto, cpu or gpu)".to_owned());
        }
        if model.mesh.total_cells() > MAX_CELLS {
            return Err("FDTD grid too large. Select a coarser mesh.".to_owned());
        }
        let result = run_fdtd_simulation(&model, solver)?;
        out.wall_ms = started.elapsed().as_secs_f64() * 1e3;
        pack_result(&result, &model, solver.output_field_dump, out)?;
        if !outputs.touchstone.is_empty() {
            let text = touchstone(&result.freqs_ghz, &result.s_matrix, ports, result.z0_ohm);
            std::fs::write(outputs.touchstone, text).map_err(|_| format!("Cannot open Touchstone file for writing: {}", outputs.touchstone))?;
        }
    }
    if !outputs.xml.is_empty() {
        std::fs::write(outputs.xml, generate_csxcad_xml(&model, solver)).map_err(|_| format!("Cannot open CSXCAD XML path for writing: {}", outputs.xml))?;
    }
    out.touchstone_path = outputs.touchstone.to_owned();
    out.xml_path = outputs.xml.to_owned();
    Ok(())
}

fn load_setup(engine: &Engine, document: Option<&ct::DocumentSpecifier>) -> Result<(PathBuf, ProjectSetup), ApiResponseStatus> {
    validate_document(engine, document)?;
    let sidecar = board(engine)?.0.with_extension(SIDECAR_EXTENSION);
    let mut setup = if sidecar.exists() { ProjectSetup::load_from_file(&sidecar).map_err(bad_request)? } else { ProjectSetup::default() };
    if setup.use_global_solver_settings {
        setup.solver = GlobalSettings::default();
    }
    Ok((sidecar, setup))
}

fn get(engine: &Engine, document: Option<&ct::DocumentSpecifier>) -> Result<ems::OpenEmsResponse, ApiResponseStatus> {
    let mut out = ems::OpenEmsResponse::default();
    describe(&load_setup(engine, document)?.1, &mut out);
    Ok(out)
}

fn solve(engine: &Engine, document: Option<&ct::DocumentSpecifier>, overrides: Option<&ems::Settings>, outputs: &Outputs<'_>) -> Result<ems::OpenEmsResponse, ApiResponseStatus> {
    let (_, mut setup) = load_setup(engine, document)?;
    let (path, board) = board(engine)?;
    let mut out = ems::OpenEmsResponse::default();
    apply_settings(&mut setup, overrides.unwrap_or(&ems::Settings::default())).map_err(bad_request)?;
    simulate(board, path, &setup, outputs, &mut out).map_err(bad_request)?;
    describe(&setup, &mut out);
    Ok(out)
}

impl PcbHandler {
    pub(super) fn handle_openems(&self, name: &str, request: &ApiRequest, engine: &Engine) -> Option<ApiResult> {
        Some(match name {
            "ListOpenEmsDevices" => run(request, |_, request: ems::ListOpenEmsDevices| get(engine, request.board.as_ref())),
            "GetOpenEmsSettings" => run(request, |_, request: ems::GetOpenEmsSettings| get(engine, request.board.as_ref())),
            "SetOpenEmsSettings" => run(request, |_, request: ems::SetOpenEmsSettings| {
                let (sidecar, mut setup) = load_setup(engine, request.board.as_ref())?;
                let settings = request.settings.ok_or_else(|| bad_request("Settings require a saved board and an idle simulator"))?;
                apply_settings(&mut setup, &settings).map_err(bad_request)?;
                setup.use_global_solver_settings = false;
                if self.commits.any_active() {
                    return Err(bad_request("Cannot change settings while the editor is busy"));
                }
                setup.save_to_file(&sidecar).map_err(bad_request)?;
                let mut out = ems::OpenEmsResponse::default();
                describe(&setup, &mut out);
                Ok(out)
            }),
            "OpenOpenEmsFrame" => run(request, |_, request: ems::OpenOpenEmsFrame| -> Result<ems::OpenEmsResponse, _> {
                validate_document(engine, request.board.as_ref())?;
                Err(status(ApiStatusCode::AsUnimplemented, "OpenOpenEmsFrame is not available in headless mode"))
            }),
            "RunOpenEmsSim" => run(request, |_, request: ems::RunOpenEmsSim| {
                let outputs = Outputs { solve: true, xml: &request.xml_path, touchstone: &request.touchstone_path };
                solve(engine, request.board.as_ref(), request.overrides.as_ref(), &outputs)
            }),
            "ExportOpenEms" => run(request, |_, request: ems::ExportOpenEms| {
                if request.xml_path.is_empty() && request.touchstone_path.is_empty() {
                    return Err(bad_request("Specify an XML or Touchstone path"));
                }
                let outputs = Outputs { solve: false, xml: &request.xml_path, touchstone: &request.touchstone_path };
                solve(engine, request.board.as_ref(), request.overrides.as_ref(), &outputs)
            }),
            _ => return None,
        })
    }
}
