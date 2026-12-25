// Port of KiCad 10.0.8 qa/tests/eeschema/sch_io/geda/test_geda_sch_import.cpp.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use crate::import::eagle::sch_io_eagle::page_size_iu;
use crate::sch::field::FieldId;
use crate::sch::items::LineLayer;
use crate::sch::label::LabelKind;
use crate::sch::lib_symbol::{LibItem, PinOrientation, PowerKind};
use crate::sch::screen::{SchItem, Screen};
use crate::sch::symbol::Symbol;

use super::sch::can_read_schematic_file;
use super::sch_post::content_bbox;
use super::sch_symbols::builtin_symbols;
use super::{load_schematic_file, LoadedGeda};

fn data_path(relative: &str) -> PathBuf {
    let reference = std::env::var("KELVIN_REF").expect("KELVIN_REF names the reference directory");
    Path::new(&reference).join("kicad/qa/data/eeschema").join(relative.trim_start_matches('/'))
}

fn load(relative: &str) -> LoadedGeda {
    load_with(relative, BTreeMap::new())
}

fn load_with(relative: &str, properties: BTreeMap<String, String>) -> LoadedGeda {
    load_schematic_file(&data_path(relative), "", properties).unwrap_or_else(|error| panic!("loading {relative}: {}", error.0))
}

fn root(loaded: &LoadedGeda) -> &Screen {
    &loaded.schematic.screens[0].screen
}

fn symbols(screen: &Screen) -> Vec<&Symbol> {
    screen
        .items
        .iter()
        .filter_map(|item| if let SchItem::Symbol(symbol) = item { Some(symbol) } else { None })
        .collect()
}

fn field_text(symbol: &Symbol, id: FieldId) -> String {
    symbol.fields.iter().find(|field| field.id == id).map(|field| field.text.text.clone()).unwrap_or_default()
}

fn reference(symbol: &Symbol) -> String {
    field_text(symbol, FieldId::Reference)
}

fn field_visible(symbol: &Symbol, id: FieldId) -> bool {
    symbol.fields.iter().find(|field| field.id == id).is_some_and(|field| field.text.visible)
}

fn lib_pin_count(screen: &Screen, symbol: &Symbol) -> usize {
    screen.lib_symbols[&symbol.sch_symbol_library_name()]
        .items
        .iter()
        .filter(|item| {
            matches!(item, LibItem::Pin(pin)
                if (pin.unit == 0 || pin.unit == symbol.unit) && (pin.body_style == 0 || pin.body_style == symbol.body_style))
        })
        .count()
}

fn lib_pin_numbers(screen: &Screen, symbol: &Symbol) -> BTreeSet<String> {
    screen.lib_symbols[&symbol.sch_symbol_library_name()]
        .items
        .iter()
        .filter_map(|item| if let LibItem::Pin(pin) = item { Some(pin.number.clone()) } else { None })
        .collect()
}

fn count_lines(screen: &Screen, layer: LineLayer) -> usize {
    screen.items.iter().filter(|item| matches!(item, SchItem::Line(line) if line.layer == layer)).count()
}

fn count_symbols(screen: &Screen) -> usize {
    symbols(screen).len()
}

fn texts(screen: &Screen) -> Vec<&crate::sch::text::Text> {
    screen.items.iter().filter_map(|item| if let SchItem::Text(text) = item { Some(text) } else { None }).collect()
}

fn global_labels(screen: &Screen) -> Vec<&crate::sch::label::Label> {
    screen
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Global => Some(label),
            _ => None,
        })
        .collect()
}

fn count_where(screen: &Screen, predicate: impl Fn(&SchItem) -> bool) -> usize {
    screen.items.iter().filter(|item| predicate(item)).count()
}

fn symbol_with_reference<'a>(screen: &'a Screen, name: &str) -> Option<&'a Symbol> {
    symbols(screen).into_iter().find(|symbol| reference(symbol) == name)
}

