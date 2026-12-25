// Port of KiCad 10.0.8 pcbnew/pcb_io/ipc2581/pcb_io_ipc2581.cpp (PCB_IO_IPC2581::SaveBoard and the helpers it shares
// with the section writers in the other files of this module).

mod bom;
mod cad;
mod features;
mod package;
mod shapes;
mod step;
mod xml;

pub(crate) use shapes::shape_poly_set;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::geom::V2;
use crate::jobs::{Ipc2581Units, Ipc2581Version};
use crate::pcb::board::Board;
use crate::pcb::board_stackup::synchronize_with_board;
use crate::pcb::connectivity::ConnectivityData;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::setup::Stackup;
use crate::pcb::units::IU_PER_MM;

use crate::plot::fmt::write_fixed;
use xml::{NodeId, XmlDoc};

use super::layer_items::{AuxLayerType, AuxLayers};
use super::{DateTime, Reporter, Severity};

#[derive(Debug, Clone)]
pub struct Ipc2581Options {
    pub units: Ipc2581Units,
    pub precision: i32,
    pub version: Ipc2581Version,
    pub oem_ref: String,
    pub mpn: String,
    pub mfg: String,
    pub dist: String,
    pub distpn: String,
    pub bom_rev: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HoleItem {
    Via(usize),
    Pad(usize, usize),
}

struct Ipc2581Writer<'a> {
    board: &'a Board,
    connectivity: &'a ConnectivityData,
    board_name: String,
    stackup: Stackup,
    now: String,
    doc: XmlDoc,
    root: NodeId,
    content_node: NodeId,
    units_str: &'static str,
    scale: f64,
    sigfig: usize,
    version: char,
    oem_ref: String,
    mpn: String,
    mfg: String,
    dist: String,
    distpn: String,
    bom_rev: String,
    enterprise_node: NodeId,
    user_shape_dict: HashMap<String, String>,
    shape_user_node: NodeId,
    std_shape_dict: HashMap<String, String>,
    shape_std_node: NodeId,
    line_dict: HashMap<(i32, i32), String>,
    line_node: NodeId,
    padstack_dict: HashMap<String, String>,
    padstacks: Vec<NodeId>,
    last_padstack: Option<NodeId>,
    padstack_backdrill_specs: BTreeMap<String, [String; 2]>,
    backdrill_spec_nodes: BTreeMap<String, NodeId>,
    backdrill_spec_used: BTreeSet<String>,
    backdrill_spec_index: i32,
    cad_header_node: Option<NodeId>,
    footprint_dict: HashMap<u128, String>,
    package_digests: Vec<u128>,
    footprint_refdes_dict: HashMap<String, usize>,
    footprint_refdes_reverse_dict: HashMap<usize, String>,
    oem_ref_dict: BTreeMap<usize, String>,
    net_pin_dict: BTreeMap<i32, Vec<(String, String)>>,
    layer_name_map: BTreeMap<PcbLayerId, String>,
    drill_layers: BTreeMap<(PcbLayerId, PcbLayerId), Vec<HoleItem>>,
    slot_holes: BTreeMap<(PcbLayerId, PcbLayerId), Vec<(usize, usize)>>,
    auxiliary_layers: AuxLayers,
    element_names: HashSet<String>,
    generated_names: HashMap<String, String>,
    reporter: Reporter,
}

pub(super) fn write_float_val(out: &mut String, value: f64, sigfig: usize) {
    let start = out.len();
    write_fixed(out, value, sigfig);
    while out[start..].ends_with("00") {
        out.pop();
    }
    if &out[start..] == "-0.0" {
        out.truncate(start);
        out.push_str("0.0");
    }
}

fn float_val(value: f64, sigfig: usize) -> String {
    let mut text = String::new();
    write_float_val(&mut text, value, sigfig);
    text
}

fn acceptable_in_version_b(c: char) -> bool {
    c.is_ascii_alphanumeric() || "_\\-.+><".contains(c)
}

