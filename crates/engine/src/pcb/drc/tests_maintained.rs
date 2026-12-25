
use crate::kiid::Kiid;
use crate::libeval::units::EdaUnits;

use super::engine::DrcEngine;
use super::job::DrcBoard;
use super::provider::RunOptions;
use super::run::run_tests;

fn id(number: usize) -> Kiid {
    Kiid::parse(&format!("dddddddd-0000-4000-8000-{number:012}")).expect("a uuid")
}

pub(crate) fn fixture() -> (String, Vec<Kiid>) {
    let mut items = Vec::new();
    let next = |items: &mut Vec<Kiid>| {
        let uuid = id(items.len() + 1);
        items.push(uuid);
        uuid
    };
    let mut body = String::new();
    let tracks = [
        ((100.0, 100.0), (101.0, 100.0), 0.1, "F.Cu", 1),
        ((101.0, 100.0), (101.0, 100.5), 0.3, "F.Cu", 1),
        ((101.0, 100.5), (103.0, 101.5), 0.3, "F.Cu", 1),
        ((110.0, 100.0), (110.2, 100.0), 0.25, "F.Cu", 2),
        ((110.2, 100.0), (112.0, 100.0), 0.1, "B.Cu", 2),
        ((100.0, 105.0), (108.0, 105.0), 0.25, "B.Cu", 3),
    ];
    for ((x1, y1), (x2, y2), width, layer, net) in tracks {
        let uuid = next(&mut items);
        body += &format!("  (segment (start {x1} {y1}) (end {x2} {y2}) (width {width}) (layer \"{layer}\") (net {net}) (uuid \"{uuid}\"))\n");
    }
    for (x, y, size, drill, net) in [(101.0, 100.0, 0.5, 0.3, 1), (104.0, 108.0, 0.6, 0.45, 2), (120.0, 100.0, 0.9, 0.3, 3)] {
        let uuid = next(&mut items);
        body += &format!("  (via (at {x} {y}) (size {size}) (drill {drill}) (layers \"F.Cu\" \"B.Cu\") (net {net}) (uuid \"{uuid}\"))\n");
    }
    for (reference, x, y) in [("R1", 120.0, 110.0), ("R2", 125.0, 110.0)] {
        let footprint = next(&mut items);
        let field = next(&mut items);
        let first = next(&mut items);
        let second = next(&mut items);
        body += &format!(
            "  (footprint \"X\" (layer \"F.Cu\") (uuid \"{footprint}\") (at {x} {y})\n    (property \"Reference\" \"{reference}\" (at 0 -2 0) (layer \"F.SilkS\") (uuid \"{field}\") (effects (font (size 0.5 0.5) (thickness 0.05))))\n    (pad \"1\" thru_hole circle (at 0 0) (size 0.7 0.7) (drill 0.35) (layers \"*.Cu\" \"*.Mask\") (net 1 \"A\") (uuid \"{first}\"))\n    (pad \"2\" thru_hole circle (at 2 0) (size 1.6 1.6) (drill 1.0) (layers \"*.Cu\" \"*.Mask\") (net 2 \"B\") (uuid \"{second}\"))\n  )\n"
        );
    }
    for (x, y, size) in [(100.0, 115.0, 0.4), (105.0, 115.0, 1.0)] {
        let uuid = next(&mut items);
        body += &format!("  (gr_text \"T\" (at {x} {y} 0) (layer \"F.SilkS\") (uuid \"{uuid}\") (effects (font (size {size} {size}) (thickness 0.05))))\n");
    }
    let uuid = next(&mut items);
    body += &format!("  (gr_text \"M\" (at 110.0 115.0 0) (layer \"F.SilkS\") (uuid \"{uuid}\") (effects (font (size 1 1) (thickness 0.15)) (justify mirror)))\n");
    let text = format!(
        "(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\")\n  (general (thickness 1.6))\n  (paper \"A4\")\n  (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (5 \"F.SilkS\" user) (1 \"F.Mask\" user) (25 \"Edge.Cuts\" user))\n  (setup (pad_to_mask_clearance 0))\n  (net 0 \"\")\n  (net 1 \"A\")\n  (net 2 \"B\")\n  (net 3 \"C\")\n{body})\n"
    );
    (text, items)
}

