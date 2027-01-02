// Port of KiCad 10.0.8 eeschema/netlist_exporters/netlist_exporter_spice.cpp.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::io_error::IoError;
use crate::font::markup;
use crate::sch::common::unescape_string;
use crate::sch::connectivity::design::Design;
use crate::sch::connectivity::items::expand_stacked_pin_notation;
use crate::sch::field::FieldId;
use crate::sch::label::{LabelKind, LabelShape};
use crate::sch::lib_symbol::{LibItem, LibSymbol};
use crate::sch::screen::SchItem;
use crate::sch::symbol::Symbol;
use crate::sim::common_models::{self, Part, PartPin, Supply};
use crate::sim::generator::{SpiceGenerator, SpiceItem};
use crate::sim::ibis::ibis_device;
use crate::sim::infer::{infer_sim_model, is_plain_amount};
use crate::sim::lib_mgr::{SimLibMgr, SymbolModelInput, sim_environment};
use crate::sim::migrate::tokenize;
use crate::sim::model::{
    Kind, SIM_DEVICE_FIELD, SIM_LIBRARY_FIELD, SIM_NAME_FIELD, SIM_NODES_FORMAT_FIELD, SIM_PARAMS_FIELD, SIM_PINS_FIELD, SIM_VALUE_FIELD, SimField, SimModel,
    get_field_value, set_field_value,
};
use crate::sim::raw_spice::LIB_PARAM;
use crate::sim::value::Notation;
use crate::sim::xspice_parser::{Rule as XspiceRule, parse_node_sequence};
use crate::sim::{Reporter, Severity, files};

use super::Netlist;
use super::base::{PinInfo, SymbolRef};
use super::spice_run::{RunCircuit, net_node_name};

pub const OPTION_ADJUST_INCLUDE_PATHS: u32 = 0x0010;
pub const OPTION_ADJUST_PASSIVE_VALS: u32 = 0x0020;
pub const OPTION_SAVE_ALL_VOLTAGES: u32 = 0x0040;
pub const OPTION_SAVE_ALL_CURRENTS: u32 = 0x0080;
pub const OPTION_SAVE_ALL_DISSIPATIONS: u32 = 0x0100;
pub const OPTION_CUR_SHEET_AS_ROOT: u32 = 0x0200;
pub const OPTION_SIM_COMMAND: u32 = 0x0400;
pub const OPTION_SAVE_ALL_EVENTS: u32 = 0x0800;
pub const OPTION_ONLY_COMMAND: u32 = 0x1000;
pub const OPTION_DEFAULT_FLAGS: u32 = OPTION_ADJUST_INCLUDE_PATHS
    | OPTION_ADJUST_PASSIVE_VALS
    | OPTION_SAVE_ALL_VOLTAGES
    | OPTION_SAVE_ALL_CURRENTS
    | OPTION_SAVE_ALL_DISSIPATIONS
    | OPTION_SAVE_ALL_EVENTS;

const DIRECTIVES: [&str; 38] = [
    ".AC", ".CONTROL", ".CSPARAM", ".DISTO", ".DC", ".ELSE", ".ELSEIF", ".END", ".ENDC", ".ENDIF", ".ENDS", ".FOUR", ".FUNC",
    ".GLOBAL", ".IC", ".IF", ".INCLUDE", ".LIB", ".MEAS", ".MODEL", ".NODESET", ".NOISE", ".OP", ".OPTIONS", ".PARAM", ".PLOT",
    ".PRINT", ".PROBE", ".PZ", ".SAVE", ".SENS", ".SP", ".SUBCKT", ".TEMP", ".TF", ".TITLE", ".TRAN", ".WIDTH",
];

const SIM_COMMANDS: [&str; 9] = [".AC", ".DC", ".TRAN", ".OP", ".DISTO", ".NOISE", ".PZ", ".SENS", ".TF"];

fn is_directive(line: &str, directive: &str) -> bool {
    line == directive || line.starts_with(&format!("{directive} "))
}

