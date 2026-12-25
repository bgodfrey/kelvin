// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/openems/openems_settings.cpp.

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::pcb::layer::{B_CU, F_CU, PcbLayerId};
use crate::project::json as nlohmann;

pub const SIDECAR_EXTENSION: &str = "kicad_ems";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ComputeBackend {
    CpuSingle,
    CpuMulti,
    GpuOpencl,
    ExternalOpenems,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoundaryType {
    Pml8,
    Mur,
    Pec,
    Pmc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExcitationType {
    GaussianPulse,
    Sinusoidal,
    Dirac,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeshDensity {
    Coarse,
    Medium,
    Fine,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimScope {
    FullBoard,
    SelectedItems,
    SelectedNets,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortType {
    Lumped,
    Microstrip,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PortConfig {
    pub id: i32,
    pub name: String,
    pub port_type: PortType,
    pub x_mm: f64,
    pub y_mm: f64,
    pub width_mm: f64,
    pub length_mm: f64,
    pub signal_layer: PcbLayerId,
    pub reference_layer: PcbLayerId,
    pub impedance_ohm: f64,
    pub active: bool,
    pub net_name: String,
    pub source_uuid: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct GlobalSettings {
    pub backend: i32,
    pub cpu_threads: i32,
    pub gpu_device_index: i32,
    pub gpu_auto_fallback: bool,
    pub openems_binary_path: String,
    pub f_start_ghz: f64,
    pub f_stop_ghz: f64,
    pub freq_points: i32,
    pub excitation_type: i32,
    pub mesh_density: i32,
    pub custom_cell_mm: f64,
    pub graded_mesh_ratio: f64,
    pub airbox_padding_mm: f64,
    pub boundary_type: i32,
    pub end_criteria_db: f64,
    pub max_timesteps: i32,
    pub output_sparameters: bool,
    pub output_touchstone: bool,
    pub output_field_dump: bool,
    pub output_csx_xml: bool,
}

impl Default for GlobalSettings {
    fn default() -> GlobalSettings {
        GlobalSettings {
            backend: ComputeBackend::GpuOpencl as i32,
            cpu_threads: 0,
            gpu_device_index: 0,
            gpu_auto_fallback: true,
            openems_binary_path: String::new(),
            f_start_ghz: 0.1,
            f_stop_ghz: 10.0,
            freq_points: 201,
            excitation_type: ExcitationType::GaussianPulse as i32,
            mesh_density: MeshDensity::Medium as i32,
            custom_cell_mm: 0.25,
            graded_mesh_ratio: 1.4,
            airbox_padding_mm: 3.0,
            boundary_type: BoundaryType::Pml8 as i32,
            end_criteria_db: -40.0,
            max_timesteps: 4000,
            output_sparameters: true,
            output_touchstone: true,
            output_field_dump: true,
            output_csx_xml: true,
        }
    }
}

pub fn hardware_threads() -> usize {
    std::thread::available_parallelism().map_or(4, usize::from)
}

impl GlobalSettings {
    pub fn backend(&self) -> ComputeBackend {
        match self.backend {
            0 => ComputeBackend::CpuSingle,
            2 => ComputeBackend::GpuOpencl,
            3 => ComputeBackend::ExternalOpenems,
            _ => ComputeBackend::CpuMulti,
        }
    }

    pub fn boundary(&self) -> BoundaryType {
        match self.boundary_type {
            1 => BoundaryType::Mur,
            2 => BoundaryType::Pec,
            3 => BoundaryType::Pmc,
            _ => BoundaryType::Pml8,
        }
    }

    pub fn excitation(&self) -> ExcitationType {
        match self.excitation_type {
            1 => ExcitationType::Sinusoidal,
            2 => ExcitationType::Dirac,
            _ => ExcitationType::GaussianPulse,
        }
    }

    pub fn mesh_density(&self) -> MeshDensity {
        match self.mesh_density {
            0 => MeshDensity::Coarse,
            2 => MeshDensity::Fine,
            3 => MeshDensity::Custom,
            _ => MeshDensity::Medium,
        }
    }

    pub fn effective_cpu_threads(&self) -> usize {
        match usize::try_from(self.cpu_threads) {
            Ok(threads) if threads > 0 => threads.min(hardware_threads().max(64)),
            _ => hardware_threads(),
        }
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        let checks = [
            (self.f_start_ghz < 0.0, "Start frequency must be >= 0 GHz."),
            (self.f_stop_ghz <= self.f_start_ghz, "Stop frequency must be strictly greater than start frequency."),
            (self.f_stop_ghz > 300.0, "Stop frequency exceeds supported 300 GHz ceiling."),
            (!(5..=4001).contains(&self.freq_points), "Frequency sweep points must be between 5 and 4001."),
            (self.graded_mesh_ratio < 1.05 || self.graded_mesh_ratio > 3.0, "Graded mesh ratio must be between 1.05 and 3.0."),
            (self.custom_cell_mm <= 0.005 || self.custom_cell_mm > 20.0, "Custom mesh cell size must be between 0.005 mm and 20 mm."),
            (self.airbox_padding_mm < 0.2 || self.airbox_padding_mm > 100.0, "Airbox padding must be between 0.2 mm and 100 mm."),
            (self.end_criteria_db >= -5.0 || self.end_criteria_db < -120.0, "Energy decay end criteria must be between -120 dB and -5 dB."),
            (!(100..=500_000).contains(&self.max_timesteps), "Maximum timesteps must be between 100 and 500000."),
        ];
        checks.into_iter().find(|(wrong, _)| *wrong).map_or(Ok(()), |(_, message)| Err(message))
    }

    fn to_json(&self) -> Value {
        json!({
            "backend": self.backend,
            "cpu_threads": self.cpu_threads,
            "gpu_device_index": self.gpu_device_index,
            "gpu_auto_fallback": self.gpu_auto_fallback,
            "openems_binary_path": self.openems_binary_path,
            "f_start_ghz": self.f_start_ghz,
            "f_stop_ghz": self.f_stop_ghz,
            "freq_points": self.freq_points,
            "excitation_type": self.excitation_type,
            "mesh_density": self.mesh_density,
            "custom_cell_mm": self.custom_cell_mm,
            "graded_mesh_ratio": self.graded_mesh_ratio,
            "airbox_padding_mm": self.airbox_padding_mm,
            "boundary_type": self.boundary_type,
            "end_criteria_db": self.end_criteria_db,
            "max_timesteps": self.max_timesteps,
            "output_sparameters": self.output_sparameters,
            "output_touchstone": self.output_touchstone,
            "output_field_dump": self.output_field_dump,
            "output_csxcad_xml": self.output_csx_xml,
        })
    }

    fn read(&mut self, from: &Fields) -> Result<(), String> {
        from.int("backend", &mut self.backend)?;
        from.int("cpu_threads", &mut self.cpu_threads)?;
        from.int("gpu_device_index", &mut self.gpu_device_index)?;
        from.flag("gpu_auto_fallback", &mut self.gpu_auto_fallback)?;
        from.text("openems_binary_path", &mut self.openems_binary_path)?;
        from.number("f_start_ghz", &mut self.f_start_ghz)?;
        from.number("f_stop_ghz", &mut self.f_stop_ghz)?;
        from.int("freq_points", &mut self.freq_points)?;
        from.int("excitation_type", &mut self.excitation_type)?;
        from.int("mesh_density", &mut self.mesh_density)?;
        from.number("custom_cell_mm", &mut self.custom_cell_mm)?;
        from.number("graded_mesh_ratio", &mut self.graded_mesh_ratio)?;
        from.number("airbox_padding_mm", &mut self.airbox_padding_mm)?;
        from.int("boundary_type", &mut self.boundary_type)?;
        from.number("end_criteria_db", &mut self.end_criteria_db)?;
        from.int("max_timesteps", &mut self.max_timesteps)?;
        from.flag("output_sparameters", &mut self.output_sparameters)?;
        from.flag("output_touchstone", &mut self.output_touchstone)?;
        from.flag("output_field_dump", &mut self.output_field_dump)?;
        from.flag("output_csxcad_xml", &mut self.output_csx_xml)
    }
}

struct Fields<'v>(&'v Map<String, Value>);

fn wrong_type(wanted: &str, value: &Value) -> String {
    let found = match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    };
    format!("[json.exception.type_error.302] type must be {wanted}, but is {found}")
}

impl Fields<'_> {
    fn number(&self, key: &str, into: &mut f64) -> Result<(), String> {
        if let Some(value) = self.0.get(key) {
            *into = value.as_f64().ok_or_else(|| wrong_type("number", value))?;
        }
        Ok(())
    }

    fn int(&self, key: &str, into: &mut i32) -> Result<(), String> {
        let mut number = f64::from(*into);
        self.number(key, &mut number)?;
        *into = number as i32;
        Ok(())
    }

    fn flag(&self, key: &str, into: &mut bool) -> Result<(), String> {
        if let Some(value) = self.0.get(key) {
            *into = value.as_bool().ok_or_else(|| wrong_type("boolean", value))?;
        }
        Ok(())
    }

    fn text(&self, key: &str, into: &mut String) -> Result<(), String> {
        if let Some(value) = self.0.get(key) {
            *into = value.as_str().ok_or_else(|| wrong_type("string", value))?.to_owned();
        }
        Ok(())
    }

    fn texts(&self, key: &str) -> Vec<String> {
        self.0.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ProjectSetup {
    pub schema_version: i32,
    pub scope: SimScope,
    pub selected_item_uuids: Vec<String>,
    pub selected_net_names: Vec<String>,
    pub ports: Vec<PortConfig>,
    pub use_global_solver_settings: bool,
    pub solver: GlobalSettings,
    pub last_touchstone_path: String,
    pub last_csx_xml_path: String,
}

impl Default for ProjectSetup {
    fn default() -> ProjectSetup {
        ProjectSetup {
            schema_version: 1,
            scope: SimScope::FullBoard,
            selected_item_uuids: Vec::new(),
            selected_net_names: Vec::new(),
            ports: Vec::new(),
            use_global_solver_settings: true,
            solver: GlobalSettings::default(),
            last_touchstone_path: String::new(),
            last_csx_xml_path: String::new(),
        }
    }
}

fn read_port(from: &Fields, number: usize) -> Result<PortConfig, String> {
    let mut id = number as i32;
    from.int("id", &mut id)?;
    let (mut port_type, mut signal, mut reference) = (PortType::Lumped as i32, F_CU.0, B_CU.0);
    let mut port = PortConfig {
        id,
        name: format!("Port {id}"),
        port_type: PortType::Lumped,
        x_mm: 0.0,
        y_mm: 0.0,
        width_mm: 0.5,
        length_mm: 0.5,
        signal_layer: F_CU,
        reference_layer: B_CU,
        impedance_ohm: 50.0,
        active: false,
        net_name: String::new(),
        source_uuid: String::new(),
    };
    from.text("name", &mut port.name)?;
    from.int("type", &mut port_type)?;
    from.number("x_mm", &mut port.x_mm)?;
    from.number("y_mm", &mut port.y_mm)?;
    from.number("width_mm", &mut port.width_mm)?;
    from.number("length_mm", &mut port.length_mm)?;
    from.int("signal_layer", &mut signal)?;
    from.int("reference_layer", &mut reference)?;
    from.number("impedance_ohm", &mut port.impedance_ohm)?;
    from.flag("active", &mut port.active)?;
    from.text("net_name", &mut port.net_name)?;
    from.text("source_uuid", &mut port.source_uuid)?;
    if port_type == PortType::Microstrip as i32 {
        port.port_type = PortType::Microstrip;
    }
    (port.signal_layer, port.reference_layer) = (PcbLayerId(signal), PcbLayerId(reference));
    Ok(port)
}

fn port_json(port: &PortConfig) -> Value {
    json!({
        "id": port.id,
        "name": port.name,
        "type": port.port_type as i32,
        "x_mm": port.x_mm,
        "y_mm": port.y_mm,
        "width_mm": port.width_mm,
        "length_mm": port.length_mm,
        "signal_layer": port.signal_layer.0,
        "reference_layer": port.reference_layer.0,
        "impedance_ohm": port.impedance_ohm,
        "active": port.active,
        "net_name": port.net_name,
        "source_uuid": port.source_uuid,
    })
}

impl ProjectSetup {
    pub fn save_to_file(&self, path: &Path) -> Result<(), String> {
        let root = json!({
            "schema_version": self.schema_version,
            "scope": self.scope as i32,
            "selected_item_uuids": self.selected_item_uuids,
            "selected_net_names": self.selected_net_names,
            "ports": self.ports.iter().map(port_json).collect::<Vec<_>>(),
            "use_global_solver_settings": self.use_global_solver_settings,
            "solver": self.solver.to_json(),
            "last_touchstone_path": self.last_touchstone_path,
            "last_csxcad_xml_path": self.last_csx_xml_path,
        });
        std::fs::write(path, nlohmann::dump(&root)).map_err(|_| format!("Cannot open file for writing: {}", path.display()))
    }

    pub fn load_from_file(path: &Path) -> Result<ProjectSetup, String> {
        let text = std::fs::read_to_string(path).map_err(|_| format!("Cannot open file for reading: {}", path.display()))?;
        let root = nlohmann::parse(&text).map_err(|error| error.to_string())?;
        let fields = Fields(root.as_object().ok_or_else(|| wrong_type("object", &root))?);
        let mut setup = ProjectSetup::default();
        let mut scope = SimScope::FullBoard as i32;
        fields.int("schema_version", &mut setup.schema_version)?;
        fields.int("scope", &mut scope)?;
        setup.scope = match scope {
            1 => SimScope::SelectedItems,
            2 => SimScope::SelectedNets,
            _ => SimScope::FullBoard,
        };
        setup.selected_item_uuids = fields.texts("selected_item_uuids");
        setup.selected_net_names = fields.texts("selected_net_names");
        for port in root["ports"].as_array().into_iter().flatten().filter_map(Value::as_object) {
            setup.ports.push(read_port(&Fields(port), setup.ports.len() + 1)?);
        }
        fields.flag("use_global_solver_settings", &mut setup.use_global_solver_settings)?;
        if let Some(solver) = root["solver"].as_object() {
            setup.solver.read(&Fields(solver))?;
        }
        fields.text("last_touchstone_path", &mut setup.last_touchstone_path)?;
        fields.text("last_csxcad_xml_path", &mut setup.last_csx_xml_path)?;
        Ok(setup)
    }
}
