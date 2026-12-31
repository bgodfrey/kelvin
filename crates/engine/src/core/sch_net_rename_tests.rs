use serde_json::{Value, json};

use super::footprint_edit::tests::{R, write_library_project};
use super::sheet_fixture_tests::{FONT, open_sheet, write_sheet};
use super::{Call, Engine};

const ROOT: &str = "ffffffff-0000-4000-8000-0000000000ff";
const CHILD: &str = "ffffffff-0000-4000-8000-0000000000ee";
const SHEET_ITEM: &str = "ffffffff-0000-4000-8000-000000000010";

fn id(n: u32) -> String {
    format!("ffffffff-0000-4000-8000-{n:012x}")
}

const LIBS: &str = "\
(symbol \"Lib:R\" (exclude_from_sim no) (in_bom yes) (on_board yes) \
(property \"Reference\" \"R\" (at 2.032 0 90) {FONT}) (property \"Value\" \"R\" (at 0 0 90) {FONT}) \
(symbol \"R_1_1\" (rectangle (start -1.016 -2.54) (end 1.016 2.54) (stroke (width 0.254) (type default)) (fill (type none))) \
(pin passive line (at 0 3.81 270) (length 1.27) (name \"~\" {FONT}) (number \"1\" {FONT})) \
(pin passive line (at 0 -3.81 90) (length 1.27) (name \"~\" {FONT}) (number \"2\" {FONT})))) \
(symbol \"Lib:+3V3\" (power global) (exclude_from_sim no) (in_bom yes) (on_board yes) \
(property \"Reference\" \"#PWR\" (at 0 -3.81 0) {FONT}) (property \"Value\" \"+3V3\" (at 0 3.81 0) {FONT}) \
(symbol \"+3V3_1_1\" (pin power_in line (at 0 0 0) (length 1.27) (name \"+3V3\" {FONT}) (number \"1\" {FONT})))) \
(symbol \"Lib:PWR_FLAG\" (power global) (exclude_from_sim no) (in_bom yes) (on_board yes) \
(property \"Reference\" \"#FLG\" (at 0 -3.81 0) {FONT}) (property \"Value\" \"PWR_FLAG\" (at 0 3.81 0) {FONT}) \
(symbol \"PWR_FLAG_1_1\" (pin power_in line (at 0 0 0) (length 1.27) (name \"PWR_FLAG\" {FONT}) (number \"1\" {FONT})))) \
(symbol \"Lib:U\" (exclude_from_sim no) (in_bom yes) (on_board yes) \
(property \"Reference\" \"U\" (at 2.032 0 90) {FONT}) (property \"Value\" \"U\" (at 0 0 90) {FONT}) \
(symbol \"U_1_1\" (rectangle (start -1.016 -2.54) (end 1.016 2.54) (stroke (width 0.254) (type default)) (fill (type none))) \
(pin passive line (at 0 3.81 270) (length 1.27) (name \"~\" {FONT}) (number \"1\" {FONT})) \
(pin power_in line (at 0 -3.81 90) (length 1.27) hide (name \"+3V3\" {FONT}) (number \"2\" {FONT}))))";

fn wire(x1: f64, y1: f64, x2: f64, y2: f64, n: u32) -> String {
    format!("(wire (pts (xy {x1} {y1}) (xy {x2} {y2})) (stroke (width 0) (type default)) (uuid \"{}\"))", id(n))
}

fn tag(kind: &str, text: &str, shape: Option<&str>, x: f64, y: f64, angle: i32, n: u32) -> String {
    let shape = shape.map_or_else(String::new, |shape| format!(" (shape {shape})"));
    format!("({kind} \"{text}\"{shape} (at {x} {y} {angle}) (effects (font (size 1.27 1.27)) (justify left bottom)) (uuid \"{}\"))", id(n))
}

fn placed(lib: &str, n: u32, reference: &str, x: f64, y: f64, path: &str, pins: &[(u32, u32)]) -> String {
    let pins: String = pins.iter().map(|(number, pin_id)| format!("(pin \"{number}\" (uuid \"{}\"))", id(*pin_id))).collect();
    format!(
        "(symbol (lib_id \"Lib:{lib}\") (at {x} {y} 0) (unit 1) (exclude_from_sim no) (in_bom yes) (on_board yes) \
         (dnp no) (uuid \"{}\") (property \"Reference\" \"{reference}\" (at 0 0 0) {FONT}) \
         (property \"Value\" \"{lib}\" (at 0 0 0) {FONT}) {pins} \
         (instances (project \"t\" (path \"{path}\" (reference \"{reference}\") (unit 1)))))",
        id(n)
    )
}

