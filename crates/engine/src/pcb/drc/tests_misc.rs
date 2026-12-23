// Port of KiCad 10.0.8 qa/tests/pcbnew/drc/ (test_drc_copper_conn.cpp, test_drc_copper_sliver.cpp,
// test_drc_invalid_outline_issue24078.cpp, test_drc_orientation.cpp, test_drc_component_classes.cpp,
// test_drc_text_var_issue24442.cpp, test_drc_lengths.cpp DRCLengths, test_drc_skew.cpp, test_drc_tuning_profiles.cpp), for
// the providers of part 3.

use std::path::Path;

use crate::libeval::drc_rule::Severity;
use crate::libeval::units::EdaUnits;

use super::code::DrcCode;
use super::engine::DrcEngine;
use super::job::DrcBoard;
use super::provider::RunOptions;
use super::report::Violation;
use super::run::run_tests;
use super::tests::{ignore, qa_board, run};

const REGRESSION_IGNORES: [DrcCode; 8] = [
    DrcCode::InvalidOutline,
    DrcCode::UnconnectedItems,
    DrcCode::CopperSliver,
    DrcCode::StarvedThermal,
    DrcCode::DrillOutOfRange,
    DrcCode::ViaDiameter,
    DrcCode::LibFootprintIssues,
    DrcCode::LibFootprintMismatch,
];

fn errors(drc: &DrcBoard, violations: &[Violation]) -> Vec<&'static str> {
    violations.iter().filter(|v| v.severity(&drc.design) == Severity::Error).map(|v| v.code.settings_key()).collect()
}

#[test]
fn invalid_outline_bezier_slot_issue24078() {
    let mut drc = qa_board("issue24078/issue24078");
    ignore(&mut drc, &DrcCode::ALL);
    drc.design.set_severity(DrcCode::InvalidOutline, Severity::Error);
    let violations = run(&mut drc);
    assert!(!errors(&drc, &violations).is_empty());
}

#[test]
fn text_variables_issue24442() {
    let mut drc = qa_board("issue24442");
    ignore(&mut drc, &DrcCode::ALL);
    drc.design.set_severity(DrcCode::GenericError, Severity::Error);
    drc.design.set_severity(DrcCode::GenericWarning, Severity::Warning);
    drc.design.set_severity(DrcCode::UnresolvedVariable, Severity::Error);
    let violations = run(&mut drc);
    let messages =
        |code: DrcCode| -> Vec<&str> { violations.iter().filter(|v| v.code == code).map(|v| v.error_message()).collect() };
    let (error_messages, warning_messages) = (messages(DrcCode::GenericError), messages(DrcCode::GenericWarning));
    assert_eq!((error_messages.len(), warning_messages.len(), messages(DrcCode::UnresolvedVariable).len()), (3, 2, 1));
    let contains = |list: &[&str], needle: &str| list.iter().any(|message| message.contains(needle));
    for needle in ["start_of_text", "placeholder_text", "text_box_error"] {
        assert!(contains(&error_messages, needle), "{needle}: {error_messages:?}");
    }
    for needle in ["this_is_warning", "embedded_warning"] {
        assert!(contains(&warning_messages, needle), "{needle}: {warning_messages:?}");
    }
    assert!(!contains(&error_messages, "not_a_real_error"));
}

fn inline_skew_rule(min: &str, max: &str, subdir: &str) -> usize {
    let dir = crate::test_ref::scratch(subdir);
    let rules = dir.join("skew.kicad_dru");
    let text = format!(
        "(version 1)\n(rule \"skew\"\n    (constraint skew (min {min}mm) (max {max}mm) (within_diff_pairs))\n    (condition \"A.inDiffPair('*')\")\n)\n"
    );
    std::fs::write(&rules, text).expect("write the rule file");
    let mut drc = qa_board("diff_pair_uncoupled_tuning_drc");
    ignore(
        &mut drc,
        &[
            DrcCode::InvalidOutline,
            DrcCode::UnconnectedItems,
            DrcCode::LibFootprintIssues,
            DrcCode::LibFootprintMismatch,
            DrcCode::DanglingVia,
            DrcCode::DrillOutOfRange,
        ],
    );
    drc.design.set_severity(DrcCode::SkewOutOfRange, Severity::Error);
    let violations = run_with_rules(&mut drc, &rules);
    let _ = std::fs::remove_file(&rules);
    violations.iter().filter(|v| v.code == DrcCode::SkewOutOfRange).count()
}

