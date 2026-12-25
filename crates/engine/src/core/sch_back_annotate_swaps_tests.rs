use std::collections::BTreeMap;

use serde_json::json;

use crate::pcb::board::Board;
use crate::sch::lib_symbol::LibItem;
use crate::sch::screen::SchItem;

use super::sheet_fixture_tests::{FONT, symbols, write_sheet};
use super::pcb_tests::call;
use super::sch_back_annotate_swaps::{UnitCandidate, plan_backannotate_unit_swaps};
use super::sch_back_annotate_tests::{SHEET, footprint, messages};
use super::Engine;

fn candidate(pins: &[&str], nets: &[(&str, &str)]) -> UnitCandidate {
    UnitCandidate { sch_nets_by_pin: pin_map(nets), unit_pin_numbers: pins.iter().map(|pin| pin.to_string()).collect() }
}

fn pin_map(nets: &[(&str, &str)]) -> BTreeMap<String, String> {
    nets.iter().map(|(pin, net)| (pin.to_string(), net.to_string())).collect()
}

fn final_units(units: &[i32], steps: &[(usize, usize)]) -> Vec<i32> {
    let mut units = units.to_vec();
    for &(first, second) in steps {
        units.swap(first, second);
    }
    units
}

#[test]
fn the_unit_swap_plan_keeps_an_aligned_footprint_and_finds_a_swap_and_the_gate_rotations() {
    let aligned = [candidate(&["1", "2", "3"], &[("1", "Aout"), ("2", "Net-(U1A--)"), ("3", "A+")]), candidate(&["5", "6", "7"], &[("5", "B+"), ("6", "B-"), ("7", "Bout")])];
    let plan = plan_backannotate_unit_swaps(
        &aligned,
        &pin_map(&[("1", "Aout"), ("2", "Net-(U1A--)"), ("3", "A+"), ("5", "B+"), ("6", "B-"), ("7", "Bout")]),
    );
    assert!(plan.mapping_ok && plan.identity && plan.swapped.is_empty());

    let two = [candidate(&["1", "2", "3"], &[("1", "A1"), ("2", "A2"), ("3", "A3")]), candidate(&["4", "5", "6"], &[("4", "B1"), ("5", "B2"), ("6", "B3")])];
    let plan = plan_backannotate_unit_swaps(&two, &pin_map(&[("1", "B1"), ("2", "B2"), ("3", "B3"), ("4", "A1"), ("5", "A2"), ("6", "A3")]));
    assert!(plan.mapping_ok && !plan.identity);
    assert_eq!(plan.swapped.iter().copied().collect::<Vec<_>>(), [0, 1]);
    assert_eq!(final_units(&[1, 2], &plan.steps), [2, 1]);

    let diodes = [
        candidate(&["6", "1"], &[("6", "K1"), ("1", "A1")]),
        candidate(&["5", "2"], &[("5", "K2"), ("2", "A2")]),
        candidate(&["4", "3"], &[("4", "K3"), ("3", "A3")]),
    ];
    let rotated = pin_map(&[("6", "K2"), ("1", "A2"), ("5", "K3"), ("2", "A3"), ("4", "K1"), ("3", "A1")]);
    let plan = plan_backannotate_unit_swaps(&diodes, &rotated);
    assert!(plan.mapping_ok && !plan.identity);
    assert_eq!(plan.swapped.len(), 3);
    assert_eq!(final_units(&[1, 2, 3], &plan.steps), [3, 1, 2]);

    let network = [
        candidate(&["1", "2"], &[("1", "R1"), ("2", "R1.2")]),
        candidate(&["1", "3"], &[("1", "R1"), ("3", "R2.2")]),
        candidate(&["1", "4"], &[("1", "R1"), ("4", "R3.2")]),
    ];
    let plan = plan_backannotate_unit_swaps(&network, &pin_map(&[("1", "R1"), ("2", "R2.2"), ("3", "R3.2"), ("4", "R1.2")]));
    assert!(plan.mapping_ok && !plan.identity);
    assert_eq!(plan.swapped.len(), 3);
    assert_eq!(final_units(&[1, 2, 3], &plan.steps), [3, 1, 2]);

    let hybrid = pin_map(&[("1", "A1"), ("2", "K3"), ("3", "A2"), ("4", "K2"), ("5", "A3"), ("6", "K1")]);
    let plan = plan_backannotate_unit_swaps(&diodes, &hybrid);
    assert!(!plan.mapping_ok && plan.steps.is_empty() && plan.swapped.is_empty(), "a gate swap with a pin swap is not a unit rotation");
}

