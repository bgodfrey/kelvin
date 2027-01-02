use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::geom::V2;
use crate::geom::box2::Box2I;
use crate::sch::bounding_box::symbol_body_bbox;
use crate::sch::common::unescape_string;
use crate::sch::connectivity::items::ItemType;
use crate::sch::format::mils_to_iu;
use crate::sch::netlist::spice::SpiceExporter;
use crate::sch::netlist::spice_run::net_node_name;
use crate::sch::screen::SchItem;
use crate::sim::common_models::{Part, PartPin, reference_prefix};
use crate::sim::generator::{SpiceGenerator, SpiceItem};
use crate::sim::model::{Kind, SimModel};

use super::SimType;
use super::circuit_model::command_to_sim_type;
use super::press::NO_SOURCE;

const TIE: &str = "100M";
const STEADIER: &str = ".option method=gear reltol=0.01 chgtol=1e-11";
const MOST_NAMED: usize = 4;

#[derive(Debug, Clone, PartialEq)]
pub enum Repair {
    AddGround { screen: usize, at: [i64; 2] },
    TieToGround { net: String, screen: usize, at: [i64; 2], ohms: &'static str },
    AddSource,
    UseModel { reference: String, label: String, fields: Vec<(String, String)> },
    LeaveOut { reference: String },
    SetLibrary { references: Vec<String>, library: String },
    SetCommand { label: String, command: String },
    EditValue { reference: String },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Problem {
    pub kind: &'static str,
    pub title: String,
    pub cause: String,
    pub recovery: String,
    pub parts: Vec<String>,
    pub nets: Vec<String>,
    pub repairs: Vec<Repair>,
}

impl Repair {
    fn to_json(&self) -> Value {
        match self {
            Repair::AddGround { screen, at } => json!({ "do": "add_ground", "label": "Add ground", "screen": screen, "at": at }),
            Repair::TieToGround { net, screen, at, ohms } => json!({ "do": "tie_to_ground", "label": format!("Add {ohms}Ω to ground"), "net": net, "screen": screen, "at": at, "ohms": ohms }),
            Repair::AddSource => json!({ "do": "add_source", "label": "Add voltage source" }),
            Repair::UseModel { reference, label, fields } => {
                let fields: serde_json::Map<String, Value> = fields.iter().map(|(name, text)| (name.clone(), json!(text))).collect();
                json!({ "do": "use_model", "label": label, "reference": reference, "fields": fields })
            }
            Repair::LeaveOut { reference } => json!({ "do": "leave_out", "label": format!("Leave {reference} out"), "reference": reference }),
            Repair::SetLibrary { references, library } => json!({ "do": "set_library", "label": format!("Use {library}"), "references": references, "library": library }),
            Repair::SetCommand { label, command } => json!({ "do": "set_command", "label": label, "command": command }),
            Repair::EditValue { reference } => json!({ "do": "edit_value", "label": format!("Edit {reference}"), "reference": reference }),
        }
    }
}

impl Problem {
    pub fn to_json(&self) -> Value {
        json!({
            "kind": self.kind, "title": self.title, "cause": self.cause, "recovery": self.recovery, "parts": self.parts, "nets": self.nets,
            "repairs": self.repairs.iter().map(Repair::to_json).collect::<Vec<_>>(),
        })
    }
}

fn grounded(net: &str) -> bool {
    net == "0" || net.eq_ignore_ascii_case("gnd")
}

fn open_net(net: &str) -> bool {
    net.starts_with("unconnected-") || net.starts_with("nc-")
}

fn shown(net: &str) -> String {
    unescape_string(net)
}

fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [only] => only.clone(),
        [first, second] => format!("{first} and {second}"),
        _ if names.len() <= MOST_NAMED => format!("{} and {}", names[..names.len() - 1].join(", "), names[names.len() - 1]),
        _ => format!("{} and {} more", names[..MOST_NAMED - 1].join(", "), names.len() - MOST_NAMED + 1),
    }
}

struct Element {
    reference: String,
    name: String,
    letter: char,
    nodes: Vec<String>,
    line: String,
}

