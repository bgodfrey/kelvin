use serde_json::json;

use crate::sch::common::{HAlign, LineStyle};
use crate::sch::label::{SpinStyle, spin_style};
use crate::sch::items::LineLayer;
use crate::sch::screen::SchItem;

use super::sheet_fixture_tests::{open_sheet, root_items};
use super::{Call, Engine};

const ROOT: &str = "dddddddd-0000-4000-8000-0000000000ff";

fn id(n: u32) -> String {
    format!("dddddddd-0000-4000-8000-{n:012}")
}

fn engine(name: &str) -> Engine {
    let dir = crate::test_ref::scratch(&format!("sch-global-edit-{name}"));
    let file = dir.join("t.kicad_sch");
    let stroke = "(stroke (width 0) (type default))";
    let effects = "(effects (font (size 1.27 1.27)) (justify left bottom))";
    let items = [
        format!("(wire (pts (xy 0 0) (xy 10 0)) {stroke} (uuid \"{}\"))", id(1)),
        format!("(bus (pts (xy 0 20) (xy 10 20)) {stroke} (uuid \"{}\"))", id(2)),
        format!("(label \"SIG\" (at 0 0 0) {effects} (uuid \"{}\"))", id(3)),
        format!("(label \"D[0..3]\" (at 0 20 0) {effects} (uuid \"{}\"))", id(4)),
        format!("(junction (at 5 0) (diameter 0) (color 0 0 0 0) (uuid \"{}\"))", id(5)),
        format!("(text \"note\" (exclude_from_sim no) (at 30 30 0) {effects} (uuid \"{}\"))", id(6)),
        format!("(rectangle (start 40 40) (end 50 50) {stroke} (fill (type none)) (uuid \"{}\"))", id(7)),
        format!(
            "(global_label \"G\" (shape input) (at 60 0 0) {effects} (uuid \"{}\") (property \"Intersheetrefs\" \"${{INTERSHEET_REFS}}\" (at 0 0 0) (effects (font (size 1.27 1.27)) hide)))",
            id(8)
        ),
    ];
    open_sheet(&file, ROOT, "", &items.join(" "))
}

fn edit(engine: &mut Engine, args: serde_json::Value) {
    engine.apply_batch(&[Call { command: "schematic.edit_text_and_graphics".to_string(), args }]).unwrap();
}

fn label(engine: &Engine, text: &str) -> crate::sch::label::Label {
    root_items(engine).into_iter().find_map(|item| if let SchItem::Label(label) = item { (label.text.text == text).then_some(label) } else { None }).unwrap()
}

