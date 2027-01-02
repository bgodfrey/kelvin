// Port of KiCad 10.0.8 eeschema/dialogs/dialog_sim_model.cpp (DIALOG_SIM_MODEL: the model source, device, type, parameters, pin assignments and code preview of a symbol, and the transfer of the model into the symbol's fields).

use crate::core::Effect;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::import::common::embedded_files::{compress_and_encode, decompress_and_decode};
use crate::project::env_vars::Environment;
use crate::pcb::embedded::{EmbeddedFile, EmbeddedFileType, EmbeddedFiles};
use crate::sch::common::{KiidPath, unescape_string};
use crate::sch::eeschema_helpers::{LoadedSchematic, load_schematic_with};
use crate::sch::erc::describe::current_sheet;
use crate::kiid::Kiid;
use crate::sch::connectivity::design::ref_des_prefix;
use crate::sch::connectivity::lib_symbol_text;
use crate::sch::field::{Field, FieldId};
use crate::sch::format::mils_to_iu;
use crate::sch::lib_symbol::{LibItem, str_num_cmp_ignore_case};
use crate::sch::netlist::new_design;
use crate::sch::netlist::spice::symbol_model_input;
use crate::sch::screen::SchItem;
use crate::sch::std_sort;
use crate::sch::symbol::Symbol;
use crate::sim::generator::{SpiceGenerator, SpiceItem};
use crate::project::EMBED_PREFIX;
use crate::sim::lib_mgr::{SimLibMgr, sim_environment};
use crate::sim::library::{LIBRARY_FIELD, NAME_FIELD};
use crate::sim::model::{Category, Dir, Kind, SIM_VALUE_FIELD, SimField, SimModel, read_type_from_fields};
use crate::sim::types::{ALL_DEVICE_TYPES, ALL_TYPES, DeviceType, Type, device_info, type_info};
use crate::libeval::numeric::NumericEvaluator;
use crate::libeval::units::EdaUnits;
use crate::sim::value::{Notation, ValueType, equal, normalize, to_double};
use crate::sim::{Reporter, Severity};

use super::sch_item::placed_symbol;
use super::sim_tuner::write_fields;
use super::args::{ArgDef, ArgKind, Args};
use super::commands::CommandDef;
use super::commit::Commit;
use super::design::{Design, Item};
mod ibis;

use super::{CommandError, Engine, variants};

pub(super) const SIM_MODEL_EDITOR_ARGS: [ArgDef; 5] = [
    ArgDef::new("id", ArgKind::Id, "The symbol.").required(),
    ArgDef::new("sheet_path", ArgKind::Text, "The sheet path of the instance, such as /uuid/uuid; the first path that shows the symbol's sheet by default."),
    ArgDef::new("session", ArgKind::Json, "The working state that an earlier call returned: {fields, stored}. Null or absent: start from the fields of the symbol."),
    ArgDef::new(
        "edit",
        ArgKind::Json,
        "One edit of the working state, as an object with an op: set_source (source: library or builtin), choose_device (device: the Sim.Device value), \
         choose_type (type: an index into the types list), set_param (name, value), evaluate_params (evaluates the expressions of the numeric parameters), set_pin (pin: a symbol pin number; model_pin: the index of a model \
         pin, or null for not connected), set_stored_in_value (on), set_library (path), choose_model (name). Absent: no edit.",
    ),
    ArgDef::new("library_models", ArgKind::Bool, "Whether to list the models of the library in the view. True by default."),
];

pub(super) const SIM_LIBRARY_MODEL_EDITOR_ARGS: [ArgDef; 5] = [
    ArgDef::new("library", ArgKind::Text, "The symbol library.").required(),
    ArgDef::new("symbol", ArgKind::Text, "The symbol of the library.").required(),
    SIM_MODEL_EDITOR_ARGS[2],
    SIM_MODEL_EDITOR_ARGS[3],
    SIM_MODEL_EDITOR_ARGS[4],
];

pub(super) const SIM_SET_LIBRARY_MODEL: CommandDef = CommandDef {
    name: "sim.set_library_model",
    effects: &[Effect::RunsSimulator],
    title: "Set simulation model of a library symbol",
    description: "Writes the working state of sim.library_model_editor into a library symbol, as the OK button of KiCad's Simulation Model \
                  Editor does when the Symbol Properties dialog opens it: the Sim.* fields take the new values (new ones are hidden), Sim.* \
                  fields that the state does not hold are removed, and the Value takes the value of a model kept in the value.",
    args: &[
        ArgDef::new("library", ArgKind::Text, "The symbol library.").required(),
        ArgDef::new("symbol", ArgKind::Text, "The symbol of the library.").required(),
        ArgDef::new("session", ArgKind::Json, "The working state that sim.library_model_editor returned: {fields, stored}.").required(),
    ],
    kicad_actions: &[],
    run: set_library_model,
};

