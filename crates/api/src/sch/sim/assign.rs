// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) eeschema/api/api_handler_sch_sim.cpp (typeFromNames, applyPinMap,
// fieldsEqual, handleAssignSimulationModel).

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::path::Path;

use kelvin_engine::core::Engine;
use kelvin_engine::core::sch_typed::{SchEdit, SchematicDraft};
use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::sch::field::{Field, FieldId};
use kelvin_engine::sch::netlist::Netlist;
use kelvin_engine::sch::screen::SchItem;
use kelvin_engine::sch::symbol::Symbol;
use kelvin_engine::sim::lib_mgr::SimLibMgr;
use kelvin_engine::sim::library::SimLibrary;
use kelvin_engine::sim::model::{SimField, SimModel, set_field_value};
use kelvin_engine::sim::types::{ALL_TYPES, Type, device_info, type_info};
use kelvin_engine::sim::value::Notation;
use kelvin_engine::io_error::IoError;
use kelvin_engine::sim::Reporter;

use super::models::{LIBRARY, NAME, Part, collect, describe, is_sim_field, library_manager};
use super::{Answer, SchHandler, one_line, open, with};
use crate::kiapi::backplane::sim::assign_simulation_model::Model;
use crate::kiapi::backplane::sim::{self, ModelError};
use crate::server::bad_request;

const VALUE: &str = "Value";
const MOST_NAMES: usize = 20;

struct Fault(ModelError, String);

impl From<IoError> for Fault {
    fn from(error: IoError) -> Fault {
        Fault(ModelError::MeOther, error.into())
    }
}

struct Plan {
    index: usize,
    units: Vec<(usize, Kiid)>,
    fields: Option<Vec<SimField>>,
    exclude_changed: bool,
}

impl Plan {
    fn changes(&self) -> bool {
        self.fields.is_some() || self.exclude_changed
    }
}

fn type_from_names(device: &str, kind: &str) -> Option<Type> {
    ALL_TYPES.into_iter().filter(|known| *known != Type::None).find(|known| {
        let info = type_info(*known);
        device_info(info.device_type).field_value.eq_ignore_ascii_case(device) && info.field_value.eq_ignore_ascii_case(kind)
    })
}

fn set_params(model: &mut SimModel, params: &[sim::Param]) -> Result<(), Fault> {
    for param in params {
        if model.find_param(&param.name).is_none() {
            return Err(Fault(ModelError::MeBadParams, format!("the model has no parameter '{}'", param.name)));
        }
        model.set_param_value_by_name(&param.name, &param.value, Notation::Si)?;
    }
    Ok(())
}

fn apply_pin_map(model: &mut SimModel, numbers: &[String], pins: &[sim::PinMap]) -> Result<(), Fault> {
    if pins.is_empty() {
        return Ok(());
    }
    let fault = |text: String| Fault(ModelError::MePinMismatch, text);
    let count = model.get_pin_count();
    (0..count).for_each(|index| model.assign_symbol_pin_number_to_model_pin_index(index, ""));
    for pin in pins {
        if !numbers.contains(&pin.pin_number) {
            return Err(fault(format!("the symbol has no pin '{}'", pin.pin_number)));
        }
        if pin.model_node.is_empty() {
            continue;
        }
        let named = (0..count).find(|index| model.get_pin(*index).model_pin_name.eq_ignore_ascii_case(&pin.model_node));
        let placed = || pin.model_node.parse::<usize>().ok().filter(|position| (1..=count).contains(position)).map(|position| position - 1);
        let Some(index) = named.or_else(placed) else {
            let known: Vec<&str> = (0..count).map(|index| model.get_pin(index).model_pin_name.as_str()).collect();
            return Err(fault(format!("the model has no node '{}' (its nodes: {})", pin.model_node, known.join(", "))));
        };
        model.assign_symbol_pin_number_to_model_pin_index(index, &pin.pin_number);
    }
    Ok(())
}

fn enough_pins(what: &str, model: &SimModel, numbers: &[String]) -> Result<(), Fault> {
    if model.get_pin_count() <= numbers.len() {
        return Ok(());
    }
    Err(Fault(ModelError::MePinMismatch, format!("{what} has {} nodes, the symbol {} pins", model.get_pin_count(), numbers.len())))
}

