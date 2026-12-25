// Port of KiCad 10.0.8 qa/tests/pcbnew/drc/test_drc_rule_editor.cpp.

use std::collections::BTreeSet;

use super::constraint_data::{
    AbsoluteLengthTwo, AllowedOrientation, ConstraintData, ConstraintKind, MinimumTextHeightThickness, NumericInput, PermittedLayers,
    RoutingDiffPair, RoutingWidth, ViaStyle, ViaStyleType, ViasUnderSmd,
};
use super::enums::{ConstraintName as P, RuleGenerationContext};
use super::panel_matcher::DrcPanelMatcher;
use super::rule_loader::{DrcRuleLoader, LoadedPanelEntry};
use super::rule_saver::DrcRuleSaver;
use super::{Constraint, Rule};
use crate::libeval::drc_rule::{DrcConstraintType as C, Severity};
use crate::libeval::layers::LayerSet;
use crate::pcb::layer::{B_SILKS, F_SILKS};

macro_rules! kind {
    ($data:expr, $variant:ident) => {
        match &$data.kind {
            ConstraintKind::$variant(value) => value,
            other => panic!("expected {}, got {other:?}", stringify!($variant)),
        }
    };
}

fn check_close(actual: f64, expected: f64) {
    let tolerance = 0.0001 / 100.0 * actual.abs().max(expected.abs());
    assert!((actual - expected).abs() <= tolerance, "{actual} is not close to {expected}");
}

fn context(data: &ConstraintData) -> RuleGenerationContext {
    RuleGenerationContext {
        rule_name: data.base.rule_name.clone(),
        condition_expression: data.base.rule_condition.clone(),
        constraint_code: data.base.constraint_code.clone(),
        ..RuleGenerationContext::default()
    }
}

fn data_with(rule_name: &str, kind: ConstraintKind, code: &str) -> ConstraintData {
    let mut data = ConstraintData::new(rule_name, kind);
    data.base.constraint_code = code.to_string();
    data
}

fn numeric(rule_name: &str, value: f64, code: &str) -> ConstraintData {
    data_with(rule_name, ConstraintKind::NumericInput(NumericInput { panel: None, numeric_input_value: value }), code)
}

fn via_style(min_dia: f64, max_dia: f64, min_hole: f64, max_hole: f64) -> ViaStyle {
    ViaStyle { min_via_diameter: min_dia, max_via_diameter: max_dia, min_via_hole_size: min_hole, max_via_hole_size: max_hole, via_type: ViaStyleType::Any }
}

fn diff_pair(opt_width: f64, width_tolerance: f64, opt_gap: f64, gap_tolerance: f64, max_uncoupled_length: f64) -> ConstraintKind {
    ConstraintKind::RoutingDiffPair(RoutingDiffPair { opt_width, width_tolerance, opt_gap, gap_tolerance, max_uncoupled_length })
}

fn abs_length(opt_length: f64, tolerance: f64) -> ConstraintKind {
    ConstraintKind::AbsoluteLengthTwo(AbsoluteLengthTwo { opt_length, tolerance, is_time_domain: false })
}

fn vias_under_smd(through: bool, micro: bool, blind: bool, buried: bool) -> ConstraintKind {
    ConstraintKind::ViasUnderSmd(ViasUnderSmd {
        disallow_through_vias: through,
        disallow_micro_vias: micro,
        disallow_blind_vias: blind,
        disallow_buried_vias: buried,
    })
}

fn edited_entry(panel_type: P, rule_name: &str, data: ConstraintData) -> LoadedPanelEntry {
    LoadedPanelEntry {
        panel_type,
        rule_name: rule_name.to_string(),
        was_edited: true,
        constraint_data: Some(data),
        ..LoadedPanelEntry::default()
    }
}

fn has_error(data: &ConstraintData, text: &str) -> bool {
    data.validate().errors.iter().any(|error| error.contains(text))
}

fn rule(name: &str, constraints: &[(C, Option<i32>, Option<i32>, Option<i32>)]) -> Rule {
    let mut rule = Rule { name: name.to_string(), ..Rule::default() };
    for &(ty, min, opt, max) in constraints {
        let mut constraint = Constraint::new(ty);
        if let Some(min) = min {
            constraint.value.set_min(min);
        }
        if let Some(opt) = opt {
            constraint.value.set_opt(opt);
        }
        if let Some(max) = max {
            constraint.value.set_max(max);
        }
        rule.constraints.push(constraint);
    }
    rule
}

fn set(types: &[C]) -> BTreeSet<C> {
    types.iter().copied().collect()
}

fn count(haystack: &str, needle: &str) -> usize {
    haystack.matches(needle).count()
}

fn save(entries: &[LoadedPanelEntry]) -> String {
    DrcRuleSaver::new().generate_rules_text(entries, None)
}

fn data(entry: &LoadedPanelEntry) -> &ConstraintData {
    entry.constraint_data.as_ref().expect("the loader gives every entry its data")
}