impl<'a> Ipc2581Writer<'a> {
    fn sanitize_id(&self, text: &str) -> String {
        if self.version == 'C' {
            return text.replace(':', "_");
        }
        text.chars().map(|c| if acceptable_in_version_b(c) { c } else { '_' }).collect()
    }

    fn gen_string(&mut self, text: &str, prefix: Option<&str>) -> String {
        let key = match prefix {
            Some(prefix) => format!("{prefix}:{text}"),
            None => text.to_string(),
        };
        if let Some(name) = self.generated_names.get(&key) {
            return name.clone();
        }
        let base = self.sanitize_id(text);
        let mut name = base.clone();
        let mut suffix = 1;
        while self.element_names.contains(&name) {
            name = format!("{base}_{suffix}");
            suffix += 1;
        }
        self.element_names.insert(name.clone());
        self.generated_names.insert(key, name.clone());
        name
    }

    fn gen_layer_string(&mut self, layer: PcbLayerId, prefix: &str) -> String {
        let name = self.board.layer_name(layer);
        self.gen_string(&name, Some(prefix))
    }

    fn gen_layers_string(&mut self, top: PcbLayerId, bottom: PcbLayerId, prefix: &str) -> String {
        let name = format!("{}_{}", self.board.layer_name(top), self.board.layer_name(bottom));
        self.gen_string(&name, Some(prefix))
    }

    fn report(&mut self, message: impl Into<String>, severity: Severity) {
        self.reporter.report(message, severity);
    }

    fn float_val(&self, value: f64) -> String {
        float_val(value, self.sigfig)
    }

    fn append_node(&mut self, parent: NodeId, name: &str) -> NodeId {
        let node = self.doc.new_node(name);
        self.doc.add_child(parent, node);
        node
    }

    fn insert_node(&mut self, parent: NodeId, name: &str) -> NodeId {
        let node = self.doc.new_node(name);
        self.doc.insert_first(parent, node);
        node
    }

    fn add_attribute(&mut self, node: NodeId, name: &str, value: &str) {
        self.doc.add_attribute(node, name, value);
    }

    fn add_xy(&mut self, node: NodeId, point: V2, names: Option<(&str, &str)>) {
        let (x_name, y_name) = names.unwrap_or(("x", "y"));
        let x = self.float_val(self.scale * point.x as f64);
        let y = self.float_val(-self.scale * point.y as f64);
        self.add_attribute(node, x_name, &x);
        self.add_attribute(node, y_name, &y);
    }

    fn add_location_node(&mut self, node: NodeId, x: f64, y: f64) {
        let location = self.append_node(node, "Location");
        self.add_xy(location, V2::new(x as i32, y as i32), None);
    }

    fn generate_xml_header(&mut self) -> NodeId {
        let node = self.doc.new_node("IPC-2581");
        self.add_attribute(node, "revision", &self.version.to_string());
        self.add_attribute(node, "xmlns", "http://webstds.ipc.org/2581");
        self.add_attribute(node, "xmlns:xsi", "http://www.w3.org/2001/XMLSchema-instance");
        self.add_attribute(node, "xmlns:xsd", "http://www.w3.org/2001/XMLSchema");
        let schema = if self.version == 'B' {
            "http://webstds.ipc.org/2581 http://webstds.ipc.org/2581/IPC-2581B1.xsd"
        } else {
            "http://webstds.ipc.org/2581 http://webstds.ipc.org/2581/IPC-2581C.xsd"
        };
        self.add_attribute(node, "xsi:schemaLocation", schema);
        node
    }

