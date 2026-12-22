// Port of KiCad 10.0.8 pcbnew/drc/rule_editor/drc_re_rule_loader.cpp, drc_re_rule_loader.h and drc_re_loaded_rule.h.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use super::constraint_data::{
    AbsoluteLengthTwo, AllowedOrientation, ConstraintData, ConstraintKind, MatchedLengthDiffPair, MinimumTextHeightThickness,
    PermittedLayers, RoutingDiffPair, RoutingWidth, ViaStyle, ViaStyleType, ViasUnderSmd, wx_trim_left, wx_trim_right,
};
use super::enums::{ConstraintName, Mode};
use super::panel_matcher::DrcPanelMatcher;
use super::utils::{create_numeric_constraint_data, get_constraint_code, is_numeric_input_type};
use super::{Constraint, Rule, parse_rules_text};
use crate::libeval::drc_rule::{
    ConstraintOption, DRC_DISALLOW_BLIND_VIAS, DRC_DISALLOW_BURIED_VIAS, DRC_DISALLOW_MICRO_VIAS, DRC_DISALLOW_THROUGH_VIAS,
    DrcConstraintType, Severity,
};
use crate::libeval::layers::LayerSet;
use crate::pcb::layer::{B_SILKS, F_SILKS};

#[derive(Debug, Clone, PartialEq)]
pub struct LoadedPanelEntry {
    pub panel_type: ConstraintName,
    pub constraint_data: Option<ConstraintData>,
    pub rule_name: String,
    pub condition: String,
    pub severity: Severity,
    pub layer_condition: LayerSet,
    pub layer_source: String,
    pub original_rule_text: String,
    pub was_edited: bool,
    pub original_entry_count: i32,
    pub source_rule: Option<usize>,
}

impl Default for LoadedPanelEntry {
    fn default() -> Self {
        LoadedPanelEntry {
            panel_type: ConstraintName::CustomRule,
            constraint_data: None,
            rule_name: String::new(),
            condition: String::new(),
            severity: Severity::Undefined,
            layer_condition: LayerSet::default(),
            layer_source: String::new(),
            original_rule_text: String::new(),
            was_edited: false,
            original_entry_count: 1,
            source_rule: None,
        }
    }
}

fn to_mm(value: i32) -> f64 {
    f64::from(value) / 1000000.0
}

fn to_ps(value: i32) -> f64 {
    f64::from(value) / 1e6
}

fn is_symmetric_min_opt_max(constraint: Option<&Constraint>) -> bool {
    let Some(constraint) = constraint else {
        return true;
    };
    let value = &constraint.value;
    if !value.has_min() || !value.has_opt() || !value.has_max() {
        return true;
    }
    value.opt() - value.min() == value.max() - value.opt()
}

fn make_custom_rule_data(rule: &Rule) -> ConstraintData {
    ConstraintData::new(&rule.name, ConstraintKind::CustomRule(String::new()))
}

fn strip_quotes(source: &str) -> String {
    if source.starts_with('\'') && source.ends_with('\'') {
        return source.get(1..source.len().saturating_sub(1).max(1)).unwrap_or("").to_string();
    }
    source.to_string()
}

pub struct DrcRuleLoader {
    matcher: DrcPanelMatcher,
}

impl Default for DrcRuleLoader {
    fn default() -> Self {
        DrcRuleLoader::new()
    }
}

impl DrcRuleLoader {
    pub fn new() -> DrcRuleLoader {
        DrcRuleLoader { matcher: DrcPanelMatcher::new() }
    }

    pub fn extract_rule_body(original_text: &str) -> String {
        let kept: Vec<&str> = original_text.split('\n').filter(|line| !wx_trim_left(line).starts_with('#')).collect();
        let text = kept.join("\n");

        let Some(rule_keyword) = text.find("rule ") else {
            return original_text.to_string();
        };
        let Some(body_start) = text[rule_keyword + 5..].find('(').map(|offset| rule_keyword + 5 + offset) else {
            return original_text.to_string();
        };

        let mut body = wx_trim_right(&text[body_start..]);
        if let Some(stripped) = body.strip_suffix(')') {
            body = stripped;
        }
        wx_trim_right(body).to_string()
    }

