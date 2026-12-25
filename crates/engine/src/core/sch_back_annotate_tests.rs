use serde_json::{json, Value};

use crate::pcb::board::Board;
use crate::sch::annotate::symbol_ref;
use crate::sch::field::FieldId;
use crate::sch::screen::SchItem;
use crate::sch::symbol::Symbol;

use super::sheet_fixture_tests::{FONT, symbols, write_sheet};
use super::design::DocId;
use super::pcb_tests::call;
use super::Engine;

pub(super) const SHEET: &str = "aaaaaaaa-0000-4000-8000-0000000000ff";

fn symbol(reference: &str, value: &str, uuid: u32) -> String {
    format!(
        "(symbol (lib_id \"Device:R\") (at 50.8 {y} 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) \
         (uuid \"aaaaaaaa-0000-4000-8000-0000000000{uuid}\") (property \"Reference\" \"{reference}\" (at 53.34 {y} 90) {FONT}) \
         (property \"Value\" \"{value}\" (at 50.8 {y} 90) {FONT}) (property \"MPN\" \"x{reference}\" (at 50.8 {y} 0) {FONT}) \
         (instances (project \"t\" (path \"/{SHEET}\" (reference \"{reference}\") (unit 1)))))",
        y = 20 + uuid
    )
}

pub(super) fn footprint(fpid: &str, reference: &str, value: &str, path: &str, attributes: &str, extra: &str, uuid: u32) -> String {
    let text = |name: &str, text: &str, n: u32| {
        format!("(property \"{name}\" \"{text}\" (at 0 0 0) (layer \"F.SilkS\") (uuid \"cccccccc-0000-4000-8000-0000000{uuid:02}{n:02}\") (effects (font (size 1 1) (thickness 0.15))))")
    };
    format!(
        "(footprint \"{fpid}\" (layer \"F.Cu\") (uuid \"bbbbbbbb-0000-4000-8000-0000000000{uuid:02}\") (at 10 10) {} {} {extra} {path} {attributes})",
        text("Reference", reference, 1),
        text("Value", value, 2)
    )
}

fn open(name: &str) -> Engine {
    open_with(name, &default_footprints())
}

fn default_footprints() -> Vec<String> {
    vec![
        footprint("Resistor_SMD:R_0603", "R1", "22k", "(path \"/aaaaaaaa-0000-4000-8000-000000000020\")", "(attr smd dnp)", "", 1),
        footprint(
            "Resistor_SMD:R_0805",
            "R9",
            "10k",
            "(path \"/aaaaaaaa-0000-4000-8000-000000000021\")",
            "",
            "(property \"MPN\" \"q\" (at 0 0 0) (layer \"F.Fab\") (uuid \"cccccccc-0000-4000-8000-000000000377\") (effects (font (size 1 1) (thickness 0.15))))",
            2,
        ),
        footprint("Resistor_SMD:R_0603", "R7", "1k", "(path \"/aaaaaaaa-0000-4000-8000-000000000099\")", "", "", 3),
        footprint("Resistor_SMD:R_0603", "R8", "1k", "", "", "", 4),
    ]
}

fn open_with(name: &str, footprints: &[String]) -> Engine {
    let dir = crate::test_ref::scratch(&format!("back-annotate-{name}"));
    std::fs::write(dir.join("t.kicad_pro"), "{}").unwrap();
    write_sheet(
        &dir.join("t.kicad_sch"),
        SHEET,
        &format!("(symbol \"Device:R\" (exclude_from_sim no) (in_bom yes) (on_board yes) (property \"Reference\" \"R\" (at 0 0 0) {FONT}) (property \"Value\" \"R\" (at 0 0 0) {FONT}))"),
        &format!("{} {}", symbol("R1", "10k", 20), symbol("R2", "10k", 21)),
    );
    let base = crate::pcb::write_board(&Board::default());
    let footprints = footprints.join(" ");
    let board = format!("{} {footprints})\n", base.trim_end().strip_suffix(')').expect("a board file ends with a parenthesis"));
    std::fs::write(dir.join("t.kicad_pcb"), board).unwrap();
    Engine::open(&dir.join("t.kicad_pro")).unwrap()
}

fn text(symbol: &Symbol, id: FieldId) -> String {
    symbol.fields.iter().find(|field| field.id == id).map(|field| field.text.text.clone()).unwrap_or_default()
}

pub(super) fn messages(outputs: &[Value]) -> Vec<String> {
    outputs[0]["messages"].as_array().unwrap().iter().map(|row| format!("{}: {}", row["severity"].as_str().unwrap(), row["message"].as_str().unwrap())).collect()
}