const DUAL: &str = "(symbol \"Test:Dual\" (exclude_from_sim no) (in_bom yes) (on_board yes) (property \"Reference\" \"U\" (at 0 0 0) {FONT}) \
    (property \"Value\" \"Dual\" (at 0 0 0) {FONT}) \
    (symbol \"Dual_1_1\" (pin passive line (at 0 3.81 270) (length 1.27) (name \"~\" {FONT}) (number \"1\" {FONT}))) \
    (symbol \"Dual_2_1\" (pin passive line (at 0 3.81 270) (length 1.27) (name \"~\" {FONT}) (number \"2\" {FONT}))))";

const RESISTOR: &str = "(symbol \"Device:R\" (exclude_from_sim no) (in_bom yes) (on_board yes) (property \"Reference\" \"R\" (at 0 0 0) {FONT}) \
    (property \"Value\" \"R\" (at 0 0 0) {FONT}) (symbol \"R_1_1\" \
    (pin passive line (at 0 3.81 270) (length 1.27) (name \"~\" {FONT}) (number \"1\" {FONT})) \
    (pin passive line (at 0 -3.81 90) (length 1.27) (name \"~\" {FONT}) (number \"2\" {FONT}))))";

fn placed(lib: &str, reference: &str, unit: u32, x: u32, uuid: u32, pins: &[&str]) -> String {
    let pins: String = pins.iter().map(|pin| format!("(pin \"{pin}\" (uuid \"dddddddd-0000-4000-8000-00000000{uuid}0{pin}\"))")).collect();
    format!(
        "(symbol (lib_id \"{lib}\") (at {x} 50.8 0) (unit {unit}) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) \
         (uuid \"aaaaaaaa-0000-4000-8000-0000000000{uuid}\") (property \"Reference\" \"{reference}\" (at {x} 50.8 90) {FONT}) \
         (property \"Value\" \"v\" (at {x} 50.8 90) {FONT}) {pins} \
         (instances (project \"t\" (path \"/{SHEET}\" (reference \"{reference}\") (unit {unit})))))"
    )
}

fn label(text: &str, x: f64, y: f64, uuid: u32) -> String {
    format!("(label \"{text}\" (at {x} {y} 180) {FONT} (uuid \"ffffffff-0000-4000-8000-0000000000{uuid}\"))")
}

fn open(name: &str, lib: &str, items: &str, footprints: &[String]) -> Engine {
    let dir = crate::test_ref::scratch(&format!("back-annotate-swaps-{name}"));
    std::fs::write(dir.join("t.kicad_pro"), "{}").unwrap();
    let lib = lib.replace("{FONT}", FONT);
    write_sheet(&dir.join("t.kicad_sch"), SHEET, &lib, &items);
    let base = crate::pcb::write_board(&Board::default());
    let board = format!("{} {})\n", base.trim_end().strip_suffix(')').expect("a board file ends with a parenthesis"), footprints.join(" "));
    std::fs::write(dir.join("t.kicad_pcb"), board).unwrap();
    Engine::open(&dir.join("t.kicad_pro")).unwrap()
}

fn pad(number: &str, net: &str) -> String {
    format!("(pad \"{number}\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"{net}\"))")
}

fn only_nets(extra: serde_json::Value) -> serde_json::Value {
    let mut args = json!({ "footprints": false, "values": false, "references": false, "attributes": false, "other_fields": false });
    args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    args
}

fn dual_engine(name: &str) -> Engine {
    dual_with(name, "B", "A")
}