struct PortInfo {
    name: String,
    shape: LabelShape,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuppliedAs {
    Model,
    KicadDefault,
    Open,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Supplied {
    pub reference: String,
    pub part: String,
    pub about: String,
    pub supplied_as: SuppliedAs,
    pub unpowered: bool,
}

pub struct SpiceExporter<'n, 'a> {
    pub(super) n: &'n Netlist<'a>,
    common_models: bool,
    supplied: Vec<Supplied>,
    unmodelled: Vec<Part>,
    net_sources: BTreeMap<String, String>,
    lib_mgr: SimLibMgr,
    items: Vec<(SpiceItem, SimModel)>,
    directives: Vec<String>,
    raw_includes: BTreeSet<String>,
    model_names: HashSet<String>,
    nets: BTreeSet<String>,
    ports: Option<BTreeMap<String, PortInfo>>,
    current_sheet: usize,
    sheet_root: Option<usize>,
    pub(super) run: RunCircuit,
    pub reporter: Reporter,
}

pub fn convert_to_spice_markup(net_name: &str) -> String {
    fn convert(node: &markup::Node, out: &mut String) {
        if !node.is_root() {
            if node.kind == markup::NodeKind::Overbar {
                out.push('~');
            }
            if node.has_content() {
                out.push_str(node.text());
            }
        }
        for child in &node.children {
            convert(child, out);
        }
    }
    let mut name = String::new();
    convert(&markup::parse(net_name), &mut name);
    let mut name: String = name.chars().map(|c| if "%(),[]<>~ ".contains(c) { '_' } else { c }).collect();
    if name.ends_with("/0") && !name.ends_with("//0") {
        name = "0".to_string();
    }
    if name.eq_ignore_ascii_case("/gnd") {
        name = name[1..].to_string();
    }
    if name.starts_with("//") {
        name = name.replacen("//", "/root/", 1);
    }
    name
}

pub fn symbol_model_input<'s>(d: &Design, screen: usize, symbol: &'s Symbol, sheet: usize, current_sheet: usize) -> SymbolModelInput<'s> {
    let fields = symbol
        .ordered_fields()
        .into_iter()
        .filter_map(|field| {
            let name = field.display_name();
            if field.id == FieldId::Reference {
                Some(SimField::new(&name, &d.symbol_ref(screen, symbol, sheet, false)))
            } else if field.id == FieldId::Value || name.starts_with("Sim.") {
                Some(SimField::new(&name, &d.symbol_field_text(screen, symbol, field, sheet)))
            } else {
                None
            }
        })
        .collect();
    let (unit_pin_numbers, lib_pin_numbers) =
        d.lib_symbol(screen, symbol).map_or((Vec::new(), Vec::new()), |lib| model_pin_numbers(symbol, lib, d.unit_selection(symbol, current_sheet)));
    SymbolModelInput { fields, prefix: &symbol.prefix, unit_pin_numbers, lib_pin_numbers }
}

fn part_of(reference: &str, symbol: &Symbol, lib: &LibSymbol, value: &str, device: &str, pins: &[PinInfo]) -> Part {
    let net_of = |number: &str| pins.iter().find(|pin| pin.num == number).map(|pin| pin.net_name.clone());
    let lib_pins = lib.items.iter().filter_map(|item| match item {
        LibItem::Pin(pin) if pin.body_style == 0 || pin.body_style == symbol.body_style => Some(pin),
        _ => None,
    });
    let pins = lib_pins
        .flat_map(|pin| expand_stacked_pin_notation(&pin.number).0.into_iter().map(|number| PartPin { unit: pin.unit, net: net_of(&number), number, name: pin.name.clone() }))
        .collect();
    Part {
        reference: reference.to_owned(),
        symbol: symbol.lib_id.item_name.clone(),
        value: value.to_owned(),
        device: device.to_owned(),
        hints: format!("{} {}", lib.name, lib.keywords).to_uppercase(),
        pins,
    }
}

