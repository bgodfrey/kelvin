// Port of KiCad 10.0.8 qa/tests/eeschema/test_sch_symbol.cpp (VariantSpecificFieldDereferencing), and cases for the
// cross references of SCHEMATIC::ResolveCrossReference (eeschema/schematic.cpp), the pin functions of
// SCH_SYMBOL::ResolveTextVar (eeschema/sch_symbol.cpp) and the attribute tokens of symbols, sheets and directive
// labels and the template field names, which no corpus text uses.

use crate::geom::V2;
use crate::kiid::Kiid;
use crate::sch::items::RuleArea;
use crate::sch::label::{Label, LabelKind};
use crate::sch::screen::SchItem;
use crate::sch::shape::{Shape, ShapeKind};
use crate::sch::symbol::{Symbol, Variant};

use super::PlotContext;
use super::text_vars_tests::session;

fn cross_reference(ctx: &PlotContext, text: &str) -> String {
    let mut token = text.to_string();
    assert!(ctx.resolve_cross_reference(&mut token, 0), "{text} resolves");
    token
}

fn symbol_token(ctx: &PlotContext, symbol: &Symbol, token: &str) -> String {
    let mut token = token.to_string();
    assert!(ctx.resolve_symbol_token(symbol, &mut token, 0));
    token
}

fn placed<'s>(ctx: &'s PlotContext, reference: &str, unit: i32) -> &'s Symbol {
    ctx.symbols()
        .find(|symbol| ctx.symbol_ref(symbol, false) == reference && ctx.symbol_unit(symbol) == unit)
        .unwrap_or_else(|| panic!("{reference} unit {unit} is placed"))
}

#[test]
fn variant_specific_field_dereferencing() {
    let mut session = session("variant_test/variant_test.kicad_sch");
    let root = session.schematic.hierarchy[0].path.clone();
    let screen = session.schematic.hierarchy[0].screen;
    let symbol = session.schematic.screens[screen].screen.items.iter_mut().find_map(|item| match item {
        SchItem::Symbol(symbol) => Some(symbol),
        _ => None,
    });
    let instance = symbol.and_then(|symbol| symbol.instances.iter_mut().find(|instance| instance.path == root)).expect("R1 on the root");
    let mut variant = Variant { name: "MilitaryGrade".to_string(), ..Variant::default() };
    variant.fields.insert("Value".to_string(), "1K-MIL".to_string());
    instance.variants.insert("MilitaryGrade".to_string(), variant);
    let ctx = session.context(0);
    assert_eq!(cross_reference(&ctx, "R1:VALUE:MilitaryGrade"), "1K-MIL");
    assert_eq!(cross_reference(&ctx, "R1:VALUE"), "1K");
    assert_eq!(cross_reference(&ctx, "R1:VALUE:NonExistentVariant"), "1K");
    let symbol = placed(&ctx, "R1", 1);
    let mut token = "VALUE".to_string();
    assert!(ctx.resolve_symbol_token_in_variant(symbol, &mut token, "MilitaryGrade", 0));
    assert_eq!(token, "1K-MIL");
    let mut token = "VALUE".to_string();
    assert!(ctx.resolve_symbol_token_in_variant(symbol, &mut token, "", 0));
    assert_eq!(token, "1K");
}

#[test]
fn cross_references_name_a_symbol_by_identifier_or_reference() {
    let session = session("variant_test/variant_test.kicad_sch");
    let ctx = session.context(0);
    let symbol = placed(&ctx, "R1", 1);
    let root: Vec<String> = ctx.sheet().path.0.iter().map(|uuid| uuid.to_string()).collect();
    assert_eq!(cross_reference(&ctx, &format!("{}:VALUE", symbol.uuid)), "1K");
    assert_eq!(cross_reference(&ctx, &format!("/{}/{}:REFERENCE", root.join("/"), symbol.uuid)), "R1");
    assert_eq!(cross_reference(&ctx, "R9:VALUE"), "<Unresolved: R9>");
    assert_eq!(cross_reference(&ctx, "R1:NO_SUCH_FIELD"), "<Unresolved: R1:NO_SUCH_FIELD>");
    let pin = symbol.pins[0].uuid;
    assert_eq!(cross_reference(&ctx, &format!("{pin}:VALUE")), format!("<Unknown reference: {pin}>"));
    assert_eq!(ctx.text_shown_text("${R1:VALUE} and ${R1:REFERENCE}", None), "1K and R1");
}

