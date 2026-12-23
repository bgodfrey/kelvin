use std::path::Path;

use kelvin_engine::libeval::units::{EdaDataType, EdaUnits, PCB_IU_SCALE, double_value_from_string_units};
use kelvin_engine::pcb::drc::rule_editor::enums::ConstraintName;
use kelvin_engine::pcb::drc::rule_editor::rule_tree::Target;
use rune::TextEdit;
use serde_json::json;

use super::{Fields, RowDraft, draft_mut, editor};
use crate::shell::State;

use crate::test_ref::pic_project as pic_path;

fn board() -> State {
    let path = Path::new(pic_path());
    let mut s = State::blank();
    s.install(crate::shell::open::open(path, s.look(), None).unwrap());
    s.ui.view = crate::shell::View::Board;
    s
}

fn mm(text: &str) -> f64 {
    double_value_from_string_units(&PCB_IU_SCALE, EdaUnits::Mm, text, EdaDataType::Distance) / PCB_IU_SCALE.iu_per_mm
}

fn edit(text: &str) -> TextEdit {
    TextEdit::new(text)
}

fn numbers(fields: &Fields) -> Vec<f64> {
    let flag = |on: &bool| f64::from(u8::from(*on));
    match fields {
        Fields::Numeric { value, integer: true } => vec![value.text.trim().parse().unwrap()],
        Fields::Numeric { value, integer: false } => vec![mm(&value.text)],
        Fields::AbsoluteLength { opt, tolerance, .. } => vec![mm(&opt.edit.text), mm(&tolerance.edit.text)],
        Fields::MatchedLength { opt, tolerance, max_skew, within_diff_pairs } => {
            vec![mm(&opt.edit.text), mm(&tolerance.edit.text), mm(&max_skew.edit.text), flag(within_diff_pairs)]
        }
        Fields::Orientation { allowed, .. } => allowed.iter().map(flag).collect(),
        Fields::TextHeight { height, thickness } => vec![mm(&height.edit.text), mm(&thickness.edit.text)],
        Fields::PermittedLayers { top, bottom } => vec![flag(top), flag(bottom)],
        Fields::RoutingWidth { opt, tolerance } => vec![mm(&opt.edit.text), mm(&tolerance.edit.text)],
        Fields::DiffPair { opt_width, width_tolerance, opt_gap, gap_tolerance, max_uncoupled } => {
            [opt_width, width_tolerance, opt_gap, gap_tolerance, max_uncoupled].into_iter().map(|v| mm(&v.edit.text)).collect()
        }
        Fields::ViaStyle { min_diameter, max_diameter, min_hole, max_hole, .. } => {
            [min_diameter, max_diameter, min_hole, max_hole].into_iter().map(|v| mm(&v.edit.text)).collect()
        }
        Fields::ViasUnderSmd { disallow } => disallow.iter().map(flag).collect(),
        Fields::Custom { .. } | Fields::Bool { .. } => vec![],
    }
}

struct Case {
    panel: ConstraintName,
    fill: fn(&mut Fields),
    expected: Vec<f64>,
}

fn cases() -> Vec<Case> {
    vec![
        Case { panel: ConstraintName::MinimumClearance, fill: |f| if let Fields::Numeric { value, .. } = f { *value = edit("0.37") }, expected: vec![0.37] },
        Case {
            panel: ConstraintName::RoutingWidth,
            fill: |f| {
                if let Fields::RoutingWidth { opt, tolerance } = f {
                    opt.edit = edit("0.41mm");
                    tolerance.edit = edit("0.05mm");
                }
            },
            expected: vec![0.41, 0.05],
        },
        Case {
            panel: ConstraintName::RoutingDiffPair,
            fill: |f| {
                if let Fields::DiffPair { opt_width, width_tolerance, opt_gap, gap_tolerance, max_uncoupled } = f {
                    opt_width.edit = edit("0.21mm");
                    width_tolerance.edit = edit("0.03mm");
                    opt_gap.edit = edit("0.19mm");
                    gap_tolerance.edit = edit("0.02mm");
                    max_uncoupled.edit = edit("7.3mm");
                }
            },
            expected: vec![0.21, 0.03, 0.19, 0.02, 7.3],
        },
        Case {
            panel: ConstraintName::ViaStyle,
            fill: |f| {
                if let Fields::ViaStyle { min_diameter, max_diameter, min_hole, max_hole, .. } = f {
                    min_diameter.edit = edit("0.61mm");
                    max_diameter.edit = edit("0.93mm");
                    min_hole.edit = edit("0.31mm");
                    max_hole.edit = edit("0.47mm");
                }
            },
            expected: vec![0.61, 0.93, 0.31, 0.47],
        },
        Case {
            panel: ConstraintName::AbsoluteLength,
            fill: |f| {
                if let Fields::AbsoluteLength { opt, tolerance, time_domain } = f {
                    *time_domain = false;
                    opt.edit = edit("42.5mm");
                    tolerance.edit = edit("0.15mm");
                }
            },
            expected: vec![42.5, 0.15],
        },
        Case {
            panel: ConstraintName::MatchedLengthDiffPair,
            fill: |f| {
                if let Fields::MatchedLength { opt, tolerance, max_skew, within_diff_pairs } = f {
                    opt.edit = edit("33.3mm");
                    tolerance.edit = edit("0.2mm");
                    max_skew.edit = edit("0.17mm");
                    *within_diff_pairs = true;
                }
            },
            expected: vec![33.3, 0.2, 0.17, 1.0],
        },
        Case {
            panel: ConstraintName::AllowedOrientation,
            fill: |f| {
                if let Fields::Orientation { allowed, .. } = f {
                    *allowed = [true, false, true, false];
                }
            },
            expected: vec![1.0, 0.0, 1.0, 0.0],
        },
        Case {
            panel: ConstraintName::PermittedLayers,
            fill: |f| {
                if let Fields::PermittedLayers { top, bottom } = f {
                    *top = true;
                    *bottom = false;
                }
            },
            expected: vec![1.0, 0.0],
        },
        Case {
            panel: ConstraintName::ViasUnderSmd,
            fill: |f| {
                if let Fields::ViasUnderSmd { disallow } = f {
                    *disallow = [true, false, true, false];
                }
            },
            expected: vec![1.0, 0.0, 1.0, 0.0],
        },
        Case {
            panel: ConstraintName::MinimumTextHeightAndThickness,
            fill: |f| {
                if let Fields::TextHeight { height, thickness } = f {
                    height.edit = edit("1.27mm");
                    thickness.edit = edit("0.17mm");
                }
            },
            expected: vec![1.27, 0.17],
        },
        Case { panel: ConstraintName::MinimumThermalReliefSpokeCount, fill: |f| if let Fields::Numeric { value, .. } = f { *value = edit("3") }, expected: vec![3.0] },
    ]
}