pub fn model_pin_numbers(symbol: &Symbol, lib: &LibSymbol, unit: i32) -> (Vec<String>, Vec<String>) {
    let lib_pin_unit = |pin: &crate::sch::symbol::SymbolPin| match pin.lib_pin.and_then(|i| lib.items.get(i)) {
        Some(LibItem::Pin(lib_pin)) => lib_pin.unit,
        _ => 0,
    };
    let unit_pin_numbers = symbol
        .pins
        .iter()
        .filter(|pin| {
            let pin_unit = lib_pin_unit(pin);
            !(unit != 0 && pin_unit != 0 && pin_unit != unit)
        })
        .map(|pin| pin.number.clone())
        .collect();
    let lib_pin_numbers = lib
        .items
        .iter()
        .filter_map(|item| match item {
            LibItem::Pin(pin) => Some(pin.number.clone()),
            _ => None,
        })
        .collect();
    (unit_pin_numbers, lib_pin_numbers)
}

impl<'n, 'a> SpiceExporter<'n, 'a> {
    pub fn new(n: &'n Netlist<'a>, model: bool) -> SpiceExporter<'n, 'a> {
        let loaded = n.loaded;
        let project_dir = loaded.project.as_ref().map(|_| loaded.project_dir.clone());
        let text_variables = loaded.project.as_ref().map(|p| p.text_variables()).unwrap_or_default();
        let environment = sim_environment(&text_variables, project_dir.as_deref());
        SpiceExporter {
            n,
            common_models: false,
            supplied: Vec::new(),
            unmodelled: Vec::new(),
            net_sources: BTreeMap::new(),
            lib_mgr: SimLibMgr::new(project_dir, environment).with_embedded_files(&loaded.schematic.embedded_files),
            items: Vec::new(),
            directives: Vec::new(),
            raw_includes: BTreeSet::new(),
            model_names: HashSet::new(),
            nets: BTreeSet::new(),
            ports: model.then(BTreeMap::new),
            current_sheet: 0,
            sheet_root: None,
            run: RunCircuit::default(),
            reporter: Reporter::default(),
        }
    }

    pub fn for_run(n: &'n Netlist<'a>) -> SpiceExporter<'n, 'a> {
        let mut exporter = SpiceExporter::new(n, false);
        exporter.common_models = true;
        exporter.lib_mgr.add_embedded_file(common_models::LIBRARY_FILE, common_models::LIBRARY.as_bytes().to_vec());
        exporter
    }

    pub fn netlist(&self) -> &'n Netlist<'a> {
        self.n
    }

    pub(crate) fn library_location(&self, path: &str) -> String {
        self.lib_mgr.project_absolute_path(&self.lib_mgr.expand(path).replace('\\', "/"))
    }

    pub fn supplied(&self) -> &[Supplied] {
        &self.supplied
    }

    pub fn unmodelled(&self) -> &[Part] {
        &self.unmodelled
    }

    pub fn schematic_net(&self, spice_net: &str) -> Option<&str> {
        self.net_sources.get(&spice_net.to_lowercase()).map(String::as_str)
    }

    pub fn with_current_sheet(mut self, sheet: usize) -> SpiceExporter<'n, 'a> {
        self.current_sheet = sheet;
        self
    }

    fn sheet_list(&self) -> Vec<usize> {
        let d = self.n.design;
        match self.sheet_root {
            None => self.n.hierarchy().filter(|&sheet| !d.excluded_from_sim(sheet)).collect(),
            Some(root) => {
                let root_path = &d.sheets[root].path.0;
                let depth = d.sheets[root].chain.len();
                self.n
                    .hierarchy()
                    .filter(|&sheet| d.sheets[sheet].path.0.starts_with(root_path))
                    .filter(|&sheet| !d.excluded_from_sim_below(sheet, depth))
                    .collect()
            }
        }
    }

    fn screen_items(&self, screen: usize) -> Vec<(usize, &'a SchItem)> {
        let items = &self.n.design.screen(screen).items;
        self.n.graph.item_orders[screen].iter().map(|&index| (index, &items[index])).collect()
    }

    pub fn write_netlist(&mut self, options: u32) -> String {
        self.do_write_netlist(None, options)
    }

