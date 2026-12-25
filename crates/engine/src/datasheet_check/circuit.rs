use std::cmp::Ordering;
use std::collections::BTreeMap;

use crate::sch::common::unescape_string;
use crate::core::Engine;
use crate::core::checks::erc_input;
use crate::pcb::board::Board;
use crate::pcb::footprint::{FP_DNP, Footprint};
use crate::pcb::netlist_reader::kicad_netlist_reader::read_netlist;
use crate::pcb::text::FieldId;
use crate::sch::lib_symbol::str_num_cmp_ignore_case;
use crate::sch::netlist::with_loaded;
use crate::sch::netlist::xml::{GNL_NETS, GNL_OPT_KICAD, GNL_SYMBOLS, XmlExporter};
use crate::sch::netlist::xnode::Syntax;

use super::CheckError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Schematic,
    Board,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pin {
    pub number: String,
    pub name: String,
    pub kind: String,
    pub net: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub reference: String,
    pub value: String,
    pub footprint: String,
    pub fields: Vec<(String, String)>,
    pub dnp: bool,
    pub pins: Vec<Pin>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Circuit {
    pub source: Source,
    pub parts: BTreeMap<String, Part>,
    pub nets: BTreeMap<String, Vec<(String, usize)>>,
}

pub fn natural(a: &str, b: &str) -> Ordering {
    str_num_cmp_ignore_case(a, b).then_with(|| a.cmp(b))
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ").replace('|', "/")
}

const UNFITTED: [&str; 8] = ["dnp", "dnf", "dnm", "do not populate", "do not fit", "do not mount", "not fitted", "nofit"];

fn says_unfitted(value: &str, fields: &[(String, String)]) -> bool {
    let marker = |text: &str| UNFITTED.contains(&text.trim().to_ascii_lowercase().replace(['_', '-'], " ").as_str());
    value.split([' ', ',', '/', '(', ')']).any(marker)
        || fields.iter().any(|(name, text)| {
            let refused = matches!(text.trim().to_ascii_lowercase().as_str(), "no" | "n" | "0" | "false" | "-");
            marker(text) || (marker(name) && !refused)
        })
}

impl Circuit {
    pub fn of(engine: &Engine) -> Result<Circuit, CheckError> {
        if engine.design().schematic.is_some() {
            return Circuit::of_schematic(engine);
        }
        match engine.design().board.as_ref() {
            Some((_, board)) => Ok(Circuit::of_board(board)),
            None => Err(CheckError::NoDesign),
        }
    }

    fn of_schematic(engine: &Engine) -> Result<Circuit, CheckError> {
        let loaded = erc_input(engine).map_err(|error| CheckError::Netlist(error.to_string()))?;
        let root = with_loaded(&loaded, |netlist| Ok(XmlExporter::new(netlist).make_root(GNL_SYMBOLS | GNL_NETS | GNL_OPT_KICAD, Syntax::Sexpr))).map_err(|error| CheckError::Netlist(error.into()))?;
        let netlist = read_netlist(root).map_err(|error| CheckError::Netlist(error.to_string()))?;
        let parts = netlist.components.iter().map(|component| {
            let mut fields: Vec<(String, String)> = component.fields.iter().filter(|(name, text)| name != "Footprint" && !text.is_empty() && text != "~").cloned().collect();
            fields.sort();
            if !component.name.is_empty() {
                fields.push(("symbol".to_owned(), component.name.clone()));
            }
            let mut pins: Vec<Pin> = component.nets.iter().map(|net| Pin { number: net.pin_name.clone(), name: net.pin_function.clone(), kind: net.pin_type.clone(), net: unescape_string(&net.net_name) }).collect();
            pins.sort_by(|a, b| natural(&a.number, &b.number));
            let dnp = component.properties.contains_key("dnp") || says_unfitted(&component.value, &fields);
            Part { reference: component.reference.clone(), value: component.value.clone(), footprint: component.fpid.item.clone(), fields, dnp, pins }
        });
        Ok(Circuit::indexed(Source::Schematic, parts))
    }

    pub fn of_board(board: &Board) -> Circuit {
        Circuit::indexed(Source::Board, board.footprints.iter().filter(|footprint| !footprint.reference().is_empty()).map(|footprint| board_part(board, footprint)))
    }

    fn indexed(source: Source, found: impl Iterator<Item = Part>) -> Circuit {
        let parts: BTreeMap<String, Part> = found.map(|part| (part.reference.clone(), part)).collect();
        let mut nets: BTreeMap<String, Vec<(String, usize)>> = BTreeMap::new();
        for part in parts.values() {
            for (index, pin) in part.pins.iter().enumerate() {
                if !pin.net.is_empty() {
                    nets.entry(pin.net.clone()).or_default().push((part.reference.clone(), index));
                }
            }
        }
        for members in nets.values_mut() {
            members.sort_by(|a, b| natural(&a.0, &b.0).then_with(|| natural(&parts[&a.0].pins[a.1].number, &parts[&b.0].pins[b.1].number)));
        }
        Circuit { source, parts, nets }
    }

    pub fn pin(&self, label: &str) -> Option<(&Part, &Pin)> {
        let (reference, number) = label.split_once('.')?;
        let part = self.parts.get(reference)?;
        part.pins.iter().find(|pin| pin.number == number).map(|pin| (part, pin))
    }

    pub fn text(&self) -> String {
        let mut out = String::from("PARTS  ref | value | footprint | fields | DNP\n");
        let mut references: Vec<&String> = self.parts.keys().collect();
        references.sort_by(|a, b| natural(a, b));
        for reference in references {
            let part = &self.parts[reference];
            let fields = part.fields.iter().map(|(name, text)| format!("{}={}", one_line(name), one_line(text))).collect::<Vec<_>>().join("; ");
            out.push_str(&format!("{reference} | {} | {} | {fields} | {}\n", one_line(&part.value), one_line(&part.footprint), if part.dnp { "DNP" } else { "" }));
        }
        out.push_str("NETS  name: ref.pin(pin name, type) ...\n");
        for (name, members) in &self.nets {
            let nodes: Vec<String> = members
                .iter()
                .map(|(reference, index)| {
                    let pin = &self.parts[reference].pins[*index];
                    if pin.name.is_empty() { format!("{reference}.{}", pin.number) } else { format!("{reference}.{}({},{})", pin.number, one_line(&pin.name), pin.kind) }
                })
                .collect();
            out.push_str(&format!("{name}: {}\n", nodes.join(" ")));
        }
        out
    }
}

fn board_part(board: &Board, footprint: &Footprint) -> Part {
    let mut fields: Vec<(String, String)> = footprint
        .fields
        .iter()
        .filter(|field| !matches!(field.id, FieldId::Reference | FieldId::Value | FieldId::Footprint) && !field.text.base.text.is_empty())
        .map(|field| (field.name(), field.text.base.text.clone()))
        .collect();
    fields.sort();
    let mut pins: Vec<Pin> = footprint
        .pads
        .iter()
        .filter(|pad| !pad.number.is_empty())
        .map(|pad| Pin { number: pad.number.clone(), name: pad.pin_function.clone(), kind: pad.pin_type.clone(), net: unescape_string(board.net_name(pad.net)) })
        .collect();
    pins.sort_by(|a, b| natural(&a.number, &b.number));
    pins.dedup_by(|a, b| a.number == b.number && a.net == b.net);
    let dnp = footprint.attributes & FP_DNP != 0 || says_unfitted(footprint.value(), &fields);
    Part { reference: footprint.reference().to_owned(), value: footprint.value().to_owned(), footprint: footprint.fpid.item.clone(), fields, dnp, pins }
}