pub(super) const SIM_SET_MODEL: CommandDef = CommandDef {
    name: "sim.set_model",
    effects: &[Effect::RunsSimulator],
    title: "Set simulation model",
    description: "Writes the working state of sim.model_editor into a symbol, as the OK button of KiCad's Simulation Model Editor does: the Sim.* \
                  fields take the new values (new ones are hidden), Sim.* fields that the state does not hold are removed, and the Value takes the \
                  value of a model kept in the value.",
    args: &[
        ArgDef::new("id", ArgKind::Id, "The symbol.").required(),
        ArgDef::new("session", ArgKind::Json, "The working state that sim.model_editor returned: {fields, stored}.").required(),
        ArgDef::new("sheet_path", ArgKind::Text, "The sheet path of the instance, such as /uuid/uuid; the first path that shows the symbol's sheet by default."),
    ],
    kicad_actions: &[],
    run: set_model,
};

struct Setup<'a> {
    reference: String,
    prefix: String,
    symbol_fields: Vec<SimField>,
    pins: Vec<(String, String)>,
    project_dir: Option<PathBuf>,
    environment: Environment,
    embedded: EmbeddedFiles,
    resolve: &'a dyn Fn(&str, i32) -> String,
}

#[derive(Clone)]
struct Session {
    fields: Vec<SimField>,
    stored: bool,
    library: bool,
    pins: Option<Vec<String>>,
    embedded: Vec<EmbeddedFile>,
    memory: Vec<Remembered>,
}

#[derive(Clone)]
struct Remembered {
    type_index: usize,
    fields: Vec<SimField>,
}

fn read_fields(list: &[Value]) -> Option<Vec<SimField>> {
    list.iter().map(|field| Some(SimField::new(field["name"].as_str()?, field["text"].as_str()?))).collect()
}

fn fields_json(fields: &[SimField]) -> Vec<Value> {
    fields.iter().map(|field| json!({ "name": field.name, "text": field.text })).collect()
}

fn read_session(value: &Value) -> Result<Session, CommandError> {
    let bad = || CommandError::bad_argument("session", "is not a state of sim.model_editor");
    let fields = read_fields(value["fields"].as_array().ok_or_else(bad)?).ok_or_else(bad)?;
    let memory = value["memory"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|entry| Some(Remembered { type_index: entry["type"].as_u64()? as usize, fields: read_fields(entry["fields"].as_array()?)? }))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(bad)?;
    let pins = match value["pins"].as_array() {
        Some(list) => Some(list.iter().map(|pin| pin.as_str().map(str::to_string)).collect::<Option<Vec<_>>>().ok_or_else(bad)?),
        None => None,
    };
    let embedded = value["embedded"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|file| {
            let (name, data, hash) = (file["name"].as_str()?, file["data"].as_str()?, file["hash"].as_str()?);
            Some(EmbeddedFile { name: name.to_string(), file_type: EmbeddedFileType::Other, compressed_encoded_data: data.to_string(), data_hash: hash.to_string() })
        })
        .collect::<Option<Vec<_>>>()
        .ok_or_else(bad)?;
    Ok(Session { fields, stored: value["stored"].as_bool().ok_or_else(bad)?, library: value["library"].as_bool().ok_or_else(bad)?, pins, embedded, memory })
}

fn session_json(session: &Session) -> Value {
    json!({ "fields": fields_json(&session.fields), "memory": session.memory.iter().map(|entry| json!({ "type": entry.type_index, "fields": fields_json(&entry.fields) })).collect::<Vec<_>>(), "stored": session.stored, "library": session.library, "pins": session.pins, "embedded": session.embedded.iter().map(|file| json!({ "name": file.name, "data": file.compressed_encoded_data, "hash": file.data_hash })).collect::<Vec<_>>() })
}

pub(super) fn symbol_of(design: &Design, id: Kiid) -> Result<(super::design::DocId, Symbol), CommandError> {
    let (doc, slot) = design.find_one(id)?;
    match design.get(doc, slot) {
        Item::Sch(SchItem::Symbol(symbol)) => Ok((doc, symbol)),
        _ => Err(CommandError::argument("id", format!("{id} is not a symbol"))),
    }
}

pub(super) fn load_copy(design: &Design) -> Result<LoadedSchematic, CommandError> {
    let schematic = design.schematic();
    let root_file = &schematic.screens[schematic.top_levels[0].screen].file;
    load_schematic_with(root_file, |_, _| Ok(schematic.clone())).map_err(|error| CommandError::Text(error.to_string()))
}