#[test]
fn rule_editor_generate() {
    let cases: &[(&str, fn())] = &[
        ("save_numeric_rules", || {
    let rule = numeric("ClearanceRule", 0.2, "clearance");
    assert!(rule.generate_rule(&context(&rule)).contains("(constraint clearance (min 0.2mm))"));

    let rule2 = numeric("ViaCountRule", 10.0, "via_count");
    assert!(rule2.generate_rule(&context(&rule2)).contains("(constraint via_count (max 10))"));

    let rule3 = numeric("AngleRule", 45.0, "track_angle");
    assert!(rule3.generate_rule(&context(&rule3)).contains("(constraint track_angle (min 45deg))"));
}),
        ("save_bool_rules", || {
    let rule = data_with("DisallowTestRule", ConstraintKind::BoolInput(true), "disallow");
    assert!(rule.generate_rule(&context(&rule)).contains("(constraint disallow)"));

    let rule2 = data_with("NoDisallowTestRule", ConstraintKind::BoolInput(false), "disallow");
    assert!(rule2.generate_rule(&context(&rule2)).is_empty());
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn rule_editor_validate() {
    let cases: &[(&str, fn())] = &[
        ("validate_via_style_valid", || {
    let data = ConstraintData::new("ValidRule", ConstraintKind::ViaStyle(via_style(0.5, 0.8, 0.2, 0.4)));
    let result = data.validate();
    assert!(result.is_valid);
    assert!(result.errors.is_empty());
}),
        ("validate_via_style_invalid_min_greater_than_max", || {
    let data = ConstraintData::new("InvalidRule", ConstraintKind::ViaStyle(via_style(0.9, 0.5, 0.2, 0.4)));
    assert!(!data.validate().is_valid);
    assert!(has_error(&data, "Minimum Via Diameter cannot be greater than Maximum Via Diameter"));
}),
        ("validate_via_style_invalid_negative_values", || {
    let data = ConstraintData::new("NegativeRule", ConstraintKind::ViaStyle(via_style(-0.5, 0.8, 0.2, 0.4)));
    assert!(!data.validate().is_valid);
    assert!(has_error(&data, "must be greater than 0"));
}),
        ("validate_diff_pair_rejects_negative_optimums", || {
    assert!(!ConstraintData::new("NegWidth", diff_pair(-0.2, 0.0, 0.2, 0.02, 0.0)).validate().is_valid);
    assert!(!ConstraintData::new("NegGap", diff_pair(0.2, 0.02, -0.2, 0.0, 0.0)).validate().is_valid);
    assert!(ConstraintData::new("GapOnly", diff_pair(0.0, 0.0, 0.2, 0.02, 0.0)).validate().is_valid);
}),
        ("validate_via_style_both_negative", || {
    assert!(!ConstraintData::new("BothNegative", ConstraintKind::ViaStyle(via_style(-0.5, -0.2, 0.2, 0.4))).validate().is_valid);
}),
        ("validate_abs_length_two_valid", || {
    let result = ConstraintData::new("ValidLengthRule", abs_length(3.0, 2.0)).validate();
    assert!(result.is_valid);
    assert!(result.errors.is_empty());
}),
        ("validate_abs_length_two_invalid", || {
    let data1 = ConstraintData::new("InvalidToleranceRule", abs_length(2.0, 5.0));
    assert!(!data1.validate().is_valid);
    assert!(has_error(&data1, "Tolerance is too large"));

    let data2 = ConstraintData::new("NegativeToleranceRule", abs_length(3.0, -1.0));
    assert!(!data2.validate().is_valid);
    assert!(has_error(&data2, "Tolerance must be greater than or equal to 0"));
}),
        ("validate_diff_pair_valid", || {
    let result = ConstraintData::new("ValidDiffPairRule", diff_pair(0.3, 0.1, 0.15, 0.05, 10.0)).validate();
    assert!(result.is_valid);
    assert!(result.errors.is_empty());
}),
        ("validate_diff_pair_invalid", || {
    let data1 = ConstraintData::new("InvalidWidthRule", diff_pair(0.3, 0.5, 0.15, 0.05, 10.0));
    assert!(!data1.validate().is_valid);
    assert!(has_error(&data1, "Width Tolerance must be less than Optimum Width"));

    let data2 = ConstraintData::new("NegativeGapRule", diff_pair(0.3, 0.1, 0.15, -0.1, 10.0));
    assert!(!data2.validate().is_valid);
    assert!(has_error(&data2, "must be greater than or equal to 0"));
}),
        ("validate_permitted_layers_valid", || {
    for (top, bottom) in [(true, false), (false, true), (true, true)] {
        let result = ConstraintData::new("Layers", ConstraintKind::PermittedLayers(PermittedLayers { top_layer: top, bottom_layer: bottom })).validate();
        assert!(result.is_valid);
        assert!(result.errors.is_empty());
    }
}),
        ("validate_permitted_layers_invalid", || {
    let data = ConstraintData::new("NoLayersRule", ConstraintKind::PermittedLayers(PermittedLayers::default()));
    assert!(!data.validate().is_valid);
    assert!(has_error(&data, "At least one layer must be selected"));
}),
        ("validate_numeric_input_valid", || {
    let result = numeric("ValidRule", 0.5, "").validate();
    assert!(result.is_valid);
    assert!(result.errors.is_empty());
}),
        ("validate_numeric_input_invalid_negative", || {
    let data = numeric("InvalidRule", -0.5, "");
    assert!(!data.validate().is_valid);
    assert!(has_error(&data, "must be greater than 0"));
}),
        ("validate_routing_width_valid", || {
    let result = ConstraintData::new("ValidRule", ConstraintKind::RoutingWidth(RoutingWidth { opt_width: 0.3, width_tolerance: 0.1 })).validate();
    assert!(result.is_valid);
    assert!(result.errors.is_empty());
}),
        ("validate_routing_width_invalid_tolerance_too_large", || {
    let data = ConstraintData::new("InvalidRule", ConstraintKind::RoutingWidth(RoutingWidth { opt_width: 0.3, width_tolerance: 0.5 }));
    assert!(!data.validate().is_valid);
    assert!(has_error(&data, "Width Tolerance must be less than Optimum Width"));
}),
        ("validate_allowed_orientation_valid", || {
    for flags in [(true, false, false, false, false), (false, true, false, false, false), (false, false, false, false, true), (true, true, false, false, false)] {
        let orientation = AllowedOrientation::new(flags.0, flags.1, flags.2, flags.3, flags.4);
        let result = ConstraintData::new("Orientation", ConstraintKind::AllowedOrientation(orientation)).validate();
        assert!(result.is_valid);
        assert!(result.errors.is_empty());
    }
}),
        ("validate_allowed_orientation_invalid", || {
    let data = ConstraintData::new("NoOrientationRule", ConstraintKind::AllowedOrientation(AllowedOrientation::new(false, false, false, false, false)));
    assert!(!data.validate().is_valid);
    assert!(has_error(&data, "At least one orientation must be selected"));
}),
        ("validate_bool_input_valid", || {
    for value in [true, false] {
        let result = ConstraintData::new("BoolRule", ConstraintKind::BoolInput(value)).validate();
        assert!(result.is_valid);
        assert!(result.errors.is_empty());
    }
}),
        ("validate_min_txt_ht_th_valid", || {
    let text = MinimumTextHeightThickness { min_text_height: 1.0, min_text_thickness: 0.15 };
    let result = ConstraintData::new("ValidTextRule", ConstraintKind::MinimumTextHeightThickness(text)).validate();
    assert!(result.is_valid);
    assert!(result.errors.is_empty());
}),
        ("validate_min_txt_ht_th_invalid", || {
    let text = |h, t| ConstraintKind::MinimumTextHeightThickness(MinimumTextHeightThickness { min_text_height: h, min_text_thickness: t });

    let data1 = ConstraintData::new("NegativeHeightRule", text(-1.0, 0.15));
    assert!(!data1.validate().is_valid);
    assert!(has_error(&data1, "Minimum Text Height must be greater than 0"));

    let data2 = ConstraintData::new("NegativeThicknessRule", text(1.0, -0.15));
    assert!(!data2.validate().is_valid);
    assert!(has_error(&data2, "Minimum Text Thickness must be greater than 0"));

    let result3 = ConstraintData::new("", ConstraintKind::MinimumTextHeightThickness(MinimumTextHeightThickness::default())).validate();
    assert!(!result3.is_valid);
    assert_eq!(result3.errors.len(), 2);
}),
        ("validate_custom_rule_valid", || {
    let result = ConstraintData::new("ValidCustomRule", ConstraintKind::CustomRule("(constraint clearance (min 0.2mm))".to_string())).validate();
    assert!(result.is_valid);
    assert!(result.errors.is_empty());
}),
        ("validate_custom_rule_invalid", || {
    let data = ConstraintData::new("InvalidCustomRule", ConstraintKind::CustomRule(String::new()));
    assert!(!data.validate().is_valid);
    assert!(has_error(&data, "Rule text cannot be empty"));
}),
        ("validate_vias_under_smd_valid", || {
    for kind in [vias_under_smd(false, true, false, false), vias_under_smd(true, true, true, true)] {
        let result = ConstraintData::new("Vias", kind).validate();
        assert!(result.is_valid);
        assert!(result.errors.is_empty());
    }
}),
        ("validate_vias_under_smd_invalid", || {
    let data = ConstraintData::new("NoneSelected", vias_under_smd(false, false, false, false));
    assert!(!data.validate().is_valid);
    assert!(has_error(&data, "At least one via type must be selected"));
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn deleted_split_entry_stays_deleted() {
    let rules = "(version 1)\n\
        (rule \"Combo\"\n\
        \x20 (condition \"A.NetClass == 'HV'\")\n\
        \x20 (constraint clearance (min 0.5mm))\n\
        \x20 (constraint track_width (opt 0.3mm)))\n";

    let mut entries = DrcRuleLoader::new().load_from_string(rules);
    assert_eq!(entries.len(), 2);

    let deleted = entries.iter().position(|entry| entry.original_rule_text.is_empty()).expect("a sibling without the rule text");
    entries.remove(deleted);

    assert_eq!(count(&save(&entries), "(constraint"), 1);
}

#[test]
fn rule_editor_panel_matcher() {
    let cases: &[(&str, fn())] = &[
        ("panel_matcher_exact_match_via_style", || {
    let rule = rule(
        "ViaStyleRule",
        &[(C::ViaDiameter, Some(500000), Some(600000), Some(800000)), (C::HoleSize, Some(200000), Some(300000), Some(400000))],
    );
    let matches = DrcPanelMatcher::new().match_rule(&rule);
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].panel_type, P::ViaStyle);
    assert_eq!(matches[0].claimed_constraints, set(&[C::ViaDiameter, C::HoleSize]));
}),
        ("panel_matcher_partial_match_via_diameter", || {
    let matches = DrcPanelMatcher::new().match_rule(&rule("ViaDiameterOnlyRule", &[(C::ViaDiameter, Some(500000), None, None)]));
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].panel_type, P::MinimumViaDiameter);
    assert_eq!(matches[0].claimed_constraints, set(&[C::ViaDiameter]));
}),
        ("panel_matcher_split_rule", || {
    let rule = rule(
        "SplitRule",
        &[(C::ViaDiameter, Some(500000), None, None), (C::HoleSize, Some(200000), None, None), (C::Clearance, Some(150000), None, None)],
    );
    let matches = DrcPanelMatcher::new().match_rule(&rule);
    assert_eq!(matches.len(), 2);
    assert_eq!(matches[0].panel_type, P::ViaStyle);
    assert_eq!(matches[0].claimed_constraints.len(), 2);
    assert_eq!(matches[1].panel_type, P::MinimumClearance);
    assert_eq!(matches[1].claimed_constraints, set(&[C::Clearance]));
}),
        ("panel_matcher_priority_diff_pair_over_routing_width", || {
    let rule = rule(
        "DiffPairRule",
        &[(C::TrackWidth, Some(200000), Some(250000), Some(300000)), (C::DiffPairGap, Some(100000), Some(150000), Some(200000))],
    );
    let matches = DrcPanelMatcher::new().match_rule(&rule);
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].panel_type, P::RoutingDiffPair);
    assert!(matches[0].claimed_constraints.contains(&C::TrackWidth));
    assert!(matches[0].claimed_constraints.contains(&C::DiffPairGap));
}),
        ("panel_matcher_diff_pair_with_optional_uncoupled", || {
    let rule = rule(
        "DiffPairWithUncoupledRule",
        &[(C::TrackWidth, Some(200000), None, None), (C::DiffPairGap, Some(100000), None, None), (C::MaxUncoupled, None, None, Some(5000000))],
    );
    let matches = DrcPanelMatcher::new().match_rule(&rule);
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].panel_type, P::RoutingDiffPair);
    assert_eq!(matches[0].claimed_constraints, set(&[C::TrackWidth, C::DiffPairGap, C::MaxUncoupled]));
}),
        ("panel_matcher_track_width_only", || {
    let matches = DrcPanelMatcher::new().match_rule(&rule("TrackWidthOnlyRule", &[(C::TrackWidth, Some(200000), Some(250000), Some(300000))]));
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].panel_type, P::RoutingWidth);
    assert!(matches[0].claimed_constraints.contains(&C::TrackWidth));
}),
        ("panel_matcher_text_height_and_thickness", || {
    let rule = rule("TextRule", &[(C::TextHeight, Some(1000000), None, None), (C::TextThickness, Some(150000), None, None)]);
    let matches = DrcPanelMatcher::new().match_rule(&rule);
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].panel_type, P::MinimumTextHeightAndThickness);
    assert_eq!(matches[0].claimed_constraints.len(), 2);
}),
        ("panel_matcher_length_constraint", || {
    let matches = DrcPanelMatcher::new().match_rule(&rule("LengthRule", &[(C::Length, Some(10000000), Some(30000000), Some(50000000))]));
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].panel_type, P::AbsoluteLength);
    assert!(matches[0].claimed_constraints.contains(&C::Length));
}),
        ("panel_matcher_length_and_skew_constraint", || {
    let rule = rule("MatchedLengthRule", &[(C::Length, Some(10000000), Some(30000000), Some(50000000)), (C::Skew, None, None, Some(1000000))]);
    let matches = DrcPanelMatcher::new().match_rule(&rule);
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].panel_type, P::MatchedLengthDiffPair);
    assert_eq!(matches[0].claimed_constraints, set(&[C::Length, C::Skew]));
}),
        ("panel_matcher_empty_rule", || {
    assert!(DrcPanelMatcher::new().match_rule(&rule("EmptyRule", &[])).is_empty());
}),
        ("panel_matcher_can_panel_load", || {
    let matcher = DrcPanelMatcher::new();
    let via_style_constraints = set(&[C::ViaDiameter, C::HoleSize]);
    let clearance_constraint = set(&[C::Clearance]);
    assert!(matcher.can_panel_load(P::ViaStyle, &via_style_constraints));
    assert!(!matcher.can_panel_load(P::ViaStyle, &clearance_constraint));
    assert!(matcher.can_panel_load(P::CustomRule, &via_style_constraints));
    assert!(matcher.can_panel_load(P::CustomRule, &clearance_constraint));
}),
        ("panel_matcher_get_panel_for_constraint", || {
    let matcher = DrcPanelMatcher::new();
    assert_eq!(matcher.get_panel_for_constraint(C::Clearance), P::MinimumClearance);
    assert_eq!(matcher.get_panel_for_constraint(C::EdgeClearance), P::CopperToEdgeClearance);
    assert_eq!(matcher.get_panel_for_constraint(C::HoleClearance), P::CopperToHoleClearance);
    assert_eq!(matcher.get_panel_for_constraint(C::HoleToHole), P::HoleToHoleDistance);
    assert_eq!(matcher.get_panel_for_constraint(C::SilkClearance), P::SilkToSilkClearance);
    assert_eq!(matcher.get_panel_for_constraint(C::TrackWidth), P::RoutingWidth);
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn rule_editor_loader() {
    let cases: &[(&str, fn())] = &[
        ("rule_loader_via_style_from_text", || {
    let rule_text = "(version 1)\n\
        (rule \"Via Test\"\n\
        \x20   (constraint via_diameter (min 0.5mm) (opt 0.6mm) (max 0.8mm))\n\
        \x20   (constraint hole_size (min 0.2mm) (opt 0.3mm) (max 0.4mm)))";
    let entries = DrcRuleLoader::new().load_from_string(rule_text);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].panel_type, P::ViaStyle);
    assert_eq!(entries[0].rule_name, "Via Test");
    let via = kind!(data(&entries[0]), ViaStyle);
    check_close(via.min_via_diameter, 0.5);
    check_close(via.max_via_diameter, 0.8);
    check_close(via.min_via_hole_size, 0.2);
    check_close(via.max_via_hole_size, 0.4);
}),
        ("rule_loader_routing_width_from_text", || {
    let rule_text = "(version 1)\n(rule \"Track Test\"\n    (constraint track_width (min 0.2mm) (opt 0.25mm) (max 0.3mm)))";
    let entries = DrcRuleLoader::new().load_from_string(rule_text);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].panel_type, P::RoutingWidth);
    assert_eq!(entries[0].rule_name, "Track Test");
    let width = kind!(data(&entries[0]), RoutingWidth);
    check_close(width.opt_width, 0.25);
    check_close(width.width_tolerance, 0.05);
}),
        ("rule_loader_diff_pair_from_text", || {
    let rule_text = "(version 1)\n\
        (rule \"Diff Pair Test\"\n\
        \x20   (constraint track_width (min 0.2mm) (opt 0.25mm) (max 0.3mm))\n\
        \x20   (constraint diff_pair_gap (min 0.1mm) (opt 0.15mm) (max 0.2mm))\n\
        \x20   (constraint diff_pair_uncoupled (max 5mm)))";
    let entries = DrcRuleLoader::new().load_from_string(rule_text);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].panel_type, P::RoutingDiffPair);
    let dp = kind!(data(&entries[0]), RoutingDiffPair);
    check_close(dp.opt_width, 0.25);
    check_close(dp.width_tolerance, 0.05);
    check_close(dp.opt_gap, 0.15);
    check_close(dp.gap_tolerance, 0.05);
    check_close(dp.max_uncoupled_length, 5.0);
}),
        ("rule_loader_split_rule_from_text", || {
    let rule_text = "(version 1)\n\
        (rule \"Split Test\"\n\
        \x20   (constraint via_diameter (min 0.5mm))\n\
        \x20   (constraint hole_size (min 0.2mm))\n\
        \x20   (constraint clearance (min 0.15mm)))";
    let entries = DrcRuleLoader::new().load_from_string(rule_text);
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0].panel_type, P::ViaStyle);
    assert_eq!(entries[0].rule_name, "Split Test");
    assert_eq!(entries[1].panel_type, P::MinimumClearance);
    assert_eq!(entries[1].rule_name, "Split Test");
    check_close(kind!(data(&entries[1]), NumericInput).numeric_input_value, 0.15);
}),
        ("rule_loader_vme_wren_clearance_under_fpga", || {
    let rule_text = "(version 1)\n\
        (rule \"clearance_under_fpga\"\n\
        \x20   (constraint clearance (min 0.1mm))\n\
        \x20   (constraint hole_size (min 0.2mm))\n\
        \x20   (constraint via_diameter (min 0.4mm))\n\
        \x20   (condition \"A.intersectsArea('underFPGA') || A.intersectsArea('underDDR')\"))";
    let entries = DrcRuleLoader::new().load_from_string(rule_text);
    assert_eq!(entries.len(), 2);
    let condition = "A.intersectsArea('underFPGA') || A.intersectsArea('underDDR')";
    assert_eq!(entries[0].panel_type, P::ViaStyle);
    assert_eq!(entries[0].rule_name, "clearance_under_fpga");
    assert_eq!(entries[0].condition, condition);
    assert_eq!(entries[1].panel_type, P::MinimumClearance);
    assert_eq!(entries[1].rule_name, "clearance_under_fpga");
    assert_eq!(entries[1].condition, condition);
    let via = kind!(data(&entries[0]), ViaStyle);
    check_close(via.min_via_diameter, 0.4);
    check_close(via.min_via_hole_size, 0.2);
    check_close(kind!(data(&entries[1]), NumericInput).numeric_input_value, 0.1);
}),
        ("rule_loader_text_height_thickness_from_text", || {
    let rule_text = "(version 1)\n(rule \"Text Test\"\n    (constraint text_height (min 1mm))\n    (constraint text_thickness (min 0.15mm)))";
    let entries = DrcRuleLoader::new().load_from_string(rule_text);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].panel_type, P::MinimumTextHeightAndThickness);
    let text = kind!(data(&entries[0]), MinimumTextHeightThickness);
    check_close(text.min_text_height, 1.0);
    check_close(text.min_text_thickness, 0.15);
}),
        ("rule_loader_absolute_length_from_text", || {
    let rule_text = "(version 1)\n(rule \"Length Test\"\n    (constraint length (min 10mm) (opt 30mm) (max 50mm)))";
    let entries = DrcRuleLoader::new().load_from_string(rule_text);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].panel_type, P::AbsoluteLength);
    assert_eq!(entries[0].rule_name, "Length Test");
    let length = kind!(data(&entries[0]), AbsoluteLengthTwo);
    check_close(length.minimum_length(), 10.0);
    check_close(length.opt_length, 30.0);
    check_close(length.maximum_length(), 50.0);
}),
        ("rule_loader_matched_length_with_skew", || {
    let rule_text = "(version 1)\n(rule \"DP Length Match\"\n    (constraint length (min 10mm) (opt 30mm) (max 50mm))\n    (constraint skew (max 1mm)))";
    let entries = DrcRuleLoader::new().load_from_string(rule_text);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].panel_type, P::MatchedLengthDiffPair);
    assert_eq!(entries[0].rule_name, "DP Length Match");
    let matched = kind!(data(&entries[0]), MatchedLengthDiffPair);
    check_close(matched.length.minimum_length(), 10.0);
    check_close(matched.length.opt_length, 30.0);
    check_close(matched.length.maximum_length(), 50.0);
    check_close(matched.max_skew, 1.0);
}),
        ("rule_loader_with_condition", || {
    let rule_text = "(version 1)\n(rule \"Conditional Test\"\n    (condition \"A.NetClass == 'Power'\")\n    (constraint clearance (min 0.3mm)))";
    let entries = DrcRuleLoader::new().load_from_string(rule_text);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].rule_name, "Conditional Test");
    assert_eq!(entries[0].condition, "A.NetClass == 'Power'");
    assert_eq!(data(&entries[0]).base.rule_condition, "A.NetClass == 'Power'");
}),
        ("rule_loader_multiple_rules", || {
    let rule_text = "(version 1)\n\
        (rule \"Rule A\"\n    (constraint clearance (min 0.2mm)))\n\
        (rule \"Rule B\"\n    (constraint track_width (min 0.15mm)))\n\
        (rule \"Rule C\"\n    (constraint via_diameter (min 0.5mm))\n    (constraint hole_size (min 0.3mm)))";
    let entries = DrcRuleLoader::new().load_from_string(rule_text);
    assert_eq!(entries.len(), 3);
    assert_eq!((entries[0].rule_name.as_str(), entries[0].panel_type), ("Rule A", P::MinimumClearance));
    assert_eq!((entries[1].rule_name.as_str(), entries[1].panel_type), ("Rule B", P::RoutingWidth));
    assert_eq!((entries[2].rule_name.as_str(), entries[2].panel_type), ("Rule C", P::ViaStyle));
}),
        ("rule_loader_empty_rule", || {
    let entries = DrcRuleLoader::new().load_from_string("(version 1)\n(rule \"Empty Rule\")");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].panel_type, P::CustomRule);
    assert_eq!(entries[0].rule_name, "Empty Rule");
}),
        ("rule_loader_invalid_text", || {
    assert!(DrcRuleLoader::new().load_from_string("not valid rule text at all").is_empty());
}),
        ("rule_loader_numeric_constraints", || {
    let rule_text = "(version 1)\n\
        (rule \"Edge Clearance\"\n    (constraint edge_clearance (min 0.5mm)))\n\
        (rule \"Hole Clearance\"\n    (constraint hole_clearance (min 0.3mm)))\n\
        (rule \"Courtyard\"\n    (constraint courtyard_clearance (min 0.25mm)))";
    let entries = DrcRuleLoader::new().load_from_string(rule_text);
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].panel_type, P::CopperToEdgeClearance);
    assert_eq!(entries[1].panel_type, P::CopperToHoleClearance);
    assert_eq!(entries[2].panel_type, P::CourtyardClearance);
}),
        ("integration_load_hole_clearance_rules", || {
    let rule_text = "(version 1)\n\
        (rule \"PTH to Track Clearance\"\n\
        \x20   (constraint hole_clearance (min 1.0mm))\n\
        \x20   (condition \"A.Type == 'Pad' && A.Pad_Type == 'Through-hole' && B.Type =='Track'\"))\n\
        (rule \"Max Drill Hole Size Mechanical\"\n\
        \x20   (constraint hole (max 2.0mm))\n\
        \x20   (condition \"A.Type == 'Pad'\"))";
    let entries = DrcRuleLoader::new().load_from_string(rule_text);
    assert!(entries.len() >= 2);
    assert_eq!(entries[0].panel_type, P::CopperToHoleClearance);
    assert_eq!(entries[0].rule_name, "PTH to Track Clearance");
    assert!(!entries[0].condition.is_empty());
    assert_eq!(entries[1].panel_type, P::HoleSize);
    assert_eq!(entries[1].rule_name, "Max Drill Hole Size Mechanical");
}),
        ("integration_load_edge_clearance_with_severity", || {
    let rule_text = "(version 1)\n(rule board_edge\n    (constraint edge_clearance (min 1mm))\n    (condition \"A.memberOf('board_edge')\")\n    (severity ignore))";
    let entries = DrcRuleLoader::new().load_from_string(rule_text);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].panel_type, P::CopperToEdgeClearance);
    assert_eq!(entries[0].rule_name, "board_edge");
    assert_eq!(entries[0].severity, Severity::Ignore);
}),
        ("integration_load_connection_width_rules", || {
    let rule_text = "(version 1)\n\
        (rule high_current_netclass\n    (constraint connection_width (min 0.16mm))\n    (condition \"A.NetClass == 'High_current'\"))\n\
        (rule high_current_area\n    (constraint connection_width (min 0.16mm))\n    (condition \"A.insideArea('high_current')\"))";
    let entries = DrcRuleLoader::new().load_from_string(rule_text);
    assert_eq!(entries.len(), 2);
    for entry in &entries {
        assert_eq!(entry.panel_type, P::MinimumConnectionWidth);
        assert!(!entry.condition.is_empty());
    }
}),
        ("integration_split_rule_preserves_order", || {
    let rule_text = "(version 1)\n\
        (rule \"Rule A\"\n    (constraint clearance (min 0.2mm)))\n\
        (rule \"Rule B\"\n    (constraint via_diameter (min 0.5mm))\n    (constraint hole_size (min 0.2mm))\n    (constraint track_width (min 0.15mm)))\n\
        (rule \"Rule C\"\n    (constraint edge_clearance (min 0.3mm)))";
    let entries = DrcRuleLoader::new().load_from_string(rule_text);
    assert!(entries.len() >= 4);

    let names: Vec<&str> = entries.iter().map(|entry| entry.rule_name.as_str()).collect();
    assert_eq!(names.iter().filter(|n| **n == "Rule A").count(), 1);
    assert!(names.iter().filter(|n| **n == "Rule B").count() >= 2);
    assert_eq!(names.iter().filter(|n| **n == "Rule C").count(), 1);

    let last_a = names.iter().rposition(|n| *n == "Rule A").expect("Rule A");
    let first_b = names.iter().position(|n| *n == "Rule B").expect("Rule B");
    let last_b = names.iter().rposition(|n| *n == "Rule B").expect("Rule B");
    let first_c = names.iter().position(|n| *n == "Rule C").expect("Rule C");
    assert!(last_a < first_b);
    assert!(last_b < first_c);
}),
        ("rule_loader_non_standard_orientation_falls_back_to_custom", || {
    let loader = DrcRuleLoader::new();
    for rule_text in [
        "(version 1)\n(rule \"Angled\"\n    (constraint assertion \"A.Orientation == 46 deg\")\n)",
        "(version 1)\n(rule Angled\n    (constraint assertion \"A.Orientation == 46 deg\")\n)",
    ] {
        let entries = loader.load_from_string(rule_text);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].panel_type, P::CustomRule);
        let text = kind!(data(&entries[0]), CustomRule);
        assert!(text.contains("46 deg"));
        assert!(!text.contains("Angled"));
    }
}),
        ("rule_loader_standard_orientation_loads_structured", || {
    let loader = DrcRuleLoader::new();
    for rule_text in [
        "(version 1)\n(rule \"Standard\"\n    (constraint assertion \"A.Orientation == 0 deg || A.Orientation == 90 deg\")\n)",
        "(version 1) (rule \"SingleLine\" (constraint assertion \"A.Orientation == 0 deg || A.Orientation == 90 deg\"))",
    ] {
        let entries = loader.load_from_string(rule_text);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].panel_type, P::AllowedOrientation);
        let o = kind!(data(&entries[0]), AllowedOrientation);
        assert!(o.allow_zero_degrees);
        assert!(o.allow_ninety_degrees);
        assert!(!o.allow_one_eighty_degrees);
        assert!(!o.allow_all_degrees);
    }
}),
        ("rule_loader_allow_all_orientation_loads_structured", || {
    let rule_text = "(version 1)\n(rule \"AllAngles\"\n    (constraint assertion \"A.Orientation == 0 deg || A.Orientation == 90 deg || A.Orientation == 180 deg || A.Orientation == 270 deg\")\n)";
    let entries = DrcRuleLoader::new().load_from_string(rule_text);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].panel_type, P::AllowedOrientation);
    let o = kind!(data(&entries[0]), AllowedOrientation);
    assert!(o.allow_all_degrees);
    assert!(o.allow_zero_degrees && o.allow_ninety_degrees && o.allow_one_eighty_degrees && o.allow_two_seventy_degrees);
}),
        ("rule_loader_permitted_layers_inner_layer_falls_back_to_custom", || {
    let rule_text = "(version 1)\n(rule \"InnerLayers\"\n    (constraint assertion \"A.Layer == 'F.Cu' || A.Layer == 'In1.Cu'\")\n)";
    let entries = DrcRuleLoader::new().load_from_string(rule_text);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].panel_type, P::CustomRule);
    assert!(kind!(data(&entries[0]), CustomRule).contains("In1.Cu"));
}),
        ("rule_loader_permitted_layers_standard_loads_structured", || {
    let rule_text = "(version 1)\n(rule \"StandardLayers\"\n    (constraint assertion \"A.Layer == 'F.Cu' || A.Layer == 'B.Cu'\")\n)";
    let entries = DrcRuleLoader::new().load_from_string(rule_text);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].panel_type, P::PermittedLayers);
    let layers = kind!(data(&entries[0]), PermittedLayers);
    assert!(layers.top_layer);
    assert!(layers.bottom_layer);
}),
        ("rule_loader_time_domain_length_loads_structured", || {
    let rule_text = "(version 1)\n(rule \"clk_delay\"\n    (constraint length (min 210ps) (max 230ps))\n)";
    let entries = DrcRuleLoader::new().load_from_string(rule_text);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].panel_type, P::AbsoluteLength);
    let length = kind!(data(&entries[0]), AbsoluteLengthTwo);
    assert!(length.is_time_domain);
    check_close(length.opt_length, 220.0);
    check_close(length.tolerance, 10.0);
}),
        ("rule_loader_time_domain_skew_still_falls_back_to_custom", || {
    let rule_text = "(version 1)\n(rule \"pair_ps\"\n    (constraint length (min 10mm) (opt 11mm) (max 12mm))\n    (constraint skew (max 5ps))\n)";
    let entries = DrcRuleLoader::new().load_from_string(rule_text);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].panel_type, P::CustomRule);
    assert!(kind!(data(&entries[0]), CustomRule).contains("5ps"));
}),
        ("rule_loader_spatial_length_stays_structured", || {
    let entries = DrcRuleLoader::new().load_from_string("(version 1)\n(rule \"len_mm\"\n    (constraint length (min 30mm) (opt 40mm) (max 50mm))\n)");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].panel_type, P::AbsoluteLength);
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn rule_editor_round_trips() {
    let cases: &[(&str, fn())] = &[
        ("rule_loader_matched_length_round_trip", || {
    let loader = DrcRuleLoader::new();
    let rule_text = "(version 1)\n(rule \"DP Match RT\"\n    (constraint length (min 10mm) (opt 30mm) (max 50mm))\n    (constraint skew (max 2.5mm)))";
    let mut entries = loader.load_from_string(rule_text);
    assert_eq!(entries.len(), 1);
    entries[0].was_edited = true;

    let saved_text = save(&entries);
    assert!(saved_text.contains("length"));
    assert!(saved_text.contains("skew"));
    assert!(saved_text.contains("2.5mm"));

    let reloaded = loader.load_from_string(&saved_text);
    assert_eq!(reloaded.len(), 1);
    assert_eq!(reloaded[0].panel_type, P::MatchedLengthDiffPair);
    let matched = kind!(data(&reloaded[0]), MatchedLengthDiffPair);
    check_close(matched.max_skew, 2.5);
    check_close(matched.length.minimum_length(), 10.0);
    check_close(matched.length.opt_length, 30.0);
    check_close(matched.length.maximum_length(), 50.0);
}),
        ("rule_loader_matched_length_within_diff_pairs", || {
    let loader = DrcRuleLoader::new();
    let rule_text =
        "(version 1)\n(rule \"DP Skew Within\"\n    (constraint length (min 10mm) (opt 30mm) (max 50mm))\n    (constraint skew (max 1mm) (within_diff_pairs)))";
    let mut entries = loader.load_from_string(rule_text);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].panel_type, P::MatchedLengthDiffPair);
    let matched = kind!(data(&entries[0]), MatchedLengthDiffPair);
    check_close(matched.max_skew, 1.0);
    assert!(matched.within_diff_pairs);

    entries[0].was_edited = true;
    let saved_text = save(&entries);
    assert!(saved_text.contains("within_diff_pairs"));

    let reloaded = loader.load_from_string(&saved_text);
    assert_eq!(reloaded.len(), 1);
    let matched = kind!(data(&reloaded[0]), MatchedLengthDiffPair);
    check_close(matched.max_skew, 1.0);
    assert!(matched.within_diff_pairs);
}),
        ("rule_loader_matched_length_without_within_diff_pairs", || {
    let rule_text = "(version 1)\n(rule \"DP Skew Bus\"\n    (constraint length (min 10mm) (opt 30mm) (max 50mm))\n    (constraint skew (max 2mm)))";
    let mut entries = DrcRuleLoader::new().load_from_string(rule_text);
    assert_eq!(entries.len(), 1);
    assert!(!kind!(data(&entries[0]), MatchedLengthDiffPair).within_diff_pairs);

    entries[0].was_edited = true;
    assert!(!save(&entries).contains("within_diff_pairs"));
}),
        ("rule_saver_load_save_round_trip", || {
    let loader = DrcRuleLoader::new();
    let mut entries = loader.load_from_string("(version 1)\n(rule \"RoundTripTest\"\n    (constraint clearance (min 0.25mm)))");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].rule_name, "RoundTripTest");
    entries[0].was_edited = true;

    let reloaded = loader.load_from_string(&save(&entries));
    assert_eq!(reloaded.len(), 1);
    assert_eq!(reloaded[0].rule_name, "RoundTripTest");
    assert_eq!(reloaded[0].panel_type, entries[0].panel_type);
}),
        ("integration_save_load_round_trip_multiple_rules", || {
    let loader = DrcRuleLoader::new();
    let original_text = "(version 1)\n\
        (rule ClearanceRule\n    (constraint clearance (min 0.2mm))\n    (condition \"A.NetClass == 'Power'\"))\n\
        (rule TrackWidthRule\n    (constraint track_width (min 0.15mm) (opt 0.2mm) (max 0.3mm)))";
    let mut entries = loader.load_from_string(original_text);
    assert_eq!(entries.len(), 2);
    for entry in &mut entries {
        entry.was_edited = true;
    }

    let reloaded = loader.load_from_string(&save(&entries));
    assert_eq!(reloaded.len(), 2);
    assert_eq!(reloaded[0].panel_type, entries[0].panel_type);
    assert_eq!(reloaded[1].panel_type, entries[1].panel_type);
    assert_eq!(reloaded[0].rule_name, "ClearanceRule");
    assert_eq!(reloaded[1].rule_name, "TrackWidthRule");
}),
        ("integration_save_load_via_style_round_trip", || {
    let loader = DrcRuleLoader::new();
    let original_text = "(version 1)\n\
        (rule \"Via Style\"\n\
        \x20   (constraint via_diameter (min 0.5mm) (opt 0.6mm) (max 0.8mm))\n\
        \x20   (constraint hole_size (min 0.2mm) (opt 0.3mm) (max 0.4mm)))";
    let mut entries = loader.load_from_string(original_text);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].panel_type, P::ViaStyle);
    let original = *kind!(data(&entries[0]), ViaStyle);

    entries[0].was_edited = true;
    let reloaded = loader.load_from_string(&save(&entries));
    assert_eq!(reloaded.len(), 1);
    assert_eq!(reloaded[0].panel_type, P::ViaStyle);
    let via = kind!(data(&reloaded[0]), ViaStyle);
    check_close(via.min_via_diameter, original.min_via_diameter);
    check_close(via.min_via_hole_size, original.min_via_hole_size);
}),
        ("integration_vias_under_smd_round_trip", || {
    let loader = DrcRuleLoader::new();
    let flags = |entry: &LoadedPanelEntry| {
        let v = kind!(data(entry), ViasUnderSmd);
        (v.disallow_through_vias, v.disallow_micro_vias, v.disallow_blind_vias, v.disallow_buried_vias)
    };

    let original_text = "(version 1)\n(rule \"ViasUnderSmdTest\"\n    (constraint disallow micro_via)\n    (condition \"A.Pad_Type == 'SMD' && A.insideArea('BGA*')\"))";
    let mut entries = loader.load_from_string(original_text);
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].panel_type, P::ViasUnderSmd);
    assert_eq!(flags(&entries[0]), (false, true, false, false));

    entries[0].was_edited = true;
    let saved_text = save(&entries);
    assert!(saved_text.contains("micro_via"));
    for absent in ["through_via", "blind_via", "buried_via"] {
        assert!(!saved_text.contains(absent));
    }

    let reloaded = loader.load_from_string(&saved_text);
    assert_eq!(reloaded.len(), 1);
    assert_eq!(flags(&reloaded[0]), (false, true, false, false));

    let blanket_text = "(version 1)\n(rule \"BlanketVia\"\n    (constraint disallow via)\n    (condition \"A.Pad_Type == 'SMD' && A.insideArea('BGA*')\"))";
    let entries = loader.load_from_string(blanket_text);
    assert_eq!(entries.len(), 1);
    assert_eq!(flags(&entries[0]), (true, true, true, true));

    let multi_text =
        "(version 1)\n(rule \"TwoVias\"\n    (constraint disallow through_via blind_via)\n    (condition \"A.Pad_Type == 'SMD' && A.insideArea('BGA*')\"))";
    let mut entries = loader.load_from_string(multi_text);
    assert_eq!(entries.len(), 1);
    assert_eq!(flags(&entries[0]), (true, false, true, false));

    entries[0].was_edited = true;
    let saved_text = save(&entries);
    assert!(saved_text.contains("through_via"));
    assert!(saved_text.contains("blind_via"));
    assert!(!saved_text.contains("micro_via"));
    assert!(!saved_text.contains("buried_via"));
}),
        ("round_trip_time_domain_length", || {
    let original =
        data_with("clk_delay", ConstraintKind::AbsoluteLengthTwo(AbsoluteLengthTwo { opt_length: 220.0, tolerance: 10.0, is_time_domain: true }), "length");
    let rule_text = original.generate_rule(&context(&original));
    for value in ["210ps", "220ps", "230ps"] {
        assert!(rule_text.contains(value));
    }

    let entries = DrcRuleLoader::new().load_from_string(&rule_text);
    assert_eq!(entries.len(), 1);
    let parsed = kind!(data(&entries[0]), AbsoluteLengthTwo);
    assert!(parsed.is_time_domain);
    check_close(parsed.opt_length, 220.0);
    check_close(parsed.tolerance, 10.0);
}),
        ("round_trip_length_without_opt", || {
    let entries = DrcRuleLoader::new().load_from_string("(version 1)\n(rule \"len_window\"\n    (constraint length (min 30mm) (max 50mm))\n)");
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].panel_type, P::AbsoluteLength);
    let loaded = data(&entries[0]);
    let length = kind!(loaded, AbsoluteLengthTwo);
    check_close(length.opt_length, 40.0);
    check_close(length.tolerance, 10.0);

    let context = RuleGenerationContext {
        rule_name: entries[0].rule_name.clone(),
        constraint_code: loaded.base.constraint_code.clone(),
        ..RuleGenerationContext::default()
    };
    let saved = loaded.generate_rule(&context);
    for value in ["30mm", "40mm", "50mm"] {
        assert!(saved.contains(value));
    }
}),
    ];
    crate::test_ref::run_cases(cases);
}