fn rule_text(s: &State) -> String {
    s.engine.as_ref().unwrap().query("drc_rules", &json!({})).unwrap()["text"].as_str().unwrap().to_string()
}

#[test]
#[ignore = "release: rescue E"]
fn every_panel_kind_saves_the_values_that_were_typed_and_reads_them_back_from_the_rules_file() {
    let mut s = board();
    s.open_rule_editor();
    let cases = cases();
    let mut faults = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        let node = editor(&mut s).tree.node_of(case.panel).unwrap();
        s.select_rule_target(Some(Target::Node(node)));
        s.add_rule();
        let name = format!("panel_{index}");
        let draft = draft_mut(&mut s);
        draft.name = edit(&name);
        (case.fill)(&mut draft.fields);
        s.save_rule();
        if let Some(fault) = editor(&mut s).fault.take() {
            faults.push(format!("{:?}: {fault}", case.panel));
        }
    }
    assert!(faults.is_empty(), "a panel refused its values: {faults:?}");
    let text = rule_text(&s);
    for index in 0..cases.len() {
        assert!(text.contains(&format!("(rule panel_{index}\n")), "the file holds the rule of panel {index}: {text}");
    }
    s.rule_editor = None;
    s.open_rule_editor();
    for (index, case) in cases.iter().enumerate() {
        let name = format!("panel_{index}");
        let id = editor(&mut s).tree.rules.iter().find(|(_, rule)| rule.data.base.rule_name == name).map(|(id, _)| *id).unwrap_or_else(|| panic!("{name} loads again"));
        s.select_rule_target(Some(Target::Rule(id)));
        let loaded = numbers(&draft_mut(&mut s).fields);
        assert_eq!(loaded.len(), case.expected.len(), "{:?}", case.panel);
        for (got, want) in loaded.iter().zip(&case.expected) {
            assert!((got - want).abs() < 1e-6, "{:?}: read back {loaded:?}, typed {:?}", case.panel, case.expected);
        }
    }
}

#[test]
fn a_custom_rule_is_saved_as_typed_and_a_rule_with_a_condition_keeps_its_condition() {
    let mut s = board();
    s.open_rule_editor();
    let node = editor(&mut s).tree.node_of(ConstraintName::CustomRule).unwrap();
    s.select_rule_target(Some(Target::Node(node)));
    s.add_rule();
    let draft = draft_mut(&mut s);
    draft.name = edit("custom_panel");
    draft.fields = Fields::Custom { text: edit("   (constraint clearance (min 0.21mm))") };
    s.save_rule();
    assert!(editor(&mut s).fault.is_none());
    let node = editor(&mut s).tree.node_of(ConstraintName::MinimumClearance).unwrap();
    s.select_rule_target(Some(Target::Node(node)));
    s.add_rule();
    let draft = draft_mut(&mut s);
    draft.name = edit("pads_only");
    draft.rows = vec![RowDraft::new(
        kelvin_engine::pcb::drc::rule_editor::condition::BoolOperator::And,
        kelvin_engine::pcb::drc::rule_editor::condition::ObjectTarget::ObjectA,
        kelvin_engine::pcb::drc::rule_editor::condition::ConditionType::Custom,
        edit("A.Type == 'Pad'"),
    )];
    if let Fields::Numeric { value, .. } = &mut draft.fields {
        *value = edit("0.23");
    }
    s.save_rule();
    assert!(editor(&mut s).fault.is_none());
    let text = rule_text(&s);
    assert!(text.contains("custom_panel") && text.contains("(min 0.21mm)"), "{text}");
    assert!(text.contains("pads_only") && text.contains("A.Type == 'Pad'") && text.contains("0.23mm"), "{text}");
}

