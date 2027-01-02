// Port of KiCad 10.0.8 eeschema/sim/sim_lib_mgr.cpp, with the parts of common/filename_resolver.cpp
// (FILENAME_RESOLVER::ResolvePath) that a simulation library path reaches.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::io_error::IoError;
use crate::import::common::embedded_files::decompress_and_decode;
use crate::project::EMBED_PREFIX;
use crate::project::env_vars::{Environment, versioned_env_var_name};
use crate::pcb::embedded::EmbeddedFiles;
use crate::sch::lib_symbol::str_num_cmp_ignore_case;
use crate::sch::std_sort;

use super::infer::infer_sim_model;
use super::library::{LIBRARY_FIELD, NAME_FIELD, SimLibrary};
use super::model::{
    Resolve, SIM_DEVICE_FIELD, SIM_DEVICE_SUBTYPE_FIELD, SIM_PARAMS_FIELD, SIM_PINS_FIELD, SimField, SimModel, get_field_value, reference_field_value,
};
use super::value::Notation;
use super::{Reporter, Severity, files, vendor_file};

const BUILTIN_MODELS: &str = "Simulation_SPICE.sp";

pub struct LibModel {
    pub name: String,
    pub model: SimModel,
}

pub struct SymbolModelInput<'a> {
    pub fields: Vec<SimField>,
    pub prefix: &'a str,
    pub unit_pin_numbers: Vec<String>,
    pub lib_pin_numbers: Vec<String>,
}

pub struct SimLibMgr {
    project_dir: Option<PathBuf>,
    environment: Environment,
    pub libraries: BTreeMap<String, SimLibrary>,
    embedded: Vec<(String, Vec<u8>)>,
}

pub fn sim_environment(text_variables: &BTreeMap<String, String>, project_dir: Option<&Path>) -> Environment {
    let mut environment = Environment::from_process();
    for (name, value) in text_variables {
        environment.set(name, value);
    }
    if let Some(dir) = project_dir {
        environment.set("KIPRJMOD", &dir.to_string_lossy());
    }
    environment
}

fn full_path(path: &Path) -> String {
    std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()).to_string_lossy().into_owned()
}

pub(crate) fn keep_library(name: &str, data: &[u8]) -> Result<String, IoError> {
    let name = name.rsplit(['/', '\\']).next().filter(|name| !name.is_empty()).ok_or_else(|| IoError::new("The model file has no name."))?;
    let directory = std::env::temp_dir().join("kelvin-embed");
    let digest = data.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3));
    let file = directory.join(format!("{digest:016x}_{name}"));
    files::keep(&file, data)?;
    Ok(full_path(&file))
}

impl SimLibMgr {
    pub fn new(project_dir: Option<PathBuf>, environment: Environment) -> SimLibMgr {
        SimLibMgr { project_dir, environment, libraries: BTreeMap::new(), embedded: Vec::new() }
    }

    pub fn with_embedded_files(mut self, files: &EmbeddedFiles) -> SimLibMgr {
        self.embedded = files
            .iter()
            .filter_map(|(name, file)| decompress_and_decode(&file.compressed_encoded_data, &file.data_hash, true).map(|(data, _)| (name.clone(), data)))
            .collect();
        self
    }

    pub fn add_embedded_file(&mut self, name: &str, data: Vec<u8>) {
        self.embedded.retain(|(existing, _)| existing != name);
        self.embedded.push((name.to_string(), data));
    }

    fn embedded_library_path(&self, link: &str) -> Option<String> {
        let name = link.strip_prefix(EMBED_PREFIX)?;
        let (_, data) = self.embedded.iter().find(|(file, _)| file == name)?;
        keep_library(name, data).ok()
    }

    pub fn expand(&self, path: &str) -> String {
        self.environment.expand(path, false)
    }

    pub(crate) fn project_absolute_path(&self, path: &str) -> String {
        let path = Path::new(path);
        if path.is_absolute() {
            return full_path(path);
        }
        match &self.project_dir {
            Some(dir) => full_path(&dir.join(path)),
            None => full_path(path),
        }
    }