    pub fn circuit_netlist(&mut self, sim_command: &str, options: u32) -> String {
        self.do_write_netlist(Some(sim_command), options)
    }

    pub fn items(&self) -> &[(SpiceItem, SimModel)] {
        &self.items
    }

    pub fn directives(&self) -> &[String] {
        &self.directives
    }

    pub fn nets(&self) -> &BTreeSet<String> {
        &self.nets
    }

    fn do_write_netlist(&mut self, circuit_command: Option<&str>, options: u32) -> String {
        self.sheet_root = (options & OPTION_CUR_SHEET_AS_ROOT != 0).then_some(self.current_sheet);
        self.raw_includes.clear();
        self.read_schematic_and_libraries();
        let mut out = String::new();
        self.write_head(&mut out);
        self.write_includes(&mut out, options);
        for (item, model) in &self.items {
            if model.is_enabled() {
                out.push_str(&SpiceGenerator::new(model).model_line(item));
            }
        }
        if !self.items.is_empty() {
            match circuit_command {
                Some(command) => self.write_circuit_directives(&mut out, command, options),
                None => self.write_directives(&mut out, options),
            }
        }
        for (item, model) in &self.items {
            if model.is_enabled() {
                out.push_str(&SpiceGenerator::new(model).item_line(item));
            }
        }
        match self.ports {
            Some(_) => out.push_str("\n.ends\n"),
            None => out.push_str(".end\n"),
        }
        out
    }

    fn write_head(&self, out: &mut String) {
        let Some(ports) = &self.ports else {
            out.push_str(".title KiCad schematic\n");
            return;
        };
        out.push_str(&format!("*\n\n.subckt {}\n", self.n.loaded.schematic.project_name));
        for port in ports.values() {
            let dir = match port.shape {
                LabelShape::Input => "input",
                LabelShape::Output => "output",
                LabelShape::Bidi => "inout",
                LabelShape::TriState => "tristate",
                LabelShape::Unspecified => "passive",
                _ => "",
            };
            out.push_str(&format!("+       {} ; {dir}\n", port.name));
        }
        out.push_str("\n\n");
    }

    fn read_ports(&mut self) {
        let Some(mut ports) = self.ports.take() else { return };
        let d = self.n.design;
        let graph = &self.n.graph;
        for sheet in self.sheet_list() {
            let screen = d.sheets[sheet].screen;
            for (index, item) in self.screen_items(screen) {
                let SchItem::Label(label) = item else { continue };
                if label.kind != LabelKind::Hierarchical {
                    continue;
                }
                let Some(id) = graph.table.first[screen][index] else { continue };
                let Some(conn) = graph.connection(id, sheet) else { continue };
                let name = graph.conns.name(conn, false).to_string();
                let text = d.field_shown_text(&unescape_string(&label.text.text), sheet);
                ports.entry(name).or_insert(PortInfo { name: text, shape: label.shape });
            }
        }
        self.ports = Some(ports);
    }

    pub fn read_schematic_and_libraries(&mut self) {
        self.read_ports();
        self.read_directives();
        self.nets.clear();
        self.items.clear();
        self.model_names.clear();
        self.supplied.clear();
        self.unmodelled.clear();
        self.net_sources.clear();
        self.begin_run();
        let mut ref_names = HashSet::new();
        let mut nc_counter = 1;
        let mut references_found = HashSet::new();
        for sheet in self.sheet_list() {
            for s in self.exported_symbols(sheet) {
                let Some(lib) = self.n.find_next_symbol(&mut references_found, s, sheet) else { continue };
                if self.n.resolve_excluded_from_sim(s.0, s.2, sheet) {
                    continue;
                }
                if let Err(error) = self.read_item(s, lib, sheet, &mut ref_names, &mut nc_counter) {
                    self.reporter.report(error.message(), Severity::Error);
                }
            }
        }
        self.finish_run();
    }

