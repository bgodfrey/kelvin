// Port of KiCad 10.0.8 common/netlist_reader/netlist.h, netlist.cpp (COMPONENT, NETLIST::SortByReference,
// FormatCvpcbNetlist) and common/netlist_reader/kicad_netlist_reader.cpp (parseComponent and parseLibPartList), and of
// cvpcb/cvpcb_mainframe.cpp (readSchematicNetlist), and of common/netlist_reader/kicad_netlist_reader.cpp (parseNet).

use crate::sch::connectivity::items::expand_stacked_pin_notation;
use crate::sch::lib_symbol::str_num_cmp_ignore_case;
use crate::sch::std_sort;
use crate::sexpr::{self, List};

use super::LibId;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Component {
    pub reference: String,
    pub value: String,
    pub fpid: LibId,
    pub alt_fpid: LibId,
    pub library: String,
    pub name: String,
    pub footprint_filters: Vec<String>,
    pub pin_count: i32,
    pub path: String,
    pub kiids: Vec<String>,
    pub nets: Vec<ComponentNet>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ComponentNet {
    pub pin_name: String,
    pub net_name: String,
    pub pin_function: String,
    pub pin_type: String,
}

impl Component {
    pub fn net(&self, pin_name: &str) -> Option<&ComponentNet> {
        self.nets.iter().find(|net| net.pin_name == pin_name || expand_stacked_pin_notation(&net.pin_name).0.iter().any(|pin| pin == pin_name))
    }

    fn is_lib_source(&self, library: &str, name: &str) -> bool {
        library == self.library && name == self.name
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Netlist {
    pub components: Vec<Component>,
}

impl Netlist {
    pub fn read(text: &str) -> Result<Netlist, String> {
        let root = sexpr::parse(text).map_err(|error| format!("Error loading schematic.\n{error}"))?;
        let mut netlist = Netlist::default();
        for section in root.children() {
            match section.name() {
                "components" => {
                    for comp in section.children().filter(|child| child.name() == "comp") {
                        netlist.components.push(parse_component(comp)?);
                    }
                }
                "libparts" => {
                    for part in section.children().filter(|child| child.name() == "libpart") {
                        netlist.assign_lib_part(part);
                    }
                }
                _ => {}
            }
        }
        for section in root.children().filter(|section| section.name() == "nets") {
            for net in section.children().filter(|child| child.name() == "net") {
                netlist.add_nets(net);
            }
        }
        for component in &mut netlist.components {
            if component.fpid.item == "$noname" {
                component.fpid = LibId::default();
            }
        }
        std_sort::sort_by(&mut netlist.components, |a, b| str_num_cmp_ignore_case(&a.reference, &b.reference).is_lt());
        Ok(netlist)
    }

    fn add_nets(&mut self, net: &List) {
        let text = |list: &List, name: &str| list.child(name).and_then(|child| child.atom(0)).map(|atom| atom.text().into_owned()).unwrap_or_default();
        let (code, mut name) = (text(net, "code"), text(net, "name"));
        for node in net.children().filter(|child| child.name() == "node") {
            let Some(component) = self.components.iter_mut().find(|component| component.reference == text(node, "ref")) else { continue };
            if code.parse::<i64>().unwrap_or(0) < 1 {
                continue;
            }
            if name.is_empty() {
                name = format!("N-00000{code}");
            }
            component.nets.push(ComponentNet { pin_name: text(node, "pin"), net_name: name.clone(), pin_function: text(node, "pinfunction"), pin_type: text(node, "pintype") });
        }
    }

    fn assign_lib_part(&mut self, part: &List) {
        let text = |name: &str| part.child(name).and_then(|child| child.atom(0)).map(|atom| atom.text().into_owned()).unwrap_or_default();
        let (library, part_name) = (text("lib"), text("part"));
        let filters: Vec<String> = part
            .child("footprints")
            .map(|footprints| footprints.children().filter(|fp| fp.name() == "fp").filter_map(|fp| fp.atom(0)).map(|atom| atom.text().into_owned()).collect())
            .unwrap_or_default();
        let aliases: Vec<String> = part
            .child("aliases")
            .map(|aliases| aliases.children().filter(|alias| alias.name() == "alias").filter_map(|alias| alias.atom(0)).map(|atom| atom.text().into_owned()).collect())
            .unwrap_or_default();
        let pin_count = part.child("pins").map_or(0, |pins| pins.children().filter(|pin| pin.name() == "pin").count()) as i32;
        for component in &mut self.components {
            let matches = component.is_lib_source(&library, &part_name) || aliases.iter().any(|alias| component.is_lib_source(&library, alias));
            if matches {
                component.footprint_filters = filters.clone();
                component.pin_count = pin_count;
            }
        }
    }

}

fn parse_component(comp: &List) -> Result<Component, String> {
    let atom = |list: &List| list.atom(0).map(|atom| atom.text().into_owned()).unwrap_or_default();
    let mut component = Component::default();
    let mut footprint = String::new();
    for child in comp.children() {
        match child.name() {
            "ref" => component.reference = atom(child),
            "value" => component.value = atom(child),
            "footprint" => footprint = atom(child),
            "libsource" => {
                for part in child.children() {
                    match part.name() {
                        "lib" => component.library = atom(part),
                        "part" => component.name = atom(part),
                        _ => {}
                    }
                }
            }
            "sheetpath" => component.path = child.child("tstamps").map(atom).unwrap_or_default(),
            "tstamps" => component.kiids = child.args().iter().filter_map(|node| node.as_atom()).map(|atom| atom.text().into_owned()).collect(),
            _ => {}
        }
    }
    if !footprint.is_empty() {
        component.fpid = LibId::parse(&footprint, true).map_err(|offset| format!("Invalid footprint ID at offset {offset} of {footprint:?}"))?;
    }
    Ok(component)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NETLIST: &str = r#"(export (version "E")
  (components
    (comp (ref "R10") (value "10k") (footprint "") (libsource (lib "Device") (part "R") (description "x"))
      (sheetpath (names "/") (tstamps "/")) (tstamps "a1"))
    (comp (ref "R2") (value "1k") (footprint "Resistor_SMD:R_0805") (libsource (lib "Device") (part "R"))
      (sheetpath (names "/") (tstamps "/")) (tstamps "a2"))
    (comp (ref "U1") (value "x") (footprint "$noname") (libsource (lib "Device") (part "Q")) (tstamps "a3")))
  (libparts
    (libpart (lib "Device") (part "R") (footprints (fp "R_*") (fp "R_Axial*"))
      (pins (pin (num "1") (name "~") (type "passive")) (pin (num "2") (name "~") (type "passive"))))))"#;

    #[test]
    fn components_sort_by_reference_and_take_their_library_part() {
        let netlist = Netlist::read(NETLIST).unwrap();
        let refs: Vec<&str> = netlist.components.iter().map(|c| c.reference.as_str()).collect();
        assert_eq!(refs, ["R2", "R10", "U1"]);
        assert_eq!(netlist.components[0].pin_count, 2);
        assert_eq!(netlist.components[0].footprint_filters, ["R_*", "R_Axial*"]);
        assert_eq!(netlist.components[0].fpid.format(), "Resistor_SMD:R_0805");
        assert!(netlist.components[2].fpid.is_empty());
        assert_eq!(netlist.components[2].pin_count, 0);
    }

    #[test]
    fn a_pin_takes_the_function_and_the_net_of_its_node_and_a_stacked_pin_name_serves_each_of_its_pins() {
        let text = NETLIST.replace(
            "(libparts",
            r#"(nets
    (net (code "1") (name "GND") (node (ref "R2") (pin "1") (pinfunction "A") (pintype "passive")) (node (ref "U1") (pin "[1-3]") (pintype "power_in")) (node (ref "X9") (pin "1")))
    (net (code "0") (name "unconnected") (node (ref "R2") (pin "2") (pinfunction "B")))
    (net (code "2") (name "") (node (ref "R10") (pin "2") (pinfunction "K"))))
  (libparts"#,
        );
        let netlist = Netlist::read(&text).unwrap();
        let by_reference = |reference: &str| netlist.components.iter().find(|component| component.reference == reference).unwrap();
        let first = by_reference("R2").net("1").unwrap();
        assert_eq!((first.net_name.as_str(), first.pin_function.as_str(), first.pin_type.as_str()), ("GND", "A", "passive"));
        assert!(by_reference("R2").net("2").is_none(), "a net of code 0 is not added");
        assert_eq!(by_reference("U1").net("2").map(|net| net.net_name.as_str()), Some("GND"));
        assert_eq!(by_reference("R10").net("2").map(|net| net.net_name.as_str()), Some("N-000002"));
    }
}
