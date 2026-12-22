// Port of KiCad 10.0.8 qa/tests/pcbnew/test_libeval_compiler.cpp (IntrospectedProperties, RenamedProperties).

use crate::libeval::compiler::Compiler;
use crate::libeval::drc_rule::DrcConstraintType;
use crate::libeval::units::PcbUnitResolver;
use crate::libeval::value::{Value, VarType};
use crate::libeval::vm::{Context, Ucode};

use super::super::connectivity::ConnectivityData;
use super::super::design_settings::BoardDesignSettings;
use super::super::layer::UNDEFINED_LAYER;
use super::super::net_settings::NetSettings;
use super::super::netclass::NetClass;
use super::item::ItemId;
use super::resolver::PcbUcode;
use super::{ExprBoard, PcbExpr, PcbExprEnv};

const BOARD: &str = r#"(kicad_pcb (version 20241229) (generator "pcbnew") (generator_version "9.0")
  (general (thickness 1.6))
  (paper "A4")
  (layers (0 "F.Cu" signal) (2 "B.Cu" signal) (25 "Edge.Cuts" user))
  (setup (pad_to_mask_clearance 0))
  (net 0 "")
  (net 1 "net1")
  (net 2 "net2")
  (segment (start 1 2) (end 3 4) (width 0.254) (layer "F.Cu") (net 1) (uuid "00000000-0000-0000-0000-00000000000a"))
  (segment (start 0 0) (end 1 0) (width 0.508) (layer "F.Cu") (net 2) (uuid "00000000-0000-0000-0000-00000000000b"))
)
"#;