    fn read_item(&mut self, s: SymbolRef<'a>, lib: &LibSymbol, sheet: usize, ref_names: &mut HashSet<String>, nc_counter: &mut i32) -> Result<(), IoError> {
        let d = self.n.design;
        let (screen, _, symbol) = s;
        let pins = self.n.create_pin_list(s, sheet);
        let reference = self.n.reference(s, sheet);
        let mut item = SpiceItem::default();
        for field in symbol.ordered_fields() {
            let text = if field.id == FieldId::Reference {
                reference.clone()
            } else {
                d.symbol_text(screen, symbol, &unescape_string(&field.text.text), sheet, 0)
            };
            item.fields.push(SimField::new(&field.display_name(), &text));
        }
        item.ref_name = reference.clone();
        ref_names.insert(item.ref_name.clone());

        let merged_sim_pins = self.collect_merged_sim_pins(s, lib, sheet);
        let mut fields = Vec::new();
        for field in symbol.ordered_fields() {
            let name = field.display_name();
            if field.id == FieldId::Reference {
                fields.push(SimField::new(&name, &reference));
            } else if field.id == FieldId::Value || name.starts_with("Sim.") {
                let text = if !merged_sim_pins.is_empty() && name == SIM_PINS_FIELD {
                    merged_sim_pins.clone()
                } else {
                    d.symbol_text(screen, symbol, &unescape_string(&field.text.text), sheet, 0)
                };
                fields.push(SimField::new(&name, &text));
            }
        }
        self.run.override_fields(&reference, &mut fields, &mut item);
        let had_sim_fields = fields.iter().any(|field| field.name.starts_with("Sim.") && !field.text.is_empty());
        let current_sheet = 0;
        let (unit_pin_numbers, lib_pin_numbers) = model_pin_numbers(symbol, lib, d.unit_selection(symbol, current_sheet));
        let mut input = SymbolModelInput { fields, prefix: &symbol.prefix, unit_pin_numbers, lib_pin_numbers };
        if self.common_models && !self.supply_model(&mut input, &reference, symbol, lib, &pins) {
            return Ok(());
        }
        let resolve = |text: &str, depth: i32| d.symbol_text(screen, symbol, &unescape_string(text), current_sheet, depth);
        let lib_model = self.lib_mgr.create_symbol_model(input, Some(&resolve), 0, &mut self.reporter)?;
        item.base_model_name = lib_model.name;
        let mut model = lib_model.model;
        self.run.override_params(&reference, had_sim_fields, &mut model, &mut self.reporter);
        let generator = SpiceGenerator::new(&model);
        let model_name = generator.model_name(&item);
        item.model_name = if model.requires_spice_model_line(&item.base_model_name) { self.generate_name(&model_name) } else { model_name };
        match model.kind {
            Kind::RawSpice => {
                let path = model.get_param(LIB_PARAM).value.clone();
                if !path.is_empty() {
                    self.raw_includes.insert(path);
                }
            }
            Kind::Ibis(_) => {
                let scratch = std::env::temp_dir().join(crate::kiid::Kiid::random().to_string());
                if !files::served() {
                    std::fs::create_dir(&scratch)?;
                }
                let folder = format!("{}{}", scratch.display(), std::path::MAIN_SEPARATOR);
                let model_data = ibis_device(&model, &item, &self.lib_mgr, &folder, &mut self.reporter);
                if !files::served() {
                    std::fs::remove_dir_all(&scratch)?;
                }
                let file = crate::sim::lib_mgr::keep_library("ibis.cache", model_data?.as_bytes())?;
                self.raw_includes.insert(file);
            }
            _ => {}
        }
        for pin in &pins {
            item.pin_numbers.push(pin.num.clone());
        }
        for pin in &pins {
            let net_name = self.generate_item_pin_net_name(&pin.net_name, nc_counter);
            if self.common_models {
                self.net_sources.entry(net_name.to_lowercase()).or_insert_with(|| pin.net_name.clone());
            }
            if !pin.net_name.is_empty() {
                self.run.net_nodes.insert(unescape_string(&pin.net_name), net_name.clone());
            }
            let net_name = self.run.break_pin(&reference, &pin.num, net_name, &mut self.nets);
            self.nets.insert(net_name.clone());
            item.pin_net_names.push(net_name);
        }
        read_node_pattern(&mut item)?;
        self.items.push((item, model));
        Ok(())
    }