#[test]
fn global_edit_scopes_cases() {
    let cases: [(&str, fn()); 7] = [("the_scope_chooses_wire_labels_bus_labels_global_labels_and_notes", || {
                let mut engine = engine("scope");
                edit(&mut engine, json!({ "text_size": 2000000, "buses": false, "global_labels": false, "schematic_graphics": false }));
                assert_eq!(label(&engine, "SIG").text.size.x, 20000, "a wire label follows the wires scope");
                assert_eq!(label(&engine, "D[0..3]").text.size.x, 12700, "a bus label follows the buses scope");
                assert_eq!(label(&engine, "G").text.size.x, 12700);
                let note = root_items(&engine).into_iter().find_map(|item| if let SchItem::Text(text) = item { Some(text) } else { None }).unwrap();
                assert_eq!(note.text.size.x, 12700);
                edit(&mut engine, json!({ "text_size": 3000000, "wires": false, "buses": true, "global_labels": true, "schematic_graphics": true }));
                assert_eq!((label(&engine, "SIG").text.size.x, label(&engine, "D[0..3]").text.size.x, label(&engine, "G").text.size.x), (20000, 30000, 30000));
                let note = root_items(&engine).into_iter().find_map(|item| if let SchItem::Text(text) = item { Some(text) } else { None }).unwrap();
                assert_eq!(note.text.size.x, 30000);
                        }),
        ("the_net_filter_keeps_only_matching_connected_items", || {
                let mut engine = engine("net");
                edit(&mut engine, json!({ "text_size": 2000000, "filter_net": "/D*" }));
                assert_eq!(label(&engine, "D[0..3]").text.size.x, 20000);
                assert_eq!(label(&engine, "SIG").text.size.x, 12700);
                assert_eq!(label(&engine, "G").text.size.x, 12700, "a global label with no net match stays");
                        }),
        ("the_selection_filter_and_the_orientation_list_and_alignment", || {
                let mut engine = engine("selection");
                let chosen = crate::kiid::Kiid::parse(&id(3)).unwrap();
                edit(&mut engine, json!({ "orientation": "up", "h_align": "right", "bold": true, "italic": true, "selection": [chosen.to_string()] }));
                let sig = label(&engine, "SIG");
                assert_eq!((spin_style(&sig.text), sig.text.h_align, sig.text.bold, sig.text.italic), (SpinStyle::Up, HAlign::Left, true, true));
                assert!(!label(&engine, "D[0..3]").text.bold);
                edit(&mut engine, json!({ "orientation": "right", "selection": [chosen.to_string()] }));
                assert_eq!(spin_style(&label(&engine, "SIG").text), SpinStyle::Left, "the dialog's list index is the spin style");
                        }),
        ("a_text_size_outside_one_mil_to_ten_inches_is_refused", || {
                let mut engine = engine("size");
                for size in [1000, 260_000_000] {
                    let result = engine.apply_batch(&[Call { command: "schematic.edit_text_and_graphics".to_string(), args: json!({ "text_size": size }) }]);
                    assert!(result.is_err(), "{size}");
                }
                        }),
        ("the_power_symbol_filter_and_the_field_name_filter_narrow_the_fields_that_change", || {
                let (_dir, mut engine) = drawn_project("filters");
                let (ordinary, power) = symbol_sizes(&engine);
                let (ordinary_before, power_before) = (ordinary.clone(), power.clone());
                edit(&mut engine, json!({ "text_size": 2_000_000, "filter_symbol_type": "power" }));
                let (ordinary, power) = symbol_sizes(&engine);
                assert_eq!(ordinary, ordinary_before, "the other symbols keep their size");
                assert!(power.iter().any(|(_, size)| *size == 20_000) && power != power_before, "the power symbol fields change");
                edit(&mut engine, json!({ "text_size": 1_500_000, "filter_symbol_type": "non_power", "references": false, "values": false, "filter_field_name": "Data*" }));
                let (ordinary, _) = symbol_sizes(&engine);
                for (name, size) in &ordinary {
                    assert_eq!(*size == 15_000, name == "Datasheet", "only the other field named Datasheet changes: {name} {size}");
                }
                        }),
        ("the_sheet_scopes_change_the_fields_the_pins_and_the_border_of_a_sheet", || {
                let (_dir, mut engine) = drawn_project("sheet-scopes");
                let sheet_of = |engine: &Engine| root_items(engine).into_iter().find_map(|item| if let SchItem::Sheet(sheet) = item { Some(sheet) } else { None }).unwrap();
                let before = sheet_of(&engine);
                let only = |scope: &str| {
                    let mut args = serde_json::Map::new();
                    for name in ["references", "values", "other_fields", "wires", "buses", "global_labels", "hier_labels", "label_fields", "sheet_titles", "sheet_fields", "sheet_pins", "sheet_borders", "schematic_graphics"] {
                        args.insert(name.to_owned(), json!(name == scope));
                    }
                    args
                };
                let mut pins = only("sheet_pins");
                pins.insert("text_size".into(), json!(2_000_000));
                edit(&mut engine, serde_json::Value::Object(pins));
                let after = sheet_of(&engine);
                assert_eq!(after.pins[0].text.size.x, 20_000, "the pin follows the pins scope");
                assert_eq!(after.fields.iter().map(|f| f.text.size.x).collect::<Vec<_>>(), before.fields.iter().map(|f| f.text.size.x).collect::<Vec<_>>(), "the fields keep their size");
                let mut titles = only("sheet_titles");
                titles.insert("text_size".into(), json!(3_000_000));
                edit(&mut engine, serde_json::Value::Object(titles));
                let after = sheet_of(&engine);
                for field in &after.fields {
                    assert_eq!(field.text.size.x == 30_000, field.id == crate::sch::field::FieldId::SheetName, "only the title changes: {}", field.name);
                }
                let mut border = only("sheet_borders");
                border.insert("line_width".into(), json!(500_000));
                edit(&mut engine, serde_json::Value::Object(border));
                assert_eq!(sheet_of(&engine).border_width, 5_000, "the border follows the borders scope");
                assert_eq!(sheet_of(&engine).pins[0].text.size.x, 20_000, "the pin keeps the size of the earlier step");
                let mut turned = only("sheet_pins");
                turned.insert("orientation".into(), json!("up"));
                edit(&mut engine, serde_json::Value::Object(turned));
                assert_eq!(spin_style(&sheet_of(&engine).pins[0].text), SpinStyle::Up, "a sheet pin is a label and takes the orientation list");
                        }),
        ("a_screen_that_two_sheets_share_changes_when_the_filter_matches_one_instance", || {
                let (_dir, mut engine) = drawn_project("shared-screen");
                engine
                    .apply_batch(&[Call { command: "symbol.place".into(), args: json!({ "document": "sub.kicad_sch", "lib_id": "Device:R", "at": [25_400_000, 25_400_000], "annotate": true }) }])
                    .unwrap();
                let sheet = root_items(&engine).into_iter().find_map(|item| if let SchItem::Sheet(sheet) = item { Some(sheet.uuid) } else { None }).unwrap();
                engine.apply_batch(&[Call { command: "item.duplicate".into(), args: json!({ "ids": [sheet.to_string()], "at": [127_000_000, 76_200_000] }) }]).unwrap();
                let schematic = engine.design().schematic();
                let children: Vec<_> = schematic.hierarchy.iter().filter(|path| path.path.0.len() > 1).collect();
                assert_eq!(children.len(), 2);
                assert_eq!(children[0].screen, children[1].screen, "the copy shares the screen");
                let shared = children[0].screen;
                let screen = &schematic.screens[shared].screen;
                let child_symbol = screen.items.iter().find_map(|item| if let SchItem::Symbol(symbol) = item { Some(symbol.clone()) } else { None }).unwrap();
                let references: Vec<String> = children.iter().map(|path| crate::sch::annotate::symbol_ref(&child_symbol, &path.path)).collect();
                assert_ne!(references[0], references[1], "{references:?}");
                let size = |engine: &Engine| {
                    let schematic = engine.design().schematic();
                    let screen = &schematic.screens[shared].screen;
                    screen.items.iter().find_map(|item| if let SchItem::Symbol(symbol) = item { Some(symbol.fields[0].text.size.x) } else { None }).unwrap()
                };
                let before = size(&engine);
                assert_ne!(before, 20_000);
                edit(&mut engine, json!({ "text_size": 2_000_000, "filter_reference": "ZZ*" }));
                assert_eq!(size(&engine), before, "no instance matches");
                edit(&mut engine, json!({ "text_size": 2_000_000, "filter_reference": references[1] }));
                assert_eq!(size(&engine), 20_000, "the instance that matches the filter changes the shared item");
                        }),
    ];
    crate::test_ref::run_cases(&cases);
}

