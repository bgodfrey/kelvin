// Port of KiCad 10.0.8 pcbnew/pcb_io/pcad/pcad_nets.cpp.

use crate::font::strings::{escape_string, EscapeContext};

use super::common::trim;
use super::xnode::XDoc;

#[derive(Debug, Clone)]
pub struct PcadNetNode {
    pub comp_ref: String,
    pub pin_ref: String,
}

#[derive(Debug, Clone)]
pub struct PcadNet {
    pub name: String,
    pub net_code: i32,
    pub net_nodes: Vec<PcadNetNode>,
}

pub fn convert_net_name(name: &str) -> String {
    let mut retval = String::new();
    let mut negate = false;
    for c in name.chars() {
        if c != '~' {
            retval.push(c);
        } else if !negate {
            retval.push_str("~{");
            negate = true;
        } else {
            retval.push('}');
            negate = false;
        }
    }
    escape_string(&retval, EscapeContext::NetName)
}

impl PcadNet {
    pub fn parse(doc: &XDoc, node: usize, net_code: i32) -> PcadNet {
        let mut value = String::new();
        doc.attribute(node, &mut value);
        let mut net = PcadNet { name: convert_net_name(&trim(&value)), net_code, net_nodes: Vec::new() };
        let mut s2 = String::new();
        let mut at = doc.find(node, "node");
        while let Some(index) = at {
            doc.attribute(index, &mut s2);
            s2 = s2.trim_start_matches([' ', '\t', '\n', '\r', '\x0b', '\x0c']).to_string();
            let split = s2.find(' ').unwrap_or(s2.len());
            let s1 = s2[..split].to_string();
            s2 = s2[split..].to_string();
            net.net_nodes.push(PcadNetNode { comp_ref: trim(&s1), pin_ref: trim(&s2) });
            s2 = trim(&s2);
            at = doc.next(index);
        }
        net
    }
}
