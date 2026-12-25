// Port of KiCad 10.0.8 pcbnew/drc/rule_editor/drc_re_base_constraint_data.h, include/dialogs/rule_editor_data_base.h, and the constraint data of pcbnew/drc/rule_editor/ (drc_re_*_constraint_data.h, drc_re_numeric_constraint_types.h).

use super::enums::{ConstraintName, RuleGenerationContext, ValidationResult};
use crate::font::strings::{EscapeContext, escape_string};
use crate::libeval::drc_rule::Severity;
use crate::pcb::layer::PcbLayerId;

#[derive(Debug, Clone, PartialEq)]
pub struct BaseConstraintData {
    pub rule_name: String,
    pub comment: String,
    pub is_new: bool,
    pub layers: Vec<PcbLayerId>,
    pub layer_source: String,
    pub rule_condition: String,
    pub constraint_code: &'static str,
    pub generated_rule: String,
    pub original_rule_text: String,
    pub was_edited: bool,
    pub original_entry_count: i32,
    pub source_rule: Option<usize>,
    pub severity: Severity,
}

impl Default for BaseConstraintData {
    fn default() -> Self {
        BaseConstraintData {
            rule_name: String::new(),
            comment: String::new(),
            is_new: false,
            layers: Vec::new(),
            layer_source: String::new(),
            rule_condition: String::new(),
            constraint_code: "",
            generated_rule: String::new(),
            original_rule_text: String::new(),
            was_edited: false,
            original_entry_count: 1,
            source_rule: None,
            severity: Severity::Undefined,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct NumericInput {
    pub panel: Option<ConstraintName>,
    pub numeric_input_value: f64,
}

impl NumericInput {
    pub fn is_integer_only(&self) -> bool {
        matches!(self.panel, Some(ConstraintName::MaximumViaCount | ConstraintName::MinimumThermalReliefSpokeCount))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AbsoluteLengthTwo {
    pub opt_length: f64,
    pub tolerance: f64,
    pub is_time_domain: bool,
}

impl AbsoluteLengthTwo {
    pub fn minimum_length(&self) -> f64 {
        self.opt_length - self.tolerance
    }

    pub fn maximum_length(&self) -> f64 {
        self.opt_length + self.tolerance
    }

    fn validate(&self) -> ValidationResult {
        let mut result = ValidationResult::default();
        if self.opt_length <= 0.0 {
            result.add_error("Optimum Length must be greater than 0");
        }
        if self.tolerance < 0.0 {
            result.add_error("Tolerance must be greater than or equal to 0");
        }
        if result.is_valid && self.minimum_length() < 0.0 {
            result.add_error("Tolerance is too large: resulting minimum length is negative");
        }
        result
    }

    fn constraint_clauses(&self, constraint_code: &str) -> Vec<String> {
        let unit = if self.is_time_domain { "ps" } else { "mm" };
        let format_distance = |value: f64| format!("{}{unit}", format_double(value));
        let code = if constraint_code.is_empty() { "length" } else { constraint_code };
        vec![format!(
            "(constraint {code} (min {}) (opt {}) (max {}))",
            format_distance(self.minimum_length()),
            format_distance(self.opt_length),
            format_distance(self.maximum_length())
        )]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MatchedLengthDiffPair {
    pub length: AbsoluteLengthTwo,
    pub max_skew: f64,
    pub within_diff_pairs: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct AllowedOrientation {
    pub allow_zero_degrees: bool,
    pub allow_ninety_degrees: bool,
    pub allow_one_eighty_degrees: bool,
    pub allow_two_seventy_degrees: bool,
    pub allow_all_degrees: bool,
}

impl AllowedOrientation {
    pub fn new(zero: bool, ninety: bool, one_eighty: bool, two_seventy: bool, all: bool) -> AllowedOrientation {
        AllowedOrientation {
            allow_zero_degrees: zero || all,
            allow_ninety_degrees: ninety || all,
            allow_one_eighty_degrees: one_eighty || all,
            allow_two_seventy_degrees: two_seventy || all,
            allow_all_degrees: all,
        }
    }

    pub fn set_is_all_degrees_allowed(&mut self, allow_all_degrees: bool) {
        self.allow_all_degrees = allow_all_degrees;
        if allow_all_degrees {
            self.allow_zero_degrees = true;
            self.allow_ninety_degrees = true;
            self.allow_one_eighty_degrees = true;
            self.allow_two_seventy_degrees = true;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MinimumTextHeightThickness {
    pub min_text_height: f64,
    pub min_text_thickness: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PermittedLayers {
    pub top_layer: bool,
    pub bottom_layer: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RoutingWidth {
    pub opt_width: f64,
    pub width_tolerance: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RoutingDiffPair {
    pub opt_width: f64,
    pub width_tolerance: f64,
    pub opt_gap: f64,
    pub gap_tolerance: f64,
    pub max_uncoupled_length: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViaStyleType {
    #[default]
    Any,
    Through,
    Micro,
    Blind,
    Buried,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ViaStyle {
    pub min_via_diameter: f64,
    pub max_via_diameter: f64,
    pub min_via_hole_size: f64,
    pub max_via_hole_size: f64,
    pub via_type: ViaStyleType,
}

impl ViaStyle {
    pub fn via_type_condition(&self) -> &'static str {
        match self.via_type {
            ViaStyleType::Through => "A.Via_Type == 'Through'",
            ViaStyleType::Micro => "A.Via_Type == 'Micro'",
            ViaStyleType::Blind => "A.Via_Type == 'Blind'",
            ViaStyleType::Buried => "A.Via_Type == 'Buried'",
            ViaStyleType::Any => "",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ViasUnderSmd {
    pub disallow_through_vias: bool,
    pub disallow_micro_vias: bool,
    pub disallow_blind_vias: bool,
    pub disallow_buried_vias: bool,
}

impl Default for ViasUnderSmd {
    fn default() -> Self {
        ViasUnderSmd { disallow_through_vias: true, disallow_micro_vias: true, disallow_blind_vias: true, disallow_buried_vias: true }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConstraintKind {
    NumericInput(NumericInput),
    BoolInput(bool),
    CustomRule(String),
    AbsoluteLengthTwo(AbsoluteLengthTwo),
    MatchedLengthDiffPair(MatchedLengthDiffPair),
    AllowedOrientation(AllowedOrientation),
    MinimumTextHeightThickness(MinimumTextHeightThickness),
    PermittedLayers(PermittedLayers),
    RoutingWidth(RoutingWidth),
    RoutingDiffPair(RoutingDiffPair),
    ViaStyle(ViaStyle),
    ViasUnderSmd(ViasUnderSmd),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConstraintData {
    pub base: BaseConstraintData,
    pub kind: ConstraintKind,
}

impl ConstraintData {
    pub fn new(rule_name: &str, kind: ConstraintKind) -> ConstraintData {
        ConstraintData { base: BaseConstraintData { rule_name: rule_name.to_string(), ..BaseConstraintData::default() }, kind }
    }

    pub fn is_custom_rule(&self) -> bool {
        matches!(self.kind, ConstraintKind::CustomRule(_))
    }

    pub fn validate(&self) -> ValidationResult {
        let mut result = ValidationResult::default();
        match &self.kind {
            ConstraintKind::NumericInput(numeric) => {
                if numeric.numeric_input_value <= 0.0 {
                    result.add_error("Numeric input value must be greater than 0");
                }
            }
            ConstraintKind::BoolInput(_) => {}
            ConstraintKind::CustomRule(rule_text) => {
                if rule_text.is_empty() {
                    result.add_error("Rule text cannot be empty");
                }
            }
            ConstraintKind::AbsoluteLengthTwo(length) => result = length.validate(),
            ConstraintKind::MatchedLengthDiffPair(matched) => {
                let has_length = matched.length.opt_length > 0.0 || matched.length.tolerance > 0.0;
                let has_skew = matched.max_skew != 0.0;
                if !has_length && !has_skew {
                    result.add_error("At least one constraint must be defined");
                }
                if has_length {
                    result = matched.length.validate();
                }
                if matched.max_skew < 0.0 {
                    result.add_error("Maximum Skew must be greater than or equal to 0");
                }
            }
            ConstraintKind::AllowedOrientation(o) => {
                if !o.allow_zero_degrees && !o.allow_ninety_degrees && !o.allow_one_eighty_degrees && !o.allow_two_seventy_degrees {
                    result.add_error("At least one orientation must be selected");
                }
            }
            ConstraintKind::MinimumTextHeightThickness(text) => {
                if text.min_text_height <= 0.0 {
                    result.add_error("Minimum Text Height must be greater than 0");
                }
                if text.min_text_thickness <= 0.0 {
                    result.add_error("Minimum Text Thickness must be greater than 0");
                }
            }
            ConstraintKind::PermittedLayers(layers) => {
                if !layers.top_layer && !layers.bottom_layer {
                    result.add_error("At least one layer must be selected");
                }
            }
            ConstraintKind::RoutingWidth(width) => {
                if width.opt_width <= 0.0 {
                    result.add_error("Optimum Width must be greater than 0");
                }
                if width.width_tolerance < 0.0 {
                    result.add_error("Width Tolerance must be greater than or equal to 0");
                }
                if width.width_tolerance >= width.opt_width {
                    result.add_error("Width Tolerance must be less than Optimum Width");
                }
            }
            ConstraintKind::RoutingDiffPair(dp) => {
                if dp.opt_width < 0.0 {
                    result.add_error("Optimum Width must be greater than or equal to 0");
                }
                if dp.opt_gap < 0.0 {
                    result.add_error("Optimum Gap must be greater than or equal to 0");
                }
                let has_width = dp.opt_width > 0.0;
                if has_width {
                    if dp.width_tolerance < 0.0 {
                        result.add_error("Width Tolerance must be greater than or equal to 0");
                    }
                    if dp.width_tolerance >= dp.opt_width {
                        result.add_error("Width Tolerance must be less than Optimum Width");
                    }
                }
                let has_gap = dp.opt_gap > 0.0;
                if has_gap {
                    if dp.gap_tolerance < 0.0 {
                        result.add_error("Gap Tolerance must be greater than or equal to 0");
                    }
                    if dp.gap_tolerance >= dp.opt_gap {
                        result.add_error("Gap Tolerance must be less than Optimum Gap");
                    }
                }
                if dp.max_uncoupled_length < 0.0 {
                    result.add_error("Maximum Uncoupled Length must be greater than or equal to 0");
                }
                if !has_width && !has_gap && dp.max_uncoupled_length <= 0.0 {
                    result.add_error("At least one constraint must be specified");
                }
            }
            ConstraintKind::ViaStyle(via) => {
                let has_diameter = via.min_via_diameter != 0.0 || via.max_via_diameter != 0.0;
                let has_hole_size = via.min_via_hole_size != 0.0 || via.max_via_hole_size != 0.0;
                if has_diameter {
                    if via.min_via_diameter <= 0.0 {
                        result.add_error("Minimum Via Diameter must be greater than 0");
                    }
                    if via.max_via_diameter <= 0.0 {
                        result.add_error("Maximum Via Diameter must be greater than 0");
                    }
                    if via.min_via_diameter > 0.0 && via.max_via_diameter > 0.0 && via.min_via_diameter > via.max_via_diameter {
                        result.add_error("Minimum Via Diameter cannot be greater than Maximum Via Diameter");
                    }
                }
                if has_hole_size {
                    if via.min_via_hole_size <= 0.0 {
                        result.add_error("Minimum Via Hole Size must be greater than 0");
                    }
                    if via.max_via_hole_size <= 0.0 {
                        result.add_error("Maximum Via Hole Size must be greater than 0");
                    }
                    if via.min_via_hole_size > 0.0 && via.max_via_hole_size > 0.0 && via.min_via_hole_size > via.max_via_hole_size {
                        result.add_error("Minimum Via Hole Size cannot be greater than Maximum Via Hole Size");
                    }
                }
                if !has_diameter && !has_hole_size {
                    result.add_error("At least one constraint must be specified");
                }
            }
            ConstraintKind::ViasUnderSmd(v) => {
                if !v.disallow_through_vias && !v.disallow_micro_vias && !v.disallow_blind_vias && !v.disallow_buried_vias {
                    result.add_error("At least one via type must be selected");
                }
            }
        }
        result
    }

    pub fn constraint_clauses(&self) -> Vec<String> {
        let code = self.base.constraint_code;
        let mm = |value: f64| format!("{}mm", format_double(value));
        match &self.kind {
            ConstraintKind::NumericInput(numeric) => {
                let value = numeric.numeric_input_value;
                let value_str =
                    if code == "via_count" || code == "min_resolved_spokes" { (value as i32).to_string() } else { format_double(value) };
                vec![match code {
                    "via_count" => format!("(constraint {code} (max {value_str}))"),
                    "min_resolved_spokes" => format!("(constraint {code} {value_str})"),
                    "track_angle" => format!("(constraint {code} (min {value_str}deg))"),
                    _ => format!("(constraint {code} (min {value_str}mm))"),
                }]
            }
            ConstraintKind::BoolInput(value) => {
                if *value {
                    vec![format!("(constraint {code})")]
                } else {
                    Vec::new()
                }
            }
            ConstraintKind::CustomRule(_) => Vec::new(),
            ConstraintKind::AbsoluteLengthTwo(length) => length.constraint_clauses(code),
            ConstraintKind::MatchedLengthDiffPair(matched) => {
                let mut clauses = Vec::new();
                if matched.length.opt_length > 0.0 {
                    clauses = matched.length.constraint_clauses(code);
                }
                if matched.max_skew > 0.0 {
                    clauses.push(if matched.within_diff_pairs {
                        format!("(constraint skew (max {}) (within_diff_pairs))", mm(matched.max_skew))
                    } else {
                        format!("(constraint skew (max {}))", mm(matched.max_skew))
                    });
                }
                clauses
            }
            ConstraintKind::AllowedOrientation(o) => {
                let terms: Vec<&str> = [
                    (o.allow_zero_degrees, "A.Orientation == 0 deg"),
                    (o.allow_ninety_degrees, "A.Orientation == 90 deg"),
                    (o.allow_one_eighty_degrees, "A.Orientation == 180 deg"),
                    (o.allow_two_seventy_degrees, "A.Orientation == 270 deg"),
                ]
                .into_iter()
                .filter_map(|(allowed, term)| allowed.then_some(term))
                .collect();
                assertion_clause(&terms)
            }
            ConstraintKind::MinimumTextHeightThickness(text) => vec![
                format!("(constraint text_height (min {}))", mm(text.min_text_height)),
                format!("(constraint text_thickness (min {}))", mm(text.min_text_thickness)),
            ],
            ConstraintKind::PermittedLayers(layers) => {
                let terms: Vec<&str> = [(layers.top_layer, "A.Layer == 'F.Cu'"), (layers.bottom_layer, "A.Layer == 'B.Cu'")]
                    .into_iter()
                    .filter_map(|(enabled, term)| enabled.then_some(term))
                    .collect();
                assertion_clause(&terms)
            }
            ConstraintKind::RoutingWidth(width) => {
                let code = if code.is_empty() { "track_width" } else { code };
                vec![format!(
                    "(constraint {code} (min {}) (opt {}) (max {}))",
                    mm(width.opt_width - width.width_tolerance),
                    mm(width.opt_width),
                    mm(width.opt_width + width.width_tolerance)
                )]
            }
            ConstraintKind::RoutingDiffPair(dp) => {
                let mut clauses = Vec::new();
                if dp.opt_width > 0.0 {
                    clauses.push(format!(
                        "(constraint track_width (min {}) (opt {}) (max {}))",
                        mm(dp.opt_width - dp.width_tolerance),
                        mm(dp.opt_width),
                        mm(dp.opt_width + dp.width_tolerance)
                    ));
                }
                if dp.opt_gap > 0.0 {
                    clauses.push(format!(
                        "(constraint diff_pair_gap (min {}) (opt {}) (max {}))",
                        mm(dp.opt_gap - dp.gap_tolerance),
                        mm(dp.opt_gap),
                        mm(dp.opt_gap + dp.gap_tolerance)
                    ));
                }
                if dp.max_uncoupled_length > 0.0 {
                    clauses.push(format!("(constraint diff_pair_uncoupled (max {}))", mm(dp.max_uncoupled_length)));
                }
                clauses
            }
            ConstraintKind::ViaStyle(via) => {
                let mut clauses = Vec::new();
                if via.min_via_diameter > 0.0 && via.max_via_diameter > 0.0 {
                    clauses.push(format!("(constraint via_diameter (min {}) (max {}))", mm(via.min_via_diameter), mm(via.max_via_diameter)));
                }
                if via.min_via_hole_size > 0.0 && via.max_via_hole_size > 0.0 {
                    clauses.push(format!("(constraint hole_size (min {}) (max {}))", mm(via.min_via_hole_size), mm(via.max_via_hole_size)));
                }
                clauses
            }
            ConstraintKind::ViasUnderSmd(v) => {
                if !v.disallow_through_vias && !v.disallow_micro_vias && !v.disallow_blind_vias && !v.disallow_buried_vias {
                    return Vec::new();
                }
                if v.disallow_through_vias && v.disallow_micro_vias && v.disallow_blind_vias && v.disallow_buried_vias {
                    return vec!["(constraint disallow via)".to_string()];
                }
                let mut items = String::new();
                for (disallowed, item) in [
                    (v.disallow_through_vias, " through_via"),
                    (v.disallow_micro_vias, " micro_via"),
                    (v.disallow_blind_vias, " blind_via"),
                    (v.disallow_buried_vias, " buried_via"),
                ] {
                    if disallowed {
                        items.push_str(item);
                    }
                }
                vec![format!("(constraint disallow {})", wx_trim_left(&items))]
            }
        }
    }

    pub fn generate_rule(&self, context: &RuleGenerationContext) -> String {
        match &self.kind {
            ConstraintKind::BoolInput(_) => {
                let clauses = self.constraint_clauses();
                if clauses.is_empty() { String::new() } else { build_rule(context, &clauses) }
            }
            ConstraintKind::CustomRule(rule_text) => {
                if rule_text.is_empty() {
                    return String::new();
                }
                let mut rule = format!("(rule \"{}\"\n", context.rule_name.replace('"', "\\\""));
                push_comment_lines(&mut rule, &context.comment);
                rule.push_str(rule_text);
                rule.push(')');
                rule
            }
            ConstraintKind::ViaStyle(via) => {
                let mut context = context.clone();
                prepend_condition(&mut context.condition_expression, via.via_type_condition());
                build_rule(&context, &self.constraint_clauses())
            }
            ConstraintKind::ViasUnderSmd(_) => {
                let mut context = context.clone();
                prepend_condition(&mut context.condition_expression, "A.Pad_Type == 'SMD'");
                build_rule(&context, &self.constraint_clauses())
            }
            _ => build_rule(context, &self.constraint_clauses()),
        }
    }
}

fn prepend_condition(condition: &mut String, prefix: &str) {
    if prefix.is_empty() {
        return;
    }
    *condition = if condition.is_empty() { prefix.to_string() } else { format!("{prefix} && {condition}") };
}

fn assertion_clause(terms: &[&str]) -> Vec<String> {
    if terms.is_empty() {
        return Vec::new();
    }
    vec![format!("(constraint assertion \"{}\")", terms.join(" || "))]
}

pub(super) fn wx_is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c')
}

pub(super) fn wx_trim_left(text: &str) -> &str {
    text.trim_start_matches(wx_is_space)
}

pub(super) fn wx_trim_right(text: &str) -> &str {
    text.trim_end_matches(wx_is_space)
}

pub fn format_rule_name(rule_name: &str) -> String {
    let Some(first) = rule_name.chars().next() else {
        return "\"\"".to_string();
    };
    let needs_quoting = first.is_ascii_digit() || !rule_name.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if !needs_quoting {
        return rule_name.to_string();
    }
    format!("\"{}\"", escape_string(rule_name, EscapeContext::QuotedStr))
}

fn trim_trailing_zeros(value: &str) -> String {
    let mut result = value.to_string();
    if !result.contains('.') {
        return result;
    }
    while result.len() > 1 && result.ends_with('0') {
        result.pop();
    }
    if result.ends_with('.') {
        result.pop();
    }
    result
}

pub fn format_double(value: f64) -> String {
    trim_trailing_zeros(&format!("{value:.6}"))
}

fn push_comment_lines(rule: &mut String, comment: &str) {
    for line in comment.split('\n').filter(|line| !line.is_empty()) {
        rule.push_str("\t# ");
        rule.push_str(line);
        rule.push('\n');
    }
}

pub fn build_rule(context: &RuleGenerationContext, constraint_clauses: &[String]) -> String {
    let mut rule = format!("(rule {}\n", format_rule_name(&context.rule_name));
    push_comment_lines(&mut rule, &context.comment);

    let mut cond_expr = context.condition_expression.clone();

    if !context.layer_clause.is_empty() {
        if context.layer_clause.starts_with("(condition ") {
            let after_first = context.layer_clause.split_once('"').map_or("", |(_, after)| after);
            let expr = after_first.rsplit_once('"').map_or("", |(before, _)| before);
            cond_expr = if cond_expr.is_empty() { expr.to_string() } else { format!("{expr} && {cond_expr}") };
        } else {
            rule.push('\t');
            rule.push_str(&context.layer_clause);
            rule.push('\n');
        }
    }

    for clause in constraint_clauses.iter().filter(|clause| !clause.is_empty()) {
        rule.push('\t');
        rule.push_str(clause);
        rule.push('\n');
    }

    if !cond_expr.is_empty() {
        rule.push_str(&format!("\t(condition \"{}\")\n", escape_string(&cond_expr, EscapeContext::QuotedStr)));
    }

    rule.push(')');
    rule
}