impl Element {
    fn of(item: &SpiceItem, model: &SimModel) -> Element {
        let generator = SpiceGenerator::new(model);
        let name = generator.item_name(item).to_lowercase();
        let letter = name.chars().next().unwrap_or(' ');
        Element {
            reference: item.ref_name.clone(),
            letter,
            nodes: generator.item_pins(item).split_whitespace().map(|node| node.trim_matches(['[', ']', '%', '(', ')']).to_lowercase()).filter(|node| !node.is_empty()).collect(),
            line: generator.item_line(item),
            name,
        }
    }

    fn conducting(&self) -> Vec<(&str, &str)> {
        let pair = |a: usize, b: usize| self.nodes.get(a).zip(self.nodes.get(b)).map(|(a, b)| (a.as_str(), b.as_str()));
        match self.letter {
            'c' | 'i' | 'f' | 'g' | 'k' => Vec::new(),
            'b' if self.line.to_lowercase().contains(" i=") => Vec::new(),
            'r' | 'l' | 'v' | 'e' | 'h' | 'b' | 'd' | 's' | 'w' => pair(0, 1).into_iter().collect(),
            'm' => pair(0, 2).into_iter().collect(),
            't' | 'o' => pair(0, 2).into_iter().chain(pair(1, 3)).collect(),
            _ => self.nodes.array_windows().map(|[a, b]| (a.as_str(), b.as_str())).collect(),
        }
    }

    fn fixes_voltage(&self) -> Option<(&str, &str)> {
        (matches!(self.letter, 'v' | 'e' | 'h' | 'l') && self.nodes.len() >= 2).then(|| (self.nodes[0].as_str(), self.nodes[1].as_str()))
    }
}

#[derive(Default)]
struct Groups<'n> {
    parent: HashMap<&'n str, &'n str>,
}

impl<'n> Groups<'n> {
    fn root(&self, mut node: &'n str) -> &'n str {
        while let Some(next) = self.parent.get(node) {
            node = next;
        }
        node
    }

    fn join(&mut self, a: &'n str, b: &'n str) -> bool {
        let (a, b) = (self.root(a), self.root(b));
        if a != b {
            self.parent.insert(a, b);
        }
        a != b
    }
}

pub struct Circuit<'e, 'n, 'a> {
    exporter: &'e SpiceExporter<'n, 'a>,
    elements: Vec<Element>,
}

fn ground_name(node: &str) -> &str {
    if grounded(node) { "0" } else { node }
}