fn project(name: &str) -> Engine {
    let dir = crate::test_ref::scratch(&format!("sch-net-rename-{name}"));
    let libs = LIBS.replace("{FONT}", FONT);
    let root_items = [
        placed("R", 1, "R1", 50.8, 50.8, &format!("/{ROOT}"), &[(1, 2), (2, 3)]),
        placed("R", 4, "R5", 50.8, 139.7, &format!("/{ROOT}"), &[(1, 5), (2, 6)]),
        wire(50.8, 46.99, 76.2, 46.99, 7),
        wire(76.2, 46.99, 76.2, 54.61, 8),
        wire(50.8, 54.61, 101.6, 54.61, 9),
        format!("(junction (at 76.2 54.61) (diameter 0) (color 0 0 0 0) (uuid \"{}\"))", id(0xa)),
        wire(50.8, 135.89, 76.2, 135.89, 0xb),
        tag("global_label", "SDA", Some("input"), 63.5, 46.99, 0, 0xc),
        tag("global_label", "SCL", Some("input"), 63.5, 135.89, 0, 0xd),
        sheet_item(SHEET_ITEM, "S", "2", 50.8, &id(0x11), 54.61),
    ];
    write_sheet(&dir.join("t.kicad_sch"), ROOT, &libs, &root_items.join(" "));
    let child_path = format!("/{ROOT}/{SHEET_ITEM}");
    let child_items = [
        placed("R", 0x20, "R3", 50.8, 50.8, &child_path, &[(1, 0x21), (2, 0x22)]),
        wire(50.8, 46.99, 76.2, 46.99, 0x23),
        wire(76.2, 46.99, 76.2, 54.61, 0x24),
        wire(50.8, 54.61, 76.2, 54.61, 0x25),
        tag("hierarchical_label", "SDA", Some("output"), 63.5, 46.99, 0, 0x26),
        tag("global_label", "SDA", Some("input"), 63.5, 54.61, 0, 0x27),
        tag("label", "SDA", None, 69.85, 46.99, 0, 0x28),
        placed("+3V3", 0x30, "#PWR01", 101.6, 25.4, &child_path, &[(1, 0x31)]),
        placed("PWR_FLAG", 0x32, "#FLG01", 101.6, 50.8, &child_path, &[(1, 0x33)]),
        wire(101.6, 25.4, 101.6, 130.81, 0x34),
        format!("(junction (at 101.6 50.8) (diameter 0) (color 0 0 0 0) (uuid \"{}\"))", id(0x44)),
        placed("R", 0x40, "R4", 50.8, 101.6, &child_path, &[(1, 0x41), (2, 0x42)]),
        wire(50.8, 97.79, 101.6, 97.79, 0x43),
        placed("U", 0x47, "U1", 50.8, 127.0, &child_path, &[(1, 0x48), (2, 0x49)]),
        wire(50.8, 130.81, 101.6, 130.81, 0x4a),
        format!("(junction (at 101.6 97.79) (diameter 0) (color 0 0 0 0) (uuid \"{}\"))", id(0x45)),
    ];
    write_sheet(&dir.join("s.kicad_sch"), CHILD, &libs, &child_items.join(" "));
    write_library_project(&dir, R);
    Engine::open(&dir.join("t.kicad_sch")).unwrap()
}

fn rename(engine: &mut Engine, args: Value) -> Result<Value, String> {
    match engine.apply_batch(&[Call { command: "net.rename".to_string(), args }]) {
        Ok(applied) => Ok(applied.output.into_iter().next().unwrap_or(Value::Null)),
        Err(error) => Err(error.to_string()),
    }
}

fn netlist(engine: &Engine) -> String {
    engine.query("schematic.kicad_netlist", &json!({})).unwrap()["text"].as_str().unwrap().to_string()
}

