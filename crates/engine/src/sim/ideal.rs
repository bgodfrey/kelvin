// Port of KiCad 10.0.8 eeschema/sim/sim_model_ideal.cpp.

use std::sync::Arc;

use super::generator::{SpiceGenerator, SpiceItem};
use super::model::{Category, ParamInfo};
use super::types::Type;
use super::value::{self, ValueType};

fn make_param_info(name: &'static str, description: &'static str, unit: &'static str) -> ParamInfo {
    ParamInfo {
        name: name.into(),
        value_type: ValueType::Float,
        unit: unit.into(),
        category: Category::Principal,
        description: description.into(),
        ..ParamInfo::default()
    }
}

pub fn param_infos(model_type: Type) -> Vec<Arc<ParamInfo>> {
    let info = match model_type {
        Type::R => make_param_info("r", "Resistance", "Ω"),
        Type::C => make_param_info("c", "Capacitance", "F"),
        _ => make_param_info("l", "Inductance", "H"),
    };
    vec![Arc::new(info)]
}

pub fn item_line(generator: &SpiceGenerator, item: &SpiceItem) -> String {
    let mut item = item.clone();
    item.model_name = value::to_spice(&generator.model.get_param(0).value);
    if item.model_name.is_empty() { String::new() } else { generator.base_item_line(&item) }
}

pub fn tuner_command(generator: &SpiceGenerator, item: &SpiceItem, value: f64) -> String {
    format!("alter @{}={}", generator.item_name(item), value::format_g(value))
}
