// Port of KiCad 10.0.8 eeschema/sim/sim_model_tline.cpp.

use std::sync::Arc;

use super::generator::{SpiceGenerator, SpiceItem};
use super::model::{Category, ParamInfo};
use super::types::Type;
use super::value::{self, ValueType};

fn make(name: &'static str, unit: &'static str, default: &'static str, description: &'static str, is_instance_param: bool) -> Arc<ParamInfo> {
    Arc::new(ParamInfo {
        name: name.into(),
        value_type: ValueType::Float,
        unit: unit.into(),
        category: Category::Principal,
        default_value: default.into(),
        description: description.into(),
        is_instance_param,
        ..ParamInfo::default()
    })
}

pub fn param_infos(model_type: Type) -> Vec<Arc<ParamInfo>> {
    match model_type {
        Type::TlineZ0 => vec![make("z0", "Ω", "", "Characteristic impedance", true), make("td", "s", "", "Transmission delay", true)],
        _ => vec![
            make("len", "m", "", "Length", true),
            make("r", "Ω/m", "0", "Resistance per length", false),
            make("l", "H/m", "0", "Inductance per length", false),
            make("g", "1/(Ω m)", "0", "Conductance per length", false),
            make("c", "F/m", "0", "Capacitance per length", false),
        ],
    }
}

pub fn model_line(generator: &SpiceGenerator, item: &SpiceItem) -> String {
    let model = generator.model;
    let (mut r, mut l, mut g, mut c, mut len) = ("0".to_string(), "0".to_string(), "0".to_string(), "0".to_string(), "1".to_string());
    match model.get_type() {
        Type::TlineZ0 => {
            let param = |name: &str| value::to_double(&model.find_param(name).expect("a Z0 line has z0 and td").value, f64::NAN);
            let (z0, td) = (param("z0"), param("td"));
            if z0.is_nan() || td.is_nan() {
                return format!(".model {} LTRA()\n", item.model_name);
            }
            l = value::format_g(td * z0);
            c = value::format_g(td / z0);
        }
        _ => {
            let read = |name: &str, target: &mut String| {
                if let Some(param) = model.find_param(name) {
                    *target = value::to_spice(&param.value);
                }
            };
            read("r", &mut r);
            read("l", &mut l);
            read("g", &mut g);
            read("c", &mut c);
            read("len", &mut len);
        }
    }
    format!(".model {} LTRA( r={r} l={l} g={g} c={c} len={len} )\n", item.model_name)
}
