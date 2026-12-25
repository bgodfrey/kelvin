// Port of KiCad 10.0.8 eeschema/schematic.cpp (ResolveCrossReference) and eeschema/sch_symbol.cpp (ResolveTextVar, the pin
// functions): cases for the connectivity resolver, the same cases and texts as sch/plot/xref_tests.rs.

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::design::Design;
use crate::sch::eeschema_helpers::{LoadedSchematic, load_schematic};
use crate::sch::netlist::Netlist;
use crate::sch::screen::SchItem;
use crate::sch::symbol::Symbol;

fn load(file: &str) -> LoadedSchematic {
    let reference = std::env::var("KELVIN_REF").expect("KELVIN_REF names the reference directory");
    let path: PathBuf = [reference.as_str(), "kicad/qa/data/eeschema", file].iter().collect();
    load_schematic(&path).expect("the test schematic loads")
}

fn placed<'a>(design: &Design<'a>, reference: &str, unit: i32) -> (usize, &'a Symbol) {
    design
        .screen(design.sheets[0].screen)
        .items
        .iter()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) if design.symbol_ref(design.sheets[0].screen, symbol, 0, false) == reference && design.unit_selection(symbol, 0) == unit => Some((design.sheets[0].screen, symbol)),
            _ => None,
        })
        .unwrap_or_else(|| panic!("{reference} unit {unit} is placed"))
}

fn cross_reference(design: &Design, text: &str) -> String {
    let mut token = text.to_string();
    assert!(design.resolve_cross_reference(&mut token, 0), "{text} resolves");
    token
}

fn symbol_token(design: &Design, reference: &str, unit: i32, token: &str) -> String {
    let (screen, symbol) = placed(design, reference, unit);
    let mut token = token.to_string();
    assert!(design.resolve_symbol_var(screen, symbol, 0, &mut token, 0), "{reference} {token}");
    token
}

#[test]
fn cross_references_name_a_symbol_by_identifier_or_reference() {
    let loaded = load("variant_test/variant_test.kicad_sch");
    let design = Design::new(&loaded.schematic, loaded.top_names.clone(), BTreeMap::new());
    let (_, symbol) = placed(&design, "R1", 1);
    let root: Vec<String> = design.sheets[0].path.0.iter().map(|uuid| uuid.to_string()).collect();
    assert_eq!(cross_reference(&design, &format!("{}:VALUE", symbol.uuid)), "1K");
    assert_eq!(cross_reference(&design, &format!("/{}/{}:REFERENCE", root.join("/"), symbol.uuid)), "R1");
    assert_eq!(cross_reference(&design, "R1:VALUE"), "1K");
    assert_eq!(cross_reference(&design, "R9:VALUE"), "<Unresolved: R9>");
    assert_eq!(cross_reference(&design, "R1:NO_SUCH_FIELD"), "<Unresolved: R1:NO_SUCH_FIELD>");
    let pin = symbol.pins[0].uuid;
    assert_eq!(cross_reference(&design, &format!("{pin}:VALUE")), format!("<Unknown reference: {pin}>"));
    assert_eq!(design.field_shown_text("${R1:VALUE} and ${R1:REFERENCE}", 0), "1K and R1");
}

#[test]
fn a_cross_reference_names_a_variant_of_the_field() {
    let mut loaded = load("variant_test/variant_test.kicad_sch");
    let root = loaded.schematic.hierarchy[0].path.clone();
    let screen = loaded.schematic.hierarchy[0].screen;
    let instance = loaded.schematic.screens[screen]
        .screen
        .items
        .iter_mut()
        .find_map(|item| match item {
            SchItem::Symbol(symbol) => symbol.instances.iter_mut().find(|instance| instance.path == root),
            _ => None,
        })
        .expect("R1 on the root");
    let mut variant = crate::sch::symbol::Variant { name: "MilitaryGrade".to_string(), ..Default::default() };
    variant.fields.insert("Value".to_string(), "1K-MIL".to_string());
    instance.variants.insert("MilitaryGrade".to_string(), variant);
    let design = Design::new(&loaded.schematic, loaded.top_names.clone(), BTreeMap::new());
    assert_eq!(cross_reference(&design, "R1:VALUE:MilitaryGrade"), "1K-MIL");
    assert_eq!(cross_reference(&design, "R1:VALUE"), "1K");
    assert_eq!(cross_reference(&design, "R1:VALUE:NonExistentVariant"), "1K");
}

#[test]
fn pin_functions_name_the_pins_and_their_nets_across_units() {
    let loaded = load("netlists/test_multiunit_reannotate/test_multiunit_reannotate.kicad_sch");
    let design = Design::new(&loaded.schematic, loaded.top_names.clone(), BTreeMap::new());
    let _netlist = Netlist::new(&loaded, &design);
    let cases = [
        ("U1", 1, "NET_NAME(3)", "unconnected-(U1A-+-Pad3)"),
        ("U1", 1, "SHORT_NET_NAME(3)", "NC"),
        ("U1", 1, "NET_CLASS(3)", "Default"),
        ("U1", 1, "NET_NAME(1)", "unconnected-(U1-Pad1)"),
        ("U1", 1, "PIN_NAME(2)", "-"),
        ("U1", 1, "PIN_BASE_NAME(2)", "-"),
        ("U1", 1, "PIN_ALT_LIST(2)", ""),
        ("U1", 1, "NET_NAME(5)", "unconnected-(U1B-+-Pad5)"),
        ("U1", 1, "PIN_NAME(6)", "_"),
        ("U1", 1, "PIN_BASE_NAME(8)", "V+"),
        ("U1", 1, "REFERENCE(5)", "U1B"),
        ("U1", 1, "SHORT_REFERENCE(5)", "U1"),
        ("U1", 1, "UNIT(8)", "C"),
        ("U1", 2, "REFERENCE(2)", "U1A"),
        ("U2", 1, "NET_NAME(5)", "<Unit B not placed>"),
        ("U2", 1, "PIN_NAME(5)", "<Unit B not placed>"),
        ("U2", 3, "NET_NAME(2)", "unconnected-(U2A---Pad2)"),
        ("U2", 1, "PIN_NAME(9)", "<Unresolved: pin 9>"),
        ("U2", 1, "UNIT(9)", "<Unresolved: pin 9>"),
    ];
    for (reference, unit, token, expected) in cases {
        assert_eq!(symbol_token(&design, reference, unit, token), expected, "{reference} unit {unit}: {token}");
    }
}