    fn supply_model(&mut self, input: &mut SymbolModelInput, reference: &str, symbol: &Symbol, lib: &LibSymbol, pins: &[PinInfo]) -> bool {
        let field = |name: &str| input.fields.iter().find(|field| field.name == name).map(|field| field.text.trim().to_owned()).unwrap_or_default();
        if [SIM_LIBRARY_FIELD, SIM_NAME_FIELD, SIM_PARAMS_FIELD].iter().any(|name| !field(name).is_empty()) {
            return true;
        }
        let device = field(SIM_DEVICE_FIELD);
        if matches!(device.as_str(), "SPICE" | "SUBCKT" | "XSPICE" | "IBIS") {
            return true;
        }
        let value = field(SIM_VALUE_FIELD);
        let mut numbers = input.unit_pin_numbers.clone();
        numbers.sort();
        let understood = infer_sim_model(input.prefix, &numbers, &input.fields, None, 0, Notation::Si).is_some();
        if understood && (is_plain_amount(&value) || !input.prefix.starts_with(['R', 'C', 'L'])) {
            return true;
        }
        let part = part_of(reference, symbol, lib, &value, &device, pins);
        let (fields, about, supplied_as, unpowered) = match common_models::supply(&part) {
            Some(Supply::Model { fields, about, unpowered }) => (fields, about, SuppliedAs::Model, unpowered),
            Some(Supply::KicadDefault { about }) => (Vec::new(), about, SuppliedAs::KicadDefault, false),
            Some(Supply::Open { about }) => (Vec::new(), about, SuppliedAs::Open, false),
            None if understood || !device.is_empty() => return true,
            None => {
                self.reporter.report(&format!("No simulation model definition found for symbol '{reference}'."), Severity::Error);
                self.unmodelled.push(part);
                return false;
            }
        };
        let own_pins = !device.is_empty() && !field(SIM_PINS_FIELD).is_empty() && !fields.iter().any(|(name, _)| *name == SIM_LIBRARY_FIELD);
        for (name, text) in fields.iter().filter(|(name, _)| !(own_pins && *name == SIM_PINS_FIELD)) {
            set_field_value(&mut input.fields, name, text);
        }
        self.supplied.push(Supplied { reference: reference.to_owned(), part: part.value, about, supplied_as, unpowered });
        supplied_as != SuppliedAs::Open
    }

    fn generate_name(&mut self, proposed: &str) -> String {
        let mut name = proposed.to_string();
        let mut ii = 1;
        while !self.model_names.insert(name.clone()) {
            name = format!("{proposed}#{ii}");
            ii += 1;
        }
        name
    }

