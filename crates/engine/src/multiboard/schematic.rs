// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) common/multiboard/mb_types.cpp (MB_SCHEMATIC).

use std::fmt::Write;
use std::path::{Path, PathBuf};

use super::{GENERATOR, PinType, VERSION, child_flag, child_number, child_string, number, number_at, quoted, resolve_path, string_at, unique_keys, yes_no};
use crate::sexpr::{self, List};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionType {
    Direct,
    Wire,
    Cable,
    Harness,
}

impl ConnectionType {
    pub fn name(self) -> &'static str {
        match self {
            ConnectionType::Direct => "direct",
            ConnectionType::Wire => "wire",
            ConnectionType::Cable => "cable",
            ConnectionType::Harness => "harness",
        }
    }

    fn from_name(name: &str) -> ConnectionType {
        match name.to_ascii_uppercase().as_str() {
            "WIRE" => ConnectionType::Wire,
            "CABLE" => ConnectionType::Cable,
            "HARNESS" => ConnectionType::Harness,
            _ => ConnectionType::Direct,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Pin {
    pub number: String,
    pub name: String,
    pub net_name: String,
    pub electrical_type: PinType,
    pub pad_mm: [f64; 2],
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mating {
    pub face_mm: [f64; 2],
    pub toward: [f64; 2],
}

#[derive(Debug, Clone, PartialEq)]
pub struct BoardEntry {
    pub reference: String,
    pub value: String,
    pub footprint: String,
    pub side: String,
    pub at_mm: [f64; 2],
    pub rot_deg: f64,
    pub height_mm: f64,
    pub mating: Option<Mating>,
    pub pads: Vec<(String, [f64; 2])>,
    pub pins: Vec<Pin>,
}

impl BoardEntry {
    pub fn pin(&self, number: &str) -> Option<&Pin> {
        self.pins.iter().find(|pin| pin.number == number)
    }

    pub fn pin_mut(&mut self, number: &str) -> Option<&mut Pin> {
        self.pins.iter_mut().find(|pin| pin.number == number)
    }

    pub fn is_bottom(&self) -> bool {
        self.side == "bottom"
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    pub id: String,
    pub title: String,
    pub project_path: String,
    pub sch_path: String,
    pub pcb_path: String,
    pub source_hash: String,
    pub sch_at_mm: [f64; 2],
    pub sch_size_mm: [f64; 2],
    pub board_mm: [f64; 3],
    pub entries: Vec<BoardEntry>,
}

impl Default for Module {
    fn default() -> Module {
        Module {
            id: String::new(),
            title: String::new(),
            project_path: String::new(),
            sch_path: String::new(),
            pcb_path: String::new(),
            source_hash: String::new(),
            sch_at_mm: [20.0, 20.0],
            sch_size_mm: [70.0, 50.0],
            board_mm: [80.0, 50.0, 1.6],
            entries: Vec::new(),
        }
    }
}

impl Module {
    pub fn entry(&self, reference: &str) -> Option<&BoardEntry> {
        self.entries.iter().find(|entry| entry.reference == reference)
    }

    pub fn entry_mut(&mut self, reference: &str) -> Option<&mut BoardEntry> {
        self.entries.iter_mut().find(|entry| entry.reference == reference)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PinMapping {
    pub from_pin: String,
    pub to_pin: String,
    pub from_net: String,
    pub to_net: String,
    pub system_net: String,
    pub swapped: bool,
}

impl PinMapping {
    fn pair_name(&self) -> String {
        format!("{} = {}", self.from_net, self.to_net)
    }

    pub fn is_accepted(&self) -> bool {
        self.system_net == self.pair_name()
    }

    pub fn accept(&mut self) {
        self.system_net = self.pair_name();
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Connection {
    pub id: String,
    pub label: String,
    pub kind: ConnectionType,
    pub from_module: String,
    pub from_entry: String,
    pub to_module: String,
    pub to_entry: String,
    pub cable_length_mm: f64,
    pub wire_gauge: String,
    pub pin_mappings: Vec<PinMapping>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Schematic {
    pub version: i32,
    pub generator: String,
    pub title: String,
    pub assembly_path: String,
    pub base_dir: PathBuf,
    pub modules: Vec<Module>,
    pub connections: Vec<Connection>,
}

fn read_entry(list: &List<'_>) -> BoardEntry {
    let pins = list.children().filter(|child| child.name() == "pin").map(|pin| Pin {
        number: string_at(pin, 0),
        name: string_at(pin, 1),
        net_name: string_at(pin, 2),
        electrical_type: PinType::from_name(&string_at(pin, 3)),
        pad_mm: [number_at(pin, 4, 0.0), number_at(pin, 5, 0.0)],
    });
    let side = child_string(list, "side");
    BoardEntry {
        reference: string_at(list, 0),
        value: child_string(list, "value"),
        footprint: child_string(list, "footprint"),
        side: if side.is_empty() { "top".to_owned() } else { side },
        at_mm: [child_number(list, "pcb_at", 0, 0.0), child_number(list, "pcb_at", 1, 0.0)],
        rot_deg: child_number(list, "pcb_at", 2, 0.0),
        height_mm: child_number(list, "pcb_at", 3, 6.0),
        mating: None,
        pads: Vec::new(),
        pins: pins.collect(),
    }
}

fn read_module(list: &List<'_>) -> Module {
    let blank = Module::default();
    let pair = |name: &str, default: [f64; 2]| [child_number(list, name, 0, default[0]), child_number(list, name, 1, default[1])];
    Module {
        id: string_at(list, 0),
        title: child_string(list, "title"),
        project_path: child_string(list, "project"),
        sch_path: child_string(list, "schematic"),
        pcb_path: child_string(list, "pcb"),
        source_hash: child_string(list, "source_hash"),
        sch_at_mm: pair("at", blank.sch_at_mm),
        sch_size_mm: pair("size", blank.sch_size_mm),
        board_mm: [0, 1, 2].map(|index| child_number(list, "board_size", index, blank.board_mm[index])),
        entries: list.children().filter(|child| child.name() == "entry").map(read_entry).collect(),
    }
}

fn read_connection(list: &List<'_>) -> Connection {
    let end = |name: &str| list.child(name).map(|child| (string_at(child, 0), string_at(child, 1))).unwrap_or_default();
    let ((from_module, from_entry), (to_module, to_entry)) = (end("from"), end("to"));
    let maps = list.children().filter(|child| child.name() == "pin_map").map(|map| PinMapping {
        from_pin: string_at(map, 0),
        to_pin: string_at(map, 1),
        from_net: child_string(map, "from_net"),
        to_net: child_string(map, "to_net"),
        system_net: child_string(map, "system_net"),
        swapped: child_flag(map, "swapped", false),
    });
    Connection {
        id: string_at(list, 0),
        label: child_string(list, "label"),
        kind: ConnectionType::from_name(&child_string(list, "type")),
        from_module,
        from_entry,
        to_module,
        to_entry,
        cable_length_mm: child_number(list, "cable_length", 0, 0.0),
        wire_gauge: child_string(list, "wire_gauge"),
        pin_mappings: maps.collect(),
    }
}

impl Schematic {
    pub fn module(&self, id: &str) -> Option<&Module> {
        self.modules.iter().find(|module| module.id == id)
    }

    pub fn module_mut(&mut self, id: &str) -> Option<&mut Module> {
        self.modules.iter_mut().find(|module| module.id == id)
    }

    pub fn connection_mut(&mut self, id: &str) -> Option<&mut Connection> {
        self.connections.iter_mut().find(|connection| connection.id == id)
    }

    pub fn resolve_path(&self, path: &str) -> PathBuf {
        resolve_path(&self.base_dir, path)
    }

    pub fn endpoint(&self, module: &str, reference: &str) -> Result<&BoardEntry, String> {
        self.module(module).and_then(|module| module.entry(reference)).ok_or_else(|| format!("Unknown endpoint {module}.{reference}"))
    }

    pub fn verify(&self) -> Result<(), String> {
        unique_keys(self.modules.iter().map(|module| &module.id))?;
        unique_keys(self.connections.iter().map(|connection| &connection.id))?;
        for module in &self.modules {
            unique_keys(module.entries.iter().map(|entry| &entry.reference))?;
            module.entries.iter().try_for_each(|entry| unique_keys(entry.pins.iter().map(|pin| &pin.number)))?;
        }
        for connection in &self.connections {
            let (from, to) = (self.endpoint(&connection.from_module, &connection.from_entry)?, self.endpoint(&connection.to_module, &connection.to_entry)?);
            let known = |entry: &BoardEntry, pin: &str| pin.is_empty() || entry.pin(pin).is_some();
            if !connection.pin_mappings.iter().all(|map| known(from, &map.from_pin) && known(to, &map.to_pin)) {
                return Err(format!("Dangling pin mapping in {}", connection.id));
            }
        }
        Ok(())
    }

    pub fn parse(text: &str) -> Result<Schematic, String> {
        let root = sexpr::parse(text).map_err(|error| error.to_string())?;
        if root.name() != "kicad_mbsch" {
            return Err("Not a valid kicad_mbsch S-expression".to_owned());
        }
        let generator = child_string(&root, "generator");
        Ok(Schematic {
            version: root.child("version").and_then(|child| child.atom(0)?.i64()).map_or(VERSION, |version| version as i32),
            generator: if generator.is_empty() { GENERATOR.to_owned() } else { generator },
            title: child_string(&root, "title"),
            assembly_path: child_string(&root, "assembly"),
            base_dir: PathBuf::new(),
            modules: root.children().filter(|child| child.name() == "module").map(read_module).collect(),
            connections: root.children().filter(|child| child.name() == "connection").map(read_connection).collect(),
        })
    }

    pub fn load(path: &Path) -> Result<Schematic, String> {
        let text = std::fs::read_to_string(path).map_err(|_| format!("Cannot open multi-board schematic: {}", path.display()))?;
        let mut schematic = Schematic::parse(&text)?;
        schematic.base_dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
        Ok(schematic)
    }

    pub fn to_sexpr(&self) -> String {
        let mut out = format!("(kicad_mbsch\n  (version {})\n  (generator {})\n", self.version, quoted(&self.generator));
        optional(&mut out, "  ", "title", &self.title);
        optional(&mut out, "  ", "assembly", &self.assembly_path);
        self.modules.iter().for_each(|module| write_module(&mut out, module));
        self.connections.iter().for_each(|connection| write_connection(&mut out, connection));
        out.push_str(")\n");
        out
    }
}

pub(super) fn optional(out: &mut String, indent: &str, name: &str, value: &str) {
    if !value.is_empty() {
        let _ = writeln!(out, "{indent}({name} {})", quoted(value));
    }
}

fn write_module(out: &mut String, module: &Module) {
    let _ = writeln!(out, "\n  (module {}", quoted(&module.id));
    for (name, value) in [
        ("title", &module.title),
        ("project", &module.project_path),
        ("schematic", &module.sch_path),
        ("pcb", &module.pcb_path),
        ("source_hash", &module.source_hash),
    ] {
        optional(out, "    ", name, value);
    }
    let _ = writeln!(out, "    (at {} {})", number(module.sch_at_mm[0]), number(module.sch_at_mm[1]));
    let _ = writeln!(out, "    (size {} {})", number(module.sch_size_mm[0]), number(module.sch_size_mm[1]));
    let _ = writeln!(out, "    (board_size {})", module.board_mm.map(number).join(" "));
    for entry in &module.entries {
        let _ = writeln!(out, "    (entry {}", quoted(&entry.reference));
        optional(out, "      ", "value", &entry.value);
        optional(out, "      ", "footprint", &entry.footprint);
        let _ = writeln!(out, "      (side {})", quoted(&entry.side));
        let _ = writeln!(out, "      (pcb_at {})", [entry.at_mm[0], entry.at_mm[1], entry.rot_deg, entry.height_mm].map(number).join(" "));
        for pin in &entry.pins {
            let texts = [&pin.number, &pin.name, &pin.net_name].map(|text| quoted(text)).join(" ");
            let _ = writeln!(out, "      (pin {texts} {} {} {})", pin.electrical_type.name(), number(pin.pad_mm[0]), number(pin.pad_mm[1]));
        }
        out.push_str("    )\n");
    }
    out.push_str("  )\n");
}

fn write_connection(out: &mut String, connection: &Connection) {
    let _ = writeln!(out, "\n  (connection {}", quoted(&connection.id));
    optional(out, "    ", "label", &connection.label);
    let _ = writeln!(out, "    (type {})", connection.kind.name());
    let _ = writeln!(out, "    (from {} {})", quoted(&connection.from_module), quoted(&connection.from_entry));
    let _ = writeln!(out, "    (to {} {})", quoted(&connection.to_module), quoted(&connection.to_entry));
    if connection.cable_length_mm > 0.0 {
        let _ = writeln!(out, "    (cable_length {})", number(connection.cable_length_mm));
    }
    optional(out, "    ", "wire_gauge", &connection.wire_gauge);
    for map in &connection.pin_mappings {
        let _ = writeln!(
            out,
            "    (pin_map {} {} (from_net {}) (to_net {}) (system_net {}) (swapped {}))",
            quoted(&map.from_pin),
            quoted(&map.to_pin),
            quoted(&map.from_net),
            quoted(&map.to_net),
            quoted(&map.system_net),
            yes_no(map.swapped)
        );
    }
    out.push_str("  )\n");
}
