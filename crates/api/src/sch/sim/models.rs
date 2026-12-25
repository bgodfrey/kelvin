// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) eeschema/api/api_handler_sch_sim.cpp (collectParts,
// classifyModelError, modelSource, packParams, describePart, ModelProblems, handleGetSimulationModels).

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;

use kelvin_engine::sch::common::unescape_string;
use kelvin_engine::sch::field::FieldId;
use kelvin_engine::sch::lib_symbol::{LibItem, PowerKind, str_num_cmp_ignore_case};
use kelvin_engine::sch::netlist::Netlist;
use kelvin_engine::sch::netlist::base::SymbolRef;
use kelvin_engine::sch::netlist::spice::{SpiceExporter, symbol_model_input};
use kelvin_engine::sim::generator::{SpiceGenerator, SpiceItem};
use kelvin_engine::sim::lib_mgr::{SimLibMgr, sim_environment};
use kelvin_engine::sim::library::SimLibrary;
use kelvin_engine::sim::model::{Category, SimModel};
use kelvin_engine::sim::types::Type;
use kelvin_engine::sim::Reporter;

use super::{one_line, problem};
use crate::kiapi::backplane::sim::{self, ModelError, ModelSource, ProblemKind, ProblemSeverity};
use crate::kiapi::common::types as ct;

pub(super) const DEVICE: &str = "Sim.Device";
pub(super) const LIBRARY: &str = "Sim.Library";
pub(super) const NAME: &str = "Sim.Name";
const PINS: &str = "Sim.Pins";
const ROOT: usize = 0;

pub(super) struct Part<'a> {
    pub reference: String,
    pub symbol: SymbolRef<'a>,
    pub sheet: usize,
    pub units: Vec<(SymbolRef<'a>, usize)>,
}

pub(super) fn is_sim_field(name: &str) -> bool {
    name.starts_with("Sim.") || name.starts_with("Spice_")
}

pub(super) fn collect<'a>(netlist: &Netlist<'a>) -> Vec<Part<'a>> {
    let mut parts: Vec<Part> = Vec::new();
    let mut by_ref: BTreeMap<String, usize> = BTreeMap::new();
    for sheet in netlist.hierarchy() {
        let mut symbols = netlist.sheet_symbols(sheet);
        symbols.sort_by(|a, b| (a.2.unit, a.2.uuid).cmp(&(b.2.unit, b.2.uuid)));
        for symbol in symbols {
            let reference = netlist.reference(symbol, sheet);
            let power = netlist.design.lib_symbol(symbol.0, symbol.2).is_some_and(|lib| lib.power != PowerKind::Normal);
            if power || reference.starts_with('#') {
                continue;
            }
            let index = *by_ref.entry(reference.clone()).or_insert(parts.len());
            if index == parts.len() {
                parts.push(Part { reference, symbol, sheet, units: Vec::new() });
            }
            parts[index].units.push((symbol, sheet));
        }
    }
    parts.sort_by(|a, b| str_num_cmp_ignore_case(&a.reference, &b.reference));
    parts
}

pub(super) fn library_manager(netlist: &Netlist) -> SimLibMgr {
    let loaded = netlist.loaded;
    let project_dir = loaded.project.as_ref().map(|_| loaded.project_dir.clone());
    let variables = loaded.project.as_ref().map(|project| project.text_variables()).unwrap_or_default();
    let environment = sim_environment(&variables, project_dir.as_deref());
    SimLibMgr::new(project_dir, environment).with_embedded_files(&loaded.schematic.embedded_files)
}