    pub fn extract_rule_comment(original_text: &str) -> String {
        let mut comment = String::new();
        for line in original_text.split('\n') {
            let trimmed = wx_trim_left(line);
            if let Some(comment_line) = trimmed.strip_prefix('#') {
                if !comment.is_empty() {
                    comment.push('\n');
                }
                comment.push_str(wx_trim_left(comment_line));
            }
        }
        comment
    }

    fn clean_stripped_condition(condition: &str) -> String {
        let mut cleaned = condition.to_string();
        loop {
            let prev = cleaned.clone();
            cleaned = cleaned.replace("()", "");
            if cleaned == prev {
                break;
            }
        }

        cleaned = cleaned.replace("&& &&", "&&");
        cleaned = cleaned.replace("|| ||", "||");
        let mut cleaned = wx_trim_left(wx_trim_right(&cleaned)).to_string();
        for op in ["&&", "||"] {
            if let Some(rest) = cleaned.strip_prefix(op) {
                cleaned = wx_trim_left(rest).to_string();
            }
            if let Some(rest) = cleaned.strip_suffix(op) {
                cleaned = wx_trim_right(rest).to_string();
            }
        }
        cleaned
    }

    fn create_constraint_data(&self, panel: ConstraintName, rule: &Rule, claimed_constraints: &BTreeSet<DrcConstraintType>) -> ConstraintData {
        let find = |ty| rule.find_constraint(ty);

        match panel {
            ConstraintName::ViaStyle => {
                let mut via = ViaStyle::default();
                if let Some(via_dia) = find(DrcConstraintType::ViaDiameter) {
                    via.min_via_diameter = to_mm(via_dia.value.min());
                    via.max_via_diameter = to_mm(via_dia.value.max());
                }
                if let Some(hole_size) = find(DrcConstraintType::HoleSize) {
                    via.min_via_hole_size = to_mm(hole_size.value.min());
                    via.max_via_hole_size = to_mm(hole_size.value.max());
                }

                let mut cleaned = None;
                if let Some(condition) = &rule.condition {
                    let expr = condition.expression();
                    if expr.contains("'Micro'") {
                        via.via_type = ViaStyleType::Micro;
                    } else if expr.contains("'Through'") {
                        via.via_type = ViaStyleType::Through;
                    } else if expr.contains("'Blind'") {
                        via.via_type = ViaStyleType::Blind;
                    } else if expr.contains("'Buried'") {
                        via.via_type = ViaStyleType::Buried;
                    }

                    let mut cleaned_condition = expr.to_string();
                    for via_type in ["Micro", "Through", "Blind", "Buried"] {
                        cleaned_condition = cleaned_condition.replace(&format!("A.Via_Type == '{via_type}'"), "");
                    }
                    cleaned = Some(Self::clean_stripped_condition(&cleaned_condition));
                }

                let mut data = ConstraintData::new(&rule.name, ConstraintKind::ViaStyle(via));
                data.base.constraint_code = "via_style".to_string();
                if let Some(cleaned) = cleaned {
                    data.base.rule_condition = cleaned;
                }
                data
            }

            ConstraintName::RoutingDiffPair => {
                let track_width = find(DrcConstraintType::TrackWidth);
                let diff_gap = find(DrcConstraintType::DiffPairGap);
                let uncoupled = find(DrcConstraintType::MaxUncoupled);

                if !is_symmetric_min_opt_max(track_width) || !is_symmetric_min_opt_max(diff_gap) {
                    return make_custom_rule_data(rule);
                }

                let mut dp = RoutingDiffPair::default();
                if let Some(track_width) = track_width {
                    let opt = to_mm(track_width.value.opt());
                    let min = to_mm(track_width.value.min());
                    dp.opt_width = opt;
                    dp.width_tolerance = opt - min;
                }
                if let Some(diff_gap) = diff_gap {
                    let opt = to_mm(diff_gap.value.opt());
                    let min = to_mm(diff_gap.value.min());
                    dp.opt_gap = opt;
                    dp.gap_tolerance = opt - min;
                }
                if let Some(uncoupled) = uncoupled {
                    dp.max_uncoupled_length = to_mm(uncoupled.value.max());
                }

                let mut data = ConstraintData::new(&rule.name, ConstraintKind::RoutingDiffPair(dp));
                data.base.constraint_code = "diff_pair_gap".to_string();
                data
            }

            ConstraintName::MinimumTextHeightAndThickness => {
                let mut text = MinimumTextHeightThickness::default();
                if let Some(text_height) = find(DrcConstraintType::TextHeight) {
                    text.min_text_height = to_mm(text_height.value.min());
                }
                if let Some(text_thickness) = find(DrcConstraintType::TextThickness) {
                    text.min_text_thickness = to_mm(text_thickness.value.min());
                }
                let mut data = ConstraintData::new(&rule.name, ConstraintKind::MinimumTextHeightThickness(text));
                data.base.constraint_code = "text_height".to_string();
                data
            }

            ConstraintName::RoutingWidth => {
                let track_width = find(DrcConstraintType::TrackWidth);
                if !is_symmetric_min_opt_max(track_width) {
                    return make_custom_rule_data(rule);
                }

                let mut width = RoutingWidth::default();
                if let Some(track_width) = track_width {
                    let opt = to_mm(track_width.value.opt());
                    let min = to_mm(track_width.value.min());
                    width.opt_width = opt;
                    width.width_tolerance = opt - min;
                }
                let mut data = ConstraintData::new(&rule.name, ConstraintKind::RoutingWidth(width));
                data.base.constraint_code = "track_width".to_string();
                data
            }

            ConstraintName::AbsoluteLength => {
                let length = find(DrcConstraintType::Length);
                if !is_symmetric_min_opt_max(length) {
                    return make_custom_rule_data(rule);
                }

                let mut data_length = AbsoluteLengthTwo::default();
                if let Some(length) = length {
                    let time_domain = length.get_option(ConstraintOption::TimeDomain);
                    let convert = |value: i32| if time_domain { to_ps(value) } else { to_mm(value) };
                    let min = convert(length.value.min());
                    let max = convert(length.value.max());
                    let opt = if length.value.has_opt() { convert(length.value.opt()) } else { (min + max) / 2.0 };
                    data_length.is_time_domain = time_domain;
                    data_length.opt_length = opt;
                    data_length.tolerance = (max - min) / 2.0;
                }
                let mut data = ConstraintData::new(&rule.name, ConstraintKind::AbsoluteLengthTwo(data_length));
                data.base.constraint_code = "length".to_string();
                data
            }

            ConstraintName::MatchedLengthDiffPair => {
                let length = find(DrcConstraintType::Length);
                if !is_symmetric_min_opt_max(length) {
                    return make_custom_rule_data(rule);
                }

                let mut matched = MatchedLengthDiffPair::default();
                if let Some(length) = length {
                    let min_mm = to_mm(length.value.min());
                    let opt_mm = to_mm(length.value.opt());
                    let max_mm = to_mm(length.value.max());
                    matched.length.opt_length = opt_mm;
                    matched.length.tolerance = (max_mm - min_mm) / 2.0;
                }
                if let Some(skew) = find(DrcConstraintType::Skew) {
                    matched.max_skew = to_mm(skew.value.max());
                    matched.within_diff_pairs = skew.get_option(ConstraintOption::SkewWithinDiffPairs);
                }
                let mut data = ConstraintData::new(&rule.name, ConstraintKind::MatchedLengthDiffPair(matched));
                data.base.constraint_code = "length".to_string();
                data
            }

            ConstraintName::PermittedLayers => {
                let mut layers = PermittedLayers::default();
                if let Some(expr) = find(DrcConstraintType::Assertion).and_then(|c| c.test.as_ref()).map(|test| test.expression()) {
                    layers.top_layer = expr.contains("F.Cu");
                    layers.bottom_layer = expr.contains("B.Cu");

                    let remaining = expr.replace("A.Layer == 'F.Cu'", "").replace("A.Layer == 'B.Cu'", "");
                    if remaining.contains("A.Layer") {
                        return make_custom_rule_data(rule);
                    }
                }
                ConstraintData::new(&rule.name, ConstraintKind::PermittedLayers(layers))
            }

            ConstraintName::AllowedOrientation => {
                let mut orientation = AllowedOrientation::default();
                let expr = find(DrcConstraintType::Assertion).and_then(|c| c.test.as_ref()).map(|test| test.expression().to_string());
                let custom = match expr {
                    Some(expr) => {
                        orientation.allow_zero_degrees = expr.contains("== 0 deg");
                        orientation.allow_ninety_degrees = expr.contains("== 90 deg");
                        orientation.allow_one_eighty_degrees = expr.contains("== 180 deg");
                        orientation.allow_two_seventy_degrees = expr.contains("== 270 deg");

                        let all = [
                            orientation.allow_zero_degrees,
                            orientation.allow_ninety_degrees,
                            orientation.allow_one_eighty_degrees,
                            orientation.allow_two_seventy_degrees,
                        ];
                        if all.iter().all(|&a| a) {
                            orientation.set_is_all_degrees_allowed(true);
                        }
                        !all.iter().any(|&a| a)
                    }
                    None => {
                        orientation.set_is_all_degrees_allowed(true);
                        false
                    }
                };
                if custom {
                    return make_custom_rule_data(rule);
                }
                let mut data = ConstraintData::new(&rule.name, ConstraintKind::AllowedOrientation(orientation));
                data.base.constraint_code = "allowed_orientation".to_string();
                data
            }

            ConstraintName::ViasUnderSmd => {
                let mut vias = ViasUnderSmd::default();
                if let Some(constraint) = find(DrcConstraintType::Disallow) {
                    let flags = constraint.disallow_flags;
                    vias.disallow_through_vias = flags & DRC_DISALLOW_THROUGH_VIAS != 0;
                    vias.disallow_micro_vias = flags & DRC_DISALLOW_MICRO_VIAS != 0;
                    vias.disallow_blind_vias = flags & DRC_DISALLOW_BLIND_VIAS != 0;
                    vias.disallow_buried_vias = flags & DRC_DISALLOW_BURIED_VIAS != 0;
                }
                let mut data = ConstraintData::new(&rule.name, ConstraintKind::ViasUnderSmd(vias));
                data.base.constraint_code = "disallow_via".to_string();
                data
            }

            ConstraintName::CustomRule => make_custom_rule_data(rule),

            _ if is_numeric_input_type(panel) => {
                let mut numeric = create_numeric_constraint_data(panel);
                if let Some((ty, constraint)) = claimed_constraints.iter().find_map(|&ty| find(ty).map(|constraint| (ty, constraint))) {
                    numeric.numeric_input_value = match ty {
                        DrcConstraintType::ViaCount => f64::from(constraint.value.max()),
                        DrcConstraintType::MinResolvedSpokes => f64::from(constraint.value.min()),
                        _ => to_mm(constraint.value.min()),
                    };
                }
                let mut data = ConstraintData::new(&rule.name, ConstraintKind::NumericInput(numeric));
                data.base.constraint_code = get_constraint_code(panel).to_string();
                data
            }

            _ => make_custom_rule_data(rule),
        }
    }