    fn collect_merged_sim_pins(&self, s: SymbolRef<'a>, lib: &LibSymbol, sheet: usize) -> String {
        if lib.unit_count <= 1 {
            return String::new();
        }
        let d = self.n.design;
        let reference = self.n.reference(s, sheet);
        let mut pin_list: Vec<(String, String)> = Vec::new();
        let mut pin_numbers = HashSet::new();
        let mut parse_pins = |pins: &str| {
            for token in tokenize(pins, " \t\r\n", false) {
                let Some((pin_number, model_pin)) = token.split_once('=') else { continue };
                if pin_numbers.insert(pin_number.to_string()) {
                    pin_list.push((pin_number.to_string(), model_pin.to_string()));
                }
            }
        };
        let pins_text = |other: SymbolRef<'a>, sheet: usize| {
            let symbol = other.2;
            symbol.field_by_name(SIM_PINS_FIELD).map(|index| d.symbol_text(other.0, symbol, &unescape_string(&symbol.fields[index].text.text), sheet, 0))
        };
        if let Some(text) = pins_text(s, sheet) {
            parse_pins(&text);
        }
        for other_sheet in self.n.hierarchy() {
            for other in self.n.sheet_symbols(other_sheet) {
                if (other.0, other.1) == (s.0, s.1) || self.n.reference(other, other_sheet) != reference {
                    continue;
                }
                if let Some(text) = pins_text(other, other_sheet) {
                    parse_pins(&text);
                }
            }
        }
        pin_list.iter().map(|(number, model_pin)| format!("{number}={model_pin}")).collect::<Vec<_>>().join(" ")
    }

    fn generate_item_pin_net_name(&self, net_name: &str, nc_counter: &mut i32) -> String {
        let net_name = match self.ports.as_ref().and_then(|ports| ports.get(net_name)) {
            Some(port) => port.name.as_str(),
            None => net_name,
        };
        let name = net_node_name(net_name);
        if name.is_empty() {
            let name = format!("NC-{nc_counter}");
            *nc_counter += 1;
            return name;
        }
        name
    }

    pub fn read_directives(&mut self) {
        let d = self.n.design;
        self.directives.clear();
        for sheet in self.sheet_list() {
            let screen = d.sheets[sheet].screen;
            for (_, item) in self.screen_items(screen) {
                let text = match item {
                    SchItem::Text(text) if !text.excluded_from_sim => d.field_shown_text(&unescape_string(&text.text.text), sheet),
                    SchItem::TextBox(text_box) if !text_box.excluded_from_sim => text_box_shown_text(d, text_box, sheet),
                    _ => continue,
                };
                let text = text.replace("<<<ESC_DOLLAR:", "${").replace("<<<ESC_AT:", "@{");
                if holds_directive(&text) {
                    self.directives.push(text);
                }
            }
        }
    }

    fn write_includes(&self, out: &mut String, options: u32) {
        let paths = self
            .lib_mgr
            .libraries
            .iter()
            .filter(|(_, library)| library.kind == crate::sim::library::LibraryKind::Spice)
            .map(|(path, _)| path)
            .chain(self.raw_includes.iter());
        for path in paths {
            let expanded = self.lib_mgr.expand(path).replace('\\', "/");
            let full_path = if options & OPTION_ADJUST_INCLUDE_PATHS != 0 {
                match self.lib_mgr.resolve_file(&expanded) {
                    resolved if resolved.is_empty() => expanded,
                    resolved => resolved.replace('\\', "/"),
                }
            } else {
                expanded
            };
            out.push_str(&format!(".include \"{full_path}\"\n"));
        }
    }

    fn write_circuit_directives(&self, out: &mut String, sim_command: &str, mut options: u32) {
        if sim_command.is_empty() {
            options |= OPTION_SIM_COMMAND;
        }
        self.write_directives(out, options);
        if !sim_command.is_empty() {
            if crate::sim::simulator::circuit_model::command_to_sim_type(sim_command) == crate::sim::simulator::SimType::Fft {
                out.push_str(&format!(".control\n{sim_command}\n.endc\n"));
            } else {
                out.push_str(&format!("{sim_command}\n"));
            }
        }
    }

    fn write_directives(&self, out: &mut String, mut options: u32) {
        for line in self.run.lines.iter().map(|line| line.trim()).filter(|line| !line.is_empty()) {
            out.push_str(&format!("{line}\n"));
        }
        if self.run.saved_requested_only {
            options &= !(OPTION_SAVE_ALL_VOLTAGES | OPTION_SAVE_ALL_CURRENTS);
        }
        if options & OPTION_SAVE_ALL_VOLTAGES != 0 {
            out.push_str(".save all\n");
        }
        if options & OPTION_SAVE_ALL_CURRENTS != 0 {
            out.push_str(".probe alli\n");
        }
        if options & OPTION_SAVE_ALL_DISSIPATIONS != 0 {
            for (item, model) in &self.items {
                let item_name = SpiceGenerator::new(model).item_name(item);
                if model.get_pin_count() >= 2 && !item_name.is_empty() && !item_name.starts_with('A') {
                    out.push_str(&format!(".probe p({item_name})\n"));
                }
            }
        }
        for directive in &self.directives {
            let sim_command = directive.starts_with('.') && {
                let candidate = directive.to_uppercase();
                SIM_COMMANDS.iter().any(|command| is_directive(&candidate, command))
            };
            if options & (OPTION_ONLY_COMMAND | OPTION_SIM_COMMAND) == OPTION_ONLY_COMMAND {
                out.push_str(&without_analyses(directive));
            } else if !sim_command || options & OPTION_SIM_COMMAND != 0 {
                out.push_str(directive);
                out.push('\n');
            }
        }
    }
}