fn dual_with(name: &str, first: &str, second: &str) -> Engine {
    let items = format!(
        "{} {} {} {}",
        placed("Test:Dual", "U1", 1, 50, 20, &["1"]),
        placed("Test:Dual", "U1", 2, 90, 21, &["2"]),
        label("A", 50.0, 46.99, 30),
        label("B", 90.0, 46.99, 31)
    );
    let swapped = footprint("Package_SO:SOIC", "U1", "v", "(path \"/aaaaaaaa-0000-4000-8000-000000000020\")", "", &format!("{} {}", pad("1", first), pad("2", second)), 1);
    open(name, DUAL, &items, &[swapped])
}

#[test]
fn a_gate_swap_on_the_board_swaps_the_units_of_the_symbols_and_one_undo_takes_it_back() {
    let mut engine = dual_engine("units");
    let units = |engine: &Engine| symbols(engine).iter().map(|symbol| symbol.unit).collect::<Vec<_>>();
    assert_eq!(units(&engine), [1, 2]);

    let dry = engine.apply_batch(&[call("schematic.update_from_board", only_nets(json!({ "dry_run": true })))]).unwrap();
    assert_eq!(messages(&dry.output), ["action: Swap U1 unit A with unit B."]);
    assert_eq!(dry.output[0]["changes"], 1);
    assert_eq!(units(&engine), [1, 2], "a dry run changes nothing");

    let done = engine.apply_batch(&[call("schematic.update_from_board", only_nets(json!({})))]).unwrap();
    assert_eq!(messages(&done.output), ["action: Swap U1 unit A with unit B."], "the labels stay: the units took the swap");
    assert_eq!(units(&engine), [2, 1]);
    let path = engine.design().schematic().hierarchy[0].path.clone();
    assert_eq!(symbols(&engine).iter().map(|symbol| symbol.instance(&path).unwrap().unit).collect::<Vec<_>>(), [2, 1], "the unit of the sheet shown follows");
    let again = engine.apply_batch(&[call("schematic.update_from_board", only_nets(json!({ "dry_run": true })))]).unwrap();
    assert_eq!(again.output[0]["changes"], 0, "after the swap the nets agree: {:?}", messages(&again.output));

    engine.undo().unwrap();
    assert_eq!(units(&engine), [1, 2], "one undo step takes the swap back");
}

#[test]
fn without_the_preference_the_labels_take_the_gate_swap_and_the_units_stay() {
    let mut engine = dual_engine("units-off");
    let done = engine.apply_batch(&[call("schematic.update_from_board", only_nets(json!({ "prefer_unit_swaps": false })))]).unwrap();
    assert!(messages(&done.output).iter().all(|row| !row.contains("Swap")), "{:?}", messages(&done.output));
    assert_eq!(done.output[0]["changes"], 2, "{:?}", messages(&done.output));
    assert_eq!(symbols(&engine).iter().map(|symbol| symbol.unit).collect::<Vec<_>>(), [1, 2]);
}

fn resistor_engine(name: &str, second: bool) -> Engine {
    let mut items = format!("{} {} {}", placed("Device:R", "R1", 1, 50, 20, &["1", "2"]), label("A", 50.0, 46.99, 30), label("B", 50.0, 54.61, 31));
    if second {
        items.push_str(&placed("Device:R", "R2", 1, 90, 21, &["1", "2"]));
    }
    let swapped = footprint("Resistor_SMD:R_0603", "R1", "v", "(path \"/aaaaaaaa-0000-4000-8000-000000000020\")", "", &format!("{} {}", pad("1", "B"), pad("2", "A")), 1);
    open(name, RESISTOR, &items, &[swapped])
}

fn pin_positions(engine: &Engine, name: &str) -> Vec<(String, i64, i64)> {
    let lib = &engine.design().schematic().screens[0].screen.lib_symbols[name];
    lib.items
        .iter()
        .filter_map(|item| match item {
            LibItem::Pin(pin) => Some((pin.number.clone(), i64::from(pin.position.x), i64::from(pin.position.y))),
            _ => None,
        })
        .collect()
}