    fn generate_content_section(&mut self) {
        let content = self.append_node(self.root, "Content");
        self.content_node = content;
        self.add_attribute(content, "roleRef", "Owner");
        let node = self.append_node(content, "FunctionMode");
        self.add_attribute(node, "mode", "ASSEMBLY");
        if self.version == 'B' {
            self.add_attribute(node, "level", "3");
        }
        let node = self.append_node(content, "StepRef");
        let name = self.gen_string(&self.board_name.clone(), Some("BOARD"));
        self.add_attribute(node, "name", &name);
        let color_node = self.generate_content_stackup(content);
        let units = self.units_str;
        if self.version == 'C' {
            self.doc.add_child(content, color_node);
            self.line_node = self.append_node(content, "DictionaryLineDesc");
            self.add_attribute(self.line_node, "units", units);
            let fill = self.append_node(content, "DictionaryFillDesc");
            self.add_attribute(fill, "units", units);
            self.shape_std_node = self.append_node(content, "DictionaryStandard");
            self.add_attribute(self.shape_std_node, "units", units);
            self.shape_user_node = self.append_node(content, "DictionaryUser");
            self.add_attribute(self.shape_user_node, "units", units);
        } else {
            self.shape_std_node = self.append_node(content, "DictionaryStandard");
            self.add_attribute(self.shape_std_node, "units", units);
            self.shape_user_node = self.append_node(content, "DictionaryUser");
            self.add_attribute(self.shape_user_node, "units", units);
            self.line_node = self.append_node(content, "DictionaryLineDesc");
            self.add_attribute(self.line_node, "units", units);
            self.doc.add_child(content, color_node);
        }
    }

    fn generate_logistic_section(&mut self) {
        let logistic = self.append_node(self.root, "LogisticHeader");
        let role = self.append_node(logistic, "Role");
        self.add_attribute(role, "id", "Owner");
        self.add_attribute(role, "roleFunction", "SENDER");
        self.enterprise_node = self.append_node(logistic, "Enterprise");
        self.add_attribute(self.enterprise_node, "id", "UNKNOWN");
        self.add_attribute(self.enterprise_node, "code", "NONE");
        let person = self.append_node(logistic, "Person");
        self.add_attribute(person, "name", "UNKNOWN");
        self.add_attribute(person, "enterpriseRef", "UNKNOWN");
        self.add_attribute(person, "roleRef", "Owner");
    }

    fn generate_history_section(&mut self) {
        let history = self.append_node(self.root, "HistoryRecord");
        let now = self.now.clone();
        self.add_attribute(history, "number", "1");
        self.add_attribute(history, "origination", &now);
        self.add_attribute(history, "software", "KiCad EDA");
        self.add_attribute(history, "lastChange", &now);
        let revision = self.append_node(history, "FileRevision");
        self.add_attribute(revision, "fileRevisionId", "1");
        self.add_attribute(revision, "comment", "NO COMMENT");
        self.add_attribute(revision, "label", "NO LABEL");
        let package = self.append_node(revision, "SoftwarePackage");
        self.add_attribute(package, "name", "KiCad");
        self.add_attribute(package, "revision", super::MAJOR_MINOR_PATCH_VERSION);
        self.add_attribute(package, "vendor", "KiCad EDA");
        let certification = self.append_node(package, "Certification");
        self.add_attribute(certification, "certificationStatus", "SELFTEST");
    }

    fn generate_ecad_section(&mut self) -> NodeId {
        let ecad = self.append_node(self.root, "Ecad");
        self.add_attribute(ecad, "name", "Design");
        self.add_cad_header(ecad);
        let cad_data = self.append_node(ecad, "CadData");
        self.generate_cad_layers(cad_data);
        self.generate_drill_layers(cad_data);
        self.generate_auxilliary_layers(cad_data);
        self.generate_stackup(cad_data);
        self.generate_step_section(cad_data);
        self.prune_unused_backdrill_specs();
        ecad
    }