fn clearance_text(rules: Option<&str>) -> Vec<(String, Option<String>)> {
    let text = "(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\")\n  (general (thickness 1.6))\n  (paper \"A4\")\n  (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user))\n  (setup (pad_to_mask_clearance 0))\n  (net 0 \"\")\n  (net 1 \"A\")\n  (net 2 \"B\")\n  (segment (start 100 100) (end 110 100) (width 0.25) (layer \"F.Cu\") (net 1) (uuid \"bbbbbbbb-0000-4000-8000-000000000901\"))\n  (segment (start 100 100.35) (end 110 100.35) (width 0.25) (layer \"F.Cu\") (net 2) (uuid \"bbbbbbbb-0000-4000-8000-000000000902\"))\n)\n";
    let drc = DrcBoard::from_board(crate::pcb::parse_board(text).expect("the board parses"));
    let expr = drc.expr_board();
    let (mut engine, error) = DrcEngine::with_rules_text(&expr, rules, "");
    assert!(error.is_none(), "{error:?}");
    engine.report_every_error();
    let found = run_tests(&engine, &expr, &drc.state, RunOptions { units: EdaUnits::Mm, report_all_track_errors: true, test_footprints: false }, None);
    found
        .into_iter()
        .filter(|violation| violation.code == super::code::DrcCode::Clearance)
        .map(|violation| (violation.message, violation.rule.map(|rule| rule.name)))
        .collect()
}

#[test]
fn a_zone_only_clearance_rule_leaves_the_text_of_a_netclass_clearance_violation_to_the_rule_machine() {
    let machine = clearance_text(Some("(version 1)\n(rule vias (condition \"A.Type == 'Via' && B.Type == 'Via'\") (constraint clearance (min 0.5mm)))\n"));
    assert_eq!(machine.len(), 1);
    assert_eq!(machine[0].1.as_deref(), Some("netclass 'Default'"), "{machine:?}");
    let zone_only = clearance_text(Some("(version 1)\n(rule zoneonly (condition \"B.Type == 'Zone'\") (constraint clearance (min 0.8mm)))\n"));
    assert_eq!(zone_only, machine, "a rule that needs a zone must not change the text of a pair with no zone");
}

fn largest_physical(items: &str) -> i32 {
    let text = format!("(kicad_pcb (version 20241229) (generator \"pcbnew\") (generator_version \"9.0\")\n  (general (thickness 1.6))\n  (paper \"A4\")\n  (layers (0 \"F.Cu\" signal) (2 \"B.Cu\" signal) (5 \"F.SilkS\" user) (25 \"Edge.Cuts\" user))\n  (setup (pad_to_mask_clearance 0))\n  (net 0 \"\")\n{items})\n");
    let drc = DrcBoard::from_board(crate::pcb::parse_board(&text).expect("the board parses"));
    let expr = drc.expr_board();
    let (engine, error) = DrcEngine::with_rules_text(&expr, None, "");
    assert!(error.is_none(), "{error:?}");
    super::cache::max_clearances(&engine, &expr).physical
}

#[test]
fn the_default_barcode_separation_counts_only_on_a_board_with_a_barcode() {
    let line = "  (gr_line (start 0 0) (end 1 1) (stroke (width 0.1) (type solid)) (layer \"F.SilkS\") (uuid \"dddddddd-0000-4000-8000-0000000000a1\"))\n";
    let barcode = "  (barcode (at 20 20 0) (layer \"F.SilkS\") (size 5 5) (text \"a\") (text_height 1) (type qr) (ecc_level M) (hide no) (knockout no) (uuid \"dddddddd-0000-4000-8000-0000000000a2\"))\n";
    assert_eq!(largest_physical(line), 0);
    assert_eq!(largest_physical(&format!("{line}{barcode}")), 1_000_000);
}