#[test]
fn a_pin_swap_on_the_board_moves_the_pins_of_the_symbol_when_the_preference_allows_it() {
    let mut engine = resistor_engine("pins", false);
    let before = pin_positions(&engine, "Device:R");
    let refused = engine.apply_batch(&[call("schematic.update_from_board", only_nets(json!({ "dry_run": true })))]).unwrap();
    assert_eq!(
        messages(&refused.output),
        ["info: Would swap R1 pins 1 and 2 to match PCB, but unconstrained pin swaps are disabled in the schematic preferences.", "action: Change R1 pin 1 net label from 'A' to 'B'.", "action: Change R1 pin 2 net label from 'B' to 'A'."]
    );

    let allowed = json!({ "allow_unconstrained_pin_swaps": true });
    let dry = engine.apply_batch(&[call("schematic.update_from_board", only_nets(json!({ "allow_unconstrained_pin_swaps": true, "dry_run": true })))]).unwrap();
    assert_eq!(messages(&dry.output), ["action: Swap R1 pins 1 and 2 to match PCB."]);
    assert_eq!(pin_positions(&engine, "Device:R"), before, "a dry run changes nothing");

    let done = engine.apply_batch(&[call("schematic.update_from_board", only_nets(allowed))]).unwrap();
    assert_eq!(done.output[0]["changes"], 1);
    let after = pin_positions(&engine, "Device:R");
    assert_eq!((after[0].1, after[0].2), (before[1].1, before[1].2), "pin 1 took the place of pin 2");
    assert_eq!((after[1].1, after[1].2), (before[0].1, before[0].2), "pin 2 took the place of pin 1");
    let again = engine.apply_batch(&[call("schematic.update_from_board", only_nets(json!({ "allow_unconstrained_pin_swaps": true, "dry_run": true })))]).unwrap();
    assert_eq!(again.output[0]["changes"], 0, "after the swap the nets agree: {:?}", messages(&again.output));

    engine.undo().unwrap();
    assert_eq!(pin_positions(&engine, "Device:R"), before, "one undo step takes the swap back");
}

#[test]
fn a_pin_swap_of_one_symbol_leaves_the_other_symbols_of_the_library_symbol_alone() {
    let mut engine = resistor_engine("pins-shared", true);
    let before = pin_positions(&engine, "Device:R");
    engine.apply_batch(&[call("schematic.update_from_board", only_nets(json!({ "allow_unconstrained_pin_swaps": true })))]).unwrap();
    assert_eq!(pin_positions(&engine, "Device:R"), before, "the entry of the other symbol stays");
    let all = symbols(&engine);
    assert_eq!(all[0].lib_name, "R_1", "the swapped symbol has its own library symbol");
    assert!(all[1].lib_name.is_empty());
    let own = pin_positions(&engine, "R_1");
    assert_eq!((own[0].1, own[0].2), (before[1].1, before[1].2));
}

fn pin_ids(engine: &Engine) -> Vec<String> {
    symbols(engine)[0].pins.iter().map(|pin| pin.uuid.to_string()).collect()
}

#[test]
fn the_pin_swap_command_swaps_the_pins_of_a_symbol_only_when_the_preference_is_on() {
    let mut engine = resistor_engine("swap-pins", false);
    let before = pin_positions(&engine, "Device:R");
    let ids = pin_ids(&engine);
    let refused = engine.apply_batch(&[call("pin.swap_pins", json!({ "pins": ids }))]).unwrap_err();
    assert!(refused.error.to_string().contains("Unconstrained pin swaps are disabled"), "{}", refused.error);
    assert_eq!(pin_positions(&engine, "Device:R"), before);

    engine.apply_batch(&[call("pin.swap_pins", json!({ "pins": ids, "allow_unconstrained_pin_swaps": true }))]).unwrap();
    let after = pin_positions(&engine, "Device:R");
    assert_eq!((after[0].1, after[0].2, after[1].1, after[1].2), (before[1].1, before[1].2, before[0].1, before[0].2));
    engine.undo().unwrap();
    assert_eq!(pin_positions(&engine, "Device:R"), before, "one undo step takes the swap back");

    let one = engine.apply_batch(&[call("pin.swap_pins", json!({ "pins": [ids[0]], "allow_unconstrained_pin_swaps": true }))]).unwrap_err();
    assert!(one.error.to_string().contains("at least two pins"), "{}", one.error);
}

