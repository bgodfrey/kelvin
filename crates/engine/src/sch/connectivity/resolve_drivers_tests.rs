// Port of KiCad 10.0.8 qa/tests/eeschema/test_resolve_drivers.cpp.
// Forced by Kelvin's graph: the subgraph is built by the connection graph from a loaded schematic, so each case writes the items of the C++ fixture into one small schematic and reads the driver of the subgraph that holds them. The C++ cases configure each label connection from its text before ResolveDrivers; the graph does so only after the first pass, so each case does it and resolves again.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use super::design::Design;
use super::items::ItemType;
use crate::sch::eeschema_helpers::load_schematic;
use crate::sch::netlist::Netlist;

const ROOT: &str = "746f5742-ce3c-46e4-ab77-e2b0fd446c7e";
const EFFECTS: &str = "(effects (font (size 1.27 1.27)))";

fn header(lib_symbols: &str, body: &str) -> String {
    format!("(kicad_sch (version 20260306) (generator \"eeschema\") (generator_version \"10.0\") (uuid \"{ROOT}\") (paper \"A4\") (lib_symbols {lib_symbols}) {body} (sheet_instances (path \"/\" (page \"1\"))) (embedded_fonts no))")
}

fn lib_symbol(name: &str, reference: &str, power: &str, pin_type: &str) -> String {
    format!(
        "(symbol \"{name}\" {power} (pin_names (offset 0) (hide yes)) (exclude_from_sim no) (in_bom yes) (on_board yes) \
         (property \"Reference\" \"{reference}\" (at 0 0 0) {EFFECTS}) (property \"Value\" \"{name}\" (at 0 0 0) {EFFECTS}) \
         (symbol \"{name}_1_1\" (pin {pin_type} line (at 0 0 0) (length 0) (name \"P\" {EFFECTS}) (number \"1\" {EFFECTS}))))"
    )
}

fn symbol(lib: &str, reference: &str, x: i32, uuid: u32) -> String {
    format!(
        "(symbol (lib_id \"{lib}\") (at {x} 100 0) (unit 1) (body_style 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) (uuid \"00000000-0000-4000-8000-0000000000{uuid:02}\") \
         (property \"Reference\" \"{reference}\" (at {x} 98 0) {EFFECTS}) (property \"Value\" \"{lib}\" (at {x} 102 0) {EFFECTS}) \
         (pin \"1\" (uuid \"00000000-0000-4000-8000-0000000001{uuid:02}\")) \
         (instances (project \"drivers\" (path \"/{ROOT}\" (reference \"{reference}\") (unit 1)))))"
    )
}

fn wire(kind: &str, from: i32, to: i32) -> String {
    let uuid = if kind == "bus" { "02" } else { "03" };
    format!("({kind} (pts (xy {from} 100) (xy {to} 100)) (stroke (width 0) (type default)) (uuid \"00000000-0000-4000-8000-0000000{uuid}{from:03}\"))")
}

fn wires() -> String {
    format!("{} {}", wire("wire", 100, 110), wire("wire", 110, 120))
}

fn label(text: &str, x: i32, uuid: u32) -> String {
    format!("(label \"{text}\" (at {x} 100 0) {EFFECTS} (uuid \"00000000-0000-4000-8000-0000000002{uuid:02}\"))")
}

fn sheet_pin(text: &str, shape: &str, x: i32, uuid: u32) -> String {
    format!("(pin \"{text}\" {shape} (at {x} 100 180) {EFFECTS} (uuid \"00000000-0000-4000-8000-0000000003{uuid:02}\"))")
}

fn sheet(pins: &str) -> String {
    format!(
        "(sheet (at 120 90) (size 30 30) (stroke (width 0.1) (type solid)) (fill (color 0 0 0 0)) (uuid \"00000000-0000-4000-8000-000000000400\") \
         (property \"Sheetname\" \"child\" (at 120 89 0) {EFFECTS}) (property \"Sheetfile\" \"child.kicad_sch\" (at 120 121 0) {EFFECTS}) {pins} \
         (instances (project \"drivers\" (path \"/{ROOT}\" (page \"2\")))))"
    )
}

