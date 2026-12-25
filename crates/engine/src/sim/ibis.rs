// Port of KiCad 10.0.8 eeschema/sim/sim_model_ibis.cpp and eeschema/sim/sim_library_ibis.cpp.

use std::sync::Arc;

use crate::io_error::IoError;
use super::generator::SpiceItem;
use super::kibis::waveform::{KibisWaveform, KibisWaveformKind};
use super::kibis::{Kibis, KibisParameter, corner_from_string};
use super::lib_mgr::SimLibMgr;
use super::library::{LIBRARY_FIELD, NAME_FIELD, SimLibrary};
use super::model::{Category, IBIS_DIFF_FIELD, IBIS_MODEL_FIELD, IBIS_PIN_FIELD, IbisData, Kind, ParamInfo, SimModel, SimModelPin, get_field_value};
use super::types::Type;
use super::value::{ValueType, to_double, to_int};
use super::{Reporter, Severity};

fn info(name: &'static str, value_type: ValueType, unit: &'static str, category: Category, default: &'static str, description: &'static str, enum_values: &'static [&'static str]) -> Arc<ParamInfo> {
    Arc::new(ParamInfo {
        name: name.into(),
        value_type,
        unit: unit.into(),
        category,
        default_value: default.into(),
        description: description.into(),
        enum_values,
        ..ParamInfo::default()
    })
}

fn param_infos(model_type: Type) -> Vec<Arc<ParamInfo>> {
    let corners: &[&str] = &["typ", "min", "max"];
    let string = ValueType::String;
    let principal = Category::Principal;
    let waveform = Category::Waveform;
    let mut infos = vec![
        info("vcc", string, "", principal, "typ", "Power supply", corners),
        info("rpin", string, "", principal, "typ", "Parasitic pin resistance", corners),
        info("lpin", string, "", principal, "typ", "Parasitic pin inductance", corners),
        info("cpin", string, "", principal, "typ", "Parasitic pin capacitance", corners),
    ];
    match model_type {
        Type::KibisDriverDc => infos.push(info("dc", string, "", waveform, "hi-Z", "DC Value", &["hi-Z", "low", "high"])),
        Type::KibisDriverRect => infos.extend([
            info("ton", ValueType::Float, "s", waveform, "", "ON time", &[]),
            info("toff", ValueType::Float, "s", waveform, "", "OFF time", &[]),
            info("td", ValueType::Float, "s", waveform, "0", "Delay", &[]),
            info("n", ValueType::Int, "", waveform, "1", "Number of cycles", &[]),
        ]),
        Type::KibisDriverPrbs => infos.extend([
            info("f0", ValueType::Float, "Hz", waveform, "", "Bitrate", &[]),
            info("td", ValueType::Float, "s", waveform, "", "Delay", &[]),
            info("n", ValueType::Int, "", waveform, "", "Number of bits", &[]),
        ]),
        _ => {}
    }
    infos
}

pub fn create(model_type: Type) -> SimModel {
    let data = IbisData { enable_diff: false, source_model: None, ibis_models: Vec::new(), ibis_pins: Vec::new(), component_name: String::new() };
    let mut model = SimModel::with_kind(Kind::Ibis(Box::new(data)), model_type, param_infos(model_type));
    switch_single_ended_diff(&mut model, false);
    model
}

pub fn switch_single_ended_diff(model: &mut SimModel, diff: bool) {
    model.clear_pins();
    if diff {
        model.add_pin(SimModelPin::new("GND", "1"));
        model.add_pin(SimModelPin::new("+", "2"));
        model.add_pin(SimModelPin::new("-", "3"));
    } else {
        model.add_pin(SimModelPin::new("GND", "1"));
        model.add_pin(SimModelPin::new("IN/OUT", "2"));
    }
}

pub fn read_library(library: &mut SimLibrary, reporter: &mut Reporter) {
    let kibis = Kibis::new(&library.file_path, reporter);
    if !kibis.valid {
        reporter.report(&format!("Invalid IBIS file '{}'", library.file_path), Severity::Error);
        return;
    }
    let pins = ["1".to_string(), "2".to_string()];
    for kcomp in &kibis.components {
        let mut model = SimModel::create_with_pins(Type::KibisDevice, &pins);
        let first = kibis.components.iter().find(|component| component.name == kcomp.name).unwrap_or(kcomp);
        if let Some(data) = model.ibis_mut() {
            data.component_name = first.name.clone();
            data.ibis_pins = first.pins.iter().map(|pin| (pin.pin_number.clone(), pin.signal_name.clone())).collect();
        }
        library.model_names.push(kcomp.name.clone());
        library.models.push(Some(Arc::new(model)));
    }
}