#[test]
fn rule_editor_saver() {
    let cases: &[(&str, fn())] = &[
        ("rule_saver_basic_generation", || {
    let entry = edited_entry(P::MinimumClearance, "TestClearance", numeric("TestClearance", 0.2, "clearance"));
    let result = save(&[entry]);
    assert!(result.contains("(version 1)"));
    assert!(result.contains("TestClearance"));
    assert!(result.contains("clearance"));
}),
        ("rule_saver_round_trip_preservation", || {
    let original = "(rule \"Preserved Rule\"\n\t(constraint clearance (min 0.5mm)))";
    let entry = LoadedPanelEntry {
        original_rule_text: original.to_string(),
        was_edited: false,
        ..edited_entry(P::MinimumClearance, "Preserved Rule", numeric("Preserved Rule", 0.5, "clearance"))
    };
    assert!(save(&[entry]).contains(original));
}),
        ("rule_saver_edited_rule_regenerated", || {
    let entry = LoadedPanelEntry {
        original_rule_text: "(rule \"EditedRule\"\n\t(constraint clearance (min 0.5mm)))".to_string(),
        ..edited_entry(P::MinimumClearance, "EditedRule", numeric("EditedRule", 0.3, "clearance"))
    };
    let result = save(&[entry]);
    assert!(!result.contains("0.5mm"));
    assert!(result.contains("EditedRule"));
}),
        ("rule_saver_via_style_rule", || {
    let entry = edited_entry(P::ViaStyle, "ViaTest", ConstraintData::new("ViaTest", ConstraintKind::ViaStyle(via_style(0.5, 0.8, 0.2, 0.4))));
    let result = save(&[entry]);
    assert!(result.contains("ViaTest"));
    assert!(result.contains("via_diameter"));
    assert!(result.contains("hole_size"));
}),
        ("rule_saver_multiple_entries", || {
    let entry1 = edited_entry(P::MinimumClearance, "RuleA", numeric("RuleA", 0.2, "clearance"));
    let entry2 =
        edited_entry(P::RoutingWidth, "RuleB", ConstraintData::new("RuleB", ConstraintKind::RoutingWidth(RoutingWidth { opt_width: 0.2, width_tolerance: 0.1 })));
    let result = save(&[entry1, entry2]);
    let pos_a = result.find("RuleA").expect("RuleA is saved");
    let pos_b = result.find("RuleB").expect("RuleB is saved");
    assert!(pos_a < pos_b);
}),
        ("rule_saver_with_condition", || {
    let mut data = numeric("ConditionalRule", 0.3, "clearance");
    data.base.rule_condition = "A.NetClass == 'Power'".to_string();
    let entry = LoadedPanelEntry { condition: "A.NetClass == 'Power'".to_string(), ..edited_entry(P::MinimumClearance, "ConditionalRule", data) };
    let result = save(&[entry]);
    assert!(result.contains("ConditionalRule"));
    assert!(result.contains("condition"));
    assert!(result.contains("Power"));
}),
        ("rule_saver_empty_entries", || {
    let result = save(&[]);
    assert!(result.contains("(version 1)"));
    assert_eq!(result.trim_end(), "(version 1)");
}),
        ("rule_saver_null_constraint_data", || {
    let entry = LoadedPanelEntry {
        panel_type: P::MinimumClearance,
        rule_name: "Null Data Rule".to_string(),
        was_edited: true,
        ..LoadedPanelEntry::default()
    };
    let result = save(&[entry]);
    assert!(result.contains("(version 1)"));
    assert!(!result.contains("Null Data Rule"));
}),
        ("rule_saver_preserves_quoted_name_with_spaces", || {
    let original_name = "Annular width: LEDs";
    let entry = edited_entry(P::MinimumClearance, original_name, numeric(original_name, 0.085, "annular_width"));
    let result = save(&[entry]);
    assert!(result.contains("\"Annular width: LEDs\""));
    assert!(!result.contains("Annular_width__LEDs"));

    let reloaded = DrcRuleLoader::new().load_from_string(&result);
    assert_eq!(reloaded.len(), 1);
    assert_eq!(reloaded[0].rule_name, original_name);
}),
        ("rule_saver_preserves_bare_symbol_name_unquoted", || {
    let entry = edited_entry(P::MinimumClearance, "My_Bare_Rule-1.0", numeric("My_Bare_Rule-1.0", 0.2, "clearance"));
    let result = save(&[entry]);
    assert!(result.contains("(rule My_Bare_Rule-1.0\n"));
    assert!(!result.contains("\"My_Bare_Rule-1.0\""));
}),
        ("rule_saver_quotes_name_starting_with_digit", || {
    let entry = edited_entry(P::MinimumClearance, "3.3V_Power", numeric("3.3V_Power", 0.2, "clearance"));
    let result = save(&[entry]);
    assert!(result.contains("\"3.3V_Power\""));

    let reloaded = DrcRuleLoader::new().load_from_string(&result);
    assert_eq!(reloaded.len(), 1);
    assert_eq!(reloaded[0].rule_name, "3.3V_Power");
}),
        ("rule_saver_diff_pair_rule", || {
    let entry = edited_entry(P::RoutingDiffPair, "DiffPairTest", ConstraintData::new("DiffPairTest", diff_pair(0.25, 0.05, 0.15, 0.05, 5.0)));
    let result = save(&[entry]);
    assert!(result.contains("DiffPairTest"));
    assert!(result.contains("track_width"));
    assert!(result.contains("diff_pair_gap"));
}),
        ("rule_saver_silk_to_soldermask_with_condition", || {
    let result = save(&[silk_entry(P::SilkToSoldermaskClearance, "SilkMaskTest", "A.NetClass == 'Power'", &[F_SILKS.0], 0.15)]);
    assert!(result.contains("L == 'F.Mask'"));
    assert!(result.contains("Power"));
    assert!(!result.contains("(layer"));
    assert_eq!(count(&result, "(condition"), 1);
}),
        ("rule_saver_silk_to_soldermask_no_extra_condition", || {
    let result = save(&[silk_entry(P::SilkToSoldermaskClearance, "SilkMaskSimple", "", &[B_SILKS.0], 0.1)]);
    assert!(result.contains("L == 'B.Mask'"));
    assert!(result.contains("(condition"));
    assert!(!result.contains("(layer"));
}),
        ("rule_saver_silk_to_silk_both_layers", || {
    let result = save(&[silk_entry(P::SilkToSilkClearance, "SilkSilkBoth", "", &[F_SILKS.0, B_SILKS.0], 0.2)]);
    assert!(result.contains("L == 'F.SilkS' || L == 'B.SilkS'"));
    assert!(result.contains("(condition"));
    assert!(!result.contains("(layer"));
}),
        ("rule_saver_silk_to_silk_front_only", || {
    let result = save(&[silk_entry(P::SilkToSilkClearance, "SilkSilkFront", "", &[F_SILKS.0], 0.2)]);
    assert!(result.contains("L == 'F.SilkS'"));
    assert!(!result.contains("B.SilkS"));
    assert!(result.contains("(condition"));
    assert!(!result.contains("(layer"));
}),
        ("rule_saver_silk_to_silk_with_condition", || {
    let result = save(&[silk_entry(P::SilkToSilkClearance, "SilkSilkCond", "A.NetClass == 'Signal'", &[F_SILKS.0], 0.2)]);
    assert!(result.contains("L == 'F.SilkS'"));
    assert!(result.contains("Signal"));
    assert_eq!(count(&result, "(condition"), 1);
}),
    ];
    crate::test_ref::run_cases(cases);
}

