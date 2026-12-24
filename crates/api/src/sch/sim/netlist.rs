// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) eeschema/api/api_handler_sch_sim.cpp (handleGetSimulationNetlist)
// and eeschema/api/api_sch_sim_run.cpp (TopologyProblems).

use std::collections::BTreeMap;

use kelvin_engine::sch::netlist::Netlist;
use kelvin_engine::sch::netlist::spice::{OPTION_ADJUST_INCLUDE_PATHS, SpiceExporter};
use kelvin_engine::sim::generator::{SpiceGenerator, SpiceItem};
use kelvin_engine::sim::model::SimModel;
use kelvin_engine::sim::types::DeviceType;

use super::{Answer, broken_pins, changes, models, options_from_proto, problem, reporter_problems, setup};
use crate::kiapi::backplane::sim::{self, ProblemKind, ProblemSeverity};

const MOST_FLOATING: usize = 20;
const MOST_USERS_TEXT: usize = 120;

pub(super) fn is_ground(node: &str) -> bool {
    node == "0" || node.eq_ignore_ascii_case("gnd")
}

pub(super) fn enabled<'e>(exporter: &'e SpiceExporter) -> impl Iterator<Item = &'e (SpiceItem, SimModel)> {
    exporter.items().iter().filter(|(_, model)| model.is_enabled())
}

fn net_of<'i>(item: &'i SpiceItem, pin: &str) -> Option<&'i String> {
    item.pin_net_names.get(item.pin_numbers.iter().position(|number| number == pin)?)
}

#[derive(Default)]
struct Joined {
    parent: BTreeMap<String, String>,
}

impl Joined {
    fn root(&mut self, node: &str) -> String {
        let parent = self.parent.entry(node.to_owned()).or_insert_with(|| node.to_owned()).clone();
        if parent == node {
            return parent;
        }
        let root = self.root(&parent);
        self.parent.insert(node.to_owned(), root.clone());
        root
    }

    fn join(&mut self, one: &str, other: &str) {
        let (one, other) = (self.root(one), self.root(other));
        if one != other {
            self.parent.insert(one, other);
        }
    }
}

fn element_pins(item: &SpiceItem, model: &SimModel) -> Vec<(String, String)> {
    if model.get_pin_count() == 0 {
        return item.pin_numbers.iter().map(|number| (number.clone(), String::new())).collect();
    }
    model.get_pins().iter().filter(|pin| !pin.symbol_pin_number.is_empty()).map(|pin| (pin.symbol_pin_number.clone(), pin.model_pin_name.clone())).collect()
}

pub(super) fn topology_problems(exporter: &SpiceExporter) -> Vec<sim::Problem> {
    let key = |node: &str| if is_ground(node) { "0".to_owned() } else { node.to_lowercase() };
    let mut joined = Joined::default();
    let mut users: BTreeMap<String, String> = BTreeMap::new();
    for (item, model) in enabled(exporter) {
        let device = model.get_device_type();
        let isolating = matches!(device, DeviceType::C | DeviceType::I);
        let mos = matches!(device, DeviceType::Nmos | DeviceType::Pmos);
        let mut first: Option<String> = None;
        for (pin, model_pin) in element_pins(item, model) {
            let Some(net) = net_of(item, &pin) else { continue };
            let node = key(net);
            joined.root(&node);
            let who = users.entry(node.clone()).or_default();
            if who.len() < MOST_USERS_TEXT {
                who.push_str(&format!("{}{} pin {pin}", if who.is_empty() { "" } else { ", " }, item.ref_name));
            }
            if isolating || (mos && model_pin.eq_ignore_ascii_case("g")) {
                continue;
            }
            match &first {
                Some(first) => joined.join(first, &node),
                None => first = Some(node),
            }
        }
    }
    let mut ground = users.contains_key("0");
    for (net, pin) in exporter.run().joined_nodes() {
        ground |= is_ground(net);
        joined.join(&key(net), &key(pin));
    }
    if enabled(exporter).next().is_none() {
        return Vec::new();
    }
    if !ground {
        let message = "the circuit has no ground: no net is node 0 (place a GND power symbol; ngspice needs a reference node)";
        return vec![sim::Problem { node: "0".to_owned(), ..problem(ProblemKind::PkNoGround, ProblemSeverity::PsError, message) }];
    }
    let mut nets: BTreeMap<String, &String> = BTreeMap::new();
    for (net, node) in &exporter.run().net_nodes {
        nets.entry(node.to_lowercase()).or_insert(net);
    }
    let grounded = joined.root("0");
    let floating = users.iter().filter(|(node, _)| joined.root(node) != grounded).take(MOST_FLOATING);
    floating
        .map(|(node, who)| sim::Problem {
            node: node.clone(),
            net: nets.get(node).map(|net| (*net).clone()).unwrap_or_default(),
            ..problem(ProblemKind::PkFloatingNode, ProblemSeverity::PsWarning, format!("node {node} has no DC path to ground (connected to: {who})"))
        })
        .collect()
}

