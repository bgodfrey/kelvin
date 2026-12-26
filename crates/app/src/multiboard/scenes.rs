use kelvin_engine::multiboard::discovery::{auto_map_entry_pins, discover_child_module};
use kelvin_engine::multiboard::schematic::{Connection, ConnectionType, Schematic};

use super::document::Document;
use super::system::{Drawer, Picked};
use super::{Page, open_window};
use crate::shell::{State, View};

fn show(s: &mut State) -> Option<()> {
    s.set_view(View::Board);
    let board = s.engine.as_ref()?.design().board.as_ref()?.0.clone();
    let folder = board.parent()?.to_path_buf();
    let mut doc = Document::<Schematic>::create(folder.join("system.kicad_mbsch")).ok()?;
    for (index, id) in ["main", "sensor"].into_iter().enumerate() {
        let mut module = discover_child_module(&board, &folder, id);
        module.entries.sort_by_key(|entry| std::cmp::Reverse(entry.pins.len()));
        module.entries.truncate(4);
        module.sch_at_mm = [20.0 + index as f64 * 115.0, 25.0];
        doc.model.modules.push(module);
    }
    let entries = doc.model.modules[0].entries.clone();
    let pairs = [(0, 0, ConnectionType::Direct), (1, 2, ConnectionType::Cable)];
    for (from, to, kind) in pairs {
        let (Some(from), Some(to)) = (entries.get(from), entries.get(to)) else { continue };
        let (id, label) = (format!("CONN_{}", doc.model.connections.len() + 1), format!("{}_TO_{}", from.reference, to.reference));
        let (from_entry, to_entry) = (from.reference.clone(), to.reference.clone());
        doc.model.connections.push(Connection { id, label, kind, from_module: "main".into(), from_entry, to_module: "sensor".into(), to_entry, cable_length_mm: 120.0, wire_gauge: String::new(), pin_mappings: auto_map_entry_pins(from, to) });
    }
    open_window(s);
    s.system_show(doc);
    Some(())
}

fn settle(s: &mut State) {
    for _ in 0..4 {
        s.multi_board_poll();
    }
}

fn first_connection(s: &mut State) {
    let first = s.system().model().and_then(|model| model.connections.last()).map(|connection| Picked::Connection(connection.id.clone()));
    s.system_pick(first);
}

pub fn empty(s: &mut State) {
    s.set_view(View::Board);
    open_window(s);
}

pub fn system(s: &mut State) {
    show(s);
    settle(s);
}

pub fn connection(s: &mut State) {
    system(s);
    first_connection(s);
    if let Some(Picked::Connection(id)) = s.system().picked.clone() {
        s.system().rows = vec![(id, 0)];
    }
}

pub fn checks(s: &mut State) {
    system(s);
    s.system().drawer = Drawer::Checks;
}

pub fn connect(s: &mut State) {
    system(s);
    s.system_ask_connection();
}

pub fn changes(s: &mut State) {
    system(s);
    s.system_edit(|schematic| schematic.connections.iter_mut().flat_map(|connection| &mut connection.pin_mappings).take(3).for_each(|map| map.system_net = format!("SYS_{}", map.from_pin)));
    settle(s);
    s.system_compare(true);
    settle(s);
}

pub fn assembly(s: &mut State) {
    system(s);
    let Some(path) = s.system().doc.as_ref().map(|doc| doc.file.with_file_name("assembly-scene.kicad_mbasm")) else { return };
    s.assembly_lay_out(&path);
    settle(s);
    open_window(s).page = Page::Assembly;
}

pub fn mate(s: &mut State) {
    assembly(s);
    s.assembly_ask_mate();
}
