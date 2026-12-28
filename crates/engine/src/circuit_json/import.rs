use std::collections::{BTreeMap, HashMap};

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::footprint::{FP_BOARD_ONLY, FP_DNP, FP_SMD, FP_THROUGH_HOLE, Footprint, LibId};
use crate::pcb::layer::*;
use crate::pcb::shared::Shared;
use crate::pcb::text::{Field, FieldId, Text};
use crate::pcb::trigo::EdaAngle;
use crate::pcb::units::mm_to_iu;

use super::import_pads::position;
use super::nets::{Graph, Nets};
use super::reader::{Element, elements};
use super::report::Report;
use super::{Error, ORIGIN};

const LIBRARY: &str = "circuit_json";

pub(super) fn point(x: f64, y: f64) -> V2 {
    V2 { x: ORIGIN.x + mm_to_iu(x), y: ORIGIN.y - mm_to_iu(y) }
}

pub(super) struct Port {
    pub number: Option<String>,
    pub name: String,
    pub source_id: String,
    pub at: Option<V2>,
}

pub(super) struct Import {
    pub board: Board,
    pub report: Report,
    pub pending: BTreeMap<String, Vec<Element>>,
    pub ports: HashMap<String, Port>,
    pub footprints: Vec<Footprint>,
    pub components: HashMap<String, usize>,
    pub nets: Nets,
    pub copper: i32,
}

impl Import {
    pub fn all(&mut self, kind: &str) -> Vec<Element> {
        self.pending.remove(kind).unwrap_or_default()
    }

    pub fn copper_layer(&self, name: &str) -> Option<PcbLayerId> {
        match name {
            "top" => Some(F_CU),
            "bottom" => Some(B_CU),
            inner => {
                let n: i32 = inner.strip_prefix("inner")?.parse().ok()?;
                (n >= 1 && n <= self.copper - 2).then(|| PcbLayerId(IN1_CU.0 + 2 * (n - 1)))
            }
        }
    }

    pub fn skip(&mut self, element: &Element, why: &str) {
        self.report.dropped(format!("{}: {why}", element.kind), element.id.clone());
    }

    pub fn footprint_of(&mut self, component: Option<&str>, element: &Element) -> Option<usize> {
        let component = component.filter(|id| !id.is_empty())?;
        let found = self.components.get(component).copied();
        if found.is_none() {
            self.report.changed(format!("{} names a pcb_component that does not exist; placed on the board", element.kind), element.id.clone());
        }
        found
    }
}

fn copper_count(source: &str) -> i32 {
    let inner = (1..=8).rev().find(|n| source.contains(&format!("\"inner{n}\""))).unwrap_or(0);
    (inner + 2 + inner % 2).max(2)
}

fn graph(import_nets: &mut Graph, element: &mut Element, prefix: &str, id: Option<&str>) {
    if let (Some(id), Some(key)) = (id, element.text("subcircuit_connectivity_map_key")) {
        import_nets.join(&format!("{prefix}:{id}"), &format!("k:{key}"));
    }
}