pub(super) fn loaded_instance<'a>(loaded: &'a LoadedSchematic, d: &crate::sch::connectivity::design::Design, path: &KiidPath, id: Kiid) -> (usize, usize, &'a Symbol) {
    let sheet = d.sheets.iter().position(|info| info.path == *path).expect("the instance path is a sheet of the hierarchy");
    let screen = d.sheets[sheet].screen;
    let symbol = placed_symbol(&loaded.schematic.screens[screen].screen, id).expect("the loaded copy holds the symbol");
    (sheet, screen, symbol)
}

fn with_setup<R>(design: &Design, path: &KiidPath, symbol: &Symbol, run: impl FnOnce(&Setup) -> Result<R, CommandError>) -> Result<R, CommandError> {
    let loaded = load_copy(design)?;
    let d = new_design(&loaded);
    let (sheet, screen, loaded_symbol) = loaded_instance(&loaded, &d, path, symbol.uuid);
    let current = current_sheet(&d);
    let input = symbol_model_input(&d, screen, loaded_symbol, sheet, current);
    let lib = d.lib_symbol(screen, loaded_symbol);
    let unit = d.unit_selection(loaded_symbol, current);
    let mut pins: Vec<(String, String)> = loaded_symbol
        .pins
        .iter()
        .filter(|pin| {
            let lib_pin = pin.lib_pin.and_then(|index| lib.and_then(|lib| lib.items.get(index)));
            let (pin_unit, body_style) = match lib_pin {
                Some(LibItem::Pin(lib_pin)) => (lib_pin.unit, lib_pin.body_style),
                _ => (0, 0),
            };
            !(unit != 0 && pin_unit != 0 && pin_unit != unit) && body_style < 2
        })
        .map(|pin| (pin.number.clone(), if pin.alt.is_empty() { pin.base_name.clone() } else { pin.alt.clone() }))
        .collect();
    std_sort::sort_by(&mut pins, |a, b| str_num_cmp_ignore_case(&a.0, &b.0).is_lt());
    let project_dir = loaded.project.as_ref().map(|_| loaded.project_dir.clone());
    let text_variables = loaded.project.as_ref().map(|project| project.text_variables()).unwrap_or_default();
    let environment = sim_environment(&text_variables, project_dir.as_deref());
    let resolve = |text: &str, depth: i32| d.symbol_text(screen, loaded_symbol, &unescape_string(text), current, depth);
    let reference = d.symbol_ref(screen, loaded_symbol, sheet, false);
    let embedded = loaded.schematic.embedded_files.clone();
    let setup = Setup { reference, prefix: loaded_symbol.prefix.clone(), symbol_fields: input.fields, pins, project_dir, environment, embedded, resolve: &resolve };
    run(&setup)
}

fn with_library_setup<R>(design: &Design, library: &str, name: &str, run: impl FnOnce(&Setup) -> Result<R, CommandError>) -> Result<R, CommandError> {
    let view = design.library_view(library)?;
    let symbol = view.symbol(name).ok_or_else(|| CommandError::argument("symbol", format!("library {library} has no symbol {name}")))?;
    let flat = view.flatten(symbol);
    let fields: Vec<SimField> = flat
        .ordered_fields()
        .into_iter()
        .filter(|field| field.id == FieldId::Reference || field.id == FieldId::Value || field.display_name().starts_with("Sim."))
        .map(|field| SimField::new(&field.display_name(), &lib_symbol_text(&flat, &unescape_string(&field.text.text), 0)))
        .collect();
    let reference = field_text(&fields, "Reference").to_string();
    let prefix = ref_des_prefix(&reference).to_string();
    let mut pins: Vec<(String, String)> = flat
        .items
        .iter()
        .filter_map(|item| match item {
            LibItem::Pin(pin) if pin.body_style < 2 => Some((pin.number.clone(), pin.name.clone())),
            _ => None,
        })
        .collect();
    std_sort::sort_by(&mut pins, |a, b| str_num_cmp_ignore_case(&a.0, &b.0).is_lt());
    let project_dir = Some(design.dir.clone());
    let environment = sim_environment(&design.text_vars, project_dir.as_deref());
    let resolve = |text: &str, depth: i32| lib_symbol_text(&flat, &unescape_string(text), depth);
    run(&Setup { reference, prefix, symbol_fields: fields, pins, project_dir, environment, embedded: flat.embedded_files.clone(), resolve: &resolve })
}