enum Expect {
    Number(f64),
    Text(&'static str),
}

fn eval(board: &ExprBoard, expr: &str, a: Option<ItemId>, b: Option<ItemId>) -> Value {
    let mut compiler: Compiler<PcbExpr> = Compiler::new(Box::new(PcbUnitResolver));
    let mut ucode = Ucode::new(Box::new(PcbUcode::default()));
    let mut preflight = Context::new(PcbExprEnv::new(None, DrcConstraintType::Null as i32, UNDEFINED_LAYER));
    assert!(compiler.compile(expr, &mut ucode, &mut preflight), "{expr}: {}", compiler.error().message);
    let mut env = PcbExprEnv::new(Some(board), DrcConstraintType::Null as i32, UNDEFINED_LAYER);
    env.items = [a, b];
    let mut ctx = Context::new(env);
    let result = ucode.run(&mut ctx);
    let mut out = Value::undefined();
    out.set_from(&result);
    out
}

fn check(board: &ExprBoard, expr: &str, expected: Expect, a: Option<ItemId>, b: Option<ItemId>) {
    let result = eval(board, expr, a, b);
    match expected {
        Expect::Number(value) => {
            assert_eq!(result.var_type(), VarType::Numeric, "{expr}");
            assert_eq!(result.as_double(), value, "{expr}");
        }
        Expect::Text(text) => assert_eq!(result.as_string(), text, "{expr}"),
    }
}

fn with_board(test: impl FnOnce(&ExprBoard)) {
    with_board_text(BOARD, test);
}

fn with_board_text(text: &str, test: impl FnOnce(&ExprBoard)) {
    let mut board = crate::pcb::parse_board(text).expect("the test board parses");
    let connectivity = ConnectivityData::build(&mut board);
    let design = BoardDesignSettings::load(None, &board);
    let mut net_settings = NetSettings::default();
    for name in ["HV_LINE", "otherClass"] {
        net_settings.net_classes.insert(name.into(), NetClass::new(name, true));
    }
    net_settings.set_netclass_pattern_assignment("net1", "HV_LINE");
    net_settings.set_netclass_pattern_assignment("net2", "otherClass");
    let expr_board = ExprBoard::new(&board, &design, &net_settings, &connectivity);
    test(&expr_board);
}

#[test]
fn introspected_properties() {
    let (a, b) = (Some(ItemId::Track(0)), Some(ItemId::Track(1)));
    let cases = [
        ("A.type == 'Pad' && B.type == 'Pad' && (A.existsOnLayer('F.Cu'))", Expect::Number(0.0)),
        ("A.Width > B.Width", Expect::Number(0.0)),
        ("A.Width + B.Width", Expect::Number((254000 + 508000) as f64)),
        ("A.Netclass", Expect::Text("HV_LINE")),
        ("(A.Netclass == 'HV_LINE') && (B.netclass == 'otherClass') && (B.netclass != 'F.Cu')", Expect::Number(1.0)),
        ("A.Netclass + 1.0", Expect::Number(1.0)),
        ("A.hasNetclass('HV_LINE')", Expect::Number(1.0)),
        ("A.hasNetclass('HV_*')", Expect::Number(1.0)),
        ("A.type == 'Track' && B.type == 'Track' && A.layer == 'F.Cu'", Expect::Number(1.0)),
        ("(A.type == 'Track') && (B.type == 'Track') && (A.layer == 'F.Cu')", Expect::Number(1.0)),
        ("A.type == 'Via' && A.isMicroVia()", Expect::Number(0.0)),
    ];
    with_board(|board| {
        for (expr, expected) in cases {
            check(board, expr, expected, a, b);
        }
    });
}

#[test]
fn renamed_properties() {
    let a = Some(ItemId::Track(0));
    let cases = [
        "A.Origin_X == 1mm",
        "A.Origin_Y == 2mm",
        "A.Origin_X != A.End_X",
        "A.origin_y != A.End_Y",
        "A.Start_X == 1mm",
        "A.Start_Y == 2mm",
    ];
    with_board(|board| {
        for expr in cases {
            check(board, expr, Expect::Number(1.0), a, None);
        }
    });
}

#[test]
fn the_signatures_of_the_functions_name_exactly_the_registered_functions() {
    use super::functions::{SIGNATURES, get};
    let names: Vec<String> = SIGNATURES.iter().map(|signature| signature.split('(').next().unwrap().to_lowercase()).collect();
    for name in &names {
        assert!(get(name).is_some(), "{name}");
    }
    assert_eq!(names.len(), 28);
    assert!(SIGNATURES.contains(&"intersectsArea('x')"));
}

#[test]
fn the_rules_editor_lists_the_properties_that_it_does_not_hide_with_underscores_for_spaces() {
    let names = crate::properties::rules_editor_names();
    assert!(names.contains("Pad_Type") || names.contains("Type"), "{names:?}");
    assert!(!names.iter().any(|name| name.contains(' ')));
    assert!(!names.contains("Net_Class"), "the Net Class property is hidden from the rules editor");
}

#[test]
fn a_class_selector_that_grows_when_uppercased_is_a_reference_pattern() {
    let board = "(kicad_pcb (version 20241229) (generator \"pcbnew\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal)) (footprint \"T:P\" (layer \"F.Cu\") (uuid \"00000000-0000-0000-0000-0000000000f1\") (at 0 0) (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (uuid \"00000000-0000-0000-0000-0000000000f2\"))))";
    with_board_text(board, |board| {
        let pad = Some(ItemId::Pad { footprint: 0, pad: 0 });
        for selector in ["${cla\u{df}:}", "${CLA\u{df}:x}", "${class:}", "${CLASS:\u{e9}}"] {
            check(board, &format!("A.memberOfFootprint('{selector}')"), Expect::Number(0.0), pad, None);
        }
    });
}

#[test]
fn pins_a_bug_the_parent_of_an_item_is_its_footprint_reference_or_the_board() {
    let board = "(kicad_pcb (version 20241229) (generator \"pcbnew\") (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal)) (net 0 \"\") (footprint \"T:P\" (layer \"F.Cu\") (uuid \"00000000-0000-0000-0000-0000000000f1\") (at 0 0) (property \"Reference\" \"U3\" (at 0 0 0) (layer \"F.SilkS\") (uuid \"00000000-0000-0000-0000-0000000000f3\")) (pad \"1\" smd rect (at 0 0) (size 1 1) (layers \"F.Cu\") (uuid \"00000000-0000-0000-0000-0000000000f2\"))) (segment (start 1 2) (end 3 4) (width 0.254) (layer \"F.Cu\") (net 0) (uuid \"00000000-0000-0000-0000-00000000000a\")))";
    with_board_text(board, |board| {
        let (pad, track) = (Some(ItemId::Pad { footprint: 0, pad: 0 }), Some(ItemId::Track(0)));
        check(board, "A.Parent == 'U3'", Expect::Number(1.0), pad, track);
        check(board, "A.Parent == B.Parent", Expect::Number(1.0), pad, pad);
        check(board, "A.Parent != B.Parent", Expect::Number(1.0), pad, track);
        check(board, "B.Parent == ''", Expect::Number(0.0), pad, track);
    });
}
