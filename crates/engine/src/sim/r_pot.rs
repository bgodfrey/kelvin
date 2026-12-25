// Port of KiCad 10.0.8 eeschema/sim/sim_model_r_pot.cpp.

use std::sync::Arc;

use super::generator::{SpiceGenerator, SpiceItem};
use super::model::{Category, ParamInfo};
use super::value::{self, ValueType};

pub fn param_infos() -> Vec<Arc<ParamInfo>> {
    let r = ParamInfo {
        name: "r".into(),
        value_type: ValueType::String,
        unit: "Ω".into(),
        category: Category::Principal,
        description: "Resistance".into(),
        ..ParamInfo::default()
    };
    let pos = ParamInfo {
        name: "pos".into(),
        value_type: ValueType::Float,
        category: Category::Principal,
        default_value: "0.5".into(),
        description: "Wiper position".into(),
        ..ParamInfo::default()
    };
    vec![Arc::new(r), Arc::new(pos)]
}

pub fn model_line(generator: &SpiceGenerator, item: &SpiceItem) -> String {
    let model = generator.model;
    let r = model.find_param("r").map_or("0".to_string(), |p| value::to_spice(&p.value));
    let position = model.find_param("pos").map_or(String::new(), |p| value::to_spice(&p.value));
    if position.is_empty() {
        format!(".model {} potentiometer( r={r} )\n", item.model_name)
    } else {
        format!(".model {} potentiometer( r={r} position={position} )\n", item.model_name)
    }
}

pub fn tuner_command(generator: &SpiceGenerator, item: &SpiceItem, value: f64) -> String {
    format!("altermod @{}[position]={}", generator.item_name(item), value::format_g(value))
}