#[test]
fn a_value_that_is_not_a_number_is_refused_with_a_message_and_nothing_is_written() {
    let mut s = board();
    s.open_rule_editor();
    let node = editor(&mut s).tree.node_of(ConstraintName::MinimumClearance).unwrap();
    s.select_rule_target(Some(Target::Node(node)));
    s.add_rule();
    let draft = draft_mut(&mut s);
    draft.name = edit("bad_value");
    if let Fields::Numeric { value, .. } = &mut draft.fields {
        *value = edit("abc");
    }
    let before = rule_text(&s);
    s.save_rule();
    assert!(editor(&mut s).fault.as_ref().is_some_and(|message| !message.is_empty()), "the dialog names the fault");
    assert_eq!(rule_text(&s), before, "a refused rule writes nothing");
}

#[test]
fn an_unsaved_edit_of_a_rule_survives_a_change_of_the_selected_rule() {
    let mut s = board();
    s.open_rule_editor();
    let node = editor(&mut s).tree.node_of(ConstraintName::MinimumClearance).unwrap();
    s.select_rule_target(Some(Target::Node(node)));
    s.add_rule();
    let first = match editor(&mut s).selected {
        Some(Target::Rule(id)) => id,
        other => panic!("the new rule is selected, not {other:?}"),
    };
    draft_mut(&mut s).name = edit("typed_but_not_saved");
    s.select_rule_target(Some(Target::Node(node)));
    s.add_rule();
    assert!(matches!(editor(&mut s).selected, Some(Target::Rule(id)) if id != first));
    s.select_rule_target(Some(Target::Rule(first)));
    assert_eq!(draft_mut(&mut s).name.text, "typed_but_not_saved", "KiCad builds a new panel at each selection and loses the edit");
}

#[test]
fn the_tree_adds_copies_removes_and_filters_rules_and_close_asks_about_unsaved_edits() {
    let mut s = board();
    s.open_rule_editor();
    let start = editor(&mut s).tree.rules.len();
    let node = editor(&mut s).tree.node_of(ConstraintName::MinimumClearance).unwrap();
    s.select_rule_target(Some(Target::Node(node)));
    s.add_rule();
    assert_eq!(editor(&mut s).tree.rules.len(), start + 1, "the plus button adds a rule under the selected node");
    let draft = draft_mut(&mut s);
    draft.name = edit("keep_me");
    if let Fields::Numeric { value, .. } = &mut draft.fields {
        *value = edit("0.3");
    }
    s.save_rule();
    assert!(editor(&mut s).fault.is_none());
    s.duplicate_rule();
    assert_eq!(editor(&mut s).tree.rules.len(), start + 2, "the copy button adds a copy of the selected rule");
    s.remove_rule();
    assert_eq!(editor(&mut s).tree.rules.len(), start + 1, "a rule that was never saved goes without a question");
    let saved = editor(&mut s).tree.rules.iter().find(|(_, rule)| rule.data.base.rule_name == "keep_me").map(|(id, _)| *id).unwrap();
    s.select_rule_target(Some(Target::Rule(saved)));
    s.remove_rule();
    assert!(matches!(editor(&mut s).prompt, Some(super::Prompt::Delete(id)) if id == saved), "a saved rule asks first");
    assert_eq!(editor(&mut s).tree.rules.len(), start + 1);
    s.delete_rule(saved);
    assert_eq!(editor(&mut s).tree.rules.len(), start, "the answer Yes deletes it");
    assert!(!rule_text(&s).contains("keep_me"), "and writes the rules without it");

    let all = editor(&mut s).rows.len();
    let e = editor(&mut s);
    e.filter = edit("via");
    e.refresh_rows();
    assert!(e.rows.len() < all && e.rows.iter().any(|row| row.label.to_lowercase().contains("via")), "the filter keeps the rows that match");

    e.filter = edit("");
    e.refresh_rows();
    s.select_rule_target(Some(Target::Node(node)));
    s.add_rule();
    if let Fields::Numeric { value, .. } = &mut draft_mut(&mut s).fields {
        *value = edit("0.4");
    }
    s.save_rule();
    assert!(editor(&mut s).fault.is_none());
    super::edited(&mut s);
    s.close_rule_editor();
    assert!(matches!(editor(&mut s).prompt, Some(super::Prompt::Unsaved(_))), "Close asks while a rule has unsaved edits");
    s.answer_unsaved(false);
    assert!(s.rule_editor.is_none(), "No closes the dialog");
}