    pub fn load_rule(&self, rule: &Rule, original_text: &str) -> Vec<LoadedPanelEntry> {
        let mut entries: Vec<LoadedPanelEntry> = Vec::new();

        let condition = rule.condition.as_ref().map_or(String::new(), |condition| condition.expression().to_string());

        let fits_structured_panels = !rule.constraints.iter().any(|constraint| {
            constraint.get_option(ConstraintOption::TimeDomain)
                && !(constraint.ty == DrcConstraintType::Length && rule.constraints.len() == 1)
        });

        let matches = if fits_structured_panels { self.matcher.match_rule(rule) } else { Vec::new() };

        let comment = Self::extract_rule_comment(original_text);
        let layer_source = strip_quotes(&rule.layer_source);

        for mut panel_match in matches {
            if panel_match.panel_type == ConstraintName::PermittedLayers
                && panel_match.claimed_constraints.contains(&DrcConstraintType::Assertion)
            {
                if let Some(expr) = rule.find_constraint(DrcConstraintType::Assertion).and_then(|c| c.test.as_ref()).map(|t| t.expression()) {
                    if expr.contains("Orientation") && !expr.contains("Layer") {
                        panel_match.panel_type = ConstraintName::AllowedOrientation;
                    }
                }
            }

            if panel_match.panel_type == ConstraintName::SilkToSilkClearance
                && panel_match.claimed_constraints.contains(&DrcConstraintType::SilkClearance)
            {
                if !condition.is_empty() && (condition.contains("L == 'F.Mask'") || condition.contains("L == 'B.Mask'")) {
                    panel_match.panel_type = ConstraintName::SilkToSoldermaskClearance;
                } else if !condition.is_empty() && !condition.contains("L == 'F.SilkS'") && !condition.contains("L == 'B.SilkS'") {
                    panel_match.panel_type = ConstraintName::CustomRule;
                }
            }

            let mut constraint_data = self.create_constraint_data(panel_match.panel_type, rule, &panel_match.claimed_constraints);

            let custom_fallback = constraint_data.is_custom_rule();
            if custom_fallback && panel_match.panel_type != ConstraintName::CustomRule {
                panel_match.panel_type = ConstraintName::CustomRule;
            }

            if panel_match.panel_type == ConstraintName::SilkToSoldermaskClearance {
                let mut cleaned_condition = condition.clone();
                if condition.contains("L == 'F.Mask' || L == 'B.Mask'") {
                    constraint_data.base.layers = vec![F_SILKS, B_SILKS];
                    constraint_data.base.layer_source = String::new();
                    cleaned_condition = cleaned_condition.replace("L == 'F.Mask' || L == 'B.Mask'", "");
                } else {
                    let is_front = condition.contains("F.Mask");
                    constraint_data.base.layers = vec![if is_front { F_SILKS } else { B_SILKS }];
                    constraint_data.base.layer_source = if is_front { "F.SilkS" } else { "B.SilkS" }.to_string();
                    cleaned_condition = cleaned_condition.replace("L == 'F.Mask'", "").replace("L == 'B.Mask'", "");
                }
                constraint_data.base.rule_condition = Self::clean_stripped_condition(&cleaned_condition);
            }

            if panel_match.panel_type == ConstraintName::SilkToSilkClearance {
                let mut cleaned_condition = condition.clone();
                if condition.contains("L == 'F.SilkS' || L == 'B.SilkS'") {
                    constraint_data.base.layers = vec![F_SILKS, B_SILKS];
                    constraint_data.base.layer_source = String::new();
                    cleaned_condition = cleaned_condition.replace("L == 'F.SilkS' || L == 'B.SilkS'", "");
                } else if condition.contains("L == 'F.SilkS'") || condition.contains("L == 'B.SilkS'") {
                    let is_front = condition.contains("F.SilkS");
                    constraint_data.base.layers = vec![if is_front { F_SILKS } else { B_SILKS }];
                    constraint_data.base.layer_source = if is_front { "F.SilkS" } else { "B.SilkS" }.to_string();
                    cleaned_condition = cleaned_condition.replace("L == 'F.SilkS'", "").replace("L == 'B.SilkS'", "");
                }
                constraint_data.base.rule_condition = Self::clean_stripped_condition(&cleaned_condition);
            }

            if panel_match.panel_type == ConstraintName::ViasUnderSmd {
                let cleaned_condition = condition.replace("A.Pad_Type == 'SMD'", "").replace("B.Pad_Type == 'SMD'", "");
                constraint_data.base.rule_condition = Self::clean_stripped_condition(&cleaned_condition);
            }

            if panel_match.panel_type == ConstraintName::CustomRule && custom_fallback {
                constraint_data.kind = ConstraintKind::CustomRule(Self::extract_rule_body(original_text));
            }

            if !matches!(
                panel_match.panel_type,
                ConstraintName::ViaStyle
                    | ConstraintName::SilkToSoldermaskClearance
                    | ConstraintName::SilkToSilkClearance
                    | ConstraintName::ViasUnderSmd
            ) {
                constraint_data.base.rule_condition = condition.clone();
            }

            if !comment.is_empty() {
                constraint_data.base.comment = comment.clone();
            }

            entries.push(LoadedPanelEntry {
                panel_type: panel_match.panel_type,
                constraint_data: Some(constraint_data),
                rule_name: rule.name.clone(),
                condition: condition.clone(),
                severity: rule.severity,
                layer_condition: rule.layer_condition,
                layer_source: layer_source.clone(),
                original_rule_text: if entries.is_empty() { original_text.to_string() } else { String::new() },
                ..LoadedPanelEntry::default()
            });
        }

        if entries.is_empty() {
            let mut custom_data = ConstraintData::new(&rule.name, ConstraintKind::CustomRule(Self::extract_rule_body(original_text)));
            custom_data.base.rule_condition = condition.clone();
            if !comment.is_empty() {
                custom_data.base.comment = comment;
            }

            entries.push(LoadedPanelEntry {
                panel_type: ConstraintName::CustomRule,
                constraint_data: Some(custom_data),
                rule_name: rule.name.clone(),
                condition,
                severity: rule.severity,
                layer_condition: rule.layer_condition,
                layer_source,
                original_rule_text: original_text.to_string(),
                ..LoadedPanelEntry::default()
            });
        }

        let count = entries.len() as i32;
        for entry in &mut entries {
            entry.original_entry_count = count;
        }

        entries
    }

