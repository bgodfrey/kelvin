// Port of KiCad 10.0.8 eeschema/sim/sim_model_behavioral.cpp.

use std::sync::Arc;

use super::generator::{SpiceGenerator, SpiceItem};
use super::model::{Category, ParamInfo};
use super::types::Type;
use super::value::{self, ValueType};

fn make_params(name: &'static str, description: &'static str, unit: &'static str) -> ParamInfo {
    ParamInfo {
        name: name.into(),
        value_type: ValueType::String,
        unit: unit.into(),
        category: Category::Principal,
        description: description.into(),
        ..ParamInfo::default()
    }
}

pub fn param_infos(model_type: Type) -> Vec<Arc<ParamInfo>> {
    let info = match model_type {
        Type::RBehavioral => make_params("r", "Expression for resistance", "Ω"),
        Type::CBehavioral => make_params("c", "Expression for capacitance", "F"),
        Type::LBehavioral => make_params("l", "Expression for inductance", "H"),
        Type::VBehavioral => make_params("v", "Expression for voltage", "V"),
        _ => make_params("i", "Expression for current", "A"),
    };
    vec![Arc::new(info)]
}

pub fn item_line(generator: &SpiceGenerator, item: &SpiceItem) -> String {
    let mut item = item.clone();
    let expression = value::to_spice(&generator.model.get_param(0).value);
    item.model_name = match generator.model.get_type() {
        Type::VBehavioral => format!("V={expression}"),
        Type::IBehavioral => format!("I={expression}"),
        _ => expression,
    };
    generator.base_item_line(&item)
}