#[test]
fn the_pin_swap_command_refuses_a_symbol_of_another_project_and_a_symbol_of_two_sheet_paths() {
    let symbol = placed("Device:R", "R1", 1, 50, 20, &["1", "2"]);
    let own_path = format!("(path \"/{SHEET}\" (reference \"R1\") (unit 1))");
    assert!(symbol.contains(&own_path), "{symbol}");
    let cases = [
        ("other-project", symbol.replace("(project \"t\"", "(project \"other\""), "symbols shared across other projects (other)"),
        ("two-paths", symbol.replace(&own_path, &format!("{own_path} (path \"/{SHEET}/bbbbbbbb-0000-4000-8000-000000000001\" (reference \"R1\") (unit 1))")), "symbols used by multiple sheet instances"),
    ];
    for (name, text, expected) in cases {
        let mut engine = open(name, RESISTOR, &text, &[]);
        let before = pin_positions(&engine, "Device:R");
        let ids = pin_ids(&engine);
        let refused = engine.apply_batch(&[call("pin.swap_pins", json!({ "pins": ids, "allow_unconstrained_pin_swaps": true }))]).unwrap_err();
        let message = refused.error.to_string();
        assert!(message.contains(expected) && message.ends_with("Duplicate the sheet to edit pins independently."), "{name}: {message}");
        assert_eq!(pin_positions(&engine, "Device:R"), before, "{name}: a refused swap changes nothing");
    }
}

fn wire(x1: f64, x2: f64, y: f64, uuid: u32) -> String {
    format!("(wire (pts (xy {x1} {y}) (xy {x2} {y})) (stroke (width 0) (type default)) (uuid \"eeeeeeee-0000-4000-8000-0000000000{uuid}\"))")
}

fn wires_and_junctions(engine: &Engine) -> (usize, usize) {
    let items = &engine.design().schematic().screens[0].screen.items;
    (items.iter().filter(|item| matches!(item, SchItem::Line(_))).count(), items.iter().filter(|item| matches!(item, SchItem::Junction(_))).count())
}

#[test]
fn a_pin_swap_adds_no_junction_and_merges_the_wires_of_its_own_sheet() {
    let tail = format!("{} {} {}", wire(45.0, 55.0, 54.61, 40), wire(20.0, 30.0, 80.0, 41), wire(30.0, 40.0, 80.0, 42));
    let items = format!("{} {} {} {tail}", placed("Device:R", "R1", 1, 50, 20, &["1", "2"]), label("A", 50.0, 46.99, 30), label("B", 50.0, 54.61, 31));
    let swapped = footprint("Resistor_SMD:R_0603", "R1", "v", "(path \"/aaaaaaaa-0000-4000-8000-000000000020\")", "", &format!("{} {}", pad("1", "B"), pad("2", "A")), 1);
    let mut engine = open("pins-clean", RESISTOR, &items, &[swapped]);
    assert_eq!(wires_and_junctions(&engine), (3, 0));
    let screen = &engine.design().schematic().screens[0].screen;
    let symbol = screen.items.iter().find(|item| matches!(item, SchItem::Symbol(_))).unwrap();
    let needed = crate::sch::wires::needed_junctions(&screen.items, &screen.lib_symbols, &[symbol]);
    assert!(!needed.is_empty(), "a pin on the middle of a wire needs a junction: {needed:?}");

    engine.apply_batch(&[call("schematic.update_from_board", only_nets(json!({ "allow_unconstrained_pin_swaps": true })))]).unwrap();
    assert_eq!(wires_and_junctions(&engine), (2, 0), "the two wires that meet end to end merge and no junction is added");
}