    pub fn load_from_string(&self, rules_text: &str) -> Vec<LoadedPanelEntry> {
        self.load_with(rules_text, Mode::KiCad)
    }

    pub fn load_with(&self, rules_text: &str, mode: Mode) -> Vec<LoadedPanelEntry> {
        let mut text = rules_text.to_string();
        if !text.contains("(version") {
            text.insert_str(0, "(version 1)\n");
        }

        let Ok(parsed_rules) = parse_rules_text(&text, "Rule Loader") else {
            return Vec::new();
        };

        let mut seen: Vec<&str> = Vec::new();
        parsed_rules
            .iter()
            .enumerate()
            .flat_map(|(index, rule)| {
                let occurrence = match mode {
                    Mode::KiCad => 0,
                    Mode::Kelvin => seen.iter().filter(|&&name| name == rule.name).count(),
                };
                seen.push(&rule.name);
                let original_text = Self::extract_rule_text(rules_text, &rule.name, occurrence);
                let mut entries = self.load_rule(rule, &original_text);
                if mode == Mode::Kelvin {
                    entries.iter_mut().for_each(|entry| entry.source_rule = Some(index));
                }
                entries
            })
            .collect()
    }

    pub fn extract_rule_text(content: &str, rule_name: &str, occurrence: usize) -> String {
        let quoted_search = format!("(rule \"{rule_name}\"");
        let unquoted_search = format!("(rule {rule_name}");

        let quoted: Vec<usize> = content.match_indices(&quoted_search).map(|(start, _)| start).collect();
        let starts = if quoted.is_empty() {
            content
                .match_indices(&unquoted_search)
                .map(|(start, _)| start)
                .filter(|start| {
                    let after_match = start + unquoted_search.len();
                    after_match >= content.len() || matches!(content.as_bytes()[after_match], b')' | b' ' | b'\n' | b'\r' | b'\t')
                })
                .collect()
        } else {
            quoted
        };

        let Some(&start_pos) = starts.get(occurrence) else {
            return String::new();
        };

        let mut paren_count = 0;
        let mut end_pos = start_pos;
        let mut in_string = false;
        let mut escaped = false;

        for (i, c) in content.bytes().enumerate().skip(start_pos) {
            if escaped {
                escaped = false;
                continue;
            }
            match c {
                b'\\' => escaped = true,
                b'"' => in_string = !in_string,
                _ if in_string => {}
                b'(' => paren_count += 1,
                b')' => {
                    paren_count -= 1;
                    if paren_count == 0 {
                        end_pos = i;
                        break;
                    }
                }
                _ => {}
            }
        }

        if paren_count != 0 {
            return String::new();
        }

        content[start_pos..=end_pos].to_string()
    }

    pub fn load_file(&self, path: &Path) -> Vec<LoadedPanelEntry> {
        match fs::read_to_string(path) {
            Ok(content) => self.load_from_string(&content),
            Err(_) => Vec::new(),
        }
    }
}