impl Setup<'_> {
    fn pin_numbers(&self) -> Vec<String> {
        self.pins.iter().map(|(number, _)| number.clone()).collect()
    }

    fn manager(&self) -> SimLibMgr {
        SimLibMgr::new(self.project_dir.clone(), self.environment.clone()).with_embedded_files(&self.embedded)
    }

    fn open(&self, mgr: &mut SimLibMgr) -> Result<Session, CommandError> {
        let input = crate::sim::lib_mgr::SymbolModelInput {
            fields: self.symbol_fields.clone(),
            prefix: &self.prefix,
            unit_pin_numbers: self.pin_numbers(),
            lib_pin_numbers: self.pin_numbers(),
        };
        let model = mgr.create_symbol_model(input, Some(self.resolve), 0, &mut Reporter::default()).map_err(|error| CommandError::Refused(error.into()))?;
        let stored = model.model.is_stored_in_value();
        let mut fields = self.symbol_fields.clone();
        model.model.write_fields(&mut fields);
        let library = !field_text(&fields, LIBRARY_FIELD).is_empty();
        Ok(Session { fields, stored, library, pins: None, embedded: Vec::new(), memory: Vec::new() })
    }

    fn typed_value_model(&self, session: &Session, pins: &[String]) -> Option<SimModel> {
        if !session.stored || session.library {
            return None;
        }
        let model_type = read_type_from_fields(&session.fields, Some(self.resolve), 0, &mut Reporter::default());
        let mut model = SimModel::create_with_pins(model_type, pins);
        let index = model.find_param_index(&model.get_tuner_param()?.info.name)?;
        model.set_param_value(index, field_text(&session.fields, SIM_VALUE_FIELD), Notation::Si);
        model.set_is_stored_in_value(true);
        Some(model)
    }

    fn model(&self, mgr: &mut SimLibMgr, session: &Session, reporter: &mut Reporter) -> (String, SimModel) {
        let pins = self.pin_numbers();
        let made = mgr.create_model_from_fields(&session.fields, Some(self.resolve), 0, &pins, reporter);
        let (name, mut model) = match made {
            Ok(made) if matches!(made.model.kind, Kind::RawSpice) => match self.typed_value_model(session, &pins) {
                Some(model) => (made.name, model),
                None => (made.name, made.model),
            },
            Ok(made) => (made.name, made.model),
            Err(error) => {
                reporter.report(error.message(), Severity::Error);
                (String::new(), SimModel::create_with_pins(Type::None, &pins))
            }
        };
        model.set_is_stored_in_value(session.stored);
        if let Some(pins) = &session.pins {
            for index in 0..model.get_pin_count() {
                model.assign_symbol_pin_number_to_model_pin_index(index, pins.get(index).map_or("", String::as_str));
            }
        }
        (name, model)
    }
}

fn field_text<'a>(fields: &'a [SimField], name: &str) -> &'a str {
    fields.iter().find(|field| field.name == name).map_or("", |field| field.text.as_str())
}

fn set_text(fields: &mut Vec<SimField>, name: &str, text: &str) {
    match fields.iter_mut().find(|field| field.name == name) {
        Some(field) => field.text = text.to_string(),
        None => fields.push(SimField::new(name, text)),
    }
}

fn is_model_field(name: &str) -> bool {
    name.starts_with("Sim.")
}

fn drop_model_fields(fields: &mut Vec<SimField>, keep: &[&str]) {
    fields.retain(|field| !is_model_field(&field.name) || keep.contains(&field.name.as_str()));
}

fn store(session: &mut Session, model: &SimModel) {
    let keep = [LIBRARY_FIELD, NAME_FIELD, ibis::FIELDS[0], ibis::FIELDS[1], ibis::FIELDS[2]];
    drop_model_fields(&mut session.fields, &keep);
    model.write_fields(&mut session.fields);
    session.stored = model.is_stored_in_value();
    session.pins = Some((0..model.get_pin_count()).map(|index| model.get_pin(index).symbol_pin_number.clone()).collect());
}

fn project_relative(setup: &Setup, path: &str) -> String {
    let Some(dir) = setup.project_dir.as_ref() else { return path.to_string() };
    let normal = |text: &str| text.replace('\\', "/");
    let (path_text, dir_text) = (normal(path), normal(&dir.to_string_lossy()));
    let prefix = format!("{}/", dir_text.trim_end_matches('/'));
    match path_text.strip_prefix(&prefix) {
        Some(rest) => rest.to_string(),
        None => path.to_string(),
    }
}

fn embed_file(mgr: &mut SimLibMgr, session: &mut Session, path: &str) -> Result<String, CommandError> {
    let bytes = std::fs::read(path).map_err(|error| CommandError::argument("edit", format!("cannot read '{path}': {error}")))?;
    let name = std::path::Path::new(path).file_name().map(|name| name.to_string_lossy().into_owned()).ok_or_else(|| CommandError::argument("edit", format!("'{path}' names no file")))?;
    let (compressed_encoded_data, data_hash) = compress_and_encode(&bytes);
    session.embedded.retain(|file| file.name != name);
    session.embedded.push(EmbeddedFile { name: name.clone(), file_type: EmbeddedFileType::Other, compressed_encoded_data, data_hash });
    mgr.add_embedded_file(&name, bytes);
    Ok(format!("{EMBED_PREFIX}{name}"))
}

