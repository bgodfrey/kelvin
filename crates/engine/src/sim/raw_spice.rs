// Port of KiCad 10.0.8 eeschema/sim/sim_model_raw_spice.cpp.

use std::sync::Arc;

use super::model::{Category, ParamInfo};
use super::value::ValueType;

pub const LIB_PARAM: usize = 2;

pub fn param_infos() -> Vec<Arc<ParamInfo>> {
    [("type", "Spice element type"), ("model", "Model name or value"), ("lib", "Library path to include")]
        .into_iter()
        .map(|(name, description)| {
            Arc::new(ParamInfo {
                name: name.into(),
                value_type: ValueType::String,
                category: Category::Principal,
                description: description.into(),
                is_spice_instance_param: true,
                ..ParamInfo::default()
            })
        })
        .collect()
}
