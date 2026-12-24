// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) eeschema/api/api_sch_sim_run.cpp (CIRCUIT, SetRun) and
// eeschema/netlist_exporters/netlist_exporter_spice.cpp (applyFieldOverrides, applyParamOverrides, PIN_BREAK, SetExtraDirectives,
// and the order, the excluded units and the ground names of ReadSchematicAndLibraries and ConvertToSpiceMarkup).

use std::collections::{BTreeMap, BTreeSet};

use crate::sch::common::unescape_string;
use crate::sim::generator::{SpiceGenerator, SpiceItem};
use crate::sim::model::{Category, SimField, SimModel};
use crate::sim::value::Notation;
use crate::sim::{Reporter, Severity};

use super::base::SymbolRef;
use super::spice::{SpiceExporter, convert_to_spice_markup};

#[derive(Debug, Clone, Default)]
pub struct PinBreak {
    pub reference: String,
    pub pin: String,
    pub insert: String,
    node: Option<String>,
}

impl PinBreak {
    pub fn new(reference: &str, pin: &str, insert: &str) -> PinBreak {
        PinBreak { reference: reference.to_owned(), pin: pin.to_owned(), insert: insert.to_owned(), node: None }
    }

    fn name(&self) -> String {
        format!("{}_{}", self.reference, self.pin).chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).collect()
    }

    fn new_node(&self) -> String {
        format!("brk_{}", self.name())
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BrokenPin {
    pub reference: String,
    pub pin: String,
    pub net_node: String,
    pub pin_node: String,
    pub insert: String,
}

#[derive(Debug, Clone, Default)]
pub struct RunChanges {
    pub overrides: BTreeMap<String, Vec<(String, String)>>,
    pub breaks: Vec<PinBreak>,
    pub directives: Vec<String>,
    pub saves: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct RunCircuit {
    pub(super) changes: RunChanges,
    pub(super) lines: Vec<String>,
    pub net_nodes: BTreeMap<String, String>,
    pub broken: Vec<BrokenPin>,
    pub saved_requested_only: bool,
}

fn is_value(field: &str) -> bool {
    field.is_empty() || field.eq_ignore_ascii_case("Value")
}

fn set_field(fields: &mut Vec<SimField>, name: &str, value: &str) {
    let mut found = false;
    for field in fields.iter_mut().filter(|field| field.name == name) {
        field.text = value.to_owned();
        found = true;
    }
    if !found {
        fields.push(SimField::new(name, value));
    }
}

impl RunCircuit {
    pub(super) fn override_fields(&self, reference: &str, fields: &mut Vec<SimField>, item: &mut SpiceItem) {
        for (field, value) in self.changes.overrides.get(reference).into_iter().flatten() {
            let name = match field.as_str() {
                field if is_value(field) => "Value",
                field if field.starts_with("Sim.") => field,
                _ => continue,
            };
            set_field(fields, name, value);
            set_field(&mut item.fields, name, value);
        }
    }

    pub(super) fn override_params(&self, reference: &str, had_sim_fields: bool, model: &mut SimModel, reporter: &mut Reporter) {
        for (field, value) in self.changes.overrides.get(reference).into_iter().flatten() {
            let param = if is_value(field) {
                if !had_sim_fields {
                    continue;
                }
                let tuned = model.get_tuner_param().map(|param| param.info.name.clone());
                tuned.or_else(|| {
                    let mut params = (0..model.get_param_count()).map(|index| model.get_param(index));
                    params.find(|param| param.info.category == Category::Principal).map(|param| param.info.name.clone())
                })
            } else if field.starts_with("Sim.") {
                continue;
            } else {
                model.find_param(field).map(|param| param.info.name.clone())
            };
            let Some(param) = param else {
                let shown = if field.is_empty() { "Value" } else { field };
                reporter.report(&format!("Override: {reference} has no parameter '{shown}'"), Severity::Error);
                continue;
            };
            if let Err(error) = model.set_param_value_by_name(&param, value, Notation::Si) {
                reporter.report(&format!("Override: {reference} {field}: {}", error.0), Severity::Error);
            }
        }
    }

    pub(super) fn break_pin(&mut self, reference: &str, pin: &str, net_name: String, nets: &mut BTreeSet<String>) -> String {
        let mut net_name = net_name;
        for pin_break in self.changes.breaks.iter_mut().filter(|asked| asked.reference == reference && asked.pin == pin) {
            nets.insert(net_name.clone());
            pin_break.node = Some(std::mem::replace(&mut net_name, pin_break.new_node()));
        }
        net_name
    }

    pub fn joined_nodes(&self) -> impl Iterator<Item = (&str, &str)> {
        self.broken.iter().map(|pin| (pin.net_node.as_str(), pin.pin_node.as_str()))
    }
}

pub fn net_node_name(net_name: &str) -> String {
    let name = convert_to_spice_markup(&unescape_string(net_name));
    let last = |name: &str| name.rsplit('/').next().unwrap_or_default().to_owned();
    let local = last(&name);
    let ground = local == "0" || local.eq_ignore_ascii_case("gnd");
    if crate::backplane::compatible() && ground && !unescape_string(&last(net_name)).contains('/') && !name.ends_with(&format!("//{local}")) {
        return local;
    }
    name
}

impl<'a> SpiceExporter<'_, 'a> {
    pub(super) fn exported_symbols(&self, sheet: usize) -> Vec<SymbolRef<'a>> {
        if !crate::backplane::compatible() {
            return self.n.sheet_symbols(sheet);
        }
        let mut symbols = self.n.sheet_symbols_by_uuid(sheet);
        symbols.retain(|s| !self.n.resolve_excluded_from_sim(s.0, s.2, sheet));
        symbols
    }

    pub fn set_run(&mut self, changes: RunChanges) {
        self.run = RunCircuit { changes, ..RunCircuit::default() };
    }

    pub fn run(&self) -> &RunCircuit {
        &self.run
    }

    pub(super) fn begin_run(&mut self) {
        self.run.net_nodes.clear();
        self.run.broken.clear();
        self.run.changes.breaks.iter_mut().for_each(|pin_break| pin_break.node = None);
    }

    pub(super) fn finish_run(&mut self) {
        let mut lines = self.run.changes.directives.clone();
        let mut broken = Vec::new();
        for pin_break in &self.run.changes.breaks {
            let Some(node) = &pin_break.node else {
                self.reporter.report(&format!("Break: the netlist has no pin {} of {}", pin_break.pin, pin_break.reference), Severity::Error);
                continue;
            };
            let insert = match pin_break.insert.trim() {
                "" => "Vbrk_{name} {net} {pin} dc 0 ac 0",
                insert => insert,
            };
            let insert = insert.replace("{net}", node).replace("{pin}", &pin_break.new_node()).replace("{name}", &pin_break.name());
            lines.push(insert.clone());
            broken.push(BrokenPin { reference: pin_break.reference.clone(), pin: pin_break.pin.clone(), net_node: node.clone(), pin_node: pin_break.new_node(), insert });
        }
        self.run.broken = broken;
        let saves = if self.run.changes.saves.is_empty() || self.reporter.has_error() { None } else { self.save_lines() };
        self.run.saved_requested_only = saves.is_some();
        lines.extend(saves.into_iter().flatten());
        self.run.lines = lines;
    }

    fn two_pin_item(&self, name: &str) -> Option<String> {
        let named = |(item, model): &(SpiceItem, SimModel)| {
            let item_name = SpiceGenerator::new(model).item_name(item).to_lowercase();
            let asked = item.ref_name.to_lowercase() == name || item_name == name;
            (model.is_enabled() && model.get_pin_count() == 2 && asked).then_some(item_name)
        };
        self.items().iter().filter_map(named).next_back().filter(|item| item.starts_with(['r', 'c', 'l', 'v', 'i', 'd']))
    }

    fn save_lines(&self) -> Option<Vec<String>> {
        let mut saves = BTreeSet::new();
        let mut probes = BTreeSet::new();
        for asked in &self.run.changes.saves {
            let signal = asked.trim().to_lowercase().replace(' ', "");
            let inner = |prefix: &str| signal.strip_prefix(prefix).and_then(|rest| rest.strip_suffix(')')).filter(|inner| !inner.is_empty());
            if let Some(name) = inner("i(") {
                let item = self.two_pin_item(name)?;
                if item.starts_with('v') {
                    saves.insert(format!("i({item})"));
                } else {
                    probes.insert(format!("i({item})"));
                    saves.insert(format!("{item}#branch"));
                }
                continue;
            }
            let signal = inner("v(").unwrap_or(&signal);
            let rooted = format!("/{signal}");
            let same = |name: &str| name == signal || name == rooted;
            let nodes = self.run.net_nodes.iter().map(|(net, node)| (net.to_lowercase(), node.to_lowercase()));
            let node = nodes.filter(|(net, node)| same(net) || same(node)).map(|(_, node)| node).next_back()?;
            if node.is_empty() || node == "0" || node.contains([' ', ',', '(', ')']) {
                return None;
            }
            saves.insert(format!("v({node})"));
        }
        let save = saves.iter().fold(".save".to_owned(), |line, vector| format!("{line} {vector}"));
        Some(std::iter::once(save).chain(probes.iter().map(|probe| format!(".probe {probe}"))).collect())
    }
}