impl<'e, 'n, 'a> Circuit<'e, 'n, 'a> {
    pub fn new(exporter: &'e SpiceExporter<'n, 'a>) -> Circuit<'e, 'n, 'a> {
        let elements = exporter.items().iter().filter(|(_, model)| model.is_enabled()).map(|(item, model)| Element::of(item, model)).collect();
        Circuit { exporter, elements }
    }

    fn original(&self, node: &str) -> String {
        self.exporter.schematic_net(node).map_or_else(|| node.to_owned(), str::to_owned)
    }

    fn has_ground(&self) -> bool {
        self.elements.iter().any(|element| element.nodes.iter().any(|node| grounded(node)))
    }

    pub fn floating(&self) -> Vec<Vec<&str>> {
        let mut groups = Groups::default();
        let mut nodes: Vec<&str> = vec!["0"];
        for element in &self.elements {
            nodes.extend(element.nodes.iter().map(|node| ground_name(node)));
            for (a, b) in element.conducting() {
                groups.join(ground_name(a), ground_name(b));
            }
        }
        let ground = groups.root("0");
        let mut islands: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for node in nodes {
            let root = groups.root(node);
            if root != ground {
                islands.entry(root).or_default().insert(node);
            }
        }
        islands.into_values().map(|island| island.into_iter().collect()).collect()
    }

    fn voltage_loop(&self) -> Option<(Vec<String>, Vec<String>)> {
        let mut groups = Groups::default();
        let mut kept: Vec<(&str, &str, &Element)> = Vec::new();
        for element in &self.elements {
            let Some((a, b)) = element.fixes_voltage().map(|(a, b)| (ground_name(a), ground_name(b))) else { continue };
            if groups.join(a, b) {
                kept.push((a, b, element));
                continue;
            }
            let mut came_from: HashMap<&str, (&str, &Element)> = HashMap::new();
            let mut queue = vec![a];
            while let Some(node) = queue.pop() {
                for (x, y, through) in &kept {
                    for (from, to) in [(*x, *y), (*y, *x)] {
                        if from == node && to != a && !came_from.contains_key(to) {
                            came_from.insert(to, (from, through));
                            queue.push(to);
                        }
                    }
                }
            }
            let (mut parts, mut nets, mut node) = (vec![element.reference.clone()], BTreeSet::from([a, b]), b);
            while let Some((from, through)) = came_from.get(node).filter(|_| node != a) {
                parts.push(through.reference.clone());
                nets.insert(from);
                node = from;
            }
            let nets = nets.into_iter().filter(|net| *net != "0").map(|net| self.original(net)).collect();
            return Some((parts, nets));
        }
        None
    }

    fn part(&self, text: &str) -> Option<&Element> {
        let wanted = text.trim_matches(|c: char| !c.is_alphanumeric() && c != '_').to_lowercase();
        self.elements.iter().find(|element| element.name == wanted || element.reference.to_lowercase() == wanted)
    }

    fn part_in_path(&self, text: &str) -> Option<&Element> {
        text.to_lowercase().split(['.', ':', '#', '@', '[', ']']).find_map(|word| self.part(word))
    }

    fn touching(&self, node: &str) -> Vec<String> {
        let mut parts: Vec<String> = self.elements.iter().filter(|element| element.nodes.iter().any(|other| other == node)).map(|element| element.reference.clone()).collect();
        parts.dedup();
        parts
    }

    fn uses_model(&self, model: &str) -> Vec<String> {
        let model = model.to_lowercase();
        self.elements.iter().filter(|element| element.line.to_lowercase().split_whitespace().skip(1).any(|word| word == model)).map(|element| element.reference.clone()).collect()
    }

    fn pin_position(&self, reference: &str, node: &str) -> Option<(usize, [i64; 2])> {
        let netlist = self.exporter.netlist();
        netlist.hierarchy().find_map(|sheet| {
            let screen = netlist.design.sheets[sheet].screen;
            netlist.graph.table.items.iter().enumerate().filter(|(_, item)| item.ty == ItemType::Pin && item.screen == screen).find_map(|(id, item)| {
                if netlist.design.symbol_ref(screen, netlist.design.symbol(screen, item.index), sheet, false) != reference {
                    return None;
                }
                let name = netlist.graph.conns.name(netlist.graph.connection(id, sheet)?, false);
                (net_node_name(name).to_lowercase() == node).then(|| (screen, [i64::from(item.start.x), i64::from(item.start.y)]))
            })
        })
    }

    fn clear_spot(&self, net: &str) -> Option<(usize, [i64; 2])> {
        let netlist = self.exporter.netlist();
        let graph = &netlist.graph;
        for &id in graph.net_name_to_subgraphs.get(net)? {
            let subgraph = &graph.subgraphs[id];
            let screen = netlist.design.sheets[subgraph.sheet].screen;
            let held = netlist.design.screen(screen);
            let mut taken: Vec<Box2I> = Vec::new();
            for item in &held.items {
                if let SchItem::Symbol(symbol) = item {
                    taken.push(symbol_body_bbox(symbol, held.lib_symbols.get(&symbol.sch_symbol_library_name()), true, mils_to_iu(1.0)));
                }
            }
            let wires = || graph.table.items.iter().filter(move |item| item.screen == screen && matches!(item.ty, ItemType::Wire | ItemType::Bus | ItemType::Label(_) | ItemType::SheetPin | ItemType::NoConnect | ItemType::Junction | ItemType::BusWireEntry));
            let mut points: Vec<V2> = subgraph.items.iter().map(|&id| graph.item(id)).filter(|item| matches!(item.ty, ItemType::Wire | ItemType::Pin)).flat_map(|item| item.connection_points()).collect();
            points.sort_by_key(|point| (std::cmp::Reverse(point.y), point.x));
            points.dedup();
            let free = |point: &V2| {
                let side = mils_to_iu(100.0);
                let (top, bottom) = (point.y.saturating_add(mils_to_iu(10.0)), point.y.saturating_add(mils_to_iu(480.0)));
                let hits = |left: i32, right: i32, above: i32, below: i32| left <= point.x.saturating_add(side) && right >= point.x.saturating_sub(side) && above <= bottom && below >= top;
                !taken.iter().any(|area| hits(area.left(), area.right(), area.top(), area.bottom()))
                    && !wires().any(|item| hits(item.start.x.min(item.end.x), item.start.x.max(item.end.x), item.start.y.min(item.end.y), item.start.y.max(item.end.y)))
            };
            if let Some(point) = points.iter().find(|point| free(point)) {
                return Some((screen, [i64::from(point.x), i64::from(point.y)]));
            }
        }
        None
    }

    pub(super) fn no_ground(&self) -> Option<Problem> {
        if self.elements.is_empty() || self.has_ground() {
            return None;
        }
        let source = self.elements.iter().find(|element| element.letter == 'v' && element.nodes.len() >= 2).or_else(|| self.elements.iter().find(|element| element.nodes.len() >= 2))?;
        let node = &source.nodes[1];
        let at = self.pin_position(&source.reference, node);
        Some(Problem {
            kind: "no_ground",
            title: "The circuit has no ground".to_owned(),
            cause: "SPICE measures every voltage against ground, and nothing is connected to it.".to_owned(),
            recovery: format!("Connect a ground symbol to {}, the minus side of {}.", shown(&self.original(node)), source.reference),
            parts: vec![source.reference.clone()],
            nets: vec![self.original(node)],
            repairs: at.map(|(screen, at)| Repair::AddGround { screen, at }).into_iter().collect(),
        })
    }

    fn voltage_loop_problem(&self) -> Option<Problem> {
        let (parts, nets) = self.voltage_loop()?;
        let first = parts[0].clone();
        let (title, cause) = if parts.len() == 1 {
            (format!("{first} is short-circuited"), "Both of its pins are on the same wire, so its voltage cannot be held.".to_owned())
        } else {
            (format!("{} fix the same voltage", listed(&parts)), "Voltage sources and inductors form a loop with no resistance, so the current in it has no limit.".to_owned())
        };
        Some(Problem {
            kind: "voltage_loop",
            title,
            cause,
            recovery: "Put a resistor in the loop, or leave one of the parts out of the simulation.".to_owned(),
            repairs: vec![Repair::LeaveOut { reference: first }],
            parts,
            nets,
        })
    }

    pub fn floating_problems(&self) -> Vec<Problem> {
        if !self.has_ground() {
            return Vec::new();
        }
        self.floating().into_iter().map(|island| self.floating_problem(&island)).collect()
    }

    fn floating_problem(&self, island: &[&str]) -> Problem {
        let named: Vec<&str> = island.iter().copied().filter(|node| !open_net(node)).collect();
        let parts: Vec<String> = island.iter().flat_map(|node| self.touching(node)).collect::<BTreeSet<_>>().into_iter().collect();
        if named.is_empty() {
            return Problem {
                kind: "open_pin",
                title: format!("{} has an open pin", listed(&parts)),
                cause: "One of its pins is connected to nothing, so the voltage there is undefined.".to_owned(),
                recovery: "Wire the pin into the circuit, or leave the part out of the simulation.".to_owned(),
                repairs: parts.first().map(|reference| Repair::LeaveOut { reference: reference.clone() }).into_iter().collect(),
                parts,
                nets: Vec::new(),
            };
        }
        let mut nets: Vec<String> = named.iter().map(|node| self.original(node)).collect();
        let spot = nets.iter().enumerate().find_map(|(i, net)| self.clear_spot(net).map(|(screen, at)| (i, screen, at)));
        if let Some((i, _, _)) = spot {
            nets.swap(0, i);
        }
        let names: Vec<String> = nets.iter().map(|net| shown(net)).collect();
        let one = names.len() == 1;
        let repairs = spot.map(|(_, screen, at)| Repair::TieToGround { net: nets[0].clone(), screen, at, ohms: TIE }).into_iter().collect();
        Problem {
            kind: "floating",
            title: format!("{} {}", listed(&names), if one { "has no path to ground" } else { "have no path to ground" }),
            cause: format!("Only capacitors, current sources or gates connect {} to the rest of the circuit, so nothing sets {} DC voltage.", if one { "it" } else { "them" }, if one { "its" } else { "their" }),
            recovery: format!("Check the return path on {}. A {TIE}Ω resistor to ground adds a DC path and can change the bias.", names[0]),
            repairs,
            parts,
            nets,
        }
    }

    fn unmodelled_problem(&self) -> Option<Problem> {
        let parts = self.exporter.unmodelled();
        let first = parts.first()?;
        let names: Vec<String> = parts.iter().map(|part| part.reference.clone()).collect();
        let mut repairs: Vec<Repair> = general_model(first).into_iter().collect();
        repairs.push(Repair::LeaveOut { reference: first.reference.clone() });
        let value = first.value.trim();
        Some(Problem {
            kind: "no_model",
            title: format!("{} {} no simulation model", listed(&names), if names.len() == 1 { "has" } else { "have" }),
            cause: if value.is_empty() { "Kelvin has no model for a part without a value.".to_owned() } else { format!("Kelvin has no model of its own for {value}.") },
            recovery: format!("Give {} a model file from its maker, or use one of the actions below.", first.reference),
            parts: names,
            nets: Vec::new(),
            repairs,
        })
    }

    fn valueless(&self) -> Option<Problem> {
        let (item, _) = self.exporter.items().iter().find(|(item, model)| {
            let value = item.fields.iter().find(|field| field.name == "Value").map(|field| field.text.trim()).unwrap_or_default();
            let amount = matches!(model.kind, Kind::Behavioral | Kind::Ideal | Kind::Source) && model.is_stored_in_value();
            amount && !value.chars().any(|c| c.is_ascii_digit()) && !value.contains(['{', '=', '('])
        })?;
        let value = item.fields.iter().find(|field| field.name == "Value").map(|field| field.text.clone()).unwrap_or_default();
        let amount = match reference_prefix(&item.ref_name).chars().next() {
            Some('R') => "resistance, such as 10k",
            Some('C') => "capacitance, such as 100n",
            Some('L') => "inductance, such as 10u",
            Some('I') => "current, such as 10m",
            _ => "voltage, such as 5",
        };
        Some(Problem {
            kind: "no_value",
            title: format!("{} has no value", item.ref_name),
            cause: if value.trim().is_empty() { "Its value is empty.".to_owned() } else { format!("Its value is \"{value}\", which is not a number.") },
            recovery: format!("Give it a {amount}."),
            parts: vec![item.ref_name.clone()],
            nets: Vec::new(),
            repairs: vec![Repair::EditValue { reference: item.ref_name.clone() }],
        })
    }

    fn missing_library(&self, text: &str) -> Option<Problem> {
        let path = between(text, "Simulation model library not found at '", "'")?;
        let file = path.replace('\\', "/").rsplit('/').next().unwrap_or_default().to_owned();
        let references = self.library_users(path);
        let found = if references.is_empty() { None } else { find_file(&self.exporter.netlist().loaded.project_dir, &file) };
        let owner = references.first().cloned();
        let mut repairs: Vec<Repair> = found.iter().map(|library| Repair::SetLibrary { references: references.clone(), library: library.clone() }).collect();
        if repairs.is_empty() {
            repairs.extend(owner.map(|reference| Repair::LeaveOut { reference }));
        }
        Some(Problem {
            kind: "no_library",
            title: format!("The model file {file} is missing"),
            cause: if references.is_empty() { format!("There is no file at {path}.") } else { format!("{} needs it, and there is no file at {path}.", listed(&references)) },
            recovery: match &found {
                Some(library) => format!("The project holds a file with this name at {library}."),
                None => "Put the file there, or choose another model.".to_owned(),
            },
            parts: references,
            nets: Vec::new(),
            repairs,
        })
    }

    fn library_users(&self, missing: &str) -> Vec<String> {
        let netlist = self.exporter.netlist();
        let mut references = BTreeSet::new();
        for sheet in netlist.hierarchy() {
            for symbol in netlist.sheet_symbols(sheet) {
                if symbol.2.fields.iter().any(|field| field.name == "Sim.Library" && self.exporter.library_location(&field.text.text) == missing) {
                    references.insert(netlist.reference(symbol, sheet));
                }
            }
        }
        references.into_iter().collect()
    }

    fn missing_model(&self, text: &str) -> Option<Problem> {
        if let Some(model) = between(text, "could not find base model '", "'") {
            let library = between(text, "in library '", "'").unwrap_or_default();
            let parts = self.named_model_users(model);
            return Some(Problem {
                kind: "no_library_model",
                title: format!("Model {model} is not in its library"),
                cause: format!("{} does not define it.", library.replace('\\', "/").rsplit('/').next().unwrap_or("The library")),
                recovery: "Choose a model that the library defines.".to_owned(),
                parts,
                ..Problem::default()
            });
        }
        for line in text.lines() {
            let low = line.to_lowercase();
            let name = if low.contains("unknown subckt") {
                line.split_whitespace().last()
            } else {
                ["unable to find definition of model ", "can't find model '", "could not find a valid modelname for "].iter().find_map(|lead| low.find(lead).map(|at| &line[at + lead.len()..])).and_then(|rest| rest.split_whitespace().next())
            };
            let Some(name) = name.map(|name| name.trim_matches(['\'', '"', '.', ',', ':'])).filter(|name| !name.is_empty()) else { continue };
            let parts = self.uses_model(name);
            return Some(Problem {
                kind: "no_model",
                title: if parts.is_empty() { format!("Model {name} is missing") } else { format!("{} needs the model {name}", listed(&parts)) },
                cause: "No library in the circuit defines it.".to_owned(),
                recovery: "Add the library that defines it, or choose another model.".to_owned(),
                repairs: parts.first().map(|reference| Repair::LeaveOut { reference: reference.clone() }).into_iter().collect(),
                parts,
                nets: Vec::new(),
            });
        }
        None
    }

    fn named_model_users(&self, model: &str) -> Vec<String> {
        let netlist = self.exporter.netlist();
        let mut references = BTreeSet::new();
        for sheet in netlist.hierarchy() {
            for symbol in netlist.sheet_symbols(sheet) {
                if symbol.2.fields.iter().any(|field| field.name == "Sim.Name" && field.text.text.eq_ignore_ascii_case(model)) {
                    references.insert(netlist.reference(symbol, sheet));
                }
            }
        }
        references.into_iter().collect()
    }

    fn refused_line(&self, text: &str) -> Option<Problem> {
        let lines: Vec<&str> = text.lines().map(str::trim).collect();
        let at = lines.iter().position(|line| {
            let low = line.to_lowercase();
            low.starts_with("error on line") || low.contains("or its substitute")
        })?;
        let element = lines[at..].iter().take(4).find_map(|line| line.split_whitespace().find_map(|word| self.part(word)))?;
        let reason = lines[at + 1..].iter().take(4).find(|line| !line.is_empty() && self.part(line.split_whitespace().next().unwrap_or_default()).is_none()).copied().unwrap_or("ngspice could not read its line.");
        Some(Problem {
            kind: "bad_part",
            title: format!("ngspice cannot read {}", element.reference),
            cause: format!("{}.", reason.trim_end_matches('.')),
            recovery: format!("Correct the value or the model parameters of {}.", element.reference),
            parts: vec![element.reference.clone()],
            nets: Vec::new(),
            repairs: vec![Repair::EditValue { reference: element.reference.clone() }],
        })
    }

    fn undefined_parameter(&self, text: &str) -> Option<Problem> {
        let low = text.to_lowercase();
        let at = low.find("undefined parameter [")? + "undefined parameter [".len();
        let name = low[at..].split(']').next()?.to_owned();
        let users: Vec<String> = self.elements.iter().filter(|element| element.line.to_lowercase().contains(&name)).map(|element| element.reference.clone()).collect();
        Some(Problem {
            kind: "no_parameter",
            title: format!("The parameter {name} is not defined"),
            cause: if users.is_empty() { "A value uses it, but no .param line sets it.".to_owned() } else { format!("{} uses it, but no .param line sets it.", listed(&users)) },
            recovery: format!("Add a text such as .param {name}=10k to the schematic."),
            repairs: users.first().map(|reference| Repair::EditValue { reference: reference.clone() }).into_iter().collect(),
            parts: users,
            nets: Vec::new(),
        })
    }

    fn trouble(&self, text: &str, command: &str) -> Option<Problem> {
        let low = text.to_lowercase();
        let small_step = low.contains("timestep too small");
        let no_start = ["no convergence", "iteration limit reached", "transient op failed", "operating point failed", "source stepping failed", "op simulation(s) aborted"].iter().any(|words| low.contains(words));
        if !small_step && !no_start {
            return None;
        }
        let word = ["trouble with node \"", "check node ", "trouble with "].iter().find_map(|lead| low.rfind(lead).map(|at| &low[at + lead.len()..])).map(|rest| rest.split(['"', '\n', ',', ' ']).next().unwrap_or_default());
        let node = word.filter(|word| self.elements.iter().any(|element| element.nodes.iter().any(|node| node == word)));
        let part = word.and_then(|word| self.part_in_path(word));
        let nets: Vec<String> = node.map(|node| self.original(node)).into_iter().collect();
        let parts: Vec<String> = part.map(|element| element.reference.clone()).into_iter().chain(node.into_iter().flat_map(|node| self.touching(node))).collect();
        let place = nets.first().map(|net| format!(" at {}", shown(net))).or_else(|| parts.first().map(|part| format!(" at {part}"))).unwrap_or_default();
        let transient = command_to_sim_type(command) == SimType::Tran;
        let mut repairs = Vec::new();
        if small_step && !low.contains("method=gear") && !command.to_lowercase().contains("method=gear") {
            repairs.push(Repair::SetCommand { label: "Use steadier settings".to_owned(), command: format!("{}\n{STEADIER}", command.trim_end()) });
        } else if no_start && transient && !command.to_lowercase().contains("uic") {
            repairs.extend(from_zero(command).map(|command| Repair::SetCommand { label: "Start from 0 V".to_owned(), command }));
        }
        Some(Problem {
            kind: if small_step { "small_step" } else { "no_convergence" },
            title: if small_step { format!("The simulation got stuck{place}") } else { format!("No starting voltages were found{place}") },
            cause: if small_step { "A voltage changes faster than ngspice can follow, even with its smallest time step.".to_owned() } else { "ngspice could not settle the circuit before the analysis.".to_owned() },
            recovery: if small_step { "Gear integration with looser limits often passes such an edge. A small resistor or capacitor at this point helps too.".to_owned() } else { "Starting every voltage at zero avoids the search.".to_owned() },
            parts,
            nets,
            repairs,
        })
    }

    fn unpowered(&self) -> Option<Problem> {
        let names: Vec<String> = self.exporter.supplied().iter().filter(|supplied| supplied.unpowered).map(|supplied| supplied.reference.clone()).collect();
        let first = names.first()?;
        Some(Problem {
            kind: "no_supply",
            title: format!("{} {} no supply", listed(&names), if names.len() == 1 { "has" } else { "have" }),
            cause: "A supply pin is not wired, so the output stays at zero.".to_owned(),
            recovery: format!("Place the power unit of {first} and wire its supply pins."),
            parts: names.clone(),
            nets: Vec::new(),
            repairs: Vec::new(),
        })
    }

    pub fn failure(&self, message: Option<&str>, log: &str, command: &str) -> Option<Problem> {
        let message = message.unwrap_or_default();
        let text = format!("{message}\n{log}");
        if message.contains(NO_SOURCE) {
            return Some(Problem {
                kind: "no_source",
                title: "The circuit has no source".to_owned(),
                cause: NO_SOURCE.to_owned(),
                recovery: "Add a voltage source where the power or the signal comes in.".to_owned(),
                repairs: vec![Repair::AddSource],
                ..Problem::default()
            });
        }
        let singular = text.to_lowercase().contains("singular matrix");
        self.unmodelled_problem()
            .or_else(|| self.missing_library(&text))
            .or_else(|| self.valueless())
            .or_else(|| self.missing_model(&text))
            .or_else(|| self.undefined_parameter(&text))
            .or_else(|| self.refused_line(&text))
            .or_else(|| self.no_ground())
            .or_else(|| self.voltage_loop_problem())
            .or_else(|| self.trouble(&text, command).filter(|_| !singular))
            .or_else(|| self.floating_problems().into_iter().next())
            .or_else(|| self.trouble(&text, command))
    }

    pub fn warnings(&self) -> Vec<Problem> {
        self.unpowered().into_iter().chain(self.floating_problems()).collect()
    }
}

fn between<'t>(text: &'t str, lead: &str, end: &str) -> Option<&'t str> {
    let rest = &text[text.find(lead)? + lead.len()..];
    rest.find(end).map(|at| &rest[..at])
}