fn type_of_index(index: usize) -> Option<Type> {
    ALL_TYPES.get(index).copied()
}

fn default_type_of_device(device: DeviceType) -> Option<Type> {
    ALL_TYPES.iter().copied().find(|model_type| type_info(*model_type).device_type == device)
}

fn remember(setup: &Setup, mgr: &mut SimLibMgr, session: &mut Session) {
    if session.library {
        return;
    }
    let (_, model) = setup.model(mgr, session, &mut Reporter::default());
    let Some(type_index) = ALL_TYPES.iter().position(|model_type| *model_type == model.get_type()) else { return };
    if model.get_type() == Type::None || matches!(model.kind, Kind::Ibis(_) | Kind::SpiceFallback) {
        return;
    }
    let mut fields = Vec::new();
    model.write_fields(&mut fields);
    session.memory.retain(|entry| entry.type_index != type_index);
    session.memory.push(Remembered { type_index, fields });
}

fn switch_builtin(setup: &Setup, mgr: &mut SimLibMgr, session: &mut Session, model_type: Type) {
    let pins = setup.pin_numbers();
    let kept = ALL_TYPES.iter().position(|candidate| *candidate == model_type).and_then(|index| session.memory.iter().find(|entry| entry.type_index == index)).cloned();
    drop_model_fields(&mut session.fields, &[]);
    session.library = false;
    let model = match kept {
        Some(entry) => {
            session.fields.extend(entry.fields);
            session.pins = None;
            session.stored = false;
            setup.model(mgr, session, &mut Reporter::default()).1
        }
        None => SimModel::create_with_pins(model_type, &pins),
    };
    store(session, &model);
}

fn remembered_type_of_device(session: &Session, device: DeviceType) -> Option<Type> {
    session.memory.iter().rev().filter_map(|entry| type_of_index(entry.type_index)).find(|model_type| type_info(*model_type).device_type == device)
}