fn source_netlist(pending: &mut BTreeMap<String, Vec<Element>>, parts: &HashMap<String, SourcePart>, ports: &mut HashMap<String, Port>, component_names: &HashMap<String, String>, report: &mut Report) -> Nets {
    let mut joins = Graph::default();
    let mut net_names = HashMap::new();
    let mut pin_names = HashMap::new();
    let mut source_ports: HashMap<String, Port> = HashMap::new();
    for mut port in pending.remove("source_port").unwrap_or_default() {
        let id = port.id.clone();
        let number = port.integer("pin_number").map(|n| n.to_string());
        let name = port.text("name").unwrap_or_default();
        let component = port.text("source_component_id").and_then(|c| component_names.get(&c).cloned());
        let hints = port.strings("port_hints").unwrap_or_default();
        let numeric = hints.iter().find(|hint| hint.parse::<u32>().is_ok()).or(hints.first()).cloned();
        let number = number.or(numeric).or_else(|| (!name.is_empty()).then(|| name.clone()));
        for hint in hints.iter().filter(|hint| Some(*hint) != number.as_ref() && **hint != name) {
            let numbered = number.as_ref().is_some_and(|n| *hint == format!("pin{n}"));
            if !numbered {
                report.dropped("source_port.port_hints: extra pin aliases", format!("{id} {hint}"));
            }
        }
        graph(&mut joins, &mut port, "p", Some(&id));
        joins.add(&format!("p:{id}"));
        if let (Some(component), Some(number)) = (component, &number) {
            pin_names.insert(format!("p:{id}"), format!("{component}-Pad{number}"));
        }
        source_ports.insert(id.clone(), Port { number, name, source_id: id, at: None });
        port.finish(report);
    }
    for group in parts.values().flat_map(|part| &part.internal) {
        for port in group.iter().skip(1) {
            joins.join(&format!("p:{}", group[0]), &format!("p:{port}"));
        }
    }
    for mut net in pending.remove("source_net").unwrap_or_default() {
        let id = net.id.clone();
        let name = net.text("name").filter(|name| !name.is_empty()).unwrap_or_else(|| id.clone());
        net.strings("member_source_group_ids");
        graph(&mut joins, &mut net, "n", Some(&id));
        joins.add(&format!("n:{id}"));
        net_names.insert(format!("n:{id}"), name);
        net.finish(report);
    }
    for mut trace in pending.remove("source_trace").unwrap_or_default() {
        let id = trace.id.clone();
        let key = format!("t:{id}");
        joins.add(&key);
        for port in trace.strings("connected_source_port_ids").unwrap_or_default() {
            joins.join(&key, &format!("p:{port}"));
        }
        for net in trace.strings("connected_source_net_ids").unwrap_or_default() {
            joins.join(&key, &format!("n:{net}"));
        }
        graph(&mut joins, &mut trace, "t", Some(&id));
        trace.finish(report);
    }
    for mut port in pending.remove("pcb_port").unwrap_or_default() {
        let id = port.id.clone();
        let at = position(&mut port);
        match port.text("source_port_id") {
            Some(source) => {
                let known = source_ports.get(&source).map(|p| Port { number: p.number.clone(), name: p.name.clone(), source_id: p.source_id.clone(), at });
                ports.insert(id.clone(), known.unwrap_or(Port { number: None, name: String::new(), source_id: source, at }));
            }
            None => report.dropped("pcb_port: no source_port_id", id.clone()),
        }
        port.text("pcb_component_id");
        port.layers("layers");
        port.finish(report);
    }
    joins.nets(&net_names, &pin_names, report)
}

struct SourcePart {
    name: String,
    value: String,
    fields: Vec<(String, String)>,
    skip_placement: bool,
    internal: Vec<Vec<String>>,
}

fn source_parts(pending: &mut BTreeMap<String, Vec<Element>>, report: &mut Report) -> HashMap<String, SourcePart> {
    let mut parts = HashMap::new();
    for mut part in pending.remove("source_component").unwrap_or_default() {
        let id = part.id.clone();
        let name = part.text("name").unwrap_or_default();
        let display = part.text("display_value");
        let value = display.clone().unwrap_or_default();
        let skip_placement = part.flag("do_not_place").unwrap_or(false);
        let internal = part.string_lists("internally_connected_source_port_ids").unwrap_or_default();
        let mut fields = Vec::new();
        for key in part.keys() {
            if matches!(key.as_str(), "source_component_id" | "source_group_id" | "subcircuit_id") {
                continue;
            }
            if let Some(value) = part.scalar(&key) {
                fields.push((key, value));
            }
        }
        parts.insert(id, SourcePart { name, value, fields, skip_placement, internal });
        part.finish(report);
    }
    parts
}

fn hidden_field(footprint: &mut Footprint, name: &str, value: &str) {
    let mut text = Text::new_in_footprint(footprint.pos, footprint.layer);
    text.layer = if footprint.layer == B_CU { B_FAB } else { F_FAB };
    text.base.text = value.to_owned();
    text.base.visible = false;
    text.base.mirrored = footprint.layer == B_CU;
    let ordinal = footprint.fields.len() as i32;
    footprint.fields.push(Field { text, id: FieldId::User, ordinal, name: name.to_owned() });
}

pub(super) fn new_footprint(reference: &str, value: &str, item: &str, pos: V2, layer: PcbLayerId) -> Footprint {
    let mut footprint = Footprint::new();
    footprint.fpid = LibId::parse(item);
    if footprint.fpid.library.is_empty() {
        footprint.fpid.library = LIBRARY.to_owned();
    }
    footprint.pos = pos;
    footprint.layer = layer;
    for field in &mut footprint.fields {
        field.text.base.pos = pos;
        field.text.base.visible = false;
        if layer == B_CU {
            field.text.layer = if field.text.layer == F_SILKS { B_SILKS } else { B_FAB };
            field.text.base.mirrored = true;
        }
        match field.id {
            FieldId::Reference => field.text.base.text = reference.to_owned(),
            FieldId::Value => field.text.base.text = value.to_owned(),
            _ => {}
        }
    }
    footprint
}