fn driver_of(name: &str, text: &str) -> String {
    let dir: PathBuf = crate::test_ref::scratch(&format!("resolve-drivers-{name}"));
    fs::write(dir.join("child.kicad_sch"), header("", "").replace(ROOT, "00000000-0000-4000-8000-000000000500")).expect("write the child sheet");
    let path = dir.join("drivers.kicad_sch");
    fs::write(&path, text).expect("write the schematic");
    let loaded = load_schematic(&path).expect("the schematic loads");
    let design = Design::new(&loaded.schematic, loaded.top_names.clone(), BTreeMap::new());
    let mut netlist = Netlist::new(&loaded, &design);
    let graph = &mut netlist.graph;
    let mut largest: Option<usize> = None;
    for sg in 0..graph.subgraphs.len() {
        if graph.subgraphs[sg].driver.is_some() && largest.is_none_or(|best| graph.subgraphs[sg].items.len() > graph.subgraphs[best].items.len()) {
            largest = Some(sg);
        }
    }
    let sg = largest.expect("a subgraph has a driver");
    let sheet = graph.subgraphs[sg].sheet;
    for item in graph.subgraphs[sg].items.clone() {
        if graph.item(item).is_label() {
            let conn = graph.get_or_init_connection(item, sheet).expect("a label has a connection");
            let text = graph.item(item).text.clone();
            graph.conns.configure_from_label(conn, &text);
        }
    }
    graph.resolve_drivers(sg);
    let driver = graph.item(graph.subgraphs[sg].driver.expect("the subgraph has a driver"));
    let described = match driver.ty {
        ItemType::Pin => design.symbol_ref(driver.screen, design.symbol(driver.screen, driver.index), sheet, false),
        _ => driver.text.clone(),
    };
    let _ = fs::remove_dir_all(&dir);
    described
}

#[test]
fn resolve_drivers_qa_cases() {
    let cases: [(&str, fn()); 5] = [
        ("bus_superset_preference", || {
            let text = header("", &format!("{} {} {}", wire("bus", 100, 120), label("BUS[1..3]", 100, 1), label("BUS[1..4]", 120, 2)));
            assert_eq!(driver_of("bus_vector", &text), "BUS[1..4]");
            let text = header("", &format!("{} {} {}", wire("bus", 100, 120), label("BUS[1..4]", 100, 1), label("BUS[1..3]", 120, 2)));
            assert_eq!(driver_of("bus_vector_swapped", &text), "BUS[1..4]");
            let text = header("", &format!("{} {}", wire("bus", 100, 120), label("BUS[1..4]", 120, 2)));
            assert_eq!(driver_of("bus_vector_alone", &text), "BUS[1..4]");
            let text = header("", &format!("{} {} {}", wire("bus", 100, 120), label("BUS{ ONE TWO THREE }", 100, 1), label("BUS{ ONE TWO THREE FOUR }", 120, 2)));
            assert_eq!(driver_of("bus_group", &text), "BUS{ ONE TWO THREE FOUR }");
        }),
        ("power_symbol_pin_precedence", || {
            let libs = format!("{} {} {}", lib_symbol("REG", "U", "", "output"), lib_symbol("L_PWR", "#PWR", "(power local)", "power_in"), lib_symbol("G_PWR", "#PWR", "(power)", "power_in"));
            let regular = symbol("REG", "U1", 100, 1);
            let local = symbol("L_PWR", "PWR2", 110, 2);
            let global = symbol("G_PWR", "PWR1", 120, 3);
            let text = header(&libs, &format!("{} {regular}", wires()));
            assert_eq!(driver_of("pin_regular", &text), "U1");
            let text = header(&libs, &format!("{} {regular} {local}", wires()));
            assert_eq!(driver_of("pin_local", &text), "PWR2");
            let text = header(&libs, &format!("{} {regular} {local} {global}", wires()));
            assert_eq!(driver_of("pin_global", &text), "PWR1");
        }),
        ("name_quality_heuristic", || {
            let text = header("", &format!("{} {} {}", wire("wire", 100, 120), label("VCC", 100, 1), label("Net-Pad1", 120, 2)));
            assert_eq!(driver_of("quality", &text), "VCC");
        }),
        ("alphabetical_tiebreaker", || {
            let text = header("", &format!("{} {} {}", wire("wire", 100, 120), label("BBB", 100, 1), label("AAA", 120, 2)));
            assert_eq!(driver_of("alphabetical", &text), "AAA");
        }),
        ("sheet_pin_output_bias", || {
            let pins = format!("{} {}", sheet_pin("IN", "input", 120, 1), sheet_pin("OUT", "output", 120, 2));
            let text = header("", &format!("{} {}", wire("wire", 100, 120), sheet(&pins)));
            assert_eq!(driver_of("sheet_pins", &text), "OUT");
        }),
    ];
    crate::test_ref::run_cases(&cases);
}