fn library_model(manager: &SimLibMgr, asked: &sim::LibraryModel, numbers: &[String]) -> Result<SimModel, Fault> {
    let mut reporter = Reporter::default();
    let path = manager.resolve_library_path(&asked.library, &mut reporter);
    if asked.library.is_empty() || !Path::new(&path).is_file() {
        return Err(Fault(ModelError::MeLibraryNotFound, format!("library file '{}' not found", asked.library)));
    }
    let library = SimLibrary::create(&path, &mut reporter, &mut |lib, relative, reporter| manager.resolve_embedded_library_path(lib, relative, reporter))?;
    let Some(base) = library.find_shared_model(&asked.name) else {
        let known: Vec<&str> = library.model_names.iter().take(MOST_NAMES).map(String::as_str).collect();
        let more = if library.model_names.len() > MOST_NAMES { ", ..." } else { "" };
        let told = if reporter.has_message() { format!("; {}", reporter.text()) } else { String::new() };
        let text = format!("no model '{}' in '{}' (it has: {}{more}){told}", asked.name, asked.library, known.join(", "));
        return Err(Fault(ModelError::MeModelNotInLibrary, text));
    };
    Ok(SimModel::create_with_base_and_fields(Some(base), numbers, &[], None, 0, &mut reporter))
}

fn stored_library(library: &str, project_dir: &Path) -> String {
    Path::new(library).strip_prefix(project_dir).map_or_else(|_| library.to_owned(), |inside| inside.to_string_lossy().into_owned())
}

