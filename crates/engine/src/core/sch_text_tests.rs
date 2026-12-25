use serde_json::{Value, json};

use crate::geom::V2;
use crate::sch::label::{LabelKind, SpinStyle, spin_style};
use crate::sch::screen::SchItem;

use super::sheet_fixture_tests::{FONT, open_sheet, passive_pin, root_items, write_sheet};
use super::{Call, Engine};

const ROOT: &str = "dddddddd-0000-4000-8000-0000000000ff";
const A: &str = "dddddddd-0000-4000-8000-000000000001";
const B: &str = "dddddddd-0000-4000-8000-000000000002";
const C: &str = "dddddddd-0000-4000-8000-000000000003";
const D: &str = "dddddddd-0000-4000-8000-000000000004";
const PIN_1: &str = "dddddddd-0000-4000-8000-000000000011";
const PIN_2: &str = "dddddddd-0000-4000-8000-000000000012";

fn engine(name: &str, lib_symbols: &str, items: &[String]) -> Engine {
    let dir = std::env::temp_dir().join(format!("kelvin-sch-text-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    open_sheet(&dir.join("t.kicad_sch"), ROOT, &lib_symbols, &items.join(" "))
}

fn run(engine: &mut Engine, command: &str, args: Value) {
    engine.apply_batch(&[Call { command: command.to_string(), args }]).unwrap();
}

fn labels(engine: &Engine) -> Vec<(V2, String)> {
    let mut labels: Vec<(V2, String)> = root_items(engine)
        .into_iter()
        .filter_map(|item| match item {
            SchItem::Label(label) => Some((label.text.pos, label.text.text)),
            _ => None,
        })
        .collect();
    labels.sort_by_key(|(pos, _)| (pos.x, pos.y));
    labels
}

fn label(kind: &str, text: &str, at: (f64, f64), angle: i32, id: &str) -> String {
    format!("({kind} \"{text}\" (at {} {} {angle}) (effects (font (size 1.27 1.27)) (justify left bottom)) (uuid \"{id}\"))", at.0, at.1)
}

fn lib_symbol(name: &str, units: &[&str]) -> String {
    let units: String = units.iter().enumerate().map(|(i, unit)| format!("(symbol \"{name}_{}_1\" {unit})", i + 1)).collect();
    format!(
        "(symbol \"Lib:{name}\" (exclude_from_sim no) (in_bom yes) (on_board yes) \
         (property \"Reference\" \"{name}\" (at 2.032 0 90) {FONT}) (property \"Value\" \"{name}\" (at 0 0 90) {FONT}) {units})"
    )
}

const BODY: &str = "(rectangle (start -1.016 -2.54) (end 1.016 2.54) (stroke (width 0.254) (type default)) (fill (type none)))";

fn resistor_lib() -> String {
    lib_symbol("R", &[&format!("{BODY} {} {}", passive_pin("1", 3.81, 270), passive_pin("2", -3.81, 90))])
}

fn symbol(lib: &str, id: &str, reference: &str, unit: i32, at: (f64, f64), pins: &[(&str, &str)]) -> String {
    let pins: String = pins.iter().map(|(number, uuid)| format!("(pin \"{number}\" (uuid \"{uuid}\"))")).collect();
    format!(
        "(symbol (lib_id \"Lib:{lib}\") (at {x} {y} 0) (unit {unit}) (exclude_from_sim no) (in_bom yes) (on_board yes) \
         (dnp no) (uuid \"{id}\") (property \"Reference\" \"{reference}\" (at {x} {y} 0) {FONT}) \
         (property \"Value\" \"10k\" (at {x} {y} 0) {FONT}) {pins} \
         (instances (project \"t\" (path \"/{ROOT}\" (reference \"{reference}\") (unit {unit})))))",
        x = at.0,
        y = at.1
    )
}

#[test]
fn a_text_box_becomes_a_global_label_at_its_text_edge_on_the_grid() {
    let text_box = format!(
        "(text_box \"Hello world\" (exclude_from_sim no) (at 50.8 50.8 0) (size 25.4 10.16) \
         (margins 0.9525 0.9525 0.9525 0.9525) (stroke (width 0) (type solid)) (fill (type none)) \
         (effects (font (size 1.27 1.27)) (justify left top)) (uuid \"{A}\"))"
    );
    let mut engine = engine("box-to-label", "", &[text_box]);
    run(&mut engine, "label.convert", json!({ "ids": [A], "kind": "global_label" }));
    let items = root_items(&engine);
    let [SchItem::Label(label)] = items.as_slice() else { panic!("one label: {items:?}") };
    assert_eq!(label.kind, LabelKind::Global);
    assert_eq!(label.text.text, "Hello_world");
    assert_eq!(label.text.pos, V2::new(508_000, 558_800));
    assert_eq!(spin_style(&label.text), SpinStyle::Right);
}

#[test]
fn a_label_becomes_a_text_with_its_unescaped_text_and_a_text_box_around_it() {
    let mut engine = engine("label-to-text", "", &[label("label", "A{slash}B", (25.4, 25.4), 0, A), label("label", "C", (76.2, 25.4), 0, B)]);
    run(&mut engine, "label.convert", json!({ "ids": [A], "kind": "text" }));
    run(&mut engine, "label.convert", json!({ "ids": [B], "kind": "text_box" }));
    let items = root_items(&engine);
    let text = items.iter().find_map(|item| if let SchItem::Text(text) = item { Some(text) } else { None }).unwrap();
    assert_eq!(text.text.text, "A/B");
    assert_eq!(text.text.pos, V2::new(254_000, 254_000));
    let text_box = items.iter().find_map(|item| if let SchItem::TextBox(text_box) = item { Some(text_box) } else { None }).unwrap();
    assert_eq!(text_box.text.text, "C");
    assert!(text_box.start.x < 762_000 && text_box.end.x > 762_000, "the box covers the label: {text_box:?}");
    assert!(text_box.start.y < 254_000 && text_box.end.y > 254_000 - 12_700, "the box covers the label: {text_box:?}");
}

#[test]
fn label_swaps_cases() {
    let cases: [(&str, fn()); 2] = [("pin_labels_swap_in_selection_order", || {
                let lib = resistor_lib();
                let mut engine = engine(
                    "pin-labels",
                    &lib,
                    &[
                        symbol("R", A, "R1", 1, (50.8, 50.8), &[("1", PIN_1), ("2", PIN_2)]),
                        label("label", "A", (50.8, 46.99), 0, B),
                        label("label", "B", (50.8, 54.61), 0, C),
                    ],
                );
                run(&mut engine, "pin.swap_labels", json!({ "pins": [PIN_1, PIN_2] }));
                assert_eq!(labels(&engine), vec![(V2::new(508_000, 469_900), "B".to_string()), (V2::new(508_000, 546_100), "A".to_string())]);
                        }),
        ("unit_labels_swap_between_the_units_of_one_symbol", || {
                let lib = lib_symbol("U", &[&passive_pin("1", 3.81, 270), &passive_pin("2", 3.81, 270)]);
                let mut engine = engine(
                    "unit-labels",
                    &lib,
                    &[
                        symbol("U", A, "U1", 1, (101.6, 50.8), &[("1", PIN_1)]),
                        symbol("U", B, "U1", 2, (127.0, 50.8), &[("2", PIN_2)]),
                        label("label", "X", (101.6, 46.99), 0, C),
                        label("label", "Y", (127.0, 46.99), 0, D),
                    ],
                );
                run(&mut engine, "symbol.swap_unit_labels", json!({ "ids": [A, B] }));
                assert_eq!(labels(&engine), vec![(V2::new(1_016_000, 469_900), "Y".to_string()), (V2::new(1_270_000, 469_900), "X".to_string())]);
                        }),
    ];
    crate::test_ref::run_cases(&cases);
}

#[test]
fn autoplaced_sheet_pins_stack_below_the_pins_on_each_edge() {
    let dir = crate::test_ref::scratch("sch-text-sheet-pins");
    let hier = |text: &str, shape: &str, y: f64, id: &str| {
        format!("(hierarchical_label \"{text}\" (shape {shape}) (at 25.4 {y} 180) (effects (font (size 1.27 1.27)) (justify right)) (uuid \"{id}\"))")
    };
    write_sheet(
        &dir.join("s.kicad_sch"),
        "dddddddd-0000-4000-8000-0000000000fe",
        "",
        &format!("{} {} {}", hier("B", "output", 25.4, B), hier("A", "input", 30.48, C), hier("C", "input", 35.56, D)),
    );
    let sheet = format!(
        "(sheet (at 101.6 50.8) (size 25.4 12.7) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) \
         (stroke (width 0.1524) (type solid)) (fill (color 0 0 0 0.0000)) (uuid \"{A}\") \
         (property \"Sheetname\" \"S\" (at 101.6 50.0884 0) (effects (font (size 1.27 1.27)) (justify left bottom))) \
         (property \"Sheetfile\" \"s.kicad_sch\" (at 101.6 64.0846 0) (effects (font (size 1.27 1.27)) (justify left top))) \
         (pin \"C\" input (at 101.6 53.34 180) (uuid \"{PIN_1}\") (effects (font (size 1.27 1.27)) (justify left))) \
         (instances (project \"t\" (path \"/{ROOT}\" (page \"2\")))))"
    );
    let mut engine = open_sheet(&dir.join("t.kicad_sch"), ROOT, "", &sheet);
    assert_eq!(sync_texts(&engine), (vec!["C".to_string()], vec!["A".to_string(), "B".to_string()], vec![]));
    run(&mut engine, "sheet.autoplace_pins", json!({ "id": A }));
    let sheet = root_items(&engine)
        .into_iter()
        .find_map(|item| if let SchItem::Sheet(sheet) = item { Some(sheet) } else { None })
        .unwrap();
    let pins: Vec<(String, V2)> = sheet.pins.iter().map(|pin| (pin.text.text.clone(), pin.text.pos)).collect();
    assert_eq!(
        pins,
        vec![
            ("C".to_string(), V2::new(1_016_000, 533_400)),
            ("A".to_string(), V2::new(1_016_000, 558_800)),
            ("B".to_string(), V2::new(1_270_000, 533_400)),
        ]
    );
    assert_eq!(sheet.size.y, 127_000);
    let mut engine = engine;
    assert!(engine.apply_batch(&[Call { command: "sheet.autoplace_pins".to_string(), args: json!({ "id": A }) }]).is_err());
    run(&mut engine, "sheet.sync_pin", json!({ "id": A, "pin": PIN_1, "label": B, "template": "pin" }));
    assert_eq!(sync_texts(&engine), (vec!["A".to_string(), "C".to_string()], vec![], vec!["B".to_string()]));
    let result = engine.query("sheet.pin_sync", &json!({ "id": A })).unwrap();
    let lonely = result["pins"][0]["id"].as_str().unwrap().to_string();
    run(&mut engine, "sheet.add_labels", json!({ "id": A, "pins": [lonely] }));
    assert_eq!(sync_texts(&engine), (vec!["A".to_string(), "B".to_string(), "C".to_string()], vec![], vec![]));
    let added = engine.design().screen(crate::core::design::DocId::Screen(1)).items.iter().find_map(|item| match item {
        SchItem::Label(label) if label.text.text == "B" => Some((label.text.pos, label.shape)),
        _ => None,
    });
    assert_eq!(added, Some((V2::new(254_000, 381_000), crate::sch::label::LabelShape::Output)));
}

#[test]
fn a_sheet_pin_is_renamed_reshaped_and_resized_and_a_name_that_another_pin_has_is_refused() {
    let sheet = format!(
        "(sheet (at 101.6 50.8) (size 25.4 12.7) (exclude_from_sim no) (in_bom yes) (on_board yes) (dnp no) \
         (stroke (width 0.1524) (type solid)) (fill (color 0 0 0 0.0000)) (uuid \"{A}\") \
         (property \"Sheetname\" \"S\" (at 101.6 50.0884 0) (effects (font (size 1.27 1.27)) (justify left bottom))) \
         (property \"Sheetfile\" \"s.kicad_sch\" (at 101.6 64.0846 0) (effects (font (size 1.27 1.27)) (justify left top))) \
         (pin \"C\" input (at 101.6 53.34 180) (uuid \"{PIN_1}\") (effects (font (size 1.27 1.27)) (justify left))) \
         (pin \"D\" input (at 101.6 55.88 180) (uuid \"{PIN_2}\") (effects (font (size 1.27 1.27)) (justify left))) \
         (instances (project \"t\" (path \"/{ROOT}\" (page \"2\")))))"
    );
    let mut engine = engine("sheet-pin-set", "", &[sheet]);
    run(&mut engine, "sheet_pin.set", json!({ "id": PIN_1, "name": "CLK", "shape": "output", "size": 1_000_000 }));
    let pin = |engine: &Engine, id: &str| {
        root_items(engine)
            .into_iter()
            .find_map(|item| if let SchItem::Sheet(sheet) = item { sheet.pins.into_iter().find(|pin| pin.uuid.to_string() == id) } else { None })
            .unwrap()
    };
    let first = pin(&engine, PIN_1);
    assert_eq!((first.text.text.as_str(), first.shape, first.text.size), ("CLK", crate::sch::label::LabelShape::Output, V2::new(10_000, 10_000)));
    let refused = engine.apply_batch(&[Call { command: "sheet_pin.set".to_string(), args: json!({ "id": PIN_1, "name": "D" }) }]);
    assert!(refused.is_err(), "another pin has the name");
    let refused = engine.apply_batch(&[Call { command: "sheet_pin.set".to_string(), args: json!({ "id": PIN_1, "name": "" }) }]);
    assert!(refused.is_err(), "the name is not empty");
    assert_eq!(pin(&engine, PIN_1).text.text, "CLK");
    assert_eq!(pin(&engine, PIN_2).text.text, "D");
    run(&mut engine, "sheet_pin.set", json!({ "id": PIN_2, "font": "Arial", "bold": true, "italic": true, "color": "#ff8000" }));
    let styled = pin(&engine, PIN_2);
    assert_eq!((styled.text.font.as_str(), styled.text.bold, styled.text.italic), ("Arial", true, true));
    assert!((styled.text.color.r - 1.0).abs() < 0.01 && (styled.text.color.g - 0.5).abs() < 0.01 && styled.text.color.b == 0.0);
    run(&mut engine, "sheet_pin.set", json!({ "id": PIN_2, "font": "Default Font", "bold": false, "italic": false, "color": "default" }));
    let plain = pin(&engine, PIN_2);
    assert_eq!((plain.text.font.as_str(), plain.text.bold, plain.text.italic, plain.text.color), ("", false, false, crate::sch::common::Color::UNSPECIFIED));
    let refused = engine.apply_batch(&[Call { command: "sheet_pin.set".to_string(), args: json!({ "id": PIN_2, "color": "nonsense" }) }]);
    assert!(refused.is_err(), "a colour that is no colour is refused");
}

#[test]
fn one_symbol_adds_a_hidden_user_field_and_deletes_it_and_refuses_the_mandatory_fields() {
    let mut engine = engine("field-rows", &resistor_lib(), &[symbol("R", A, "R1", 1, (25.4, 25.4), &[])]);
    let names = |engine: &Engine| {
        root_items(engine).into_iter().find_map(|item| if let SchItem::Symbol(symbol) = item { Some(symbol.fields) } else { None }).unwrap()
    };
    let before = names(&engine).len();
    run(&mut engine, "symbol.field_add", json!({ "id": A }));
    run(&mut engine, "symbol.field_add", json!({ "id": A, "name": "Supplier" }));
    let fields = names(&engine);
    assert_eq!(fields.len(), before + 2);
    assert_eq!(fields[before].display_name(), format!("Field{before}"));
    assert_eq!(fields[before + 1].display_name(), "Supplier");
    assert!(fields[before].text.text.is_empty() && !fields[before].text.visible);
    assert_eq!(fields[before].text.pos, V2::new(254_000, 254_000), "the new field sits at the symbol position");
    assert!(engine.apply_batch(&[Call { command: "symbol.field_add".to_string(), args: json!({ "id": A, "name": "Supplier" }) }]).is_err());
    run(&mut engine, "symbol.field_add", json!({ "id": A }));
    assert_eq!(names(&engine).last().unwrap().display_name(), format!("Field{}", before + 2), "a taken default name counts up");
    let rows = names(&engine).len();
    run(&mut engine, "symbol.field_add", json!({ "id": A, "name": format!("Field{}", rows + 1) }));
    run(&mut engine, "field.set", json!({ "id": A, "field": format!("Field{}", rows + 1), "text": "typed" }));
    run(&mut engine, "symbol.field_add", json!({ "id": A }));
    let fields = names(&engine);
    assert_eq!(fields.len(), rows + 1, "the default name Field{} is taken: the new empty field replaces it, as the merge of two rows of one name does in KiCad", rows + 1);
    assert!(fields[rows].text.text.is_empty(), "the text that the person typed is gone, as in KiCad 10.0.8");
    run(&mut engine, "symbol.field_delete", json!({ "id": A, "field": "Supplier" }));
    assert!(names(&engine).iter().all(|field| field.display_name() != "Supplier"));
    let refused = engine.apply_batch(&[Call { command: "symbol.field_delete".to_string(), args: json!({ "id": A, "field": "Value" }) }]).unwrap_err();
    assert!(refused.to_string().contains("The first 5 fields are mandatory."), "{refused}");
}

#[test]
fn the_alternate_of_a_pin_is_set_cleared_refused_and_copied_to_the_other_unit() {
    let alt_pin = format!("(pin bidirectional line (at 0 3.81 270) (length 1.27) (name \"PA0\" {FONT}) (number \"1\" {FONT}) (alternate \"SDA\" bidirectional line))");
    let lib = lib_symbol("U", &[&format!("{BODY} {alt_pin}"), &alt_pin]);
    let mut engine = engine("pin-alt", &lib, &[symbol("U", A, "U1", 1, (25.4, 25.4), &[("1", PIN_1)]), symbol("U", B, "U1", 2, (50.8, 25.4), &[("1", PIN_2)])]);
    let alt = |engine: &Engine, id: &str| {
        root_items(engine).into_iter().find_map(|item| match item {
            SchItem::Symbol(symbol) if symbol.uuid.to_string() == id => Some(symbol.pins[0].alt.clone()),
            _ => None,
        })
    };
    run(&mut engine, "symbol.pin_alt", json!({ "id": A, "number": "1", "alt": "SDA" }));
    assert_eq!(alt(&engine, A).as_deref(), Some("SDA"));
    assert_eq!(alt(&engine, B).as_deref(), Some("SDA"), "the pin of the same number on the other unit takes the alternate");
    run(&mut engine, "symbol.pin_alt", json!({ "id": A, "number": "1", "alt": "PA0" }));
    assert_eq!((alt(&engine, A).as_deref(), alt(&engine, B).as_deref()), (Some(""), Some("")), "the base name clears the alternate");
    for args in [json!({ "id": A, "number": "1", "alt": "SCL" }), json!({ "id": A, "number": "9", "alt": "SDA" })] {
        assert!(engine.apply_batch(&[Call { command: "symbol.pin_alt".to_string(), args }]).is_err());
    }
}

#[test]
fn the_pin_numbers_and_names_of_a_symbol_are_part_of_its_library_symbol_and_a_shared_entry_is_split() {
    let open_engine = engine;
    let mut engine = open_engine("pin-display", &resistor_lib(), &[symbol("R", A, "R1", 1, (25.4, 25.4), &[("1", PIN_1), ("2", PIN_2)]), symbol("R", B, "R2", 1, (50.8, 25.4), &[("1", C), ("2", D)])]);
    let state = |engine: &Engine, id: &str| {
        let design = engine.design();
        let screen = design.screen(design.documents()[0]);
        let symbol = screen.items.iter().find_map(|item| match item {
            SchItem::Symbol(symbol) if symbol.uuid.to_string() == id => Some(symbol),
            _ => None,
        })?;
        let lib = screen.lib_symbols.get(&symbol.sch_symbol_library_name())?;
        Some((symbol.sch_symbol_library_name(), lib.show_pin_numbers, lib.show_pin_names))
    };
    assert_eq!(state(&engine, A), Some(("Lib:R".to_owned(), true, true)));
    run(&mut engine, "symbol.pin_display", json!({ "id": A, "numbers": false }));
    let (name_a, numbers_a, names_a) = state(&engine, A).expect("the symbol has its entry");
    assert_eq!((numbers_a, names_a), (false, true), "only the named setting changes");
    assert_ne!(name_a, "Lib:R", "the other symbol keeps the entry: this one takes a numbered entry of its own");
    assert_eq!(state(&engine, B), Some(("Lib:R".to_owned(), true, true)));
    run(&mut engine, "symbol.pin_display", json!({ "id": A, "names": false }));
    assert_eq!(state(&engine, A), Some((name_a.clone(), false, false)), "a symbol that holds its own entry changes it in place");
    let before = engine.design().screen(engine.design().documents()[0]).lib_symbols.len();
    run(&mut engine, "symbol.pin_display", json!({ "id": B, "numbers": false, "names": false }));
    assert_eq!(state(&engine, B), Some(("Lib:R".to_owned(), false, false)), "the symbol that is alone on its entry changes it in place");
    assert_eq!(engine.design().screen(engine.design().documents()[0]).lib_symbols.len(), before);
    engine.undo().unwrap();
    assert_eq!(state(&engine, B), Some(("Lib:R".to_owned(), true, true)), "one undo step");
    assert!(engine.apply_batch(&[Call { command: "symbol.pin_display".to_string(), args: json!({ "id": C }) }]).is_err());
    let mut fresh = open_engine("pin-display-property", &resistor_lib(), &[symbol("R", A, "R1", 1, (25.4, 25.4), &[("1", PIN_1), ("2", PIN_2)]), symbol("R", B, "R2", 1, (50.8, 25.4), &[("1", C), ("2", D)])]);
    run(&mut fresh, "item.set", json!({ "id": A, "property": "Pin numbers", "value": false }));
    assert_eq!(state(&fresh, B), Some(("Lib:R".to_owned(), true, true)), "the property of one symbol leaves the other symbol of the entry alone");
    assert_eq!(state(&fresh, A).map(|(_, numbers, names)| (numbers, names)), Some((false, true)));
}

fn bus(from: (f64, f64), to: (f64, f64), id: &str) -> String {
    format!("(bus (pts (xy {} {}) (xy {} {})) (stroke (width 0) (type default)) (uuid \"{id}\"))", from.0, from.1, to.0, to.1)
}

#[test]
fn a_bus_with_labels_of_different_texts_is_listed_for_migration_with_the_widest_range_and_accepting_a_name_sets_every_label() {
    let items = [bus((25.4, 25.4), (76.2, 25.4), C), label("label", "DATA[0..7]", (30.48, 25.4), 0, A), label("label", "ADR[11..4]", (60.96, 25.4), 0, B)];
    let mut engine = engine("bus-migration", "", &items);
    let listed = engine.query("schematic.bus_migrations", &json!({})).unwrap();
    let migrations = listed["migrations"].as_array().unwrap();
    assert_eq!(migrations.len(), 1);
    let entry = &migrations[0];
    let texts: Vec<&str> = entry["labels"].as_array().unwrap().iter().map(|label| label["text"].as_str().unwrap()).collect();
    assert_eq!(texts.len(), 2);
    assert!(texts.contains(&"DATA[0..7]") && texts.contains(&"ADR[11..4]"));
    let proposals: Vec<&str> = entry["proposals"].as_array().unwrap().iter().map(|text| text.as_str().unwrap()).collect();
    let expected: Vec<String> = texts.iter().map(|text| format!("{}[11..0]", text.split('[').next().unwrap())).collect();
    assert_eq!(
        proposals, expected,
        "the proposal takes the lowest start and the highest end of the real vectors, which KiCad 10.0.8 meant to do and does not (it reads fields that stay 0)"
    );
    let ids: Vec<String> = entry["labels"].as_array().unwrap().iter().map(|label| label["id"].as_str().unwrap().to_owned()).collect();
    run(&mut engine, "bus_migration.apply", json!({ "ids": ids, "text": "DATA[0..7]" }));
    assert!(labels(&engine).iter().all(|(_, text)| text == "DATA[0..7]"));
    let listed = engine.query("schematic.bus_migrations", &json!({})).unwrap();
    assert!(listed["migrations"].as_array().unwrap().is_empty(), "labels of one text need no migration");
    let wire_label = [label("label", "NET", (30.48, 25.4), 0, A), label("label", "OTHER", (60.96, 25.4), 0, B)];
    let engine = self::engine("bus-migration-nets", "", &[bus((25.4, 25.4), (76.2, 25.4), C), wire_label[0].clone(), wire_label[1].clone()]);
    assert!(engine.query("schematic.bus_migrations", &json!({})).unwrap()["migrations"].as_array().unwrap().is_empty(), "labels that are not vector bus labels do not count");
}

fn sync_texts(engine: &Engine) -> (Vec<String>, Vec<String>, Vec<String>) {
    let result = engine.query("sheet.pin_sync", &json!({ "id": A })).unwrap();
    let texts = |key: &str| result[key].as_array().unwrap().iter().map(|entry| entry["text"].as_str().unwrap().to_string()).collect();
    (texts("matched"), texts("labels"), texts("pins"))
}

#[test]
fn increment_steps_the_primary_or_secondary_part_of_labels_of_one_kind() {
    let mut engine = engine("increment", "", &[label("label", "A12", (25.4, 25.4), 0, A), label("label", "D9", (50.8, 25.4), 0, B), label("global_label", "G1", (76.2, 25.4), 0, C)]);
    run(&mut engine, "text.increment", json!({ "ids": [A, B] }));
    run(&mut engine, "text.increment", json!({ "ids": [A], "part": "secondary", "delta": -1 }));
    assert!(engine.apply_batch(&[Call { command: "text.increment".to_string(), args: json!({ "ids": [A, C] }) }]).is_err());
    let texts: Vec<String> = labels(&engine).into_iter().map(|(_, text)| text).collect();
    assert_eq!(texts, ["A13", "D10", "G1"]);
}

fn references(engine: &Engine) -> Vec<String> {
    let design = engine.design();
    let doc = design.documents()[0];
    design
        .screen(doc)
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Symbol(symbol) => Some(super::sch_create::shown_reference(design, doc, symbol)),
            _ => None,
        })
        .collect()
}

#[test]
fn increment_annotations_moves_each_reference_of_the_prefix_at_or_above_the_first() {
    let symbols = [(A, "R1"), (B, "R3"), (C, "R5"), (D, "C3")];
    let items: Vec<String> = symbols.iter().enumerate().map(|(i, (id, reference))| symbol("R", id, reference, 1, (25.4 * (i + 1) as f64, 25.4), &[])).collect();
    let mut engine = engine("increment-annotations", &resistor_lib(), &items);
    run(&mut engine, "annotation.increment", json!({ "first": "R3", "increment": 2, "document": "t.kicad_sch" }));
    assert_eq!(references(&engine), ["R1", "R5", "R7", "C3"]);
    run(&mut engine, "annotation.increment", json!({ "first": "R5", "all_sheets": true }));
    assert_eq!(references(&engine), ["R1", "R6", "R8", "C3"]);
    assert!(engine.apply_batch(&[Call { command: "annotation.increment".to_string(), args: json!({ "first": "R", "document": "t.kicad_sch" }) }]).is_err());
}