pub fn ibis_device(model: &SimModel, item: &SpiceItem, lib_mgr: &SimLibMgr, cache_dir: &str, reporter: &mut Reporter) -> Result<String, IoError> {
    let field = |name: &str| get_field_value(Some(&item.fields), name, None, 0);
    let ibis_lib_filename = field(LIBRARY_FIELD);
    let ibis_comp_name = field(NAME_FIELD);
    let ibis_pin_name = field(IBIS_PIN_FIELD);
    let ibis_model_name = field(IBIS_MODEL_FIELD);
    let diff_mode = field(IBIS_DIFF_FIELD) == "1";
    let mut path_reporter = Reporter::default();
    let path = lib_mgr.resolve_library_path(&ibis_lib_filename, &mut path_reporter);
    if path_reporter.has_message() {
        return Err(IoError::new(path_reporter.text()));
    }
    let mut kibis = Kibis::new(&path, &mut Reporter::default());
    kibis.cache_dir = cache_dir.to_string();
    if !kibis.valid {
        return Err(IoError::new(format!("Invalid IBIS file '{ibis_lib_filename}'")));
    }
    let kcomp = kibis.get_component(&ibis_comp_name).map(|index| &kibis.components[index]);
    let Some(kcomp) = kcomp else { return Err(IoError::new(format!("Could not find IBIS component '{ibis_comp_name}'"))) };
    let Some(kpin) = kcomp.get_pin(&ibis_pin_name).map(|index| &kcomp.pins[index]) else {
        return Err(IoError::new(format!("Could not find IBIS pin '{ibis_pin_name}' in component '{ibis_comp_name}'")));
    };
    let Some(kmodel) = kibis.get_model(&ibis_model_name).map(|index| &kibis.models[index]) else {
        return Err(IoError::new(format!("Could not find IBIS model '{ibis_model_name}'")));
    };
    let param = |name: &str| model.find_param(name).map(|param| param.value.as_str());
    let mut kparams = KibisParameter::default();
    for (name, corner) in [("vcc", &mut kparams.supply), ("rpin", &mut kparams.rpin), ("lpin", &mut kparams.lpin), ("cpin", &mut kparams.cpin)] {
        if let Some(value) = param(name) {
            *corner = corner_from_string(value);
        }
    }
    let double = |name: &str, default: f64| param(name).map_or(default, |value| to_double(value, 0.0));
    kparams.waveform = match model.get_type() {
        Type::KibisDevice => None,
        Type::KibisDriverDc => match param("dc").unwrap_or_default() {
            "hi-Z" => Some(KibisWaveformKind::HighZ),
            "low" => Some(KibisWaveformKind::StuckLow),
            "high" => Some(KibisWaveformKind::StuckHigh),
            _ => None,
        },
        Type::KibisDriverRect => Some(KibisWaveformKind::Rectangular {
            ton: double("ton", 100e-9),
            toff: double("toff", 100e-9),
            delay: double("td", 0.0),
            cycles: param("n").map_or(1, |value| to_int(value, 1)),
        }),
        Type::KibisDriverPrbs => Some(KibisWaveformKind::Prbs {
            bitrate: double("f0", 10e6),
            delay: double("td", 0.0),
            bits: param("n").map_or(10, |value| to_int(value, 0).wrapping_abs()),
        }),
        _ => return Ok(String::new()),
    }
    .map(KibisWaveform::new);
    let mut result = String::new();
    let mut pin_reporter = Reporter::default();
    if model.get_type() == Type::KibisDevice {
        if diff_mode {
            kpin.write_spice_diff_device(&mut result, &item.model_name, kmodel, &kparams, &mut pin_reporter);
        } else {
            kpin.write_spice_device(&mut result, &item.model_name, kmodel, &kparams, &mut pin_reporter);
        }
    } else if diff_mode {
        kpin.write_spice_diff_driver(&mut result, &item.model_name, kmodel, &kparams, &kibis.cache_dir, &mut pin_reporter, reporter)?;
    } else {
        kpin.write_spice_driver(&mut result, &item.model_name, kmodel, &kparams, &kibis.cache_dir, &mut pin_reporter, reporter)?;
    }
    Ok(result)
}