fn model_fields(netlist: &Netlist, part: &Part, asked: &Model, pins: &[sim::PinMap]) -> Result<Vec<SimField>, Fault> {
    let stored = part.symbol.2.fields.iter().map(|field| SimField::new(&field.display_name(), &field.text.text));
    let mut fields: Vec<SimField> = stored.filter(|field| !is_sim_field(&field.name)).collect();
    let numbers = part.sorted_pin_numbers(netlist);
    let model = match asked {
        Model::Clear(_) => return Ok(fields),
        Model::Builtin(asked) => {
            let Some(kind) = type_from_names(&asked.device, &asked.r#type).filter(|kind| *kind != Type::Rawspice) else {
                return Err(Fault(ModelError::MeBadParams, format!("no built-in device '{}' of type '{}'", asked.device, asked.r#type)));
            };
            let mut model = SimModel::create_with_pins(kind, &numbers);
            enough_pins("the device", &model, &numbers)?;
            set_params(&mut model, &asked.params)?;
            apply_pin_map(&mut model, &numbers, pins)?;
            model.set_is_stored_in_value(model.has_primary_value());
            model
        }
        Model::Library(asked) => {
            let mut model = library_model(&library_manager(netlist), asked, &numbers)?;
            enough_pins(&format!("model '{}'", asked.name), &model, &numbers)?;
            set_params(&mut model, &asked.params)?;
            apply_pin_map(&mut model, &numbers, pins)?;
            set_field_value(&mut fields, LIBRARY, &stored_library(&asked.library, &netlist.loaded.project_dir));
            set_field_value(&mut fields, NAME, &asked.name);
            model
        }
        Model::Raw(asked) => {
            if asked.primitive.is_empty() {
                return Err(Fault(ModelError::MeBadParams, "a raw SPICE model needs its primitive (the item letter)".to_owned()));
            }
            let mut model = SimModel::create_with_pins(Type::Rawspice, &numbers);
            model.set_param_value_by_name("type", &asked.primitive, Notation::Si)?;
            model.set_param_value_by_name("model", &asked.model, Notation::Si)?;
            if !asked.library.is_empty() {
                model.set_param_value_by_name("lib", &asked.library, Notation::Si)?;
            }
            apply_pin_map(&mut model, &numbers, pins)?;
            model
        }
    };
    model.write_fields(&mut fields);
    Ok(fields)
}

fn differs(part: &Part, fields: &[SimField]) -> bool {
    let old: BTreeMap<_, &str> = part.symbol.2.fields.iter().map(|field| (field.display_name(), field.text.text.as_str())).collect();
    let new: BTreeMap<_, &str> = fields.iter().map(|field| (Cow::Borrowed(field.name.as_str()), field.text.as_str())).collect();
    old != new
}

fn write_fields(symbol: &mut Symbol, fields: &[SimField], text_size: i32) {
    symbol.fields.retain(|field| !is_sim_field(&field.display_name()) || fields.iter().any(|kept| kept.name == field.display_name()));
    for field in fields.iter().filter(|field| field.name.starts_with("Sim.") || field.name == VALUE) {
        if let Some(existing) = symbol.fields.iter_mut().find(|existing| existing.display_name() == field.name) {
            if existing.text.text != field.text {
                existing.set_text(&field.text);
            }
            continue;
        }
        let ordinal = symbol.fields.iter().map(|field| field.ordinal()).max().unwrap_or_default() + 1;
        let mut added = Field::new(FieldId::User, &field.name, ordinal);
        added.set_text(&field.text);
        added.text.size = V2::new(text_size, text_size);
        added.text.visible = false;
        added.text.pos = symbol.position;
        symbol.fields.push(added);
    }
}

fn apply(draft: &mut SchematicDraft, plans: &[Plan], exclude: Option<bool>) -> Answer<()> {
    for plan in plans.iter().filter(|plan| plan.changes()) {
        for &(screen, id) in &plan.units {
            let items = &draft.design().schematic().screens[screen].screen.items;
            let Some(SchItem::Symbol(symbol)) = items.iter().find(|item| item.uuid() == id) else { continue };
            let mut symbol = symbol.clone();
            if let Some(fields) = &plan.fields {
                write_fields(&mut symbol, fields, draft.design().drawing.default_text_size);
            }
            symbol.excluded_from_sim = exclude.unwrap_or(symbol.excluded_from_sim);
            draft.apply(SchEdit::Replace { screen, item: SchItem::Symbol(symbol), lib: None }).map_err(|error| bad_request(error.to_string()))?;
        }
    }
    Ok(())
}

fn plan(netlist: &Netlist, request: &sim::AssignSimulationModel, model: Option<&Model>) -> (Vec<Plan>, Vec<sim::AssignResult>) {
    let parts = collect(netlist);
    let mut plans = Vec::new();
    let mut results = Vec::new();
    for (index, reference) in request.references.iter().enumerate() {
        let mut result = sim::AssignResult { reference: reference.clone(), ..Default::default() };
        let part = parts.iter().find(|part| part.reference == *reference);
        let fields = match (part, model) {
            (None, _) => Err(Fault(ModelError::MeOther, format!("the schematic has no symbol {reference}"))),
            (Some(part), Some(model)) => model_fields(netlist, part, model, &request.pins).map(|fields| differs(part, &fields).then_some(fields)),
            (Some(_), None) => Ok(None),
        };
        match (fields, part) {
            (Ok(fields), Some(part)) => plans.push(Plan {
                index,
                units: part.units.iter().map(|(unit, _)| (unit.0, unit.2.uuid)).collect(),
                fields,
                exclude_changed: request.exclude_from_sim.is_some_and(|exclude| part.units.iter().any(|(unit, _)| unit.2.excluded_from_sim != exclude)),
            }),
            (Err(Fault(kind, text)), _) => {
                result.error_kind = kind as i32;
                result.error = one_line(&text);
            }
            (Ok(_), None) => {}
        }
        results.push(result);
    }
    (plans, results)
}

pub(super) fn assign(handler: &mut SchHandler, engine: &mut Engine, connection: u64, client: &str, request: &sim::AssignSimulationModel) -> Answer<sim::AssignSimulationModelResponse> {
    let loaded = open(engine, handler.held(engine, connection, client), request.document.as_ref())?;
    if request.references.is_empty() {
        return Err(bad_request("no references given"));
    }
    let model = request.model.as_ref().filter(|model| !matches!(model, Model::Clear(false)));
    if model.is_none() && request.exclude_from_sim.is_none() {
        return Err(bad_request("nothing to do: give a model (builtin, library, raw or clear) or exclude_from_sim"));
    }
    let (plans, mut results) = with(&loaded, |netlist| Ok(plan(netlist, request, model)))?;
    let failed = results.iter().filter(|result| !result.error.is_empty()).count();
    let write = !plans.is_empty() && (failed == 0 || request.partial);
    let changed = if write { plans.iter().filter(|plan| plan.changes()).count() } else { 0 };
    if changed > 0 {
        handler.commits.edit_schematic(engine, connection, client, "Assign Simulation Model", |draft| apply(draft, &plans, request.exclude_from_sim))?;
    }
    let after = open(engine, handler.held(engine, connection, client), request.document.as_ref())?;
    with(&after, |netlist| {
        let parts = collect(netlist);
        let mut manager = library_manager(netlist);
        for plan in &plans {
            let result = &mut results[plan.index];
            result.changed = write && plan.changes();
            result.model = parts.iter().find(|part| part.reference == result.reference).map(|part| describe(netlist, part, &mut manager, None, false));
        }
        Ok(())
    })?;
    Ok(sim::AssignSimulationModelResponse { results, changed: changed as i32, failed: failed as i32 })
}