const POWERED: &str = "(symbol \"Test:Powered\" (exclude_from_sim no) (in_bom yes) (on_board yes) (property \"Reference\" \"U\" (at 0 0 0) {FONT}) \
    (property \"Value\" \"P\" (at 0 0 0) {FONT}) (symbol \"Powered_1_1\" \
    (pin passive line (at 0 3.81 270) (length 1.27) (name \"~\" {FONT}) (number \"1\" {FONT})) \
    (pin passive line (at 5 3.81 270) (length 1.27) (name \"~\" {FONT}) (number \"2\" {FONT})) \
    (pin power_in line (at 10 3.81 270) (length 1.27) hide (name \"VCC\" {FONT}) (number \"3\" {FONT}))))";

#[test]
fn a_pin_swap_leaves_the_hidden_power_pins_of_a_symbol_alone() {
    let items = format!("{} {}", placed("Test:Powered", "U1", 1, 50, 20, &["1", "2", "3"]), label("A", 50.0, 46.99, 30));
    let pins = format!("{} {} {}", pad("1", "VCC"), pad("2", "A"), pad("3", "A"));
    let swapped = footprint("Package_SO:SOIC", "U1", "v", "(path \"/aaaaaaaa-0000-4000-8000-000000000020\")", "", &pins, 1);
    let mut engine = open("pins-power", POWERED, &items, &[swapped]);
    let before = pin_positions(&engine, "Test:Powered");
    let done = engine.apply_batch(&[call("schematic.update_from_board", only_nets(json!({ "allow_unconstrained_pin_swaps": true })))]).unwrap();
    assert!(messages(&done.output).iter().all(|row| !row.contains("Swap") && !row.contains("Would swap")), "{:?}", messages(&done.output));
    assert_eq!(pin_positions(&engine, "Test:Powered"), before);
}

#[test]
fn a_shared_symbol_is_never_pin_swapped_and_the_message_names_why() {
    let symbol = placed("Device:R", "R1", 1, 50, 20, &["1", "2"]);
    let own_path = format!("(path \"/{SHEET}\" (reference \"R1\") (unit 1))");
    let nets = format!("{} {}", label("A", 50.0, 46.99, 30), label("B", 50.0, 54.61, 31));
    let swapped = footprint("Resistor_SMD:R_0603", "R1", "v", "(path \"/aaaaaaaa-0000-4000-8000-000000000020\")", "", &format!("{} {}", pad("1", "B"), pad("2", "A")), 1);
    let cases = [
        ("shared-project", symbol.replace("(project \"t\"", "(project \"other\""), "info: Would swap R1 pins 1 and 2 to match PCB, but the symbol is shared across other projects (other)."),
        (
            "shared-sheets",
            symbol.replace(&own_path, &format!("{own_path} (path \"/{SHEET}/bbbbbbbb-0000-4000-8000-000000000001\" (reference \"R1\") (unit 1))")),
            "info: Would swap R1 pins 1 and 2 to match PCB, but the symbol is used by multiple sheet instances (/, /aaaaaaaa-0000-4000-8000-0000000000ff/bbbbbbbb-0000-4000-8000-000000000001).",
        ),
    ];
    for (name, symbol, expected) in cases {
        let mut engine = open(name, RESISTOR, &format!("{symbol} {nets}"), &[swapped.clone()]);
        let before = pin_positions(&engine, "Device:R");
        let done = engine.apply_batch(&[call("schematic.update_from_board", only_nets(json!({ "allow_unconstrained_pin_swaps": true })))]).unwrap();
        assert_eq!(messages(&done.output)[0], expected, "{name}: {:?}", messages(&done.output));
        assert_eq!(pin_positions(&engine, "Device:R"), before, "{name}: the pins stay");
        assert_eq!(done.output[0]["changes"], 2, "{name}: the labels take the change: {:?}", messages(&done.output));
    }
}

#[test]
fn a_footprint_whose_nets_no_unit_assignment_matches_keeps_the_units_and_changes_the_labels() {
    let mut engine = dual_with("units-no-match", "C", "B");
    let done = engine.apply_batch(&[call("schematic.update_from_board", only_nets(json!({})))]).unwrap();
    assert_eq!(messages(&done.output), ["action: Change U1 pin 1 net label from 'A' to 'C'."], "{:?}", messages(&done.output));
    assert_eq!(symbols(&engine).iter().map(|symbol| symbol.unit).collect::<Vec<_>>(), [1, 2]);
}