fn pin_currents(item: &SpiceItem, model: &SimModel) -> Vec<sim::PinCurrent> {
    let pins = model.get_pins();
    let currents = SpiceGenerator::new(model).current_names(item);
    let pack = |(index, signal): (usize, String)| sim::PinCurrent {
        reference: item.ref_name.clone(),
        pin_number: pins.get(index).map(|pin| pin.symbol_pin_number.clone()).unwrap_or_default(),
        pin_name: pins.get(index).map(|pin| pin.model_pin_name.clone()).unwrap_or_default(),
        vector: signal.to_lowercase(),
        signal,
    };
    currents.into_iter().enumerate().map(pack).collect()
}

fn item_line(item: &SpiceItem, model: &SimModel, text: &str) -> sim::ItemLine {
    let generator = SpiceGenerator::new(model);
    let (name, line) = (generator.item_name(item), generator.item_line(item));
    let at = text.lines().position(|line| line.split_whitespace().next() == Some(name.as_str()));
    let tokens: Vec<&str> = line.lines().next().unwrap_or_default().split_whitespace().collect();
    let raw = model.get_pin_count() == 0;
    let mut from = 1;
    let mut nodes = Vec::new();
    for (index, (pin, model_pin)) in element_pins(item, model).into_iter().enumerate() {
        let Some(node) = net_of(item, &pin).filter(|_| !raw).or_else(|| item.pin_net_names.get(index).filter(|_| raw)) else { continue };
        let token = tokens.iter().enumerate().skip(from).find(|(_, token)| *token == node).map(|(at, _)| at);
        from = token.map_or(from, |at| at + 1);
        let model_node = if raw { (index + 1).to_string() } else { model_pin };
        nodes.push(sim::ItemNode { pin_number: pin, model_node, node: node.clone(), token: token.map_or(-1, |at| at as i32) });
    }
    sim::ItemLine { reference: item.ref_name.clone(), item: name, line, line_number: at.map_or(0, |at| at as i32 + 1), nodes }
}

pub(super) fn describe(netlist: &Netlist, request: &sim::GetSimulationNetlist) -> Answer<sim::GetSimulationNetlistResponse> {
    let mut options = options_from_proto(request.options.as_ref());
    let mut command = request.command.trim().to_owned();
    if command.is_empty() {
        let (saved, saved_options) = setup::saved_command(netlist);
        command = saved;
        if request.options.is_none() {
            options = saved_options.unwrap_or(options) | OPTION_ADJUST_INCLUDE_PATHS;
        }
    }
    let mut exporter = SpiceExporter::new(netlist, false);
    exporter.set_run(changes(&request.directives, &request.overrides, &request.breaks)?);
    let text = exporter.circuit_netlist(&command, options);
    let mut problems = models::problems(netlist);
    if problems.is_empty() {
        problems = reporter_problems(&exporter.reporter);
    }
    problems.extend(topology_problems(&exporter));
    let nodes = exporter.run().net_nodes.iter().map(|(net, node)| sim::NetNode { net: net.clone(), node: node.to_lowercase() });
    Ok(sim::GetSimulationNetlistResponse {
        problems,
        broken: broken_pins(exporter.run()),
        nodes: nodes.collect(),
        items: enabled(&exporter).count() as i32,
        pin_currents: enabled(&exporter).flat_map(|(item, model)| pin_currents(item, model)).collect(),
        lines: enabled(&exporter).map(|(item, model)| item_line(item, model, &text)).collect(),
        directives: exporter.directives().to_vec(),
        netlist: text,
        command,
    })
}