    fn save_board(&mut self) -> NodeId {
        self.root = self.generate_xml_header();
        self.generate_content_section();
        self.generate_logistic_section();
        self.generate_history_section();
        let ecad = self.generate_ecad_section();
        let bom = self.generate_bom_section(ecad);
        let avl = self.generate_avl_section();
        if bom.is_some() || avl.is_some() {
            let content = self.content_node;
            let insert_before = self.doc.children(content).find(|&child| self.doc.name(child).starts_with("Dictionary"));
            for (name, section) in [("BomRef", bom), ("AvlRef", avl)] {
                let Some(section) = section else { continue };
                let reference = self.doc.new_node(name);
                let section_name = self.doc.attribute(section, "name");
                self.doc.add_attribute(reference, "name", &section_name);
                match insert_before {
                    Some(before) => self.doc.insert_before(content, reference, before),
                    None => self.doc.add_child(content, reference),
                }
            }
        }
        self.root
    }
}

pub struct Ipc2581Xml {
    doc: XmlDoc,
    root: NodeId,
}

impl Ipc2581Xml {
    pub fn text(&self) -> String {
        self.doc.save(self.root)
    }

    pub fn save_chunks(&self, sink: &mut dyn FnMut(Vec<u8>)) {
        self.doc.save_chunks(self.root, sink);
    }
}

pub fn write_ipc2581(board: &Board, connectivity: &ConnectivityData, board_name: &str, options: &Ipc2581Options, now: &DateTime) -> (Ipc2581Xml, Reporter) {
    let (units_str, scale) = match options.units {
        Ipc2581Units::Mm => ("MILLIMETER", 1.0 / IU_PER_MM),
        Ipc2581Units::Inch => ("INCH", (1.0 / 25.4) / IU_PER_MM),
    };
    let mut doc = XmlDoc::default();
    let placeholder = doc.new_node("");
    let mut writer = Ipc2581Writer {
        board,
        connectivity,
        board_name: board_name.to_string(),
        stackup: synchronize_with_board(board),
        now: now.iso8601(),
        doc,
        root: placeholder,
        content_node: placeholder,
        units_str,
        scale,
        sigfig: options.precision.max(0) as usize,
        version: match options.version {
            Ipc2581Version::B => 'B',
            Ipc2581Version::C => 'C',
        },
        oem_ref: options.oem_ref.clone(),
        mpn: options.mpn.clone(),
        mfg: options.mfg.clone(),
        dist: options.dist.clone(),
        distpn: options.distpn.clone(),
        bom_rev: options.bom_rev.clone(),
        enterprise_node: placeholder,
        user_shape_dict: HashMap::new(),
        shape_user_node: placeholder,
        std_shape_dict: HashMap::new(),
        shape_std_node: placeholder,
        line_dict: HashMap::new(),
        line_node: placeholder,
        padstack_dict: HashMap::new(),
        padstacks: Vec::new(),
        last_padstack: None,
        padstack_backdrill_specs: BTreeMap::new(),
        backdrill_spec_nodes: BTreeMap::new(),
        backdrill_spec_used: BTreeSet::new(),
        backdrill_spec_index: 0,
        cad_header_node: None,
        footprint_dict: HashMap::new(),
        package_digests: Vec::new(),
        footprint_refdes_dict: HashMap::new(),
        footprint_refdes_reverse_dict: HashMap::new(),
        oem_ref_dict: BTreeMap::new(),
        net_pin_dict: BTreeMap::new(),
        layer_name_map: BTreeMap::new(),
        drill_layers: BTreeMap::new(),
        slot_holes: BTreeMap::new(),
        auxiliary_layers: AuxLayers::new(),
        element_names: HashSet::new(),
        generated_names: HashMap::new(),
        reporter: Reporter::default(),
    };
    let root = writer.save_board();
    (Ipc2581Xml { doc: writer.doc, root }, writer.reporter)
}

#[cfg(test)]
mod tests {
    use super::float_val;

    #[test]
    fn float_val_keeps_one_trailing_zero() {
        assert_eq!(float_val(1.0, 6), "1.0");
        assert_eq!(float_val(1.5, 6), "1.50");
        assert_eq!(float_val(-0.0000001, 6), "0.0");
        assert_eq!(float_val(-0.5, 6), "-0.50");
        assert_eq!(float_val(2.54, 3), "2.540");
    }
}