#[test]
fn a_physical_clearance_marker_carries_the_path_between_the_two_shapes() {
    let dir = crate::test_ref::scratch("physical-clearance-path");
    let rules = dir.join("physical.kicad_dru");
    std::fs::write(&rules, "(version 1)
(rule \"physical\"
    (constraint physical_clearance (min 3mm))
)
").expect("write the rule file");
    let mut drc = qa_board("issue4139");
    ignore(&mut drc, &DrcCode::ALL);
    drc.design.set_severity(DrcCode::Clearance, Severity::Error);
    let violations: Vec<Violation> = run_with_rules(&mut drc, &rules).into_iter().filter(|v| v.code == DrcCode::Clearance).collect();
    let _ = std::fs::remove_file(&rules);
    assert!(!violations.is_empty());
    assert!(violations.iter().all(|violation| violation.path.is_some()));
    assert!(violations.iter().any(|violation| violation.path.is_some_and(|(start, end)| start != end)));
}

fn run_with_rules(drc: &mut DrcBoard, rules: &Path) -> Vec<Violation> {
    drc.rebuild_connectivity();
    let board = drc.expr_board();
    let engine = DrcEngine::new(&board, Some(rules)).0;
    run_tests(&engine, &board, &drc.state, RunOptions { units: EdaUnits::Mm, report_all_track_errors: true, test_footprints: false }, None)
}

fn silk_markers(rule: &str, subdir: &str) -> usize {
    let dir = crate::test_ref::scratch(subdir);
    let rules = dir.join("silk.kicad_dru");
    std::fs::write(&rules, format!("(version 1)\n{rule}\n")).expect("write the rule file");
    let mut drc = qa_board("multinetclasses_drc");
    ignore(&mut drc, &DrcCode::ALL);
    drc.design.set_severity(DrcCode::SilkClearance, Severity::Error);
    let violations = run_with_rules(&mut drc, &rules);
    let _ = std::fs::remove_file(&rules);
    violations.iter().filter(|v| v.code == DrcCode::SilkClearance).count()
}

#[test]
fn a_silk_clearance_rule_on_a_copper_layer_still_tests_silk_against_copper() {
    let plain = silk_markers("", "kelvin-silk-plain");
    let copper = silk_markers("(rule \"silk_cu\" (layer \"F.Cu\") (constraint silk_clearance (min 2mm)))", "kelvin-silk-cu");
    let ignored = silk_markers("(rule \"silk_cu\" (layer \"F.Cu\") (severity ignore) (constraint silk_clearance (min 2mm)))", "kelvin-silk-ignored");
    assert_eq!((plain, copper, ignored), (0, 36, 0));
}

#[test]
fn the_silk_stamp_of_a_text_changes_with_each_input_of_its_shape() {
    use crate::pcb::text::Text;
    use super::silk_clearance::shape_stamp;
    let text = Text::new_on_board();
    let base = shape_stamp(&text, "R1", true, 5000);
    assert_eq!(base, shape_stamp(&text.clone(), "R1", true, 5000));
    let mut moved = text.clone();
    moved.base.pos.x += 1;
    let mut knocked = text.clone();
    knocked.knockout = true;
    let others = [shape_stamp(&moved, "R1", true, 5000), shape_stamp(&knocked, "R1", true, 5000), shape_stamp(&text, "R2", true, 5000), shape_stamp(&text, "R1", false, 5000), shape_stamp(&text, "R1", true, 5001)];
    assert!(others.iter().all(|&other| other != base), "{base} {others:?}");
}

#[test]
fn inline_skew_rule_cases() {
    let cases: [(&str, fn()); 2] = [
        ("skew_minimum_not_tested_against_reference_net", || {
            assert_eq!(inline_skew_rule("0.05", "0.55", "kicad_drc_skew_min_ref"), 0);
        }),
        ("skew_minimum_still_catches_under_skewed_pair", || {
            assert_eq!(inline_skew_rule("0.45", "0.55", "kicad_drc_skew_min_under"), 1);
        }),
    ];
    for (label, case) in cases {
        if let Err(payload) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(case)) {
            let message = payload.downcast_ref::<&str>().map(|text| (*text).to_owned()).or_else(|| payload.downcast_ref::<String>().cloned()).unwrap_or_default();
            panic!("{label}: {message}");
        }
    }
}

fn reported_board(name: &str, text: &str) -> DrcBoard {
    let path = crate::test_ref::scratch(name).join("reported.kicad_pcb");
    std::fs::write(&path, text).unwrap();
    DrcBoard::load(&path).unwrap()
}

fn count(drc: &mut DrcBoard, code: DrcCode) -> usize {
    run(drc).iter().filter(|violation| violation.code == code).count()
}