#[test]
fn lines_take_width_style_and_color_and_a_junction_follows_the_items_it_touches() {
    let mut engine = engine("lines");
    edit(&mut engine, json!({ "line_width": 200000, "line_style": "dash", "line_color": "#ff0000", "junction_size": 900000, "junction_color": "#00ff00", "buses": false }));
    for item in root_items(&engine) {
        match item {
            SchItem::Line(line) if line.layer == LineLayer::Wire => {
                assert_eq!((line.stroke.width, line.stroke.style), (2000, LineStyle::Dash));
                assert_eq!((line.stroke.color.r, line.stroke.color.g, line.stroke.color.a), (1.0, 0.0, 1.0));
            }
            SchItem::Line(line) => assert_eq!(line.stroke.width, 0, "a bus is out of scope"),
            SchItem::Shape(shape) => assert_eq!((shape.stroke.width, shape.stroke.style), (2000, LineStyle::Dash)),
            SchItem::Junction(junction) => assert_eq!((junction.diameter, junction.color.g), (9000, 1.0)),
            _ => {}
        }
    }
}




fn drawn_project(name: &str) -> (std::path::PathBuf, Engine) {
    let (dir, mut engine) = super::sch_import_tests::project(name);
    engine
        .apply_batch(&[
            Call { command: "symbol.place".into(), args: json!({ "document": "p.kicad_sch", "lib_id": "Device:R", "at": [25_400_000, 25_400_000], "annotate": true }) },
            Call { command: "symbol.place".into(), args: json!({ "document": "p.kicad_sch", "lib_id": "power:GND", "at": [76_200_000, 25_400_000], "annotate": true }) },
            Call { command: "sheet.add".into(), args: json!({ "document": "p.kicad_sch", "name": "Sub", "file": "sub.kicad_sch", "at": [127_000_000, 25_400_000], "size": [25_400_000, 12_700_000] }) },
        ])
        .unwrap();
    let sheet = root_items(&engine).into_iter().find_map(|item| if let SchItem::Sheet(sheet) = item { Some(sheet.uuid) } else { None }).unwrap();
    engine.apply_batch(&[Call { command: "sheet_pin.add".into(), args: json!({ "sheet": sheet.to_string(), "name": "IN" }) }]).unwrap();
    (dir, engine)
}

fn symbol_sizes(engine: &Engine) -> (Vec<(String, i32)>, Vec<(String, i32)>) {
    let mut ordinary = Vec::new();
    let mut power = Vec::new();
    for item in root_items(engine) {
        if let SchItem::Symbol(symbol) = item {
            let into = if symbol.lib_id.lib_nickname == "power" { &mut power } else { &mut ordinary };
            into.extend(symbol.fields.iter().map(|field| (field.name.clone(), field.text.size.x)));
        }
    }
    (ordinary, power)
}



