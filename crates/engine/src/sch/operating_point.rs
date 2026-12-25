// Port of KiCad 10.0.8 eeschema/sch_symbol.cpp: the operating point tokens of SCH_SYMBOL::ResolveTextVar before a
// simulation, where SCHEMATIC::GetOperatingPoint (eeschema/schematic.cpp) has no results and gives "--", and of
// eeschema/sch_edit_frame.cpp (RefreshOperatingPointDisplay: the signal of each model pin of a symbol with other than two pins).

use std::collections::BTreeMap;
use std::path::Path;

use crate::sch::symbol::Symbol;
use crate::sim::Reporter;
use crate::sim::generator::{SpiceGenerator, SpiceItem};
use crate::sim::lib_mgr::{SimLibMgr, SymbolModelInput, sim_environment};
use crate::sim::model::Resolve;

pub fn operating_point_pin(token: &str) -> Option<&str> {
    let rest = token.strip_prefix("OP")?;
    let pin_end = if rest.starts_with(':') { rest.find('.').unwrap_or(rest.len()) } else { 0 };
    let (pin, rest) = rest.split_at(pin_end);
    let mut chars = rest.chars();
    if chars.next().is_none() {
        return Some(pin);
    }
    let rest = chars.as_str();
    let rest = rest.strip_prefix(|c: char| c.is_ascii_digit()).unwrap_or(rest);
    rest.chars().all(|c| c.is_ascii_alphabetic()).then_some(pin)
}

pub struct SimProject<'a> {
    pub dir: Option<&'a Path>,
    pub text_vars: &'a BTreeMap<String, String>,
}

pub fn shown_operating_point<'s>(
    symbol: &Symbol,
    pin: &str,
    input: impl FnOnce() -> SymbolModelInput<'s>,
    resolve: Resolve,
    depth: i32,
    project: &SimProject,
) -> String {
    let pin = pin.to_lowercase();
    let Some(wanted) = pin.strip_prefix(':').filter(|pin| *pin != "power") else { return "--".to_string() };
    let mut lib_mgr = SimLibMgr::new(project.dir.map(Path::to_path_buf), sim_environment(project.text_vars, project.dir));
    let Ok(model) = lib_mgr.create_symbol_model(input(), resolve, depth + 1, &mut Reporter::default()) else { return "?".to_string() };
    let is_model_pin = model.model.get_pins().iter().any(|model_pin| {
        symbol.pins.iter().find(|symbol_pin| symbol_pin.number == model_pin.symbol_pin_number).is_some_and(|symbol_pin| {
            let name = if symbol_pin.alt.is_empty() { &symbol_pin.base_name } else { &symbol_pin.alt };
            name.to_lowercase() == wanted || symbol_pin.number.to_lowercase() == wanted
        })
    });
    if is_model_pin { "--" } else { "?" }.to_string()
}

pub fn model_pin_signals(
    reference: &str,
    input: SymbolModelInput<'_>,
    resolve: Resolve,
    depth: i32,
    project: &SimProject,
) -> Vec<(String, String)> {
    let mut lib_mgr = SimLibMgr::new(project.dir.map(Path::to_path_buf), sim_environment(project.text_vars, project.dir));
    let Ok(model) = lib_mgr.create_symbol_model(input, resolve, depth + 1, &mut Reporter::default()) else { return Vec::new() };
    let item = SpiceItem { ref_name: reference.to_string(), ..SpiceItem::default() };
    let item_name = SpiceGenerator::new(&model.model).item_name(&item);
    model.model.get_pins().iter().map(|pin| (pin.symbol_pin_number.clone(), format!("{item_name}:{}", pin.model_pin_name))).collect()
}
