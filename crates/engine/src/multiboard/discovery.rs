// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/multiboard/mb_discovery.cpp.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use super::schematic::{BoardEntry, Mating, Module, Pin, PinMapping};
use super::{child_number, child_string, classify_net, number_at, string_at, weakly_canonical};
use crate::project::env_paths::make_relative_path;
use crate::sexpr::{self, List};

const CONNECTOR_WORDS: [&str; 6] = ["CONNECTOR", "PINHEADER", "PINSOCKET", "HEADER", "MEZZ", "CONN_"];
const PAD_MM: f64 = 1.5;
const OVERHANG_MM: f64 = 2.0;

type Extent = ([f64; 2], [f64; 2]);

#[derive(Debug, Clone, PartialEq)]
pub struct Component {
    pub reference: String,
    pub value: String,
    pub footprint: String,
    pub is_bottom: bool,
    pub min_mm: [f64; 2],
    pub max_mm: [f64; 2],
    pub body_mm: Option<Extent>,
    pub height_mm: f64,
    pub is_connector: bool,
    pub is_fitted: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PcbGeometry {
    pub min_mm: [f64; 2],
    pub max_mm: [f64; 2],
    pub thickness_mm: f64,
    pub components: Vec<Component>,
}

pub fn child_source_hash(pcb: &Path, sch: &Path) -> String {
    let bytes = [pcb, sch].into_iter().filter_map(|path| std::fs::read(path).ok()).flatten();
    let hash = bytes.fold(14695981039346656037_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(1099511628211));
    format!("{hash:016x}")
}

fn is_connector(reference: &str, value: &str, footprint: &str, marked: bool) -> bool {
    let reference = reference.to_ascii_uppercase();
    let bytes = reference.as_bytes();
    let numbered = matches!(bytes, [b'J' | b'P' | b'X', digit, ..] if digit.is_ascii_digit());
    let (footprint, value) = (footprint.to_ascii_uppercase(), value.to_ascii_uppercase());
    marked || numbered || reference.starts_with("CN") || reference.starts_with("CON") || CONNECTOR_WORDS.iter().any(|word| footprint.contains(word) || value.contains(word))
}

struct Names {
    reference: String,
    value: String,
    marked: bool,
}

fn names(footprint: &List<'_>) -> Names {
    let mut names = Names { reference: String::new(), value: String::new(), marked: false };
    for child in footprint.children() {
        let (key, text) = (string_at(child, 0), string_at(child, 1));
        match (child.name(), key.as_str()) {
            ("property", "Reference") => names.reference = text,
            ("property", "Value") => names.value = text,
            ("property", "MB_CONNECTOR") => names.marked |= ["1", "yes", "true"].contains(&text.as_str()),
            ("fp_text", "reference") if names.reference.is_empty() => names.reference = text,
            ("fp_text", "value") if names.value.is_empty() => names.value = text,
            _ => {}
        }
    }
    names
}

fn placement(footprint: &List<'_>) -> ([f64; 2], f64) {
    let (at, angle, turn) = match footprint.child("transform") {
        Some(transform) => (transform.child("translate"), transform.child("rotate"), 0),
        None => (footprint.child("at"), footprint.child("at"), 2),
    };
    let value = |list: Option<&List<'_>>, index| list.map_or(0.0, |list| number_at(list, index, 0.0));
    ([value(at, 0), value(at, 1)], value(angle, turn))
}

pub(super) fn on_board(at: [f64; 2], rot_deg: f64, [x, y]: [f64; 2]) -> [f64; 2] {
    let (sin, cos) = rot_deg.to_radians().sin_cos();
    [at[0] + cos * x + sin * y, at[1] + cos * y - sin * x]
}

fn pad_at(pad: &List<'_>) -> [f64; 2] {
    [0, 1].map(|axis| child_number(pad, "at", axis, 0.0))
}

fn extent(points: impl Iterator<Item = [f64; 2]>) -> Option<Extent> {
    points.fold(None, |known, point| {
        let (min, max) = known.unwrap_or((point, point));
        Some(([0, 1].map(|axis| point[axis].min(min[axis])), [0, 1].map(|axis| point[axis].max(max[axis]))))
    })
}

fn body(footprint: &List<'_>) -> Option<Extent> {
    let drawn = |suffix: &str| {
        let shapes = footprint.children().filter(|child| matches!(child.name(), "fp_line" | "fp_rect" | "fp_poly" | "fp_arc") && child_string(child, "layer").ends_with(suffix));
        let corners = shapes.flat_map(|shape| {
            let ends = ["start", "mid", "end"].into_iter().filter_map(|name| shape.child(name));
            ends.chain(shape.child("pts").into_iter().flat_map(List::children).filter(|child| child.name() == "xy"))
        });
        extent(corners.map(|corner| [0, 1].map(|axis| number_at(corner, axis, 0.0))))
    };
    drawn(".Fab").or_else(|| drawn(".CrtYd"))
}

fn mating(footprint: &List<'_>) -> Option<Mating> {
    let (min, max) = body(footprint)?;
    let pads = footprint.children().filter(|child| child.name() == "pad").map(pad_at);
    let (low, high) = extent(pads)?;
    let middle = [0, 1].map(|axis| (min[axis] + max[axis]) * 0.5);
    let sides = [
        (min[0] - low[0], high[0] - max[0], Mating { face_mm: [min[0], middle[1]], toward: [-1.0, 0.0] }),
        (high[0] - max[0], min[0] - low[0], Mating { face_mm: [max[0], middle[1]], toward: [1.0, 0.0] }),
        (min[1] - low[1], high[1] - max[1], Mating { face_mm: [middle[0], min[1]], toward: [0.0, -1.0] }),
        (high[1] - max[1], min[1] - low[1], Mating { face_mm: [middle[0], max[1]], toward: [0.0, 1.0] }),
    ];
    let (reach, behind, found) = sides.into_iter().min_by(|a, b| a.0.total_cmp(&b.0))?;
    (reach + OVERHANG_MM < behind.min(0.0)).then_some(found)
}

fn is_fitted(footprint: &List<'_>, is_connector: bool) -> bool {
    let attributes: Vec<String> = footprint.child("attr").map(|list| (0..).map_while(|index| list.atom(index)).map(|atom| atom.text().into_owned()).collect()).unwrap_or_default();
    let has = |name: &str| attributes.iter().any(|attribute| attribute == name);
    let listed = !(has("exclude_from_bom") && has("exclude_from_pos_files"));
    !has("dnp") && (is_connector || (listed && (has("smd") || has("through_hole"))))
}

fn component(footprint: &List<'_>) -> Component {
    let Names { reference, value, marked } = names(footprint);
    let name = string_at(footprint, 0);
    let is_connector = is_connector(&reference, &value, &name, marked);
    let mut pads: Option<Extent> = None;
    for pad in footprint.children().filter(|child| child.name() == "pad") {
        let (at, size) = ([0, 1].map(|axis| child_number(pad, "at", axis, 0.0)), [0, 1].map(|axis| child_number(pad, "size", axis, PAD_MM)));
        let (low, high) = ([0, 1].map(|axis| at[axis] - size[axis] * 0.5), [0, 1].map(|axis| at[axis] + size[axis] * 0.5));
        pads = Some(match pads {
            Some((min, max)) => ([0, 1].map(|axis| low[axis].min(min[axis])), [0, 1].map(|axis| high[axis].max(max[axis]))),
            None => (low, high),
        });
    }
    let (min, max) = pads.map_or(([-2.0; 2], [2.0; 2]), |(min, max)| {
        let margin = [0, 1].map(|axis| ((2.5 - max[axis] + min[axis]) * 0.5).max(1.0));
        ([0, 1].map(|axis| min[axis] - margin[axis]), [0, 1].map(|axis| max[axis] + margin[axis]))
    });
    let (at, rot_deg) = placement(footprint);
    let turned = |(min, max): Extent| extent([min, [min[0], max[1]], [max[0], min[1]], max].into_iter().map(|corner| on_board(at, rot_deg, corner)));
    let (min_mm, max_mm) = turned((min, max)).unwrap_or((at, at));
    let height_mm = match reference.to_ascii_uppercase().bytes().next() {
        _ if is_connector => 7.5,
        Some(b'U') => 2.8,
        Some(b'L' | b'C') => 3.2,
        _ => 1.4,
    };
    Component {
        reference,
        value,
        footprint: name,
        is_bottom: child_string(footprint, "layer") == "B.Cu",
        min_mm,
        max_mm,
        body_mm: body(footprint).filter(|_| is_connector).and_then(turned),
        height_mm,
        is_connector,
        is_fitted: is_fitted(footprint, is_connector),
    }
}

fn geometry(root: &List<'_>) -> Option<PcbGeometry> {
    let mut outline: Vec<[f64; 2]> = Vec::new();
    for item in root.children().filter(|item| child_string(item, "layer") == "Edge.Cuts") {
        let point = |list: &List<'_>| [number_at(list, 0, 0.0), number_at(list, 1, 0.0)];
        match item.name() {
            "gr_rect" | "gr_line" => outline.extend(["start", "end"].iter().filter_map(|name| item.child(name)).map(point)),
            "gr_poly" => outline.extend(item.child("pts").into_iter().flat_map(List::children).filter(|child| child.name() == "xy").map(point)),
            _ => {}
        }
    }
    let bound = |pick: fn(f64, f64) -> f64, start: f64| [0, 1].map(|axis| outline.iter().fold(start, |bound, point| pick(bound, point[axis])));
    let (min_mm, max_mm) = (bound(f64::min, f64::INFINITY), bound(f64::max, f64::NEG_INFINITY));
    (max_mm[0] > min_mm[0] && max_mm[1] > min_mm[1]).then(|| PcbGeometry {
        min_mm,
        max_mm,
        thickness_mm: root.child("general").map_or(1.6, |general| child_number(general, "thickness", 0, 1.6)),
        components: root.children().filter(|child| child.name() == "footprint").map(component).collect(),
    })
}

pub fn pcb_geometry(pcb: &Path) -> Option<PcbGeometry> {
    let text = std::fs::read_to_string(pcb).ok()?;
    let root = sexpr::parse(&text).ok()?;
    geometry(&root)
}

fn pad_net(pad: &List<'_>, table: &HashMap<i64, String>) -> String {
    let Some(net) = pad.child("net") else { return String::new() };
    let named = string_at(net, 1);
    if !named.is_empty() {
        return named;
    }
    match net.atom(0) {
        Some(atom) if !atom.quoted => atom.i64().and_then(|code| table.get(&code).cloned()).unwrap_or_default(),
        _ => string_at(net, 0),
    }
}

fn entry(footprint: &List<'_>, table: &HashMap<i64, String>) -> Option<BoardEntry> {
    let Names { reference, value, marked } = names(footprint);
    let name = string_at(footprint, 0);
    if !is_connector(&reference, &value, &name, marked) {
        return None;
    }
    let mut pins: BTreeMap<String, Pin> = BTreeMap::new();
    for pad in footprint.children().filter(|child| child.name() == "pad") {
        let (number, net_name) = (string_at(pad, 0), pad_net(pad, table));
        if number.is_empty() || pins.get(&number).is_some_and(|known| !known.net_name.is_empty() || net_name.is_empty()) {
            continue;
        }
        let pin = Pin {
            name: pad.child("pinfunction").map_or_else(|| format!("Pin_{number}"), |function| string_at(function, 0)),
            electrical_type: classify_net(&net_name),
            pad_mm: pad_at(pad),
            number: number.clone(),
            net_name,
        };
        pins.insert(number, pin);
    }
    let mut pins: Vec<Pin> = pins.into_values().collect();
    pins.sort_by_cached_key(|pin| (pin.number.parse::<i32>().map_or((1, 0), |number| (0, number)), pin.number.clone()));
    let is_bottom = child_string(footprint, "layer") == "B.Cu";
    let (at_mm, rot_deg) = placement(footprint);
    Some(BoardEntry {
        reference,
        value,
        footprint: name,
        side: if is_bottom { "bottom" } else { "top" }.to_owned(),
        at_mm,
        rot_deg,
        height_mm: 6.0,
        mating: mating(footprint),
        pads: footprint.children().filter(|child| child.name() == "pad").map(|pad| (string_at(pad, 0), pad_at(pad))).collect(),
        pins,
    })
}

pub fn discover_child_module(child: &Path, base_dir: &Path, id: &str) -> Module {
    let child = weakly_canonical(child);
    let sibling = |extension: &str| Some(child.with_extension(extension)).filter(|path| *path == child || path.exists()).unwrap_or_default();
    let base = if base_dir.as_os_str().is_empty() { PathBuf::new() } else { weakly_canonical(base_dir) };
    let relative = |path: &Path| make_relative_path(&path.to_string_lossy(), &base.to_string_lossy());
    let (project, sch, pcb) = (sibling("kicad_pro"), sibling("kicad_sch"), sibling("kicad_pcb"));
    let stem = child.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let mut module = Module {
        id: if id.is_empty() { stem.clone() } else { id.to_owned() },
        title: stem,
        project_path: relative(&project),
        sch_path: relative(&sch),
        pcb_path: relative(&pcb),
        source_hash: child_source_hash(&pcb, &sch),
        ..Module::default()
    };
    let text = std::fs::read_to_string(&pcb).unwrap_or_default();
    let Ok(root) = sexpr::parse(&text) else { return module };
    if let Some(geometry) = geometry(&root) {
        module.board_mm = [geometry.max_mm[0] - geometry.min_mm[0], geometry.max_mm[1] - geometry.min_mm[1], geometry.thickness_mm];
    }
    let nets = root.children().filter(|child| child.name() == "net");
    let table = nets.filter_map(|net| Some((net.atom(0)?.i64()?, string_at(net, 1)))).collect();
    module.entries = root.children().filter(|child| child.name() == "footprint").filter_map(|footprint| entry(footprint, &table)).collect();
    module.entries.sort_by(|a, b| a.reference.cmp(&b.reference));
    module
}

pub fn auto_map_entry_pins(from: &BoardEntry, to: &BoardEntry) -> Vec<PinMapping> {
    let map = |(from, to): (&Pin, &Pin)| PinMapping {
        from_pin: from.number.clone(),
        to_pin: to.number.clone(),
        from_net: from.net_name.clone(),
        to_net: to.net_name.clone(),
        system_net: if from.net_name.is_empty() { &to.net_name } else { &from.net_name }.clone(),
        swapped: false,
    };
    from.pins.iter().zip(&to.pins).map(map).collect()
}