fn silk_entry(panel_type: P, rule_name: &str, condition: &str, layers: &[i32], value: f64) -> LoadedPanelEntry {
    let mut data = data_with(
        rule_name,
        ConstraintKind::NumericInput(NumericInput { panel: Some(panel_type), numeric_input_value: value }),
        "silk_clearance",
    );
    data.base.rule_condition = condition.to_string();
    let mut layer_condition = LayerSet::default();
    for &layer in layers {
        layer_condition.set(layer);
    }
    LoadedPanelEntry { condition: condition.to_string(), layer_condition, ..edited_entry(panel_type, rule_name, data) }
}

#[test]
fn vias_under_smd_clause_generation() {
    let clauses = |kind| data_with("TestRule", kind, "disallow_via").constraint_clauses();

    let all = clauses(vias_under_smd(true, true, true, true));
    assert_eq!(all.len(), 1);
    assert!(all[0].contains("disallow via"));
    assert!(!all[0].contains("through_via"));

    let micro = clauses(vias_under_smd(false, true, false, false));
    assert_eq!(micro.len(), 1);
    assert!(micro[0].contains("micro_via"));
    for absent in ["through_via", "blind_via", "buried_via"] {
        assert!(!micro[0].contains(absent));
    }

    let two = clauses(vias_under_smd(true, false, true, false));
    assert_eq!(two.len(), 1);
    assert!(two[0].contains("through_via"));
    assert!(two[0].contains("blind_via"));
    assert!(!two[0].contains("micro_via"));
    assert!(!two[0].contains("buried_via"));

    assert!(clauses(vias_under_smd(false, false, false, false)).is_empty());
}

