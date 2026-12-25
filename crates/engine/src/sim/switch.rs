// Port of KiCad 10.0.8 eeschema/sim/sim_model_switch.cpp.

use std::sync::Arc;

use super::generator::{SpiceGenerator, SpiceItem};
use super::model::{Category, ParamInfo, SimModelPin};
use super::types::Type;
use super::value::ValueType;

fn make(name: &'static str, value_type: ValueType, unit: &'static str, default: &'static str, description: &'static str, spice_model_name: &'static str) -> ParamInfo {
    ParamInfo {
        name: name.into(),
        value_type,
        unit: unit.into(),
        category: Category::Principal,
        default_value: default.into(),
        description: description.into(),
        spice_model_name: spice_model_name.into(),
        ..ParamInfo::default()
    }
}

pub fn param_infos(model_type: Type) -> Vec<Arc<ParamInfo>> {
    let voltage = model_type == Type::SwV;
    let (threshold, hysteresis) = if voltage {
        (make("thr", ValueType::Float, "V", "0", "Threshold voltage", "vt"), make("his", ValueType::Float, "V", "0", "Hysteresis voltage", "vh"))
    } else {
        (make("thr", ValueType::Float, "A", "0", "Threshold current", "it"), make("his", ValueType::Float, "A", "0", "Hysteresis current", "ih"))
    };
    let mut ic = make("ic", ValueType::String, "", if voltage { "none" } else { "1" }, "Initial state", "");
    ic.is_spice_instance_param = true;
    ic.enum_values = &["none", "off", "on"];
    vec![
        Arc::new(threshold),
        Arc::new(hysteresis),
        Arc::new(make("ron", ValueType::Float, "Ω", "1", "Resistance when closed", "")),
        Arc::new(make("roff", ValueType::Float, "Ω", "1e+12", "Resistance when open", "")),
        Arc::new(ic),
    ]
}

pub fn pins<'a>(generator: &SpiceGenerator<'a>) -> Vec<&'a SimModelPin> {
    let model = generator.model;
    match model.get_type() {
        Type::SwV => vec![model.get_pin(2), model.get_pin(3), model.get_pin(0), model.get_pin(1)],
        _ => vec![model.get_pin(2), model.get_pin(3)],
    }
}

pub fn item_line(generator: &SpiceGenerator, item: &SpiceItem) -> String {
    match generator.model.get_type() {
        Type::SwV => generator.base_item_line(item),
        _ => {
            if item.pin_net_names.len() < 2 {
                return String::new();
            }
            let vsource_name = format!("V__{}", item.ref_name);
            let mut result = format!("{} {} 0\n", item.pin_net_names[0], item.pin_net_names[1]);
            let mut current = item.clone();
            current.model_name = format!("{vsource_name} {}", item.model_name);
            result.push_str(&generator.base_item_line(&current));
            result
        }
    }
}

pub fn item_params(generator: &SpiceGenerator) -> String {
    let model = generator.model;
    let mut result = String::new();
    for ii in 0..model.get_param_count() {
        let param = model.get_param(ii);
        if param.info.is_spice_instance_param && param.value != "none" {
            result.push(' ');
            result.push_str(&param.value);
        }
    }
    result
}