fn components(import: &mut Import, parts: &HashMap<String, SourcePart>) {
    for mut component in import.all("pcb_component") {
        let id = component.id.clone();
        let part = component.text("source_component_id").and_then(|source| parts.get(&source));
        let center = component.point("center", &mut import.report);
        let origin = component.point("footprint_origin", &mut import.report);
        let Some((x, y)) = origin.or(center) else {
            import.skip(&component, "no center");
            continue;
        };
        let layer = match component.layer("layer").as_deref() {
            Some("bottom") => B_CU,
            Some("top") | None => F_CU,
            Some(other) => {
                import.report.changed(format!("pcb_component on layer {other} was placed on top"), id.clone());
                F_CU
            }
        };
        let rotation = component.degrees("rotation").unwrap_or(0.0);
        let reference = part.map_or_else(|| id.clone(), |p| p.name.clone());
        let value = part.map(|p| p.value.as_str()).unwrap_or("");
        let name = component.object("metadata").and_then(|mut metadata| {
            let mut kicad = metadata.object("kicad_footprint");
            let name = kicad.as_mut().and_then(|k| k.text("footprintName"));
            if let Some(kicad) = kicad {
                kicad.finish(&mut import.report);
            }
            metadata.finish(&mut import.report);
            name
        });
        let mut footprint = new_footprint(&reference, value, name.as_deref().unwrap_or(&reference), point(x, y), layer);
        footprint.orient = EdaAngle(rotation).normalized();
        if let Some(name) = &name {
            footprint.fpid = LibId::parse(name);
        }
        let mut dnp = component.flag("do_not_place").unwrap_or(false);
        if let Some(part) = part {
            for (name, value) in &part.fields {
                hidden_field(&mut footprint, name, value);
            }
            dnp |= part.skip_placement;
        }
        if dnp {
            footprint.attributes |= FP_DNP;
        }
        component.mm("width");
        component.mm("height");
        component.flag("obstructs_within_bounds");
        if component.flag("is_allowed_to_be_off_board") == Some(true) {
            import.report.changed("pcb_component.is_allowed_to_be_off_board has no KiCad equivalent", id.clone());
        }
        import.components.insert(id, import.footprints.len());
        import.footprints.push(footprint);
        component.finish(&mut import.report);
    }
}

fn finish_footprints(import: &mut Import) {
    for mut footprint in std::mem::take(&mut import.footprints) {
        let through = footprint.pads.iter().any(|pad| pad.padstack.drill.size.x > 0);
        let surface = footprint.pads.iter().any(|pad| pad.padstack.drill.size.x <= 0);
        if through {
            footprint.attributes |= FP_THROUGH_HOLE;
        } else if surface {
            footprint.attributes |= FP_SMD;
        }
        if footprint.pads.is_empty() {
            footprint.attributes |= FP_BOARD_ONLY;
        }
        import.board.footprints.push(Shared::from(footprint));
    }
}

pub fn import(source: &str) -> Result<(Board, Report), Error> {
    let elements = elements(source)?;
    if !elements.iter().any(|e| e.kind.starts_with("pcb_")) {
        return Err(Error::Shape("there is no pcb_ element; only the board part of Circuit JSON can be imported".to_owned()));
    }
    let mut pending: BTreeMap<String, Vec<Element>> = BTreeMap::new();
    for element in elements {
        pending.entry(element.kind.clone()).or_default().push(element);
    }
    let mut report = Report::default();
    let copper = copper_count(source);
    let parts = source_parts(&mut pending, &mut report);
    let names = parts.iter().map(|(id, part)| (id.clone(), part.name.clone())).collect();
    let mut ports = HashMap::new();
    let nets = source_netlist(&mut pending, &parts, &mut ports, &names, &mut report);
    let mut import = Import { board: Board::default(), report, pending, ports, footprints: Vec::new(), components: HashMap::new(), nets, copper };
    import.board_outline();
    components(&mut import, &parts);
    import.pads();
    import.graphics();
    import.copper_items();
    finish_footprints(&mut import);
    import.board.nets = std::mem::take(&mut import.nets.names);
    for (kind, rest) in std::mem::take(&mut import.pending) {
        let why = if kind.starts_with("schematic_") {
            "schematics are not imported"
        } else if kind.ends_with("_error") || kind.ends_with("_warning") {
            "diagnostics from the producing tool"
        } else {
            "element type not supported"
        };
        for element in rest {
            import.report.dropped(format!("{kind}: {why}"), element.id);
        }
    }
    Ok((import.board, import.report))
}