impl Part<'_> {
    pub fn pins(&self, netlist: &Netlist) -> Vec<(String, String)> {
        let lib = netlist.design.lib_symbol(self.symbol.0, self.symbol.2);
        let items = lib.into_iter().flat_map(|lib| &lib.items);
        items
            .filter_map(|item| match item {
                LibItem::Pin(pin) => Some((pin.number.clone(), pin.name.clone())),
                _ => None,
            })
            .collect()
    }

    pub fn sorted_pin_numbers(&self, netlist: &Netlist) -> Vec<String> {
        let mut numbers: Vec<String> = self.pins(netlist).into_iter().map(|(number, _)| number).collect();
        numbers.sort_by(|a, b| str_num_cmp_ignore_case(a, b));
        numbers
    }

    pub fn stored(&self, name: &str) -> &str {
        self.symbol.2.fields.iter().find(|field| field.display_name() == name).map_or("", |field| field.text.text.as_str())
    }

    fn shown(&self, netlist: &Netlist, name: &str) -> String {
        let (screen, _, symbol) = self.symbol;
        let field = symbol.fields.iter().find(|field| field.display_name() == name);
        field.map(|field| netlist.design.symbol_field_text(screen, symbol, field, self.sheet)).unwrap_or_default()
    }

    fn library_file(&self, netlist: &Netlist, manager: &SimLibMgr) -> Option<String> {
        let library = self.shown(netlist, LIBRARY);
        let path = manager.resolve_library_path(&library, &mut Reporter::default());
        (!library.is_empty() && Path::new(&path).is_file()).then_some(path)
    }

    fn error_kind(&self, netlist: &Netlist, manager: &SimLibMgr, message: &str, no_model: bool) -> ModelError {
        if !self.shown(netlist, LIBRARY).is_empty() {
            let Some(path) = self.library_file(netlist, manager) else { return ModelError::MeLibraryNotFound };
            let name = self.shown(netlist, NAME);
            let mut embedded = |lib: &str, relative: &str, reporter: &mut Reporter| manager.resolve_embedded_library_path(lib, relative, reporter);
            match SimLibrary::create(&path, &mut Reporter::default(), &mut embedded) {
                Err(_) => return ModelError::MeLibraryNotFound,
                Ok(library) if !name.is_empty() && library.find_model(&name).is_none() => return ModelError::MeModelNotInLibrary,
                Ok(_) => {}
            }
        }
        let numbers: BTreeSet<String> = self.pins(netlist).into_iter().map(|(number, _)| number).collect();
        let mapped = |token: &str| token.split_once('=').is_some_and(|(number, _)| numbers.contains(number));
        if !self.shown(netlist, PINS).split_whitespace().all(mapped) {
            return ModelError::MePinMismatch;
        }
        let message = message.to_lowercase();
        match () {
            () if no_model => ModelError::MeNoModel,
            () if message.contains("pin") => ModelError::MePinMismatch,
            () if message.contains("param") || message.contains("value") => ModelError::MeBadParams,
            () => ModelError::MeOther,
        }
    }

    fn source(&self, no_model: bool) -> ModelSource {
        let device = self.stored(DEVICE);
        match () {
            () if !self.stored(LIBRARY).is_empty() => ModelSource::MsLibrary,
            () if device.eq_ignore_ascii_case("SPICE") => ModelSource::MsRaw,
            () if !device.is_empty() => ModelSource::MsBuiltin,
            () if !self.stored("Spice_Primitive").is_empty() || !self.stored("Spice_Model").is_empty() => ModelSource::MsRaw,
            () if !no_model => ModelSource::MsInferred,
            () => ModelSource::MsNone,
        }
    }

    pub fn excluded(&self, netlist: &Netlist) -> bool {
        netlist.resolve_excluded_from_sim(self.symbol.0, self.symbol.2, self.sheet)
    }
}

fn pack_params(model: &SimModel) -> Vec<sim::Param> {
    let tuner = model.get_tuner_param().map(|param| param.info.name.clone());
    let pack = |index: usize| {
        let param = model.get_param(index);
        let info = &param.info;
        sim::Param {
            name: info.name.to_string(),
            value: param.value.clone(),
            unit: info.unit.to_string(),
            default_value: info.default_value.to_string(),
            description: info.description.to_string(),
            is_instance: info.is_instance_param || info.is_spice_instance_param,
            is_principal: tuner.as_ref().map_or(index == 0 && info.category == Category::Principal, |tuner| *tuner == info.name),
        }
    };
    (0..model.get_param_count()).map(pack).collect()
}

fn pack_pins(netlist: &Netlist, part: &Part, item: Option<&SpiceItem>, model: Option<&SimModel>, failure: &mut String) -> Vec<sim::PinMap> {
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    for (number, name) in part.pins(netlist) {
        names.entry(number).or_insert(name);
    }
    let nets: BTreeMap<&String, &String> = item.iter().flat_map(|item| item.pin_numbers.iter().zip(&item.pin_net_names)).collect();
    let pack = |number: &str, node: &str| sim::PinMap {
        pin_number: number.to_owned(),
        pin_name: names.get(number).cloned().unwrap_or_default(),
        model_node: node.to_owned(),
        net: nets.get(&number.to_owned()).map(|net| (*net).clone()).unwrap_or_default(),
    };
    let mut mapped = HashSet::new();
    let mut pins = Vec::new();
    for pin in model.iter().flat_map(|model| model.get_pins()).filter(|pin| !pin.symbol_pin_number.is_empty()) {
        mapped.insert(pin.symbol_pin_number.clone());
        pins.push(pack(&pin.symbol_pin_number, &pin.model_pin_name));
        if !names.contains_key(&pin.symbol_pin_number) && failure.is_empty() {
            *failure = format!("Sim.Pins connects model node '{}' to pin '{}', which the symbol does not have", pin.model_pin_name, pin.symbol_pin_number);
        }
    }
    let rest = part.sorted_pin_numbers(netlist).into_iter().filter(|number| mapped.insert(number.clone()));
    pins.extend(rest.map(|number| pack(&number, "")));
    pins
}