    fn resolve_path(&self, file_name: &str) -> String {
        if file_name.is_empty() {
            return String::new();
        }
        let name = self.expand(file_name);
        if name.starts_with("kicad-embed://") {
            return String::new();
        }
        if files::is_file(Path::new(&name)) {
            return full_path(Path::new(&name));
        }
        if file_name.starts_with("${") || file_name.starts_with("$(") {
            return String::new();
        }
        if let Some(dir) = self.project_dir.as_ref().filter(|_| !name.starts_with(':')) {
            let mut base = dir.to_string_lossy().into_owned();
            if !base.ends_with(std::path::MAIN_SEPARATOR) {
                base.push(std::path::MAIN_SEPARATOR);
            }
            let candidate = self.expand(&(base + &name));
            if files::is_file(Path::new(&candidate)) {
                return full_path(Path::new(&candidate));
            }
        }
        if !name.starts_with(':') {
            let candidate = self.expand(&format!("${{{}}}{}{name}", versioned_env_var_name("3DMODEL_DIR"), std::path::MAIN_SEPARATOR));
            if files::is_file(Path::new(&candidate)) {
                return full_path(Path::new(&candidate));
            }
        }
        String::new()
    }

    pub fn resolve_file(&self, file_name: &str) -> String {
        let create_file_path = |path: &str| {
            let mut path = path.to_string();
            if !path.ends_with(std::path::MAIN_SEPARATOR) {
                path.push(std::path::MAIN_SEPARATOR);
            }
            path + file_name
        };
        if Path::new(file_name).is_absolute() {
            return full_path(Path::new(file_name));
        }
        let project_dir = self.project_dir.iter().map(|dir| dir.to_string_lossy().into_owned());
        let local_variables = self.environment.variables.iter().filter(|(name, _)| name.starts_with("KICAD")).map(|(_, value)| value.clone());
        project_dir
            .chain(local_variables)
            .map(|dir| create_file_path(&dir))
            .find(|candidate| files::exists(Path::new(candidate)))
            .map(|candidate| full_path(Path::new(&candidate)))
            .unwrap_or_default()
    }

    pub fn resolve_library_path(&self, library_path: &str, reporter: &mut Reporter) -> String {
        if let Some(path) = self.embedded_library_path(library_path) {
            return path;
        }
        let resolved = self.resolve_path(library_path);
        if !resolved.is_empty() && Path::new(&resolved).is_absolute() {
            return resolved;
        }
        let expanded = self.expand(library_path).replace('\\', "/");
        let path = Path::new(&expanded);
        if path.is_absolute() && files::exists(path) {
            return full_path(path);
        }
        let project_path = self.project_absolute_path(&expanded);
        if files::exists(Path::new(&project_path)) {
            return project_path;
        }
        let spice_lib_dir = std::env::var("SPICE_LIB_DIR").unwrap_or_default();
        let spice_lib_path = if spice_lib_dir.is_empty() { None } else { Some(full_path(&Path::new(&spice_lib_dir).join(&expanded))) };
        if let Some(found) = spice_lib_path.as_ref().filter(|p| files::exists(Path::new(p))) {
            return found.clone();
        }
        if Path::new(&expanded).file_name().is_some_and(|name| name == BUILTIN_MODELS)
            && let Ok(kept) = keep_library(BUILTIN_MODELS, include_bytes!("kicad_builtin_models.sp"))
        {
            return kept;
        }
        match spice_lib_path.filter(|p| *p != project_path) {
            Some(spice_lib_path) => reporter.report(
                &format!("Simulation model library not found at '{project_path}' or '{spice_lib_path}'"),
                Severity::Undefined,
            ),
            None => reporter.report(&format!("Simulation model library not found at '{project_path}'"), Severity::Undefined),
        }
        library_path.to_string()
    }

    pub fn resolve_embedded_library_path(&self, lib_path: &str, relative_lib: &str, reporter: &mut Reporter) -> String {
        let mut full = lib_path.to_string();
        if !Path::new(lib_path).is_absolute() && !relative_lib.is_empty() {
            let relative = self.resolve_library_path(relative_lib, reporter);
            let dir = Path::new(&relative).parent().map(Path::to_path_buf).unwrap_or_default();
            full = full_path(&dir.join(lib_path));
        }
        if !files::exists(Path::new(&full)) {
            full = lib_path.to_string();
        }
        self.resolve_library_path(&full, reporter)
    }