#[test]
fn a_hidden_layer_does_not_hide_its_mirrored_text_issue58() {
    let board = |visibility: &str| {
        format!(
            "(kicad_pcb (version 20260206) (generator \"pcbnew\") (generator_version \"10.0\") (general (thickness 1.6)) (paper \"A4\") (layers (0 \"F.Cu\" signal{visibility}) (2 \"B.Cu\" signal) (25 \"Edge.Cuts\" user)) (gr_text \"A\" (at 10 10 0) (layer \"F.Cu\") (uuid \"11111111-1111-4111-8111-111111111111\") (effects (font (size 1 1) (thickness 0.2)) (justify mirror))))"
        )
    };
    for visibility in ["", " hide"] {
        assert_eq!(count(&mut reported_board("issue58", &board(visibility)), DrcCode::MirroredTextOnFrontLayer), 1, "{visibility:?}");
    }
    let mut drc = reported_board("issue58-prl", &board(""));
    std::fs::write(drc.path.with_extension("kicad_prl"), "{\"board\": {\"visible_layers\": \"ffffffff_ffffffff_ffffffff_fffffffe\"}}").unwrap();
    drc = DrcBoard::load(&drc.path).unwrap();
    assert_eq!(count(&mut drc, DrcCode::MirroredTextOnFrontLayer), 1);
}

#[test]
fn rule_areas_that_share_an_id_resolve_to_the_last_one_as_in_kicad_issue62() {
    let area = |rule: &str, id: &str, left: u32| {
        let right = left + 10;
        format!(
            "(zone (net 0) (net_name \"\") (layer F.Cu) (tstamp {id}) (hatch edge 0.508) (connect_pads (clearance 0.2)) (min_thickness 0.254) (keepout (tracks {rule}) (vias {rule}) (copperpour not_allowed)) (fill (arc_segments 32) (thermal_gap 0.5) (thermal_bridge_width 0.5)) (polygon (pts (xy {left} 5) (xy {right} 5) (xy {right} 15) (xy {left} 15))))"
        )
    };
    let board = |areas: [String; 2]| {
        format!(
            "(kicad_pcb (version 20171130) (host pcbnew 5.1.5) (general (thickness 1.6)) (page A4) (layers (0 F.Cu signal) (31 B.Cu signal) (44 Edge.Cuts user)) (setup (pad_to_mask_clearance 0)) (net 0 \"\") (net 1 A) {} (via (at 9 10) (size 0.8) (drill 0.4) (layers F.Cu B.Cu) (net 1) (tstamp 5F000012)))",
            areas.concat()
        )
    };
    let cases = [
        ([area("allowed", "0", 4), area("not_allowed", "0", 21)], 0),
        ([area("not_allowed", "0", 21), area("allowed", "0", 4)], 1),
        ([area("allowed", "5F000001", 4), area("not_allowed", "5F000002", 21)], 0),
    ];
    for (index, (areas, kicad)) in cases.into_iter().enumerate() {
        assert_eq!(count(&mut reported_board("issue62", &board(areas)), DrcCode::AllowedItems), kicad, "case {index}");
    }
}

#[test]
fn a_stack_of_microvias_and_a_narrow_hole_break_their_custom_rules() {
    if !crate::backplane::compatible() {
        return;
    }
    let micro = |at: &str, layers: &str| format!("(via micro (at {at}) (size 0.3) (drill 0.1) (layers {layers}) (net 0))");
    let text = format!(
        "(kicad_pcb (version 20241229) (generator \"test\") (general (thickness 1.6)) (paper \"A4\")
        (layers (0 \"F.Cu\" signal) (4 \"In1.Cu\" signal) (6 \"In2.Cu\" signal) (2 \"B.Cu\" signal) (1 \"F.Mask\" user) (3 \"B.Mask\" user))
        (net 0 \"\") {} {} (via (at 20 20) (size 0.6) (drill 0.3) (layers \"F.Cu\" \"B.Cu\") (net 0)))",
        micro("10 10", "\"F.Cu\" \"In1.Cu\""),
        micro("10 10", "\"In1.Cu\" \"In2.Cu\""),
    );
    let dir = crate::test_ref::scratch("via-stack-rules");
    let messages = |rules: &str| {
        let path = dir.join("vias.kicad_dru");
        std::fs::write(&path, format!("(version 1)\n{rules}\n")).expect("write the rule file");
        let mut drc = DrcBoard::from_board(crate::pcb::parse_board(&text).expect("the board parses"));
        ignore(&mut drc, DrcCode::all());
        drc.design.set_severity(DrcCode::HoleAspectRatio, Severity::Error);
        drc.design.set_severity(DrcCode::MicroviaStackDepth, Severity::Error);
        run_with_rules(&mut drc, &path).into_iter().map(|violation| violation.message).collect::<Vec<_>>()
    };
    assert_eq!(messages("(rule depth (constraint microvia_stack_depth (max 1)))"), ["Stack is 2 hops deep, limit is 1"]);
    assert_eq!(messages("(rule ratio (condition \"A.Via_Type == 'Through'\") (constraint hole_aspect_ratio (max 5.25)))"), ["Aspect ratio 5.27 exceeds the 5.25 limit"]);
    assert!(messages("(rule ratio (constraint hole_aspect_ratio (max 5.25)) (severity ignore))").is_empty());
}