#[test]
fn a_net_has_one_name_on_every_sheet_after_a_rename() {
    let mut engine = project("everywhere");
    let before = netlist(&engine);
    assert!(before.contains("(name \"SDA\")"), "the netlist before has SDA:\n{before}");
    let reply = rename(&mut engine, json!({ "from": "SDA", "to": "I2C_SDA" })).expect("the rename runs");
    assert_eq!(reply["from"], "SDA");
    assert_eq!(reply["to"], "I2C_SDA");
    let kinds: Vec<&str> = reply["changed"].as_array().unwrap().iter().map(|row| row["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["global_label", "sheet_pin", "global_label", "hierarchical_label", "label"], "every carrier changed: {reply}");
    let sheets: Vec<&str> = reply["changed"].as_array().unwrap().iter().map(|row| row["sheet"].as_str().unwrap()).collect();
    assert!(sheets.contains(&"/") && sheets.contains(&"/S"), "both sheets listed: {sheets:?}");
    assert!(reply["warnings"].as_array().unwrap().is_empty(), "no warnings: {reply}");
    let after = netlist(&engine);
    assert!(after.contains("(name \"I2C_SDA\")"), "the netlist after has I2C_SDA:\n{after}");
    assert!(!after.contains("(name \"SDA\")"), "no net is left named SDA:\n{after}");
    assert!(after.contains("R3"), "the child sheet node is on the renamed net:\n{after}");
}

#[test]
fn two_nets_join_only_when_asked_by_rename_or_pin_connect() {
    let mut engine = project("collision");
    let refused = rename(&mut engine, json!({ "from": "+3V3", "to": "SDA" })).unwrap_err();
    assert!(refused.contains("rename would join it with +3V3 (2 pads)"), "power symbol and flag pins do not count: {refused}");
    let refused = rename(&mut engine, json!({ "from": "SDA", "to": "SCL" })).unwrap_err();
    assert!(refused.contains("net SCL exists with 1 pads"), "both nets counted: {refused}");
    assert!(refused.contains("rename would join it with SDA (4 pads)"), "the from net counted: {refused}");
    assert!(refused.contains("merge: true"), "the hint is there: {refused}");
    assert!(netlist(&engine).contains("(name \"SDA\")"), "a refusal changes nothing");
    let reply = rename(&mut engine, json!({ "from": "SDA", "to": "SCL", "merge": true })).expect("merge joins them");
    assert_eq!(reply["joined"], json!({ "with": "SCL", "pads": 1 }), "{reply}");
    let after = netlist(&engine);
    assert!(!after.contains("(name \"SDA\")"), "SDA is gone:\n{after}");
    assert!(after.contains("(name \"SCL\")") && after.contains("R5"), "R5 is on the joined net:\n{after}");
    assert!(after.contains("R3"), "the child node joined too:\n{after}");
    engine.apply_batch(&[Call { command: "footprint.edit".to_string(), args: json!({ "footprint": "Test:R" }) }]).unwrap();
    let connect = |pins: Value| Call { command: "pin.connect".to_string(), args: json!({ "pins": pins }) };
    engine.apply_batch(&[connect(json!({ "R4.2": "UART0/TX", "U1.1": "UART1/TX" })), connect(json!({ "R4.1": "/S/UART0/TX", "R3.1": "S/UART0/TX" }))]).unwrap();
    let after = netlist(&engine);
    assert!(after.contains("(name \"/S/UART1{slash}TX\")"), "UART1/TX is a net of its own:\n{after}");
    let joined = after.split("(net\n").find(|net| net.contains("(name \"/S/UART0{slash}TX\")")).unwrap();
    assert!(joined.matches("(ref \"R4\")").count() == 2 && joined.contains("(ref \"R3\")"), "/S/UART0/TX and S/UART0/TX name the net of the sheet:\n{after}");
    let refused = engine.apply_batch(&[connect(json!({ "R5.2": "/S/UART0/RX" }))]).unwrap_err().to_string();
    assert!(refused.contains("R5.2 is on another sheet than /S/UART0/RX, and a label there makes it /UART0/RX"), "{refused}");
    let by_id = format!("{}.2", id(4).to_ascii_uppercase());
    let refused = engine.apply_batch(&[connect(json!({ &by_id: "/S/NEW" }))]).unwrap_err().to_string();
    assert!(refused.contains("a label there makes it /NEW"), "{refused}");
    assert_eq!(netlist(&engine), after, "refused connections leave the netlist unchanged");
    let dir = project("two-roots").design().dir.clone();
    let roots = json!([{ "filename": "t.kicad_sch", "name": "Main", "uuid": ROOT }, { "filename": "s.kicad_sch", "name": "Aux", "uuid": CHILD }]);
    std::fs::write(dir.join("t.kicad_pro"), json!({ "meta": { "version": 3 }, "schematic": { "top_level_sheets": roots } }).to_string()).unwrap();
    let mut engine = Engine::open(&dir.join("t.kicad_pro")).unwrap();
    engine.apply_batch(&[connect(json!({ "R5.2": "/Main/UART0/TX" }))]).unwrap();
    let after = netlist(&engine);
    assert!(after.contains("(name \"/Main/UART0{slash}TX\")"), "the name of a root sheet is a sheet path too:\n{after}");
    let path = format!("/{ROOT}");
    let parts = [placed("R", 1, "R1", 50.8, 50.8, &path, &[(1, 2), (2, 3)]), placed("R", 4, "R2", 76.2, 50.8, &path, &[(1, 5), (2, 6)])];
    let named = [tag("label", "KEEP", None, 50.8, 46.99, 0, 8), placed("+3V3", 9, "#PWR01", 50.8, 54.61, &path, &[(1, 0xa)])];
    let items = [parts.join(" "), named.join(" "), wire(50.8, 46.99, 76.2, 46.99, 7), wire(50.8, 54.61, 76.2, 54.61, 0xb)].join(" ");
    let mut engine = open_sheet(&crate::test_ref::scratch("sch-pin-leaves-net").join("t.kicad_sch"), ROOT, &LIBS.replace("{FONT}", FONT), &items);
    let before = netlist(&engine);
    engine.apply_batch(&[connect(json!({ "R1.1": "NEW", "R1.2": "OTHER" }))]).unwrap();
    let after = netlist(&engine);
    let on = |name: &str| after.split("(net\n").find(|net| net.contains(&format!("(name \"{name}\")"))).is_some_and(|net| net.contains("(ref \"R2\")") && !net.contains("(ref \"R1\")"));
    assert!(on("/KEEP") && on("+3V3"), "a pin that leaves its net leaves the label and the power symbol to the other pin:\n{after}");
    engine.undo().unwrap();
    assert_eq!(netlist(&engine), before, "one undo restores both connections");
    engine.apply_batch(&[Call { command: "item.delete".to_string(), args: json!({ "ids": [id(1)], "tidy_wires": true }) }]).unwrap();
    let after = netlist(&engine);
    let held = |name: &str| after.split("(net\n").any(|net| net.contains(&format!("(name \"{name}\")")) && net.contains("(ref \"R2\")"));
    assert!(held("/KEEP") && held("+3V3"), "a deleted part leaves its label and its power symbol to the other pin:\n{after}");
    let sheet = engine.design().render(engine.design().documents()[0]);
    assert!(!sheet.contains("(wire"), "the wires to the deleted part go:\n{sheet}");
    engine.undo().unwrap();
    assert_eq!(netlist(&engine), before, "one undo restores the deleted part and its wires");
    let at = |n: u32, x: f64, y: f64| placed("R", 0x100 + n * 3, &format!("R{n}"), x, y, &path, &[(1, 0x101 + n * 3), (2, 0x102 + n * 3)]);
    let resistors = [at(1, 50.8, 50.8), at(2, 88.9, 50.8), at(3, 45.72, 41.91), at(5, 101.6, 41.91), at(6, 127.0, 41.91), at(7, 114.3, 41.91), at(8, 139.7, 88.9), at(9, 139.7, 77.47), at(10, 165.1, 50.8), at(11, 177.8, 50.8), at(12, 190.5, 50.8), at(13, 215.9, 50.8), at(14, 228.6, 50.8), at(15, 241.3, 50.8), at(16, 254.0, 50.8), at(17, 266.7, 50.8), at(18, 292.1, 50.8), at(19, 304.8, 50.8), at(20, 317.5, 50.8)];
    let wires = [wire(50.8, 46.99, 50.8, 38.1, 0x200), wire(45.72, 38.1, 76.2, 38.1, 0x201), wire(101.6, 38.1, 127.0, 38.1, 0x202), wire(139.7, 85.09, 139.7, 63.5, 0x203), wire(165.1, 46.99, 165.1, 38.1, 0x204), wire(215.9, 46.99, 241.3, 46.99, 0x205), wire(254.0, 46.99, 254.0, 38.1, 0x206), wire(292.1, 46.99, 317.5, 46.99, 0x207), wire(304.8, 38.1, 304.8, 48.26, 0x208)];
    let at_point = |name: &str, x: f64, y: f64, n: u32| tag("label", name, None, x, y, 0, n);
    let labels = [at_point("XXX", 50.8, 43.18, 0x210), at_point("XXX", 88.9, 46.99, 0x211), at_point("YYY", 76.2, 38.1, 0x212), at_point("AAA", 165.1, 43.18, 0x213), at_point("BBB", 165.1, 38.1, 0x214), at_point("AAA", 177.8, 46.99, 0x215), at_point("BBB", 190.5, 46.99, 0x216), at_point("KEEP", 228.6, 46.99, 0x217), at_point("CROSS", 304.8, 46.99, 0x218)];
    let vcc = |x: f64, y: f64, n: u32| tag("global_label", "VCC", Some("input"), x, y, 0, n);
    let supply = [vcc(254.0, 43.18, 0x220), vcc(266.7, 46.99, 0x221), placed("+3V3", 0x222, "#PWR01", 254.0, 38.1, &path, &[(1, 0x223)]), placed("U", 0x224, "U1", 279.4, 50.8, &path, &[(1, 0x225), (2, 0x226)])];
    let group = format!("(group \"\" (uuid \"{}\") (members \"{}\"))", id(0x230), id(0x103));
    let loose = [resistors.join(" "), wires.join(" "), labels.join(" "), supply.join(" "), group].join(" ");
    let mut engine = open_sheet(&crate::test_ref::scratch("sch-leftovers-mid-wire").join("t.kicad_sch"), ROOT, &LIBS.replace("{FONT}", FONT), &loose);
    let removed: Vec<String> = [0x230, 0x10f, 0x11b, 0x11e, 0x127, 0x130, 0x136].map(id).to_vec();
    engine.apply_batch(&[Call { command: "item.delete".to_string(), args: json!({ "ids": removed, "tidy_wires": true }) }]).unwrap();
    let after = netlist(&engine);
    let net_of = |reference: &str| after.split("(net\n").find(|net| net.contains(&format!("(ref \"{reference}\")\n\t\t\t\t(pin \"1\")"))).unwrap_or_else(|| panic!("{reference}.1 is in the netlist:\n{after}"));
    let alone = |reference: &str| net_of(reference).contains("(name \"unconnected-(");
    assert!(net_of("R2").contains("(name \"/XXX\")") && net_of("R3").contains("(name \"/YYY\")"), "a wire that only touches another wire does not join its net:\n{after}");
    assert!(alone("R7") && alone("R8"), "a pin in the middle of a wire stays unconnected:\n{after}");
    assert!(net_of("R11").contains("(name \"/AAA\")") && net_of("R11") == net_of("R12"), "a stub that ties two used names stays:\n{after}");
    assert!(net_of("R14").contains("(name \"/KEEP\")") && alone("R15"), "a label on a pin in the middle of a wire does not join the wire:\n{after}");
    assert!(net_of("R17").contains("(ref \"U1\")"), "a stub that ties a label to a hidden power pin's net stays:\n{after}");
    assert!(net_of("R19").contains("(name \"/CROSS\")") && net_of("R19") == net_of("R20"), "a label on a pin where two wires cross joins them:\n{after}");
    let sheet = engine.design().render(engine.design().documents()[0]);
    assert_eq!(sheet.matches("(wire").count(), 6, "the other net's wire, R8's stub, the two ties and the crossing are left:\n{sheet}");
    assert!(!sheet.contains("(xy 165.1 46.99)"), "the end at the removed pin is cut off the tie:\n{sheet}");
    let middle = placed("R", 0xc, "R3", 63.5, 50.8, &path, &[(1, 0xd), (2, 0xe)]);
    let mut engine = open_sheet(&crate::test_ref::scratch("sch-pin-mid-wire").join("t.kicad_sch"), ROOT, &LIBS.replace("{FONT}", FONT), &format!("{items} {middle}"));
    let before = netlist(&engine);
    let refused = engine.apply_batch(&[connect(json!({ "R3.1": "NEW" }))]).unwrap_err().to_string();
    assert!(refused.contains("R3.1 lies in the middle of a wire"), "{refused}");
    assert_eq!(netlist(&engine), before, "a refused mid-wire move must leave both ends connected");
    let dir = project("library-open").design().dir.clone();
    std::fs::write(dir.join("t.kicad_pro"), "{}").unwrap();
    let mut engine = Engine::open(&dir.join("t.kicad_pro")).unwrap();
    engine.apply_batch(&[Call { command: "footprint.edit".to_string(), args: json!({ "footprint": "Test:R" }) }]).unwrap();
    let library = engine.design().footprint(engine.design().document("Test:R").unwrap()).uuid.to_string();
    let block = engine.design().dir.join("blk.kicad_blocks").join("B1.kicad_block");
    std::fs::create_dir_all(&block).unwrap();
    std::fs::write(block.join("B1.kicad_sch"), "").unwrap();
    let table = "(design_block_lib_table (version 7) (lib (name \"blk\") (type \"KiCad\") (uri \"${KIPRJMOD}/blk.kicad_blocks\") (options \"\") (descr \"\")))";
    std::fs::write(engine.design().dir.join("design-block-lib-table"), table).unwrap();
    for (command, args, said) in [
        ("item.delete", json!({ "ids": [library] }), "footprint.delete removes"),
        ("item.rotate", json!({ "ids": [library] }), "is not a schematic item"),
        ("design_block.place", json!({ "block": "blk:B1", "document": "Test:R" }), "goes on a schematic or the board"),
    ] {
        let refused = engine.apply_batch(&[Call { command: command.to_string(), args }]).unwrap_err().to_string();
        assert!(refused.contains(said), "{command}: {refused}");
    }
    let sheet = engine.design().dir.join("d.kicad_wks");
    std::fs::write(&sheet, "(kicad_wks (version 20231118) (generator \"pl_editor\"))").unwrap();
    let paste = Call { command: "clipboard.paste".to_string(), args: json!({ "document": "d.kicad_wks", "text": "x" }) };
    let refused = Engine::open(&sheet).unwrap().apply_batch(&[paste]).unwrap_err().to_string();
    assert!(refused.contains("ds_item.add changes a drawing sheet"), "{refused}");
}

#[test]
fn a_power_symbol_with_a_fixed_library_value_is_left_and_listed() {
    let mut engine = project("power");
    let before = netlist(&engine);
    assert!(before.contains("(name \"+3V3\")"), "the power net before:\n{before}");
    let reply = rename(&mut engine, json!({ "from": "+3V3", "to": "+5V" })).expect("the rename runs");
    let left = reply["left"].as_array().unwrap();
    assert_eq!(left.len(), 2, "the flag and the hidden pin: {reply}");
    let flag = left.iter().find(|entry| entry["id"] == id(0x32)).expect("the power flag is listed");
    assert_eq!(flag["kind"], "power_symbol");
    assert!(flag["what"].as_str().unwrap().contains("power flag"), "{flag}");
    assert_eq!(flag["why"], "its name is the library's");
    let hidden = left.iter().find(|entry| entry["kind"] == "pin").expect("the hidden pin is listed");
    assert_eq!(hidden["what"], "hidden power pin U1:2", "{hidden}");
    assert_eq!(hidden["why"], "its name is the library pin's");
    let changed = reply["changed"].as_array().unwrap();
    assert!(changed.iter().any(|row| row["kind"] == "power_symbol" && row["id"] == id(0x30)), "the +3V3 symbol changed: {reply}");
    let after = netlist(&engine);
    assert!(after.contains("(name \"+5V\")"), "the power net after:\n{after}");
    let hidden_block = after.split("\n\t\t(net\n\t\t\t").skip(1).find(|block| block.contains("(ref \"U1\")")).expect("U1 is in the netlist");
    assert!(hidden_block.contains("(name \"+5V\")"), "the hidden pin rides the renamed net here but is still listed in left:\n{after}");
}

const SHEET_A: &str = "ffffffff-0000-4000-8000-000000000050";
const SHEET_B: &str = "ffffffff-0000-4000-8000-000000000052";

fn sheet_item(uuid: &str, name: &str, page: &str, y: f64, pin_uuid: &str, pin_y: f64) -> String {
    format!(
        "(sheet (at 101.6 {y}) (size 25.4 12.7) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) \
         (stroke (width 0.1524) (type solid)) (fill (color 0 0 0 0.0000)) (uuid \"{uuid}\") \
         (property \"Sheetname\" \"{name}\" (at 101.6 50.0884 0) (effects (font (size 1.27 1.27)) (justify left bottom))) \
         (property \"Sheetfile\" \"s.kicad_sch\" (at 101.6 64.0846 0) (effects (font (size 1.27 1.27)) (justify left top))) \
         (pin \"SDA\" input (at 101.6 {pin_y} 180) (uuid \"{pin_uuid}\") (effects (font (size 1.27 1.27)) (justify left))) \
         (instances (project \"t\" (path \"/{ROOT}\" (page \"{page}\")))))"
    )
}

fn project_two_instances() -> Engine {
    let dir = crate::test_ref::scratch("sch-net-rename-two-instances");
    let libs = LIBS.replace("{FONT}", FONT);
    let root_items = [
        placed("R", 0x54, "R1", 50.8, 50.8, &format!("/{ROOT}"), &[(1, 0x55), (2, 0x56)]),
        wire(50.8, 54.61, 101.6, 54.61, 0x57),
        placed("R", 0x58, "R6", 50.8, 88.9, &format!("/{ROOT}"), &[(1, 0x59), (2, 0x5a)]),
        wire(50.8, 85.09, 101.6, 85.09, 0x5b),
        tag("label", "MOTOR", None, 63.5, 85.09, 0, 0x5c),
        sheet_item(SHEET_A, "S", "2", 50.8, &id(0x51), 54.61),
        sheet_item(SHEET_B, "T", "3", 76.2, &id(0x53), 85.09),
    ];
    write_sheet(&dir.join("t.kicad_sch"), ROOT, &libs, &root_items.join(" "));
    let child_path = format!("/{ROOT}/{SHEET_A}");
    let child_items = [
        placed("R", 0x60, "R3", 50.8, 50.8, &child_path, &[(1, 0x61), (2, 0x62)]).replace("(project \"t\" ", &format!("(project \"t\" (path \"/{ROOT}/{SHEET_B}\" (reference \"R7\") (unit 1)) ")),
        wire(50.8, 46.99, 76.2, 46.99, 0x63),
        wire(76.2, 46.99, 76.2, 54.61, 0x64),
        wire(50.8, 54.61, 76.2, 54.61, 0x65),
        tag("hierarchical_label", "SDA", Some("output"), 63.5, 46.99, 0, 0x66),
        tag("label", "SDA", None, 69.85, 46.99, 0, 0x67),
    ];
    write_sheet(&dir.join("s.kicad_sch"), CHILD, &libs, &child_items.join(" "));
    Engine::open(&dir.join("t.kicad_sch")).unwrap()
}

fn shares_a_net(text: &str, first: &str, second: &str) -> bool {
    text.split("\n\t\t(net\n\t\t\t").skip(1).any(|block| block.contains(&format!("(ref \"{first}\")")) && block.contains(&format!("(ref \"{second}\")")))
}

#[test]
fn a_rename_through_one_instance_renames_the_pair_on_every_instance() {
    let mut engine = project_two_instances();
    let before = netlist(&engine);
    assert!(shares_a_net(&before, "R1", "R3") && shares_a_net(&before, "R6", "R7"), "both instances connected before:\n{before}");
    let reply = rename(&mut engine, json!({ "from": "/S/SDA", "to": "/S/I2C_SDA" })).expect("the rename through one instance runs");
    let warned: Vec<&Value> = reply["warnings"].as_array().unwrap().iter().filter(|entry| entry["reason"].as_str().is_some_and(|reason| reason.contains("sheet instances"))).collect();
    assert_eq!(warned.len(), 1, "warned once about the reused sheet: {reply}");
    let after = netlist(&engine);
    assert!(shares_a_net(&after, "R1", "R3"), "instance S part still shares its net with the child part:\n{after}");
    assert!(shares_a_net(&after, "R6", "R7"), "instance T part still shares its net with the child part:\n{after}");
    rename(&mut engine, json!({ "from": "/MOTOR", "to": "/I2C_SDA" })).expect("the label at the sheet pin of T gets the name of the net in it");
    let mut connect = |pin: &str, net: &str| engine.apply_batch(&[Call { command: "pin.connect".to_string(), args: json!({ "pins": { pin: net } }) }]);
    let refused = connect("R3.1", "/T/NEW").unwrap_err().to_string();
    assert!(refused.contains("a label there makes it /S/NEW"), "R3 is in S, which uses the same file as T: {refused}");
    connect("R3.1", "S/NEW").expect("S is the sheet that R3 is in");
    connect("R1.1", "/T/I2C_SDA").expect("the label of a root pin reaches the net in T");
    let after = netlist(&engine);
    assert!(shares_a_net(&after, "R1", "R6"), "R1 is on the net of T:\n{after}");
}