pub(super) fn describe(netlist: &Netlist, part: &Part, manager: &mut SimLibMgr, item: Option<&(SpiceItem, SimModel)>, include_params: bool) -> sim::SymbolModel {
    let (screen, _, symbol) = part.symbol;
    let design = netlist.design;
    let stored = symbol.fields.iter().filter(|field| is_sim_field(&field.display_name()));
    let mut out = sim::SymbolModel {
        reference: part.reference.clone(),
        value: part.shown(netlist, &FieldId::Value.canonical_name()),
        lib_id: symbol.lib_id.format(),
        sheet_path: design.path_human_readable(part.sheet, false, false),
        id: Some(ct::Kiid { value: symbol.uuid.to_string() }),
        exclude_from_sim: part.excluded(netlist),
        dnp: part.units.iter().any(|&(unit, sheet)| netlist.resolve_dnp(unit, sheet)),
        fields: stored.map(|field| sim::Field { name: field.display_name().into_owned(), value: field.text.text.clone() }).collect(),
        library: part.stored(LIBRARY).to_owned(),
        library_path: part.library_file(netlist, manager).unwrap_or_default(),
        ..Default::default()
    };

    let mut reporter = Reporter::default();
    let mut failure = String::new();
    let built = if item.is_none() {
        let resolve = |text: &str, depth: i32| design.symbol_text(screen, symbol, &unescape_string(text), ROOT, depth);
        manager.create_symbol_model(symbol_model_input(design, screen, symbol, part.sheet, ROOT), Some(&resolve), 0, &mut reporter).map_err(|error| failure = error.into()).ok()
    } else {
        None
    };
    if failure.is_empty() && reporter.has_error() {
        failure = reporter.text();
    }
    let (model, model_name) = match (item, &built) {
        (Some((item, model)), _) => (Some(model), item.model_name.clone()),
        (None, Some(built)) => (Some(&built.model), built.name.clone()),
        (None, None) => (None, String::new()),
    };
    let model = model.filter(|model| model.get_type() != Type::None);
    let source = part.source(model.is_none());
    out.source = source as i32;
    out.pins = pack_pins(netlist, part, item.map(|(item, _)| item), model, &mut failure);
    if let Some(model) = model {
        out.device = model.get_device_info().field_value.to_owned();
        out.r#type = model.get_type_info().field_value.to_owned();
        out.spice_primitive = model.get_spice_info().item_type.to_owned();
        if let Some((item, model)) = item {
            let generator = SpiceGenerator::new(model);
            out.spice_primitive = generator.item_name(item).chars().take(1).collect();
            out.netlist_line = generator.item_line(item);
            if !item.base_model_name.is_empty() || model.get_base_model().is_some() {
                out.model_name = item.model_name.clone();
            }
        }
        if out.model_name.is_empty() && source == ModelSource::MsLibrary {
            out.model_name = if model_name.is_empty() { part.shown(netlist, NAME) } else { model_name };
        }
        if include_params {
            out.params = pack_params(model);
        }
    }
    if out.exclude_from_sim {
        return out;
    }
    if model.is_none() && failure.is_empty() {
        failure = format!("{} ({}) has no simulation model", part.reference, out.lib_id);
    }
    if !failure.is_empty() {
        let kind = part.error_kind(netlist, manager, &failure, model.is_none());
        out.error = one_line(&failure);
        out.error_kind = kind as i32;
        if kind == ModelError::MeNoModel {
            out.source = ModelSource::MsNone as i32;
        }
    }
    out
}

pub(super) fn problems(netlist: &Netlist) -> Vec<sim::Problem> {
    let mut manager = library_manager(netlist);
    let models = collect(netlist).into_iter().map(|part| describe(netlist, &part, &mut manager, None, false));
    models
        .filter(|model| model.error_kind() != ModelError::MeNone)
        .map(|model| {
            let kind = match model.error_kind() {
                ModelError::MeNoModel => ProblemKind::PkMissingModel,
                ModelError::MeLibraryNotFound => ProblemKind::PkLibraryNotFound,
                ModelError::MeModelNotInLibrary => ProblemKind::PkModelNotInLibrary,
                ModelError::MePinMismatch => ProblemKind::PkPinMismatch,
                ModelError::MeBadParams => ProblemKind::PkBadParams,
                _ => ProblemKind::PkNetlist,
            };
            sim::Problem { reference: model.reference, ..problem(kind, ProblemSeverity::PsError, model.error) }
        })
        .collect()
}

pub(super) fn list(netlist: &Netlist, request: &sim::GetSimulationModels) -> sim::GetSimulationModelsResponse {
    let mut wanted: BTreeSet<&String> = request.references.iter().collect();
    let all = wanted.is_empty();
    let mut exporter = SpiceExporter::new(netlist, false);
    exporter.read_schematic_and_libraries();
    let mut manager = library_manager(netlist);
    let parts = collect(netlist);
    let mut response = sim::GetSimulationModelsResponse { symbols: parts.len() as i32, ..Default::default() };
    for part in &parts {
        let item = exporter.items().iter().find(|(item, _)| item.ref_name == part.reference);
        let model = describe(netlist, part, &mut manager, item, request.include_params);
        let faulty = model.error_kind() != ModelError::MeNone;
        response.excluded += i32::from(model.exclude_from_sim || model.dnp);
        response.problems += i32::from(faulty);
        if (all || wanted.remove(&part.reference)) && (faulty || !request.only_problems) {
            response.models.push(model);
        }
    }
    response.not_found = wanted.into_iter().cloned().collect();
    response
}