#[test]
fn rule_body_excludes_comment_lines() {
    let rule_text = "(rule \"length_DDR_Byte0\"\n\
        \t# byte lane 0\n\
        \t# (constraint length (min 29.5mm) (max 30.5mm) (opt 30mm))\n\
        (constraint length (min 210ps) (max 230ps) (opt 223ps))\n\
        \t# tightened after bring-up\n\
        \t(condition \"A.NetClass == 'DDR4_BYTE0'\"))";

    let body = DrcRuleLoader::extract_rule_body(rule_text);
    assert!(body.starts_with("(constraint length (min 210ps)"));
    assert!(!body.contains("29.5mm"));
    assert!(!body.contains("byte lane"));
    assert!(!body.contains("bring-up"));
    assert!(body.contains("condition"));

    let comment = DrcRuleLoader::extract_rule_comment(rule_text);
    assert!(comment.contains("byte lane 0"));
    assert!(comment.contains("29.5mm"));
    assert!(comment.contains("bring-up"));
}

#[test]
fn kelvin_mode_saves_two_rules_of_one_name_and_condition_as_two_rules() {
    use super::enums::Mode;
    use super::rule_tree::RuleTree;
    let text = "(version 1)\n(rule mains1\n    (condition \"A.hasNetclass('L') && B.hasNetclass('N')\")\n    (constraint clearance (min 4mm))\n)\n(rule mains1\n    (condition \"A.hasNetclass('L') && B.hasNetclass('N')\")\n    (constraint creepage (min 10mm))\n)\n";
    let kelvin = RuleTree::load(DrcRuleLoader::new().load_with(text, Mode::Kelvin), Mode::Kelvin);
    assert!(kelvin.merged_names().is_empty());
    assert_eq!(count(&kelvin.text(None), "(rule mains1"), 2);
    let kicad = RuleTree::load(DrcRuleLoader::new().load_with(text, Mode::KiCad), Mode::KiCad);
    assert_eq!(count(&kicad.text(None), "(rule mains1"), 1);
}