fn from_zero(command: &str) -> Option<String> {
    let (first, rest) = command.split_once('\n').unwrap_or((command, ""));
    let words: Vec<&str> = first.split_whitespace().collect();
    let [tran, step, stop, tail @ ..] = &words[..] else { return None };
    let start = tail.first().unwrap_or(&"0");
    let most = tail.get(1).unwrap_or(step);
    let line = format!("{tran} {step} {stop} {start} {most} uic");
    Some(if rest.is_empty() { line } else { format!("{line}\n{rest}") })
}

fn find_file(folder: &Path, name: &str) -> Option<String> {
    if crate::sim::files::served() {
        return None;
    }
    let mut queue: Vec<(PathBuf, usize)> = vec![(folder.to_path_buf(), 0)];
    let mut found = None;
    while let Some((at, depth)) = queue.pop() {
        let Ok(entries) = std::fs::read_dir(&at) else { continue };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            let file = entry.file_name();
            if kind.is_dir() && depth < 3 && !file.to_string_lossy().starts_with('.') {
                queue.push((entry.path(), depth + 1));
            } else if kind.is_file() && file.to_string_lossy().eq_ignore_ascii_case(name) {
                if found.is_some() {
                    return None;
                }
                found = Some(entry.path().strip_prefix(folder).ok()?.to_str()?.replace('\\', "/"));
            }
        }
    }
    found
}