fn apply_edit(setup: &Setup, mgr: &mut SimLibMgr, session: &mut Session, edit: &Value, notes: &mut Vec<String>) -> Result<(), CommandError> {
    let text = |key: &str| edit[key].as_str().unwrap_or_default().to_string();
    let pins = setup.pin_numbers();
    let mut ignore = Reporter::default();
    match edit["op"].as_str().unwrap_or_default() {
        "set_source" => match edit["source"].as_str() {
            Some("library") => {
                remember(setup, mgr, session);
                drop_model_fields(&mut session.fields, &[LIBRARY_FIELD]);
                session.stored = false;
                session.pins = None;
                session.library = true;
            }
            Some("builtin") => {
                remember(setup, mgr, session);
                session.library = false;
                let (_, previous) = setup.model(mgr, session, &mut ignore);
                let model_type = if matches!(previous.kind, Kind::Ibis(_) | Kind::SpiceFallback) { Type::None } else { previous.get_type() };
                switch_builtin(setup, mgr, session, model_type);
            }
            _ => return Err(CommandError::bad_argument("edit", "set_source takes the source library or builtin")),
        },
        "choose_device" => {
            let device = ALL_DEVICE_TYPES.iter().copied().find(|device| device_info(*device).field_value == text("device")).ok_or_else(|| CommandError::argument("edit", format!("unknown device '{}'", text("device"))))?;
            remember(setup, mgr, session);
            let model_type = remembered_type_of_device(session, device).or_else(|| default_type_of_device(device)).unwrap_or(Type::None);
            switch_builtin(setup, mgr, session, model_type);
        }
        "choose_type" => {
            let index = edit["type"].as_u64().ok_or_else(|| CommandError::bad_argument("edit", "choose_type takes the index of a type"))?;
            let model_type = type_of_index(index as usize).ok_or_else(|| CommandError::argument("edit", format!("no type {index}")))?;
            remember(setup, mgr, session);
            switch_builtin(setup, mgr, session, model_type);
        }
        "set_param" => {
            let (_, mut model) = setup.model(mgr, session, &mut ignore);
            match model.set_param_value_by_name(&text("name"), &text("value"), Notation::Si) {
                Ok(()) => store(session, &model),
                Err(error) => notes.push(error.into()),
            }
        }
        "evaluate_params" => {
            let (_, mut model) = setup.model(mgr, session, &mut ignore);
            let mut evaluator = NumericEvaluator::new(EdaUnits::Unscaled);
            for index in 0..model.get_param_count() {
                let param = model.get_param(index);
                let typed = param.value.clone();
                if !matches!(param.info.value_type, ValueType::Int | ValueType::Float) || typed.is_empty() || !evaluator.process(&typed) {
                    continue;
                }
                let value = to_double(evaluator.result(), f64::NAN);
                if !value.is_nan() && !equal(value, &typed) {
                    model.set_param_value(index, &normalize(value), Notation::Si);
                }
            }
            store(session, &model);
        }
        "set_pin" => {
            let (_, mut model) = setup.model(mgr, session, &mut ignore);
            let pin = text("pin");
            for index in 0..model.get_pin_count() {
                if model.get_pin(index).symbol_pin_number == pin {
                    model.assign_symbol_pin_number_to_model_pin_index(index, "");
                }
            }
            if let Some(index) = edit["model_pin"].as_u64() {
                model.assign_symbol_pin_number_to_model_pin_index(index as usize, &pin);
            }
            store(session, &model);
        }
        "set_stored_in_value" => {
            let (_, mut model) = setup.model(mgr, session, &mut ignore);
            let on = edit["on"].as_bool().unwrap_or(false);
            model.set_is_stored_in_value(on);
            store(session, &model);
            if !on && model.has_primary_value() {
                set_text(&mut session.fields, SIM_VALUE_FIELD, field_text(&setup.symbol_fields, SIM_VALUE_FIELD));
            }
        }
        "set_library" => {
            let path = if edit["embed"].as_bool().unwrap_or(false) { embed_file(mgr, session, &text("path"))? } else { project_relative(setup, &text("path")) };
            let kept_name = field_text(&session.fields, NAME_FIELD).to_string();
            drop_model_fields(&mut session.fields, &[]);
            session.stored = false;
            session.pins = None;
            session.library = true;
            set_text(&mut session.fields, LIBRARY_FIELD, &path);
            if !path.is_empty() {
                let mut reporter = Reporter::default();
                let found = mgr.create_library_model(&path, &kept_name, &session.fields, Some(setup.resolve), 0, &pins, &mut reporter);
                let known = found.is_ok() && !kept_name.is_empty() && mgr.libraries.values().any(|library| library.find_model(&kept_name).is_some());
                if known {
                    set_text(&mut session.fields, NAME_FIELD, &kept_name);
                    let (_, model) = setup.model(mgr, session, &mut ignore);
                    store(session, &model);
                } else if !kept_name.is_empty() {
                    notes.push(format!("No model named '{kept_name}' in '{path}'."));
                }
            }
        }
        "choose_model" => {
            let name = text("name");
            let path = field_text(&session.fields, LIBRARY_FIELD).to_string();
            drop_model_fields(&mut session.fields, &[LIBRARY_FIELD]);
            set_text(&mut session.fields, NAME_FIELD, &name);
            session.stored = false;
            let mut reporter = Reporter::default();
            match mgr.create_library_model(&path, &name, &session.fields, Some(setup.resolve), 0, &pins, &mut reporter) {
                Ok(made) => store(session, &made.model),
                Err(error) => notes.push(error.into()),
            }
        }
        "set_ibis_pin" | "set_ibis_model" | "set_ibis_diff" | "choose_waveform" => ibis::apply_edit(setup, mgr, session, edit)?,
        other => return Err(CommandError::argument("edit", format!("unknown op '{other}'"))),
    }
    Ok(())
}

fn value_type_name(value_type: ValueType) -> &'static str {
    match value_type {
        ValueType::Bool => "bool",
        ValueType::Int => "int",
        ValueType::Float => "float",
        ValueType::Complex => "complex",
        ValueType::String => "string",
        ValueType::BoolVector => "bool_vector",
        ValueType::IntVector => "int_vector",
        ValueType::FloatVector => "float_vector",
        ValueType::ComplexVector => "complex_vector",
    }
}

const GROUPS: [(Category, &str, bool); 13] = [
    (Category::Principal, "Model", true),
    (Category::Geometry, "Geometry", false),
    (Category::Ac, "AC", true),
    (Category::Dc, "DC", false),
    (Category::SParam, "S-Parameters", false),
    (Category::Capacitance, "Capacitance", false),
    (Category::Temperature, "Temperature", false),
    (Category::Noise, "Noise", false),
    (Category::DistributedQuantities, "Distributed Quantities", false),
    (Category::Waveform, "Waveform", true),
    (Category::LimitingValues, "Limiting Values", false),
    (Category::Advanced, "Advanced", false),
    (Category::Flags, "Flags", false),
];

fn params_view(model: &SimModel) -> Vec<Value> {
    GROUPS
        .iter()
        .filter_map(|(category, title, expanded)| {
            let rows: Vec<Value> = (0..model.get_param_count())
                .filter_map(|index| {
                    let param = model.get_param(index);
                    let info = &param.info;
                    if info.category != *category || info.dir == Dir::Out {
                        return None;
                    }
                    let label = if info.description.is_empty() { info.name.to_string() } else { format!("{} ({})", info.description, info.name) };
                    let value = model.get_param_override(index).value.clone();
                    Some(json!({
                        "name": info.name,
                        "label": label,
                        "value": value,
                        "unit": info.unit,
                        "default": info.default_value,
                        "kind": if info.enum_values.is_empty() { value_type_name(info.value_type) } else { "enum" },
                        "choices": info.enum_values,
                    }))
                })
                .collect();
            (!rows.is_empty()).then(|| json!({ "title": title, "expanded": expanded, "params": rows }))
        })
        .collect()
}