#[test]
fn geda_can_read() {
    let cases: &[(&str, fn())] = &[
        ("can_read_schematic_file_accepts_a_geda_file", || {
    assert!(can_read_schematic_file(&data_path("/io/geda/minimal_test.sch")));
}),
        ("rejects_non_sch_extension", || {
    assert!(!can_read_schematic_file(&data_path("/io/geda/minimal_test.txt")));
}),
        ("rejects_non_geda_sch_files", || {
    assert!(!can_read_schematic_file(&data_path("/io/geda/legacy_kicad.sch")));
    assert!(!can_read_schematic_file(&data_path("/io/geda/random.sch")));
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn geda_minimal() {
    let cases: &[(&str, fn())] = &[
        ("minimal_schematic_load", || {
    let loaded = load("/io/geda/minimal_test.sch");
    assert_eq!(count_symbols(root(&loaded)), 2);
}),
        ("minimal_schematic_symbol_attributes", || {
    let loaded = load("/io/geda/minimal_test.sch");
    let screen = root(&loaded);
    let r1 = symbol_with_reference(screen, "R1").expect("R1 symbol not found");
    assert_eq!(field_text(r1, FieldId::Value), "10k");
    let c1 = symbol_with_reference(screen, "C1").expect("C1 symbol not found");
    assert_eq!(field_text(c1, FieldId::Value), "100nF");
}),
        ("minimal_schematic_wires", || {
    let loaded = load("/io/geda/minimal_test.sch");
    assert_eq!(count_lines(root(&loaded), LineLayer::Wire), 4);
}),
        ("minimal_schematic_net_labels", || {
    let loaded = load("/io/geda/minimal_test.sch");
    let names: Vec<String> = root(&loaded)
        .items
        .iter()
        .filter_map(|item| match item {
            SchItem::Label(label) if label.kind == LabelKind::Local => Some(label.text.text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(names.len(), 3);
    for expected in ["INPUT", "MID", "GND"] {
        assert!(names.iter().any(|name| name == expected), "{expected} label not found");
    }
}),
        ("minimal_schematic_junctions", || {
    let loaded = load("/io/geda/minimal_test.sch");
    assert_eq!(count_where(root(&loaded), |item| matches!(item, SchItem::Junction(_))), 0);
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn geda_ayab() {
    let cases: &[(&str, fn())] = &[
        ("ayab_schematic_load", || {
    let loaded = load("/io/geda/ayab/ayab_rs.sch");
    let screen = root(&loaded);
    assert_eq!(count_symbols(screen), 127);
    assert_eq!(count_lines(screen, LineLayer::Wire), 355);
}),
        ("ayab_symbol_attributes", || {
    let loaded = load("/io/geda/ayab/ayab_rs.sch");
    let screen = root(&loaded);
    let expected: BTreeMap<&str, &str> = BTreeMap::from([
        ("U1", "METROMINI"),
        ("U4", ""),
        ("U2", ""),
        ("R1", "5k"),
        ("R2", "62"),
        ("R3", "320"),
        ("C1", "1 uF"),
        ("C2", "0.1 uF"),
        ("C3", "22 uF 16V"),
        ("D1", ""),
        ("L1", "AT-1224-TWT-5V-2-R"),
        ("Q1", ""),
        ("S1", ""),
        ("RN1", "1k"),
        ("J1", ""),
    ]);
    let mut found = BTreeSet::new();
    for symbol in symbols(screen) {
        let name = reference(symbol);
        if let Some(value) = expected.get(name.as_str()) {
            found.insert(name.clone());
            if !value.is_empty() {
                assert_eq!(field_text(symbol, FieldId::Value), *value, "{name} value mismatch");
            }
        }
    }
    for name in expected.keys() {
        assert!(found.contains(*name), "{name} symbol not found");
    }
}),
        ("ayab_footprint_attributes", || {
    let loaded = load("/io/geda/ayab/ayab_rs.sch");
    let screen = root(&loaded);
    let expected = BTreeMap::from([
        ("U1", "MetroMini"),
        ("R1", "0805_reflow_solder_2"),
        ("C2", "0603_reflow_solder"),
        ("D1", "DO214AA_HSMB"),
        ("S1", "TYCO_FSMJSM"),
        ("L1", "buzzer.fp"),
        ("Q1", "SOT23_3"),
        ("RN1", "ResArray_1206x4_YC164"),
    ]);
    for symbol in symbols(screen) {
        if let Some(footprint) = expected.get(reference(symbol).as_str()) {
            assert_eq!(field_text(symbol, FieldId::Footprint), *footprint, "{} footprint mismatch", reference(symbol));
        }
    }
}),
        ("ayab_custom_symbols_loaded", || {
    let loaded = load("/io/geda/ayab/ayab_rs.sch");
    let screen = root(&loaded);
    let expected = BTreeMap::from([("U1", 28), ("D3", 2), ("D1", 2), ("S1", 4), ("Q1", 3), ("J1", 3)]);
    for symbol in symbols(screen) {
        if let Some(count) = expected.get(reference(symbol).as_str()) {
            assert_eq!(lib_pin_count(screen, symbol), *count, "{} pin count mismatch", reference(symbol));
        }
    }
}),
        ("ayab_stdlib_symbols_loaded", || {
    let loaded = load("/io/geda/ayab/ayab_rs.sch");
    let screen = root(&loaded);
    let expected = BTreeMap::from([("R1", 2), ("C1", 2), ("C3", 2)]);
    for symbol in symbols(screen) {
        if let Some(count) = expected.get(reference(symbol).as_str()) {
            assert_eq!(lib_pin_count(screen, symbol), *count, "{} pin count mismatch", reference(symbol));
        }
    }
}),
        ("ayab_global_labels_from_net_attributes", || {
    let loaded = load("/io/geda/ayab/ayab_rs.sch");
    let found: BTreeSet<String> = global_labels(root(&loaded)).iter().map(|label| label.text.text.clone()).collect();
    for net in ["5V", "GND", "SDA", "SCL", "RST", "BUZZ", "D5", "D6", "AREF", "ENCA", "ENCB", "ENCC", "EOLR", "EOLL"] {
        assert!(found.contains(net), "Global label for net '{net}' not found");
    }
}),
        ("ayab_global_label_counts", || {
    let loaded = load("/io/geda/ayab/ayab_rs.sch");
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for label in global_labels(root(&loaded)) {
        *counts.entry(label.text.text.clone()).or_default() += 1;
    }
    assert_eq!(counts["5V"], 7);
    assert_eq!(counts["SCL"], 5);
    assert_eq!(counts["SDA"], 5);
    assert_eq!(counts["BUZZ"], 2);
    assert_eq!(counts["RST"], 2);
    assert_eq!(counts["GND"], 1);
}),
        ("ayab_power_symbols", || {
    let loaded = load("/io/geda/ayab/ayab_rs.sch");
    let screen = root(&loaded);
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut total = 0;
    for symbol in symbols(screen) {
        let lib = &screen.lib_symbols[&symbol.sch_symbol_library_name()];
        if lib.power == PowerKind::Normal {
            continue;
        }
        total += 1;
        *counts.entry(field_text(symbol, FieldId::Value)).or_default() += 1;
        assert!(reference(symbol).starts_with("#PWR"), "Power symbol ref should start with #PWR, got: {}", reference(symbol));
        assert!(!field_visible(symbol, FieldId::Reference));
        assert!(field_visible(symbol, FieldId::Value));
    }
    assert_eq!(total, 28);
    assert_eq!(counts["GND"], 17);
    assert_eq!(counts["5V"], 7);
    assert_eq!(counts["9V"], 4);
}),
        ("ayab_all_refdes_unique", || {
    let loaded = load("/io/geda/ayab/ayab_rs.sch");
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for symbol in symbols(root(&loaded)) {
        let name = reference(symbol);
        if !name.is_empty() {
            *counts.entry(name).or_default() += 1;
        }
    }
    for (name, count) in counts {
        assert_eq!(count, 1, "Refdes '{name}' appears {count} times (expected 1)");
    }
}),
        ("ayab_text_annotations", || {
    let loaded = load("/io/geda/ayab/ayab_rs.sch");
    let all = texts(root(&loaded));
    assert_eq!(all.len(), 13);
    assert!(all.iter().any(|text| text.text.text.contains("AYAB Interface")));
    assert!(all.iter().any(|text| text.text.text.contains("Windell")));
}),
        ("ayab_total_global_label_count", || {
    let loaded = load("/io/geda/ayab/ayab_rs.sch");
    assert_eq!(global_labels(root(&loaded)).len(), 45);
}),
        ("ayab_no_connects_created", || {
    let loaded = load("/io/geda/ayab/ayab_rs.sch");
    assert_eq!(count_where(root(&loaded), |item| matches!(item, SchItem::NoConnect(_))), 5);
}),
        ("ayab_description_field_visibility", || {
    let loaded = load("/io/geda/ayab/ayab_rs.sch");
    let d3 = symbol_with_reference(root(&loaded), "D3").expect("D3 symbol not found");
    assert_eq!(field_text(d3, FieldId::Description), "9V Power");
    assert!(field_visible(d3, FieldId::Description));
}),
        ("ayab_bus_layer_fixed", || {
    let loaded = load("/io/geda/ayab/ayab_rs.sch");
    assert_eq!(count_lines(root(&loaded), LineLayer::Notes), 0);
}),
        ("page_size_and_content_placement", || {
    let loaded = load("/io/geda/ayab/ayab_rs.sch");
    let screen = root(&loaded);
    let page = page_size_iu(screen);
    let width_mils = f64::from(page.x) / 254.0;
    let height_mils = f64::from(page.y) / 254.0;
    assert!(width_mils < 40000.0 && height_mils < 30000.0);
    assert!(width_mils > 20000.0 && height_mils > 15000.0);
    let bbox = content_bbox(screen);
    assert!(bbox.width() > 0 && bbox.height() > 0);
    let margin = 500 * 254;
    assert!(i64::from(bbox.origin().x) >= -i64::from(margin));
    assert!(i64::from(bbox.origin().y) >= -i64::from(margin));
    assert!(i64::from(bbox.end().x) <= i64::from(page.x) + i64::from(margin));
    assert!(i64::from(bbox.end().y) <= i64::from(page.y) + i64::from(margin));
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn project_symbol_overrides_system() {
    let loaded = load("/io/geda/priority_test/priority_test.sch");
    let screen = root(&loaded);
    let symbol = *symbols(screen).first().expect("Symbol not found");
    assert_eq!(lib_pin_count(screen, symbol), 3);
}

#[test]
fn comment_lines_ignored() {
    let loaded = load("/io/geda/comments_test.sch");
    let screen = root(&loaded);
    assert_eq!(count_symbols(screen), 1);
    assert_eq!(count_lines(screen, LineLayer::Wire), 1);
}

#[test]
fn old_format_graphics_parse() {
    let loaded = load("/io/geda/old_format_test.sch");
    let screen = root(&loaded);
    assert_eq!(count_lines(screen, LineLayer::Notes), 1);
    assert_eq!(count_lines(screen, LineLayer::Wire), 1);
    assert_eq!(count_where(screen, |item| matches!(item, SchItem::Shape(_))), 3);
}

#[test]
fn old_format_bus_pin_parse() {
    let loaded = load("/io/geda/old_bus_pin_test.sch");
    let screen = root(&loaded);
    assert_eq!(count_lines(screen, LineLayer::Bus), 1);
    assert_eq!(count_lines(screen, LineLayer::Wire), 2);
}

#[test]
fn geda_old_format_text() {
    let cases: &[(&str, fn())] = &[
        ("old_format_text_parse", || {
    let loaded = load("/io/geda/old_text_test.sch");
    let all = texts(root(&loaded));
    assert_eq!(all.len(), 1);
    assert!(all.iter().any(|text| text.text.text == "Hello World"));
}),
        ("very_old_format_text_parse", || {
    let loaded = load("/io/geda/very_old_text_test.sch");
    let all = texts(root(&loaded));
    assert_eq!(all.len(), 1);
    assert!(all.iter().any(|text| text.text.text == "Old Text"));
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn bus_layer_correct() {
    let loaded = load("/io/geda/bus_test.sch");
    let screen = root(&loaded);
    assert_eq!(count_lines(screen, LineLayer::Bus), 2);
    assert_eq!(count_lines(screen, LineLayer::Wire), 1);
    assert_eq!(count_lines(screen, LineLayer::Notes), 0);
}

#[test]
fn no_connect_from_nc_symbol() {
    let loaded = load("/io/geda/graphical_test.sch");
    let screen = root(&loaded);
    assert_eq!(count_symbols(screen), 1);
    assert_eq!(count_where(screen, |item| matches!(item, SchItem::NoConnect(_))), 1);
}

#[test]
fn documentation_to_datasheet() {
    let loaded = load("/io/geda/documentation_test.sch");
    let found = symbols(root(&loaded)).iter().any(|symbol| field_text(symbol, FieldId::Datasheet) == "http://www.example.com/datasheet.pdf");
    assert!(found, "DATASHEET field with documentation URL not found");
}

#[test]
fn text_overbar_conversion() {
    let loaded = load("/io/geda/overbar_test.sch");
    let contents: Vec<String> = texts(root(&loaded)).iter().map(|text| text.text.text.clone()).collect();
    assert!(contents.len() >= 6);
    for expected in ["~{ACTIVE}", "DATA~{LOW}", "ACTIVE ~{HIGH}", "\\backslash", "No overbar here", "~{CS} and ~{WR}"] {
        assert!(contents.iter().any(|text| text == expected), "{expected} not found in {contents:?}");
    }
}

#[test]
fn bezier_curve_subdivision() {
    let loaded = load("/io/geda/bezier_test.sch");
    let screen = root(&loaded);
    let beziers = count_where(screen, |item| matches!(item, SchItem::Shape(shape) if shape.kind == crate::sch::shape::ShapeKind::Bezier));
    let lines = count_where(screen, |item| matches!(item, SchItem::Line(_)));
    assert_eq!(beziers, 2);
    assert_eq!(lines, 1);
}

#[test]
fn embedded_picture_import() {
    let loaded = load("/io/geda/picture_test.sch");
    assert_eq!(count_where(root(&loaded), |item| matches!(item, SchItem::Bitmap(_))), 1);
}

#[test]
fn text_size_scaling() {
    let loaded = load("/io/geda/text_size_test.sch");
    let all = texts(root(&loaded));
    assert!(all.len() >= 2);
    assert!(all.iter().any(|text| text.text.size.y == 10 * 10 * 254), "Expected text with size=10 (25400 IU)");
    assert!(all.iter().any(|text| text.text.size.y == 20 * 10 * 254), "Expected text with size=20 (50800 IU)");
}

#[test]
fn text_angle_normalization() {
    let loaded = load("/io/geda/text_angle_test.sch");
    let angles: BTreeSet<i32> = texts(root(&loaded)).iter().map(|text| (text.text.angle * 10.0).round() as i32).collect();
    assert!(angles.contains(&900));
    assert!(angles.contains(&0));
    assert!(angles.contains(&1800));
}

#[test]
fn relative_path_commands() {
    let loaded = load("/io/geda/relative_path_test.sch");
    let mut line_count = 0;
    for item in &root(&loaded).items {
        if let SchItem::Line(line) = item && line.layer == LineLayer::Notes {
            line_count += 1;
            assert_eq!((line.end.x - line.start.x).abs(), 500 * 254);
        }
    }
    assert_eq!(line_count, 2);
}

#[test]
fn embedded_prefix_stripped() {
    let loaded = load("/io/geda/embedded_prefix_test.sch");
    let screen = root(&loaded);
    let all = symbols(screen);
    for symbol in &all {
        assert!(!symbol.lib_id.item_name.starts_with("EMBEDDED"), "Symbol name should not have EMBEDDED prefix: {}", symbol.lib_id.item_name);
    }
    assert_eq!(all.len(), 1);
}

#[test]
fn geda_library_discovery() {
    let cases: &[(&str, fn())] = &[
        ("lepton_conf_library_discovery", || {
    let loaded = load("/io/geda/lepton_conf_test.sch");
    let screen = root(&loaded);
    let r1 = symbol_with_reference(screen, "R1").expect("R1 symbol not found");
    assert_eq!(lib_pin_count(screen, r1), 2);
    assert_eq!(field_text(r1, FieldId::Value), "4.7k");
}),
        ("gschemrc_library_discovery", || {
    let loaded = load("/io/geda/gschemrc_test.sch");
    let screen = root(&loaded);
    let r1 = symbol_with_reference(screen, "R1").expect("R1 symbol not found");
    assert_eq!(lib_pin_count(screen, r1), 2);
}),
        ("properties_search_paths", || {
    let extra = data_path("/io/geda/extra-syms");
    let properties = BTreeMap::from([("sym_search_paths".to_string(), extra.to_string_lossy().into_owned())]);
    let loaded = load_with("/io/geda/props_test.sch", properties);
    let screen = root(&loaded);
    let symbol = *symbols(screen).first().expect("Symbol not found");
    assert_eq!(lib_pin_count(screen, symbol), 2);
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn bus_ripper_creation() {
    let loaded = load("/io/geda/bus_ripper_test.sch");
    let screen = root(&loaded);
    let mut entries = 0;
    for item in &screen.items {
        if let SchItem::BusEntry(entry) = item {
            entries += 1;
            assert!(entry.size.x < 0, "Bus entry x-size should be negative (wire goes left)");
        }
    }
    assert_eq!(count_lines(screen, LineLayer::Bus), 1);
    assert_eq!(count_lines(screen, LineLayer::Wire), 2);
    assert_eq!(entries, 2);
}

#[test]
fn symversion_mismatch_warning() {
    let loaded = load("/io/geda/symversion_test.sch");
    let messages = loaded.reports.join("\n");
    assert!(messages.contains("version mismatch"), "Expected symversion mismatch warning in reporter output, got: {messages}");
    assert!(messages.contains("R1"), "Expected R1 reference in warning message, got: {messages}");
}

#[test]
fn fuzzy_match_suggestion() {
    let loaded = load("/io/geda/fuzzy_match_test.sch");
    let messages = loaded.reports.join("\n");
    assert!(messages.contains("Did you mean"), "Expected fuzzy match suggestion in reporter output, got: {messages}");
    assert!(messages.contains("resistor-1.sym"), "Expected 'resistor-1.sym' as suggestion, got: {messages}");
}

#[test]
fn hierarchical_sheet_creation() {
    let loaded = load("/io/geda/hierarchy_test.sch");
    let schematic = &loaded.schematic;
    let screen = root(&loaded);
    let mut sheet_count = 0;
    let mut found_s1 = false;
    for sheet in screen.sheets() {
        sheet_count += 1;
        let name = sheet.field(FieldId::SheetName).map(|field| field.text.text.clone()).unwrap_or_default();
        if name == "S1" {
            found_s1 = true;
            assert_eq!(sheet.file_name(), "hierarchy_sub.sch");
            let child = schematic.sheet_screens[0][0];
            let sub_wires = count_lines(&schematic.screens[child].screen, LineLayer::Wire);
            assert!(sub_wires > 0, "Sub-schematic should contain wires");
        }
    }
    assert_eq!(sheet_count, 1);
    assert!(found_s1, "Sheet S1 not found");
    assert_eq!(count_lines(screen, LineLayer::Wire), 1);
}

#[test]
fn multi_slot_pin_remapping() {
    let loaded = load("/io/geda/multislot_test.sch");
    let screen = root(&loaded);
    let mut all = symbols(screen);
    assert_eq!(all.len(), 2);
    all.sort_by_key(|symbol| symbol.position.x);
    let slot1 = lib_pin_numbers(screen, all[0]);
    for pin in ["1", "2", "3"] {
        assert!(slot1.contains(pin), "Slot 1 missing pin {pin}");
    }
    assert!(!slot1.contains("4"), "Slot 1 should not have pin 4");
    let slot2 = lib_pin_numbers(screen, all[1]);
    for pin in ["4", "5", "6"] {
        assert!(slot2.contains(pin), "Slot 2 missing pin {pin}");
    }
    assert!(!slot2.contains("1"), "Slot 2 should not have pin 1");
}

#[test]
fn graphical_attribute_exclusion() {
    let loaded = load("/io/geda/graphical_attr_test.sch");
    let screen = root(&loaded);
    let r1 = symbol_with_reference(screen, "R1").expect("R1 symbol not found");
    assert!(!r1.excluded_from_bom && !r1.excluded_from_board && !r1.excluded_from_sim);
    let r2 = symbol_with_reference(screen, "R2").expect("R2 symbol not found");
    assert!(r2.excluded_from_bom && r2.excluded_from_board && r2.excluded_from_sim);
}

#[test]
fn multi_page_schematic_import() {
    let page2 = data_path("/io/geda/multipage_page2.sch");
    let properties = BTreeMap::from([("additional_schematics".to_string(), page2.to_string_lossy().into_owned())]);
    let loaded = load_with("/io/geda/multipage_page1.sch", properties);
    let schematic = &loaded.schematic;
    let screen = root(&loaded);
    assert_eq!(count_lines(screen, LineLayer::Wire), 1);
    let sheets: Vec<_> = screen.sheets().collect();
    assert_eq!(sheets.len(), 1);
    let sub_sheet = sheets[0];
    assert_eq!(sub_sheet.name(), "Page 2");
    assert_eq!(sub_sheet.file_name(), "multipage_page2.sch");
    let child = schematic.sheet_screens[0][0];
    assert!(count_lines(&schematic.screens[child].screen, LineLayer::Wire) > 0, "Sub-sheet should contain wires from page 2");
}

#[test]
fn builtin_symbols_load() {
    let names = [
        "resistor-1.sym", "resistor-2.sym", "capacitor-1.sym", "capacitor-2.sym", "gnd-1.sym", "gnd-2.sym", "generic-power.sym",
        "input-1.sym", "output-1.sym", "nc-right-1.sym", "nc-left-1.sym", "terminal-1.sym", "vcc-1.sym", "vcc-2.sym", "vdd-1.sym",
        "vss-1.sym", "vee-1.sym", "5V-plus-1.sym", "3.3V-plus-1.sym", "12V-plus-1.sym", "diode-1.sym", "zener-1.sym",
        "schottky-1.sym", "led-1.sym", "npn-1.sym", "pnp-1.sym", "nmos-1.sym", "pmos-1.sym", "opamp-1.sym", "inductor-1.sym",
        "7400-1.sym", "7402-1.sym", "7404-1.sym", "7408-1.sym", "7432-1.sym", "7486-1.sym", "busripper-1.sym", "busripper-2.sym",
        "title-B.sym",
    ];
    let builtins: BTreeMap<&str, &str> = builtin_symbols().collect();
    for name in names {
        let content = builtins.get(name).unwrap_or_else(|| panic!("Builtin symbol should exist: {name}"));
        assert!(content.starts_with("v "), "Builtin symbol should start with version line: {name}");
    }
    assert!(builtins.len() >= names.len());
}

#[test]
fn t_junction_detection() {
    let loaded = load("/io/geda/tjunction_test.sch");
    assert_eq!(count_where(root(&loaded), |item| matches!(item, SchItem::Junction(_))), 2);
}

#[test]
fn pin_orientation_correct() {
    let loaded = load("/io/geda/minimal_test.sch");
    let screen = root(&loaded);
    let r1 = symbol_with_reference(screen, "R1").expect("R1 symbol not found");
    let lib = &screen.lib_symbols[&r1.sch_symbol_library_name()];
    let orientations: Vec<PinOrientation> =
        lib.items.iter().filter_map(|item| if let LibItem::Pin(pin) = item { Some(pin.orientation) } else { None }).collect();
    assert!(orientations.len() >= 2);
    assert!(
        orientations.contains(&PinOrientation::Right) && orientations.contains(&PinOrientation::Left),
        "Resistor should have both PIN_RIGHT and PIN_LEFT pins"
    );
}

#[test]
fn power_detection_with_project_override() {
    let loaded = load("/io/geda/power_override_test/power_override_test.sch");
    let screen = root(&loaded);
    let mut found = false;
    for symbol in symbols(screen) {
        let lib = &screen.lib_symbols[&symbol.sch_symbol_library_name()];
        if lib.power == PowerKind::Global {
            found = true;
            assert_eq!(field_text(symbol, FieldId::Value), "GND");
            assert!(!field_visible(symbol, FieldId::Reference));
        }
    }
    assert!(found, "gnd-1.sym without net= attribute should still be detected as power symbol when builtin has net=GND:1");
}