fn general_model(part: &Part) -> Option<Repair> {
    let pin = |name: &str| -> Option<&PartPin> { part.pins.iter().find(|pin| pin.name.eq_ignore_ascii_case(name)) };
    let mapped = |names: &[&str]| names.iter().map(|name| pin(name).map(|pin| format!("{}={name}", pin.number))).collect::<Option<Vec<_>>>().map(|pins| pins.join(" "));
    let p_type = ["PNP", "PMOS", "P-CHANNEL", "P-MOS", "PCH"].iter().any(|word| part.hints.contains(word));
    let (device, subtype, pins, what) = if let Some(pins) = mapped(&["C", "B", "E"]) {
        if p_type { ("PNP", "GUMMELPOON", pins, "a general PNP") } else { ("NPN", "GUMMELPOON", pins, "a general NPN") }
    } else if let Some(pins) = mapped(&["D", "G", "S"]) {
        if p_type { ("PMOS", "VDMOS", pins, "a general P-channel MOSFET") } else { ("NMOS", "VDMOS", pins, "a general N-channel MOSFET") }
    } else if let Some(pins) = mapped(&["A", "K"]).filter(|_| !part.hints.contains("ZENER")) {
        ("D", "", pins, "a general diode")
    } else {
        return None;
    };
    let mut fields = vec![("Sim.Device".to_owned(), device.to_owned()), ("Sim.Pins".to_owned(), pins)];
    if !subtype.is_empty() {
        fields.push(("Sim.Type".to_owned(), subtype.to_owned()));
    }
    Some(Repair::UseModel { reference: part.reference.clone(), label: format!("Use {what}"), fields })
}