fn preview(setup: &Setup, model: &SimModel, library_model: &str) -> String {
    let mut item = SpiceItem { ref_name: setup.reference.clone(), base_model_name: library_model.to_string(), ..SpiceItem::default() };
    for number in setup.pin_numbers() {
        item.pin_numbers.push(number.clone());
        item.pin_net_names.push(number);
    }
    let generator = SpiceGenerator::new(model);
    item.model_name = generator.model_name(&item);
    generator.preview(&item)
}

fn view(setup: &Setup, mgr: &mut SimLibMgr, session: &Session, notes: Vec<String>) -> Value {
    let mut reporter = Reporter::default();
    let library_path = field_text(&session.fields, LIBRARY_FIELD).to_string();
    let selected_name = field_text(&session.fields, NAME_FIELD).to_string();
    let from_library = session.library;
    let (library_model, model) = setup.model(mgr, session, &mut reporter);
    let model_type = model.get_type();
    let device = type_info(model_type).device_type;
    let devices: Vec<Value> = ALL_DEVICE_TYPES
        .iter()
        .copied()
        .filter(|candidate| device_info(*candidate).show_in_menu || *candidate == device)
        .map(|candidate| {
            let info = device_info(candidate);
            json!({ "device": info.field_value, "description": if info.description.is_empty() { "None" } else { info.description }, "selected": candidate == device })
        })
        .collect();
    let types: Vec<Value> = ALL_TYPES
        .iter()
        .enumerate()
        .filter(|(_, candidate)| {
            let info = type_info(**candidate);
            info.device_type == device && !ibis::is_waveform(**candidate)
        })
        .map(|(index, candidate)| json!({ "index": index, "description": type_info(*candidate).description, "selected": *candidate == model_type }))
        .collect();
    let model_pins: Vec<String> = (0..model.get_pin_count()).map(|index| format!("{} (\"{}\")", index + 1, model.get_pin(index).model_pin_name)).collect();
    let pin_rows: Vec<Value> = setup
        .pins
        .iter()
        .map(|(number, name)| {
            let label = if name.is_empty() { number.clone() } else { format!("{number} (\"{name}\")") };
            json!({ "pin": number, "name": name, "label": label, "model_pin": model.find_model_pin_index(number) })
        })
        .collect();
    let (library_names, descriptions, resolved) = {
        let resolved = if library_path.is_empty() { String::new() } else { mgr.resolve_library_path(&library_path, &mut Reporter::default()) };
        let library = mgr.libraries.get(&resolved);
        let names = library.map(|library| library.model_names.clone()).unwrap_or_default();
        let descriptions: Vec<_> = library
            .map(|library| {
                library
                    .model_names
                    .iter()
                    .enumerate()
                    .map(|(index, name)| {
                        if library.locked.contains(&name.to_lowercase()) {
                            "Locked to PSpice".to_string()
                        } else {
                            library.models.get(index).and_then(|model| model.as_ref()).map(|model| model.get_device_info().description.to_string()).unwrap_or_default()
                        }
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        (names, descriptions, resolved)
    };
    let primary = if model.has_primary_value() {
        let param = model.get_param(0);
        (true, format!("Save parameter '{} ({})' in Value field", param.info.description, param.info.name))
    } else {
        (false, "Save primary parameter in Value field".to_string())
    };
    let mut messages = notes;
    if !selected_name.is_empty() || library_path.is_empty() {
        messages.extend(reporter.messages.iter().map(|(_, text)| text.clone()));
    } else {
        messages.extend(
            reporter
                .messages
                .iter()
                .map(|(_, text)| text)
                .filter(|text| text.contains(" is locked to LTspice.") || text.contains("not a SPICE model."))
                .cloned(),
        );
    }
    let subckt = model.subckt_spice_code();
    json!({
        "reference": setup.reference,
        "source": if from_library { "library" } else { "builtin" },
        "devices": devices,
        "types": types,
        "groups": params_view(&model),
        "pins": pin_rows,
        "model_pins": model_pins,
        "code": preview(setup, &model, &library_model),
        "subckt": subckt,
        "stored_in_value": session.stored,
        "store_label": primary.1,
        "store_enabled": primary.0,
        "library": { "path": library_path, "resolved": resolved, "models": library_names, "descriptions": descriptions, "model": selected_name },
        "ibis": ibis::view(mgr, session, &model),
        "raw_spice": matches!(model.kind, Kind::RawSpice),
        "message": messages.join("\n"),
    })
}

pub(super) fn sim_model_editor(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    let design = engine.design();
    let (doc, symbol) = symbol_of(design, args.id("id"))?;
    let path = variants::instance_path(design, doc, args)?;
    with_setup(design, &path, &symbol, |setup| model_editor_reply(setup, args))
}

fn model_editor_reply(setup: &Setup, args: &Args) -> Result<Value, CommandError> {
    let mut mgr = setup.manager();
    let mut session = match args.opt_json("session").filter(|value| !value.is_null()) {
        Some(value) => read_session(value)?,
        None => setup.open(&mut mgr)?,
    };
    for file in &session.embedded {
        if let Some((data, _)) = decompress_and_decode(&file.compressed_encoded_data, &file.data_hash, true) {
            mgr.add_embedded_file(&file.name, data);
        }
    }
    let mut notes = Vec::new();
    if let Some(edit) = args.opt_json("edit").filter(|value| !value.is_null()) {
        apply_edit(setup, &mut mgr, &mut session, edit, &mut notes)?;
    }
    let mut shown = view(setup, &mut mgr, &session, notes);
    if !args.opt_bool("library_models").unwrap_or(true) {
        shown["library"]["models"] = json!([]);
        shown["library"]["descriptions"] = json!([]);
    }
    Ok(json!({ "session": session_json(&session), "view": shown }))
}

pub(super) fn sim_library_model_editor(engine: &Engine, args: &Args) -> Result<Value, CommandError> {
    with_library_setup(engine.design(), args.text("library"), args.text("symbol"), |setup| model_editor_reply(setup, args))
}

fn set_library_model(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let (library, name) = (args.text("library"), args.text("symbol"));
    let doc = commit.open_library(library)?;
    let session = read_session(args.json("session"))?;
    let original = with_library_setup(commit.design(), library, name, |setup| Ok(setup.symbol_fields.clone()))?;
    let Some(mut symbol) = commit.design().lib(doc).symbol(name).cloned() else {
        return Err(CommandError::argument("symbol", format!("library {library} has no symbol {name}")));
    };
    store_model_fields(&mut symbol.fields, &session, &original, |field| field.display_name().into_owned(), mils_to_iu(50.0));
    for file in used_embedded_files(&session) {
        symbol.embedded_files.insert(file.name.clone(), file);
    }
    commit.set_library_symbol(doc, name, Some(symbol));
    Ok(())
}

fn store_model_fields(fields: &mut Vec<Field>, session: &Session, original: &[SimField], name_of: impl Fn(&Field) -> String, text_size: i32) {
    let wanted: Vec<&SimField> = session.fields.iter().filter(|field| field.name != "Reference").collect();
    let value_changed = wanted.iter().find(|field| field.name == SIM_VALUE_FIELD).filter(|field| field_text(original, SIM_VALUE_FIELD) != field.text);
    fields.retain(|field| !is_model_field(&field.display_name()) || wanted.iter().any(|kept| kept.name == field.display_name()));
    let mut written: Vec<SimField> = fields.iter().map(|field| SimField::new(&name_of(field), &field.text.text)).collect();
    for field in wanted.iter().filter(|field| is_model_field(&field.name)) {
        set_text(&mut written, &field.name, &field.text);
    }
    if let Some(value) = value_changed {
        set_text(&mut written, SIM_VALUE_FIELD, &value.text);
    }
    write_fields(fields, written, name_of, text_size);
}

fn used_embedded_files(session: &Session) -> Vec<EmbeddedFile> {
    let library = field_text(&session.fields, LIBRARY_FIELD);
    session.embedded.iter().filter(|file| library == format!("{EMBED_PREFIX}{}", file.name)).cloned().collect()
}

fn set_model(commit: &mut Commit, args: &Args) -> Result<(), CommandError> {
    let id = args.id("id");
    let design = commit.design();
    let (doc, mut symbol) = symbol_of(design, id)?;
    if !design.schematic().variants.get_current_variant().is_empty() {
        return Err(CommandError::Refused("a simulation model for a design variant is not ported: the simulator reads no variant".to_string()));
    }
    let session = read_session(args.json("session"))?;
    let path = variants::instance_path(design, doc, args)?;
    let original = with_setup(design, &path, &symbol, |setup| Ok(setup.symbol_fields.clone()))?;
    store_model_fields(&mut symbol.fields, &session, &original, |field| field.name.clone(), design.drawing.default_text_size);
    let used = used_embedded_files(&session);
    if !used.is_empty() {
        commit.edit_schematic_embedded_files(|files, _| {
            for file in used {
                files.insert(file.name.clone(), file);
            }
        });
    }
    commit.modify(doc, id, |item| *item = Item::Sch(SchItem::Symbol(symbol)))
}