#[test]
fn back_annotation_gives_symbols_the_reference_footprint_value_attributes_and_fields_of_their_footprints() {
    let mut engine = open("apply");
    let before = engine.design().render(DocId::Screen(0));
    let outputs = engine.apply_batch(&[call("schematic.update_from_board", json!({}))]).unwrap();
    let rows = messages(&outputs.output);
    for expected in [
        "warning: Footprint 'R8' has no assigned symbol.",
        "action: Change R1 footprint assignment from '' to 'Resistor_SMD:R_0603'.",
        "action: Change R1 value from '10k' to '22k'.",
        "action: Change R1 'Do not populate' from 'false' to 'true'.",
        "action: Delete R1 field 'MPN.'",
        "action: Change R2 reference designator to 'R9'.",
        "action: Change R2 footprint assignment from '' to 'Resistor_SMD:R_0805'.",
        "action: Change R2 field 'MPN' value to 'q'.",
        "error: Cannot find symbol for footprint 'R7'.",
    ] {
        assert!(rows.contains(&expected.to_string()), "{expected}\n{rows:#?}");
    }
    assert_eq!(rows.first().unwrap(), "warning: Footprint 'R8' has no assigned symbol.", "heads come first in the order of reporting");
    assert_eq!(rows.last().unwrap(), "error: Cannot find symbol for footprint 'R7'.", "tails come last");
    assert_eq!(outputs.output[0]["changes"], 7);

    let all = symbols(&engine);
    let (first, second) = (&all[0], &all[1]);
    assert_eq!((text(first, FieldId::Footprint), text(first, FieldId::Value), first.dnp), ("Resistor_SMD:R_0603".to_string(), "22k".to_string(), true));
    assert!(first.field_by_name("MPN").is_none(), "a field that the footprint lacks is deleted");
    assert_eq!(symbol_ref(second, &engine.design().schematic().hierarchy[0].path), "R9");
    assert_eq!(text(second, FieldId::Reference), "R9", "the field of the sheet shown follows the instance");
    assert_eq!(second.fields[second.field_by_name("MPN").unwrap()].text.text, "q");

    engine.undo().unwrap();
    assert_eq!(engine.design().render(DocId::Screen(0)), before, "one undo step takes the whole update back");
}

#[test]
fn a_dry_run_reports_and_changes_nothing_and_each_option_limits_the_update() {
    let mut engine = open("options");
    let before = engine.design().render(DocId::Screen(0));
    let dry = engine.apply_batch(&[call("schematic.update_from_board", json!({ "dry_run": true }))]).unwrap();
    assert_eq!(dry.output[0]["changes"], 7);
    assert_eq!(engine.design().render(DocId::Screen(0)), before);
    assert!(!engine.can_undo(), "a dry run stages nothing");

    let values_only = engine
        .apply_batch(&[call("schematic.update_from_board", json!({ "footprints": false, "references": false, "attributes": false, "other_fields": false, "dry_run": true }))])
        .unwrap();
    assert_eq!(messages(&values_only.output).iter().filter(|row| row.starts_with("action:")).count(), 1, "only the value of R1 changes");

    let relinked = engine.apply_batch(&[call("schematic.update_from_board", json!({ "relink_footprints": true, "dry_run": true }))]).unwrap();
    let rows = messages(&relinked.output);
    assert!(rows.iter().all(|row| !row.contains("reference designator")), "relinking by reference never changes references: {rows:#?}");
    assert!(rows.contains(&"error: Cannot find symbol for footprint 'R9'.".to_string()), "R9 matches no symbol by reference: {rows:#?}");

    let none = engine.apply_batch(&[call(
        "schematic.update_from_board",
        json!({ "footprints": false, "values": false, "references": false, "net_names": false, "attributes": false, "other_fields": false }),
    )]);
    assert!(format!("{none:?}").contains("Select at least one property to back annotate."));
}

fn open_with_nets(name: &str) -> Engine {
    let dir = crate::test_ref::scratch(&format!("back-annotate-nets-{name}"));
    std::fs::write(dir.join("t.kicad_pro"), "{}").unwrap();
    let lib = format!(
        "(symbol \"Device:R\" (exclude_from_sim no) (in_bom yes) (on_board yes) (property \"Reference\" \"R\" (at 0 0 0) {FONT}) \
         (property \"Value\" \"R\" (at 0 0 0) {FONT}) (symbol \"R_1_1\" \
         (pin passive line (at 0 3.81 270) (length 1.27) (name \"~\" {FONT}) (number \"1\" {FONT})) \
         (pin passive line (at 0 -3.81 90) (length 1.27) (name \"~\" {FONT}) (number \"2\" {FONT}))))"
    );
    let placed = |reference: &str, x: u32, uuid: u32| {
        format!(
            "(symbol (lib_id \"Device:R\") (at {x} 50.8 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) \
             (uuid \"aaaaaaaa-0000-4000-8000-0000000000{uuid}\") (property \"Reference\" \"{reference}\" (at {x} 50.8 90) {FONT}) \
             (property \"Value\" \"10k\" (at {x} 50.8 90) {FONT}) \
             (pin \"1\" (uuid \"dddddddd-0000-4000-8000-0000000000{uuid}\")) (pin \"2\" (uuid \"eeeeeeee-0000-4000-8000-0000000000{uuid}\")) \
             (instances (project \"t\" (path \"/{SHEET}\" (reference \"{reference}\") (unit 1)))))"
        )
    };
    write_sheet(
        &dir.join("t.kicad_sch"),
        SHEET,
        &lib,
        &format!("{} {} (wire (pts (xy 50 46.99) (xy 40.64 46.99)) (stroke (width 0) (type default)) (uuid \"ffffffff-0000-4000-8000-000000000001\")) (label \"A\" (at 40.64 46.99 180) {FONT} (uuid \"ffffffff-0000-4000-8000-000000000002\"))", placed("R1", 50, 20), placed("R2", 90, 21)),
    );
    let base = crate::pcb::write_board(&Board::default());
    let pad = |net: &str| format!("(pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (net \"{net}\"))");
    let footprints = [
        footprint("Resistor_SMD:R_0603", "R1", "10k", "(path \"/aaaaaaaa-0000-4000-8000-000000000020\")", "", &pad("/sheet/B"), 1),
        footprint("Resistor_SMD:R_0603", "R2", "10k", "(path \"/aaaaaaaa-0000-4000-8000-000000000021\")", "", &pad("C"), 2),
    ]
    .join(" ");
    let board = format!("{} {footprints})\n", base.trim_end().strip_suffix(')').expect("a board file ends with a parenthesis"));
    std::fs::write(dir.join("t.kicad_pcb"), board).unwrap();
    Engine::open(&dir.join("t.kicad_pro")).unwrap()
}

