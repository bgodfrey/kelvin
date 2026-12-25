// Port of KiCad 10.0.8 eeschema/sim/spice_model_parser.cpp.

use crate::io_error::IoError;
use super::library::SimLibrary;
use super::model::SimModel;
use super::spice_grammar::{Rule, parse_unit};
use super::types::{ALL_TYPES, Type, spice_info};
use super::value::Notation;

fn spice_unit_selector(rule: Rule) -> bool {
    matches!(
        rule,
        Rule::DotModelAko | Rule::DotModelCpl | Rule::DotModel | Rule::ModelName | Rule::DotModelType | Rule::Param | Rule::ParamValue | Rule::DotSubckt
    )
}

fn ako_parent<'l>(library: &'l SimLibrary, model_name: &str, ako_name: &str) -> Result<&'l SimModel, IoError> {
    library
        .find_model(ako_name)
        .ok_or_else(|| IoError::new(format!("Could not find parent model '{ako_name}' for \"A Kind Of\" model '{model_name}'")))
}

pub fn read_type(library: &SimLibrary, spice_code: &str, first_pass: bool) -> Result<Option<Type>, IoError> {
    let Ok(root) = parse_unit(spice_code, "Spice_Code", spice_unit_selector) else { return Ok(Some(Type::None)) };
    let Some(node) = root.first() else { return Ok(Some(Type::None)) };
    match node.kind {
        Rule::DotModelAko => {
            if first_pass {
                return Ok(None);
            }
            let model_name = node.children[0].text(spice_code);
            let ako_name = node.children[1].text(spice_code);
            Ok(Some(ako_parent(library, model_name, ako_name)?.get_type()))
        }
        Rule::DotModelCpl => Ok(Some(Type::Rawspice)),
        Rule::DotModel => {
            let (mut param_name, mut type_string, mut level, mut version) = ("", "", "", "");
            for subnode in &node.children {
                match subnode.kind {
                    Rule::DotModelType => {
                        type_string = subnode.text(spice_code);
                        let model_type = read_type_from_spice_strings(type_string, "", "", true);
                        if model_type != Type::Rawspice {
                            return Ok(Some(model_type));
                        }
                    }
                    Rule::Param => param_name = subnode.text(spice_code),
                    Rule::ParamValue if param_name == "level" => level = subnode.text(spice_code),
                    Rule::ParamValue if param_name == "version" => version = subnode.text(spice_code),
                    _ => {}
                }
            }
            Ok(Some(read_type_from_spice_strings(type_string, level, version, false)))
        }
        Rule::DotSubckt => Ok(if first_pass { None } else { Some(Type::Subckt) }),
        _ => Ok(Some(Type::None)),
    }
}

pub fn read_model(model: &mut SimModel, library: &SimLibrary, spice_code: &str) -> Result<(), IoError> {
    let root = parse_unit(spice_code, "Spice_Code", spice_unit_selector).map_err(|e| IoError::new(e.what()))?;
    for node in &root {
        match node.kind {
            Rule::DotModelAko => {
                let model_name = node.children[0].text(spice_code);
                let ako_name = node.children[1].text(spice_code);
                let source = ako_parent(library, model_name, ako_name)?;
                for ii in 0..source.get_param_count() {
                    model.set_param_value(ii, &source.get_param(ii).value, Notation::Si);
                }
                set_params(model, spice_code, &node.children)?;
            }
            Rule::DotModel => set_params(model, spice_code, &node.children)?,
            _ => {}
        }
    }
    model.spice_code = spice_code.to_string();
    Ok(())
}

fn set_params(model: &mut SimModel, spice_code: &str, children: &[super::peg::Node<Rule>]) -> Result<(), IoError> {
    let mut param_name = "";
    for subnode in children {
        match subnode.kind {
            Rule::Param => param_name = subnode.text(spice_code),
            Rule::ParamValue => model.set_param_from_spice_code(param_name, subnode.text(spice_code), Notation::Spice)?,
            _ => {}
        }
    }
    Ok(())
}

pub fn read_type_from_spice_strings(type_string: &str, level: &str, version: &str, skip_default_level: bool) -> Type {
    let input_level = level.split('.').next().unwrap_or_default();
    let input_type = type_string.to_uppercase();
    let vdmos = input_type.starts_with("VDMOS");
    let pchan = vdmos && input_type.contains("PCHAN");
    for candidate in ALL_TYPES {
        let info = spice_info(candidate);
        let candidate_type = info.model_type;
        if candidate_type.is_empty() {
            continue;
        }
        if candidate_type.starts_with("VDMOS") && vdmos {
            if (pchan && candidate_type.ends_with("PCHAN")) || (!pchan && candidate_type.ends_with("NCHAN")) {
                return candidate;
            }
        } else if input_type.starts_with(candidate_type) {
            if info.version != version {
                continue;
            }
            if info.level == input_level {
                return candidate;
            }
            if skip_default_level {
                continue;
            }
            if info.is_default_level && level.is_empty() {
                return candidate;
            }
        }
    }
    Type::Rawspice
}
