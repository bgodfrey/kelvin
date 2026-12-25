// Port of KiCad 10.0.8 eeschema/sim/sim_model_subckt.cpp.

use std::borrow::Cow;
use std::sync::Arc;

use crate::io_error::IoError;
use super::model::{ParamInfo, SimModel, SimModelPin};
use super::spice_grammar::{Rule, parse_unit};

fn spice_unit_selector(rule: Rule) -> bool {
    matches!(rule, Rule::DotSubckt | Rule::ModelName | Rule::DotSubcktPinName | Rule::DotSubcktParams | Rule::Param | Rule::ParamValue)
}

pub fn read_model(model: &mut SimModel, spice_code: &str) -> Result<(), IoError> {
    let root = parse_unit(spice_code, "from_content", spice_unit_selector).map_err(|e| IoError::new(e.what()))?;
    for node in root.iter().filter(|node| node.is(Rule::DotSubckt)) {
        for subnode in &node.children {
            match subnode.kind {
                Rule::DotSubcktPinName => {
                    let number = (model.get_pin_count() + 1).to_string();
                    model.add_pin(SimModelPin::new(subnode.text(spice_code), &number));
                }
                Rule::DotSubcktParams => {
                    let mut infos: Vec<ParamInfo> = Vec::new();
                    for subsubnode in &subnode.children {
                        match subsubnode.kind {
                            Rule::Param => infos.push(ParamInfo {
                                name: Cow::Owned(subsubnode.text(spice_code).to_owned()),
                                is_instance_param: true,
                                is_spice_instance_param: true,
                                ..ParamInfo::default()
                            }),
                            Rule::ParamValue => {
                                if let Some(info) = infos.last_mut() {
                                    info.default_value = Cow::Owned(subsubnode.text(spice_code).to_owned());
                                }
                            }
                            _ => {}
                        }
                    }
                    for info in infos {
                        model.add_param(Arc::new(info));
                    }
                }
                _ => {}
            }
        }
    }
    model.spice_code = spice_code.to_string();
    Ok(())
}