    pub fn create_symbol_model(&mut self, input: SymbolModelInput, resolve: Resolve, depth: i32, reporter: &mut Reporter) -> Result<LibModel, IoError> {
        let SymbolModelInput { mut fields, prefix, mut unit_pin_numbers, mut lib_pin_numbers } = input;
        unit_pin_numbers.sort();
        let mut store_in_value = false;
        if let Some(inferred) = infer_sim_model(prefix, &unit_pin_numbers, &fields, resolve, depth, Notation::Si) {
            let mut set = |name: &str, text: &str| match fields.iter_mut().find(|f| f.name == name) {
                Some(field) => field.text = text.to_string(),
                None => fields.push(SimField::new(name, text)),
            };
            set(SIM_DEVICE_FIELD, &inferred.device_type);
            if !inferred.model_type.is_empty() {
                set(SIM_DEVICE_SUBTYPE_FIELD, &inferred.model_type);
            }
            set(SIM_PARAMS_FIELD, &inferred.model_params);
            set(SIM_PINS_FIELD, &inferred.pin_map);
            store_in_value = true;
        }
        std_sort::sort_by(&mut lib_pin_numbers, |a, b| str_num_cmp_ignore_case(a, b).is_lt());
        let mut model = self.create_model_from_fields(&fields, resolve, depth, &lib_pin_numbers, reporter)?;
        model.model.set_is_stored_in_value(store_in_value);
        Ok(model)
    }

    pub fn create_model_from_fields(
        &mut self,
        fields: &[SimField],
        resolve: Resolve,
        depth: i32,
        pins: &[String],
        reporter: &mut Reporter,
    ) -> Result<LibModel, IoError> {
        let library_path = get_field_value(Some(fields), LIBRARY_FIELD, resolve, depth);
        let base_model_name = get_field_value(Some(fields), NAME_FIELD, resolve, depth);
        if !library_path.is_empty() {
            return self.create_library_model(&library_path, &base_model_name, fields, resolve, depth, pins, reporter);
        }
        let model = SimModel::create_from_fields(fields, resolve, depth, pins, reporter);
        Ok(LibModel { name: base_model_name, model })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_library_model(
        &mut self,
        library_path: &str,
        base_model_name: &str,
        fields: &[SimField],
        resolve: Resolve,
        depth: i32,
        pins: &[String],
        reporter: &mut Reporter,
    ) -> Result<LibModel, IoError> {
        let path = self.resolve_library_path(library_path, reporter);
        if !self.libraries.contains_key(&path) {
            let library = SimLibrary::create(&path, reporter, &mut |lib_path, relative_lib, reporter| {
                self.resolve_embedded_library_path(lib_path, relative_lib, reporter)
            })?;
            self.libraries.insert(path.clone(), library);
        }
        let library = &self.libraries[&path];
        let reference = reference_field_value(fields);
        let at = if reference.is_empty() { String::new() } else { format!("{reference}: ") };
        if let Some(unreadable) = &library.unreadable {
            reporter.report(&format!("{at}Library '{path}' is {unreadable}"), Severity::Error);
        }
        let mut base_model: Option<Arc<SimModel>> = None;
        let model_name = if base_model_name.is_empty() {
            reporter.report(&format!("Error loading simulation model: no '{NAME_FIELD}' field"), Severity::Error);
            "unknown".to_string()
        } else {
            base_model = library.find_shared_model(base_model_name).cloned();
            if library.locked.contains(&base_model_name.to_lowercase()) {
                reporter.report(
                    &format!(
                        "{at}Model '{base_model_name}' is locked to {}. Its maker encrypted it, and no other simulator can read it. Look on the maker's page for an unencrypted version.",
                        vendor_file::Program::Pspice.name()
                    ),
                    Severity::Error,
                );
            } else if base_model.is_none() && library.unreadable.is_none() {
                reporter.report(
                    &format!("Error loading simulation model: could not find base model '{base_model_name}' in library '{path}'"),
                    Severity::Error,
                );
            }
            base_model_name.to_string()
        };
        let model = SimModel::create_with_base_and_fields(base_model.as_ref(), pins, fields, resolve, depth, reporter);
        Ok(LibModel { name: model_name, model })
    }
}