#[test]
fn pin_functions_name_the_pins_and_their_nets_across_units() {
    let session = session("netlists/test_multiunit_reannotate/test_multiunit_reannotate.kicad_sch");
    let ctx = session.context(0);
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
        assert_eq!(symbol_token(&ctx, placed(&ctx, reference, unit), token), expected, "{reference} unit {unit}: {token}");
    }
}

#[test]
fn pin_functions_show_the_alternate_and_list_the_others() {
    let session = session("issue22286/bugtest.kicad_sch");
    let ctx = session.context(0);
    let j1 = placed(&ctx, "J1", 1);
    assert_eq!(symbol_token(&ctx, j1, "PIN_NAME(1)"), "1.pow");
    assert_eq!(symbol_token(&ctx, j1, "PIN_BASE_NAME(1)"), "1");
    assert_eq!(
        symbol_token(&ctx, j1, "PIN_ALT_LIST(1)"),
        "1.bidir, 1.free, 1.in, 1.oc, 1.oe, 1.out, 1.pas, 1.pow, 1.sup, 1.tristate, 1.unspec"
    );
}

fn mm(value: i32) -> i32 {
    value * 10_000
}

fn rule_area(corners: [(i32, i32); 4]) -> SchItem {
    let mut polyline = Shape::new(ShapeKind::Poly, Kiid::random());
    polyline.points = corners.iter().map(|&(x, y)| V2::new(mm(x), mm(y))).collect();
    SchItem::RuleArea(RuleArea { polyline, excluded_from_sim: false, excluded_from_bom: true, excluded_from_board: false, dnp: true })
}

fn directive_label(at: (i32, i32)) -> Label {
    let mut label = Label::new(LabelKind::Directive);
    label.uuid = Kiid::random();
    label.text.pos = V2::new(mm(at.0), mm(at.1));
    label
}

fn attribute_texts(area: [(i32, i32); 4], label_at: (i32, i32)) -> Vec<String> {
    let mut session = session("variant_test/variant_test.kicad_sch");
    let screen = session.schematic.hierarchy[0].screen;
    let label = directive_label(label_at);
    let items = &mut session.schematic.screens[screen].screen.items;
    items.push(rule_area(area));
    items.push(SchItem::Label(label.clone()));
    let ctx = session.context(0);
    let symbol = placed(&ctx, "R1", 1);
    let mut texts = Vec::new();
    for token in ["EXCLUDE_FROM_BOM", "EXCLUDE_FROM_SIM", "DNP"] {
        texts.push(symbol_token(&ctx, symbol, token));
        let mut label_token = token.to_string();
        assert!(ctx.resolve_label_token(&label, &mut label_token, 0));
        texts.push(label_token);
    }
    texts
}

#[test]
fn a_rule_area_gives_its_attributes_to_the_symbol_inside_and_to_its_directive_label() {
    let around = [(100, 75), (120, 75), (120, 100), (100, 100)];
    let away = [(10, 10), (30, 10), (30, 30), (10, 30)];
    let both = ["Excluded from BOM", "Excluded from BOM", "", "", "DNP", "DNP"];
    assert_eq!(attribute_texts(around, (110, 75)), both);
    assert_eq!(attribute_texts(away, (20, 10)), ["", "Excluded from BOM", "", "", "", "DNP"]);
    assert_eq!(attribute_texts(around, (110, 70)), ["Excluded from BOM", "", "", "", "DNP", ""]);
}
