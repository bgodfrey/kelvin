// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/multiboard/mb_types.cpp (MB_ASSEMBLY) and
// common/multiboard/mb_assembly_solver.cpp.

use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::path::{Path, PathBuf};

use serde_json::json;

use super::discovery::{Component, PcbGeometry, discover_child_module, on_board, pcb_geometry};
use super::schematic::{BoardEntry, Module, Schematic, optional};
use super::{GENERATOR, VERSION, child_flag, child_number, child_string, number, quoted, resolve_path, string_at, unique_keys, yes_no};
use crate::geom::xyz::dot;
use crate::sexpr::{self, List};

const ALIGNED_MM: f64 = 0.25;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub translation_mm: [f64; 3],
    pub rotation_deg: [f64; 3],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Instance {
    pub id: String,
    pub module_id: String,
    pub pcb_path: String,
    pub fixed: bool,
    pub transform: Transform,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mate {
    pub id: String,
    pub from_instance: String,
    pub from_connector: String,
    pub to_instance: String,
    pub to_connector: String,
    pub standoff_mm: f64,
    pub offset_mm: [f64; 2],
    pub flip: bool,
    pub rotate_deg: f64,
    pub sideways: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Assembly {
    pub version: i32,
    pub generator: String,
    pub name: String,
    pub schematic_path: String,
    pub base_dir: PathBuf,
    pub instances: Vec<Instance>,
    pub mates: Vec<Mate>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Collision {
    pub first: (String, String),
    pub second: (String, String),
    pub clearance_mm: f64,
    pub from_box: bool,
}

pub struct Alignment {
    pub mate_id: String,
    pub from_pin: String,
    pub to_pin: String,
    pub lateral_error_mm: f64,
    pub z_gap_mm: f64,
    pub aligned: bool,
}

fn triple(list: &List<'_>, name: &str) -> [f64; 3] {
    [0, 1, 2].map(|index| child_number(list, name, index, 0.0))
}

fn read_instance(list: &List<'_>) -> Instance {
    Instance {
        id: string_at(list, 0),
        module_id: child_string(list, "module"),
        pcb_path: child_string(list, "pcb"),
        fixed: child_flag(list, "fixed", false),
        transform: Transform { translation_mm: triple(list, "translation"), rotation_deg: triple(list, "rotation") },
    }
}

fn read_mate(list: &List<'_>) -> Mate {
    let end = |name: &str| list.child(name).map(|child| (string_at(child, 0), string_at(child, 1))).unwrap_or_default();
    let ((from_instance, from_connector), (to_instance, to_connector)) = (end("from"), end("to"));
    let sideways = child_flag(list, "sideways", false);
    Mate {
        id: string_at(list, 0),
        from_instance,
        from_connector,
        to_instance,
        to_connector,
        standoff_mm: child_number(list, "standoff", 0, if sideways { 0.0 } else { 8.0 }),
        offset_mm: [0, 1].map(|index| child_number(list, "offset", index, 0.0)),
        flip: child_flag(list, "flip", true),
        rotate_deg: child_number(list, "rotate", 0, 0.0),
        sideways,
    }
}

impl Assembly {
    pub fn instance(&self, id: &str) -> Option<&Instance> {
        self.instances.iter().find(|instance| instance.id == id)
    }

    pub fn resolve_path(&self, path: &str) -> PathBuf {
        resolve_path(&self.base_dir, path)
    }

    pub fn verify(&self) -> Result<(), String> {
        unique_keys(self.instances.iter().map(|instance| &instance.id))?;
        unique_keys(self.mates.iter().map(|mate| &mate.id))?;
        let dangling = |mate: &&Mate| self.instance(&mate.from_instance).is_none() || self.instance(&mate.to_instance).is_none();
        self.mates.iter().find(dangling).map_or(Ok(()), |mate| Err(format!("Dangling mate: {}", mate.id)))
    }

    pub fn parse(text: &str) -> Result<Assembly, String> {
        let root = sexpr::parse(text).map_err(|error| error.to_string())?;
        if root.name() != "kicad_mbasm" {
            return Err("Not a valid kicad_mbasm S-expression".to_owned());
        }
        let generator = child_string(&root, "generator");
        Ok(Assembly {
            version: root.child("version").and_then(|child| child.atom(0)?.i64()).map_or(VERSION, |version| version as i32),
            generator: if generator.is_empty() { GENERATOR.to_owned() } else { generator },
            name: child_string(&root, "name"),
            schematic_path: child_string(&root, "schematic"),
            base_dir: PathBuf::new(),
            instances: root.children().filter(|child| child.name() == "board_instance").map(read_instance).collect(),
            mates: root.children().filter(|child| child.name() == "connector_mate").map(read_mate).collect(),
        })
    }

    pub fn load(path: &Path) -> Result<Assembly, String> {
        let text = std::fs::read_to_string(path).map_err(|_| format!("Cannot open multi-board assembly: {}", path.display()))?;
        let mut assembly = Assembly::parse(&text)?;
        assembly.base_dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        Ok(assembly)
    }

    pub fn to_sexpr(&self) -> String {
        let mut out = format!("(kicad_mbasm\n  (version {})\n  (generator {})\n", self.version, quoted(&self.generator));
        optional(&mut out, "  ", "name", &self.name);
        optional(&mut out, "  ", "schematic", &self.schematic_path);
        for instance in &self.instances {
            let _ = writeln!(out, "\n  (board_instance {}", quoted(&instance.id));
            optional(&mut out, "    ", "module", &instance.module_id);
            let _ = writeln!(out, "    (pcb {})\n    (fixed {})", quoted(&instance.pcb_path), yes_no(instance.fixed));
            let _ = writeln!(out, "    (translation {})", instance.transform.translation_mm.map(number).join(" "));
            let _ = writeln!(out, "    (rotation {})\n  )", instance.transform.rotation_deg.map(number).join(" "));
        }
        for mate in &self.mates {
            let _ = writeln!(out, "\n  (connector_mate {}", quoted(&mate.id));
            let _ = writeln!(out, "    (from {} {})", quoted(&mate.from_instance), quoted(&mate.from_connector));
            let _ = writeln!(out, "    (to {} {})", quoted(&mate.to_instance), quoted(&mate.to_connector));
            let _ = writeln!(out, "    (standoff {})", number(mate.standoff_mm));
            let _ = writeln!(out, "    (offset {})", mate.offset_mm.map(number).join(" "));
            let _ = writeln!(out, "    (flip {})\n    (rotate {})", yes_no(mate.flip), number(mate.rotate_deg));
            out.push_str(if mate.sideways { "    (sideways yes)\n  )\n" } else { "  )\n" });
        }
        out.push_str(")\n");
        out
    }

    fn boards(&self) -> HashMap<String, Module> {
        let found = self.instances.iter().filter_map(|instance| {
            let pcb = self.resolve_path(&instance.pcb_path);
            pcb.exists().then(|| (instance.id.clone(), discover_child_module(&pcb, &self.base_dir, &instance.id)))
        });
        found.collect()
    }

    pub fn manifest_json(&self) -> String {
        let instances: Vec<_> = self.instances.iter().map(|instance| {
            let Transform { translation_mm, rotation_deg } = instance.transform;
            json!({
                "id": instance.id, "source": self.resolve_path(&instance.pcb_path).to_string_lossy(), "kind": "board",
                "transform": { "translation": translation_mm, "rotation": rotation_deg },
            })
        }).collect();
        let anchor = self.instances.iter().find(|instance| instance.fixed).or(self.instances.first()).map_or("", |instance| &instance.id);
        let name = if self.name.is_empty() { "multiboard_assembly" } else { &self.name };
        format!("{:#}", json!({ "schema": 1, "name": name, "anchor": anchor, "instances": instances, "mates": [] }))
    }
}

pub(super) fn rotate_xyz(point: [f64; 3], degrees: [f64; 3]) -> [f64; 3] {
    let [(sx, cx), (sy, cy), (sz, cz)] = degrees.map(|angle| (angle * (std::f64::consts::PI / 180.0)).sin_cos());
    let x = [point[0], cx * point[1] - sx * point[2], sx * point[1] + cx * point[2]];
    let y = [cy * x[0] + sy * x[2], x[1], -sy * x[0] + cy * x[2]];
    [cz * y[0] - sz * y[1], sz * y[0] + cz * y[1], y[2]]
}

pub fn transform_point(point: [f64; 3], transform: &Transform) -> [f64; 3] {
    let turned = rotate_xyz(point, transform.rotation_deg);
    [0, 1, 2].map(|axis| turned[axis] + transform.translation_mm[axis])
}

pub(super) fn seen_from(point: [f64; 3], transform: &Transform) -> [f64; 3] {
    let moved = [0, 1, 2].map(|axis| point[axis] - transform.translation_mm[axis]);
    [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|axis| dot(rotate_xyz(axis, transform.rotation_deg), moved))
}

fn compose_xyz(parent: [f64; 3], child: [f64; 3]) -> [f64; 3] {
    let column = |unit: [f64; 3]| rotate_xyz(rotate_xyz(unit, child), parent);
    let (x, y, z) = (column([1.0, 0.0, 0.0]), column([0.0, 1.0, 0.0]), column([0.0, 0.0, 1.0]));
    let degrees = 180.0 / std::f64::consts::PI;
    let cy = x[0].hypot(x[1]);
    if cy < 1e-10 {
        return [(-z[1]).atan2(y[1]) * degrees, (-x[2]).atan2(cy) * degrees, 0.0];
    }
    [y[2].atan2(z[2]) * degrees, (-x[2]).atan2(cy) * degrees, x[1].atan2(x[0]) * degrees]
}

fn mated(mate: &Mate, parent: &Transform, from: (&Module, &BoardEntry), to: (&Module, &BoardEntry)) -> Transform {
    let face = |(module, entry): (&Module, &BoardEntry)| if entry.is_bottom() { 0.0 } else { module.board_mm[2] };
    let (from_entry, to_entry) = (from.1, to.1);
    let outward = if from_entry.is_bottom() { -1.0 } else { 1.0 };
    let anchor = [from_entry.at_mm[0] + mate.offset_mm[0], -from_entry.at_mm[1] + mate.offset_mm[1], face(from) + outward * mate.standoff_mm];
    let target = transform_point(anchor, parent);
    let (over, own) = if mate.flip { (180.0, to_entry.rot_deg) } else { (0.0, -to_entry.rot_deg) };
    let turn = [0.0, over, from_entry.rot_deg + own + mate.rotate_deg];
    let rotation_deg = compose_xyz(parent.rotation_deg, turn);
    let turned = rotate_xyz([to_entry.at_mm[0], -to_entry.at_mm[1], face(to)], rotation_deg);
    Transform { translation_mm: [0, 1, 2].map(|axis| target[axis] - turned[axis]), rotation_deg }
}

struct Facing {
    face: [f64; 3],
    toward: [f64; 3],
    along: [f64; 3],
    up: f64,
}

fn facing(module: &Module, entry: &BoardEntry) -> Option<Facing> {
    let mating = entry.mating.as_ref()?;
    let [x, y] = on_board(entry.at_mm, entry.rot_deg, mating.face_mm);
    let [dx, dy] = on_board([0.0; 2], entry.rot_deg, mating.toward);
    let (level, up) = if entry.is_bottom() { (0.0, -1.0) } else { (module.board_mm[2], 1.0) };
    Some(Facing { face: [x, -y, level], toward: [dx, -dy, 0.0], along: [up * dy, up * dx, 0.0], up })
}

fn mated_sideways(mate: &Mate, parent: &Transform, from: (&Module, &BoardEntry), to: (&Module, &BoardEntry)) -> Result<Transform, String> {
    let side = |instance: &str, (module, entry): (&Module, &BoardEntry)| {
        facing(module, entry).ok_or_else(|| format!("Mate '{}' is sideways, but {instance}:{} does not look like a right-angle connector: its outline on the Fab layer should reach furthest from the pads on the mating side.", mate.id, entry.reference))
    };
    let (from, to) = (side(&mate.from_instance, from)?, side(&mate.to_instance, to)?);
    let [across, height] = mate.offset_mm;
    let anchor = [0, 1, 2].map(|axis| from.face[axis] + mate.standoff_mm * from.toward[axis] + across * from.along[axis] + if axis == 2 { height * from.up } else { 0.0 });
    let target = transform_point(anchor, parent);
    let (over, mirrored) = if mate.flip { (180.0, -1.0) } else { (0.0, 1.0) };
    let angle = (-from.toward[1]).atan2(-from.toward[0]) - to.toward[1].atan2(mirrored * to.toward[0]);
    let rotation_deg = compose_xyz(parent.rotation_deg, [0.0, over, angle.to_degrees() + mate.rotate_deg]);
    let turned = rotate_xyz(to.face, rotation_deg);
    Ok(Transform { translation_mm: [0, 1, 2].map(|axis| target[axis] - turned[axis]), rotation_deg })
}

pub fn resolve_connector_mates(assembly: &mut Assembly) -> Result<(), String> {
    let boards = assembly.boards();
    resolve_on(assembly, &boards)
}

fn resolve_on(assembly: &mut Assembly, boards: &HashMap<String, Module>) -> Result<(), String> {
    let find = |instance: &str, connector: &str| boards.get(instance).and_then(|board| Some((board, board.entry(connector)?)));
    let mut placed: HashSet<String> = assembly.instances.iter().filter(|instance| instance.fixed).map(|instance| instance.id.clone()).collect();
    if placed.is_empty() {
        placed.extend(assembly.instances.first().map(|instance| instance.id.clone()));
    }
    let mut waiting = assembly.mates.clone();
    loop {
        let mut later = Vec::new();
        let before = waiting.len();
        for mate in waiting {
            let parent = assembly.instance(&mate.from_instance).filter(|instance| placed.contains(&instance.id)).map(|instance| instance.transform);
            let Some(parent) = parent else {
                later.push(mate);
                continue;
            };
            let ends = (find(&mate.from_instance, &mate.from_connector), find(&mate.to_instance, &mate.to_connector));
            let (Some(from), Some(to)) = ends else {
                let Mate { id, from_instance, from_connector, to_instance, to_connector, .. } = &mate;
                return Err(format!("Mate '{id}' could not find connectors {from_instance}:{from_connector} / {to_instance}:{to_connector}."));
            };
            let transform = if mate.sideways { mated_sideways(&mate, &parent, from, to)? } else { mated(&mate, &parent, from, to) };
            assembly.instances.iter_mut().filter(|instance| instance.id == mate.to_instance).for_each(|instance| instance.transform = transform);
            placed.insert(mate.to_instance);
        }
        match later.first() {
            None => return Ok(()),
            Some(mate) if later.len() == before => return Err(format!("Mate '{}' could not be resolved (cyclic or disconnected anchor).", mate.id)),
            Some(_) => waiting = later,
        }
    }
}

struct WorldBox {
    instance: String,
    component: String,
    is_connector: bool,
    min: [f64; 3],
    max: [f64; 3],
}

impl WorldBox {
    fn new(instance: &Instance, component: &str, is_connector: bool, min: [f64; 3], max: [f64; 3]) -> WorldBox {
        let mut bounds = ([1e30; 3], [-1e30; 3]);
        for corner in 0..8 {
            let local = [0, 1, 2].map(|axis| if corner >> axis & 1 == 1 { max[axis] } else { min[axis] });
            let point = transform_point(local, &instance.transform);
            bounds = ([0, 1, 2].map(|axis| point[axis].min(bounds.0[axis])), [0, 1, 2].map(|axis| point[axis].max(bounds.1[axis])));
        }
        WorldBox { instance: instance.id.clone(), component: component.to_owned(), is_connector, min: bounds.0, max: bounds.1 }
    }

    fn clearance(&self, other: &WorldBox) -> f64 {
        let gaps = [0, 1, 2].map(|axis| self.min[axis].max(other.min[axis]) - self.max[axis].min(other.max[axis]));
        gaps.into_iter().fold(f64::NEG_INFINITY, f64::max)
    }
}

pub(super) fn part_box(assembly: &Assembly, instance: &str, board: &PcbGeometry, part: &Component) -> ([f64; 3], [f64; 3]) {
    let top = board.thickness_mm;
    let (low, high) = if part.is_bottom { (-part.height_mm, 0.0) } else { (top, top + part.height_mm) };
    let own = (instance, part.reference.as_str());
    let sideways = assembly.mates.iter().filter(|mate| mate.sideways).any(|mate| (mate.from_instance.as_str(), mate.from_connector.as_str()) == own || (mate.to_instance.as_str(), mate.to_connector.as_str()) == own);
    let body = part.body_mm.filter(|_| sideways).unwrap_or((part.min_mm, part.max_mm));
    let (left, right) = ([0, 1].map(|axis| part.min_mm[axis].min(body.0[axis])), [0, 1].map(|axis| part.max_mm[axis].max(body.1[axis])));
    ([left[0], -right[1], low], [right[0], -left[1], high])
}

pub(super) fn engaged(assembly: &Assembly, a: (&str, &str), b: (&str, &str)) -> bool {
    assembly.mates.iter().any(|mate| {
        let (from, to) = ((mate.from_instance.as_str(), mate.from_connector.as_str()), (mate.to_instance.as_str(), mate.to_connector.as_str()));
        (a == from && b == to) || (b == from && a == to)
    })
}

fn world_boxes(assembly: &Assembly) -> Result<Vec<WorldBox>, String> {
    let mut boxes = Vec::new();
    for instance in &assembly.instances {
        let board = pcb_geometry(&assembly.resolve_path(&instance.pcb_path)).ok_or_else(|| format!("Collision check incomplete for {}", instance.id))?;
        let top = board.thickness_mm;
        boxes.push(WorldBox::new(instance, "BOARD", false, [board.min_mm[0], -board.max_mm[1], 0.0], [board.max_mm[0], -board.min_mm[1], top]));
        for part in &board.components {
            let (min, max) = part_box(assembly, &instance.id, &board, part);
            boxes.push(WorldBox::new(instance, &part.reference, part.is_connector, min, max));
        }
    }
    Ok(boxes)
}

pub fn assembly_interferences(assembly: &Assembly, min_clearance_mm: f64) -> Result<Vec<Collision>, String> {
    let boxes = world_boxes(assembly)?;
    let mut collisions = Vec::new();
    for (index, first) in boxes.iter().enumerate() {
        for second in boxes[index + 1..].iter().filter(|second| second.instance != first.instance) {
            let clearance_mm = first.clearance(second);
            if clearance_mm < min_clearance_mm - 1e-4 && !(first.is_connector && second.is_connector && engaged(assembly, (&first.instance, &first.component), (&second.instance, &second.component))) {
                let name = |known: &WorldBox| (known.instance.clone(), known.component.clone());
                collisions.push(Collision { first: name(first), second: name(second), clearance_mm, from_box: true });
            }
        }
    }
    Ok(collisions)
}

fn pads_world(module: &Module, entry: &BoardEntry, pin: &str, transform: &Transform) -> Vec<[f64; 3]> {
    let level = if entry.is_bottom() { 0.0 } else { module.board_mm[2] };
    let pads = entry.pads.iter().filter(|(number, _)| number == pin).map(|(_, at)| on_board(entry.at_mm, entry.rot_deg, *at));
    pads.map(|[x, y]| transform_point([x, -y, level], transform)).collect()
}

fn sideways_errors(from: (&Transform, &Facing), to: (&Transform, &Facing), pads: &[([f64; 3], [f64; 3])]) -> Vec<(f64, f64)> {
    let [toward, along] = [from.1.toward, from.1.along].map(|axis| rotate_xyz(axis, from.0.rotation_deg));
    let back = rotate_xyz(to.1.toward, to.0.rotation_deg);
    let level = |(transform, side): (&Transform, &Facing)| rotate_xyz([0.0, 0.0, side.up], transform.rotation_deg);
    let same_side_up = dot(level(from), level(to)) > 0.0;
    let row = |depths: Vec<f64>| {
        let (low, high) = depths.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(low, high), depth| (low.min(*depth), high.max(*depth)));
        depths.into_iter().map(|depth| depth - (low + high) * 0.5).collect::<Vec<_>>()
    };
    let (from_rows, to_rows) = (row(pads.iter().map(|(a, _)| dot(*a, toward)).collect()), row(pads.iter().map(|(_, b)| dot(*b, back)).collect()));
    pads.iter().zip(from_rows.into_iter().zip(to_rows)).map(|((a, b), (from_row, to_row))| {
        let to_row = if same_side_up { to_row } else { -to_row };
        let other_row = from_row.abs().max(to_row.abs()) > ALIGNED_MM && from_row * to_row <= 0.0;
        let gap = [0, 1, 2].map(|axis| b[axis] - a[axis]);
        (dot(gap, along).hypot(if other_row { from_row - to_row } else { 0.0 }), dot(gap, toward).abs())
    }).collect()
}

pub fn line_up_pins(schematic: &Schematic, assembly: &mut Assembly, mates: &[String]) -> Result<(), String> {
    let boards = assembly.boards();
    for id in mates {
        let Some(at) = assembly.mates.iter().position(|mate| mate.id == *id) else { continue };
        let mate = &assembly.mates[at];
        let is_bottom = |instance: &str, connector: &str| boards.get(instance).and_then(|board| board.entry(connector)).map(|entry| entry.is_bottom());
        let same_side = is_bottom(&mate.from_instance, &mate.from_connector) == is_bottom(&mate.to_instance, &mate.to_connector);
        let turns = if mate.sideways { vec![(mate.flip, 0.0), (!mate.flip, 0.0)] } else { [0.0, 90.0, 180.0, 270.0].map(|turn| (same_side, turn)).to_vec() };
        let mut best: Option<(f64, (bool, f64))> = None;
        for turn in turns {
            (assembly.mates[at].flip, assembly.mates[at].rotate_deg) = turn;
            resolve_on(assembly, &boards)?;
            let missed = alignment_on(schematic, assembly, &boards).iter().filter(|pin| pin.mate_id == *id).map(|pin| pin.lateral_error_mm).sum::<f64>();
            if best.is_none_or(|(least, _)| missed < least - ALIGNED_MM) {
                best = Some((missed, turn));
            }
        }
        if let Some((_, turn)) = best {
            (assembly.mates[at].flip, assembly.mates[at].rotate_deg) = turn;
        }
    }
    resolve_on(assembly, &boards)
}

pub fn mated_pin_alignment(schematic: &Schematic, assembly: &Assembly) -> Vec<Alignment> {
    alignment_on(schematic, assembly, &assembly.boards())
}

fn alignment_on(schematic: &Schematic, assembly: &Assembly, boards: &HashMap<String, Module>) -> Vec<Alignment> {
    let mut found = Vec::new();
    for mate in &assembly.mates {
        let end = |instance: &str, connector: &str| {
            let (instance, board) = (assembly.instance(instance)?, boards.get(instance)?);
            Some((instance, board, board.entry(connector)?))
        };
        let ends = (end(&mate.from_instance, &mate.from_connector), end(&mate.to_instance, &mate.to_connector));
        let (Some((from, from_board, from_entry)), Some((to, to_board, to_entry))) = ends else { continue };
        let ends = [[&from.module_id, &mate.from_connector], [&to.module_id, &mate.to_connector]];
        let joins = |first: usize| schematic.connections.iter().find(|connection| [&connection.from_module, &connection.from_entry] == ends[first] && [&connection.to_module, &connection.to_entry] == ends[1 - first]);
        let (connection, reversed) = (joins(0), joins(1));
        let pairs: Vec<(&str, &str)> = match connection {
            Some(connection) => connection.pin_mappings.iter().map(|map| (map.from_pin.as_str(), map.to_pin.as_str())).collect(),
            None => match reversed {
                Some(connection) => connection.pin_mappings.iter().map(|map| (map.to_pin.as_str(), map.from_pin.as_str())).collect(),
                None => from_entry.pins.iter().map(|pin| (pin.number.as_str(), pin.number.as_str())).collect(),
            },
        };
        let (mut pins, mut pads) = (Vec::new(), Vec::new());
        for pair in pairs {
            let (from_pads, to_pads) = (pads_world(from_board, from_entry, pair.0, &from.transform), pads_world(to_board, to_entry, pair.1, &to.transform));
            let meeting = from_pads.iter().flat_map(|a| to_pads.iter().map(move |b| (*a, *b)));
            pads.extend(meeting);
            pins.resize(pads.len(), pair);
        }
        let sides = facing(from_board, from_entry).zip(facing(to_board, to_entry)).filter(|_| mate.sideways);
        let errors = match &sides {
            Some((from_side, to_side)) => sideways_errors((&from.transform, from_side), (&to.transform, to_side), &pads),
            None => pads.iter().map(|(a, b)| (seen_from(*a, &from.transform), seen_from(*b, &from.transform))).map(|(a, b)| ((a[0] - b[0]).hypot(a[1] - b[1]), (b[2] - a[2]).abs())).collect(),
        };
        let mut nearest: Vec<Alignment> = Vec::new();
        for ((from_pin, to_pin), (lateral_error_mm, z_gap_mm)) in pins.into_iter().zip(errors) {
            let same = nearest.last().filter(|known| known.from_pin == from_pin && known.to_pin == to_pin);
            match same.map(|known| lateral_error_mm < known.lateral_error_mm) {
                Some(false) => continue,
                Some(true) => drop(nearest.pop()),
                None => {}
            }
            nearest.push(Alignment {
                mate_id: mate.id.clone(),
                from_pin: from_pin.to_owned(),
                to_pin: to_pin.to_owned(),
                lateral_error_mm,
                z_gap_mm,
                aligned: lateral_error_mm <= ALIGNED_MM,
            });
        }
        found.extend(nearest);
    }
    found
}