#[test]
fn net_names_change_the_label_that_drives_the_net_or_add_one_at_the_driving_pin() {
    let mut engine = open_with_nets("labels");
    let only_nets = |dry_run: bool| json!({ "footprints": false, "values": false, "references": false, "attributes": false, "other_fields": false, "dry_run": dry_run });
    let dry = engine.apply_batch(&[call("schematic.update_from_board", only_nets(true))]).unwrap();
    let rows = messages(&dry.output);
    assert_eq!(
        rows,
        ["action: Change R1 pin 1 net label from 'A' to 'B'.", "action: Add label 'C' to R2 pin 1 net."],
        "the short name of a pad net is the part after the last slash"
    );
    assert_eq!(dry.output[0]["changes"], 2);
    assert!(!engine.can_undo());

    let done = engine.apply_batch(&[call("schematic.update_from_board", only_nets(false))]).unwrap();
    assert_eq!(done.output[0]["changes"], 2);
    let labels: Vec<_> = engine.design().schematic().screens[0]
        .screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Label(label) => Some((label.text.text.clone(), label.text.pos.x, label.text.pos.y)),
            _ => None,
        })
        .collect();
    assert_eq!(labels.len(), 2, "{labels:?}");
    assert_eq!(labels[0], ("B".to_string(), 406_400, 469_900), "the label that drove the net takes the pad net name");
    assert_eq!(labels[1], ("C".to_string(), 900_000, 469_900), "the new label sits at the pin");

    let again = engine.apply_batch(&[call("schematic.update_from_board", only_nets(true))]).unwrap();
    assert_eq!(again.output[0]["changes"], 0, "after the update the nets agree: {:?}", messages(&again.output));
    engine.undo().unwrap();
    let after_undo = engine.apply_batch(&[call("schematic.update_from_board", only_nets(true))]).unwrap();
    assert_eq!(after_undo.output[0]["changes"], 2, "one undo step takes the label changes back");
}

#[test]
fn a_back_annotation_that_matches_by_reference_gives_the_footprints_the_paths_of_their_symbols() {
    let stale = [footprint("Resistor_SMD:R_0603", "R1", "10k", "(path \"/aaaaaaaa-0000-4000-8000-000000000099\")", "", "", 1), footprint("Resistor_SMD:R_0603", "R2", "10k", "", "", "", 2)];
    let mut engine = open_with("push-links", &stale);
    let paths = |engine: &Engine| -> Vec<(String, String)> { engine.design().pcb().footprints.iter().map(|f| (f.reference().to_string(), f.path.clone())).collect() };
    assert_eq!(paths(&engine), [("R1".to_string(), "/aaaaaaaa-0000-4000-8000-000000000099".to_string()), ("R2".to_string(), String::new())]);

    engine.apply_batch(&[call("schematic.update_from_board", json!({ "relink_footprints": true, "dry_run": true }))]).unwrap();
    assert_eq!(paths(&engine)[0].1, "/aaaaaaaa-0000-4000-8000-000000000099", "a dry run pushes nothing");

    engine.apply_batch(&[call("schematic.update_from_board", json!({ "relink_footprints": true }))]).unwrap();
    assert_eq!(paths(&engine), [("R1".to_string(), "/aaaaaaaa-0000-4000-8000-000000000020".to_string()), ("R2".to_string(), "/aaaaaaaa-0000-4000-8000-000000000021".to_string())], "PushNewLinksToPCB relinks the board");

    engine.undo().unwrap();
    assert_eq!(paths(&engine)[0].1, "/aaaaaaaa-0000-4000-8000-000000000099", "one undo step takes the links back");
    engine.apply_batch(&[call("schematic.update_from_board", json!({}))]).unwrap();
    assert_eq!(paths(&engine)[0].1, "/aaaaaaaa-0000-4000-8000-000000000099", "without relink the board keeps its links");
}