fn without_analyses(directive: &str) -> String {
    let mut in_control = false;
    let mut dropped = false;
    let mut kept = String::new();
    for line in directive.lines() {
        let upper = line.trim_start().to_uppercase();
        if upper.starts_with(".CONTROL") {
            in_control = true;
        } else if upper.starts_with(".ENDC") {
            in_control = false;
        }
        dropped = if upper.starts_with('+') { dropped } else { !in_control && SIM_COMMANDS.iter().any(|command| is_directive(&upper, command)) };
        if !dropped {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    kept
}

fn holds_directive(text: &str) -> bool {
    for line in tokenize(text, "\r\n", false) {
        let line = line.to_uppercase();
        if line.starts_with('.') {
            if DIRECTIVES.iter().any(|directive| is_directive(&line, directive)) {
                return true;
            }
        } else if line.starts_with('K') {
            let tokens = tokenize(&line, " \t", false);
            if tokens.len() > 3 && tokens[0].starts_with('K') && tokens[1].starts_with('L') && tokens[2].starts_with('L') {
                return true;
            }
        }
    }
    false
}

fn text_box_shown_text(d: &crate::sch::connectivity::design::Design, text_box: &crate::sch::text::TextBox, sheet: usize) -> String {
    let t = &text_box.text;
    let text = d.field_shown_text(&unescape_string(&t.text), sheet);
    let size = text_box.end - text_box.start;
    let [left, top, right, bottom] = text_box.margins;
    let vertical = (t.angle - 90.0).abs() < f64::EPSILON || (t.angle - 270.0).abs() < f64::EPSILON;
    let column_width = if vertical { size.y.abs() - (top + bottom) } else { size.x.abs() - (left + right) };
    let mut pen_width = t.thickness;
    if pen_width <= 1 {
        pen_width = if t.bold { crate::font::text::pen_size_for_bold(t.size.x) } else { crate::font::text::pen_size_for_normal(t.size.x) };
    }
    let pen_width = crate::font::text::clamp_text_pen_size(pen_width, t.size);
    let font = crate::font::get_font(&t.font, t.bold, t.italic, &[]);
    font.linebreak_text(&text, column_width, t.size, pen_width, t.bold, t.italic)
}

fn read_node_pattern(item: &mut SpiceItem) -> Result<(), IoError> {
    let input = get_field_value(Some(&item.fields), SIM_NODES_FORMAT_FIELD, Some(&|text: &str, _| unescape_string(text)), 0);
    if input.is_empty() {
        return Ok(());
    }
    let root = parse_node_sequence(&input)
        .map_err(|e| IoError::new(format!("Error in parsing model '{}', error: '{}'", item.ref_name, e.what())))?;
    let mut modifiers: Vec<String> = Vec::new();
    let mut single = String::new();
    for node in &root {
        let text = node.text(&input);
        if node.is(XspiceRule::SquareBracketC) {
            if let Some(last) = modifiers.last_mut() {
                last.push_str(text);
            }
        } else {
            single.push_str(text);
        }
        if node.is(XspiceRule::NodeName) {
            modifiers.push(std::mem::take(&mut single));
        }
    }
    if modifiers.is_empty() {
        return Ok(());
    }
    if modifiers.len() != item.pin_net_names.len() {
        return Err(IoError::new(format!(
            "Error in parsing model '{}', wrong number of nodes '?' in Sim.NodesFormat compared to connections",
            item.ref_name
        )));
    }
    for (pattern, net_name) in modifiers.iter_mut().zip(item.pin_net_names.iter_mut()) {
        if let Some(at) = pattern.find('?') {
            pattern.replace_range(at..at + 1, &format!(" {net_name} "));
        }
        *net_name = pattern.clone();
    }
    Ok(())
}
