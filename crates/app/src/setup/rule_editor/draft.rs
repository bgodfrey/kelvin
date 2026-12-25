// Port of KiCad 10.0.8 pcbnew/drc/rule_editor/panel_drc_rule_editor.cpp (TransferDataToWindow, TransferDataFromWindow, ValidateInputs) and the overlay panels of pcbnew/drc/rule_editor/ (drc_re_*_overlay_panel.cpp, drc_re_custom_rule_panel.cpp): the values of one rule while the user edits them.

use kelvin_engine::libeval::units::{EdaDataType, EdaUnits, PCB_IU_SCALE, double_value_from_string_units};
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::drc::rule_editor::check_board_rules_text;
use kelvin_engine::pcb::drc::rule_editor::condition::{
    BoolOperator, ConditionRow, ConditionType, ObjectTarget, build_condition, constraint_needs_two_objects, parse_condition,
};
use kelvin_engine::pcb::drc::rule_editor::constraint_data::{ConstraintData, ConstraintKind, ViaStyleType};
use kelvin_engine::pcb::drc::rule_editor::enums::{ConstraintName, RuleGenerationContext};
use kelvin_engine::pcb::drc::rule_editor::layer_choice::LayerSelector;
use kelvin_engine::pcb::drc::rule_editor::utils::format_error_message;
use kelvin_engine::pcb::drc::rule_editor::validators::{NumericCtrlState, validate_numeric_text};
use kelvin_engine::properties::units::string_from_value;
use rune::TextEdit;

pub const CUSTOM_RULE_PLACEHOLDER: &str = "   (constraint clearance (min 0.2mm))";

#[derive(Clone)]
pub struct Value {
    pub edit: TextEdit,
}

impl Value {
    fn length(mm: f64, units: EdaUnits) -> Value {
        let iu = f64::from(PCB_IU_SCALE.mm_to_iu(mm));
        Value { edit: TextEdit::new(string_from_value(&PCB_IU_SCALE, units, iu, false, EdaDataType::Distance)) }
    }

    fn time(ps: f64) -> Value {
        Value { edit: TextEdit::new(string_from_value(&PCB_IU_SCALE, EdaUnits::Ps, ps * PCB_IU_SCALE.iu_per_ps, false, EdaDataType::Time)) }
    }

    fn mm(&self, units: EdaUnits) -> f64 {
        double_value_from_string_units(&PCB_IU_SCALE, units, &self.edit.text, EdaDataType::Distance) / PCB_IU_SCALE.iu_per_mm
    }

    fn ps(&self) -> f64 {
        double_value_from_string_units(&PCB_IU_SCALE, EdaUnits::Ps, &self.edit.text, EdaDataType::Time) / PCB_IU_SCALE.iu_per_ps
    }
}

#[derive(Clone)]
pub enum Fields {
    Numeric { value: TextEdit, integer: bool },
    AbsoluteLength { opt: Value, tolerance: Value, time_domain: bool },
    MatchedLength { opt: Value, tolerance: Value, max_skew: Value, within_diff_pairs: bool },
    Orientation { allowed: [bool; 4], all: bool },
    TextHeight { height: Value, thickness: Value },
    PermittedLayers { top: bool, bottom: bool },
    RoutingWidth { opt: Value, tolerance: Value },
    DiffPair { opt_width: Value, width_tolerance: Value, opt_gap: Value, gap_tolerance: Value, max_uncoupled: Value },
    ViaStyle { min_diameter: Value, max_diameter: Value, min_hole: Value, max_hole: Value, via_type: ViaStyleType },
    ViasUnderSmd { disallow: [bool; 4] },
    Custom { text: TextEdit },
    Bool { value: bool },
}

pub(super) fn text_fields<'a>(fields: &'a Fields, title: &'a str) -> Vec<(&'a str, &'a TextEdit, Unit)> {
    let mut list = Vec::new();
    let mut add = |label: &'a str, edit: &'a TextEdit, unit: Unit| list.push((label, edit, unit));
    match fields {
        Fields::Numeric { value, integer } => add(title, value, if *integer { Unit::Count } else { Unit::Length }),
        Fields::AbsoluteLength { opt, tolerance, time_domain } => {
            let unit = if *time_domain { Unit::Time } else { Unit::Length };
            add(if *time_domain { "Optimum delay" } else { "Optimum length" }, &opt.edit, unit);
            add("Tolerance \u{b1}", &tolerance.edit, unit);
        }
        Fields::MatchedLength { opt, tolerance, max_skew, .. } => {
            add("Optimum length", &opt.edit, Unit::Length);
            add("Tolerance \u{b1}", &tolerance.edit, Unit::Length);
            add("Maximum skew", &max_skew.edit, Unit::Length);
        }
        Fields::TextHeight { height, thickness } => {
            add("Minimum text height", &height.edit, Unit::Length);
            add("Minimum text thickness", &thickness.edit, Unit::Length);
        }
        Fields::RoutingWidth { opt, tolerance } => {
            add("Optimum width", &opt.edit, Unit::Length);
            add("Width tolerance \u{b1}", &tolerance.edit, Unit::Length);
        }
        Fields::DiffPair { opt_width, width_tolerance, opt_gap, gap_tolerance, max_uncoupled } => {
            add("Optimum width", &opt_width.edit, Unit::Length);
            add("Width tolerance \u{b1}", &width_tolerance.edit, Unit::Length);
            add("Optimum gap", &opt_gap.edit, Unit::Length);
            add("Gap tolerance \u{b1}", &gap_tolerance.edit, Unit::Length);
            add("Maximum uncoupled length", &max_uncoupled.edit, Unit::Length);
        }
        Fields::ViaStyle { min_diameter, max_diameter, min_hole, max_hole, .. } => {
            add("Minimum via diameter", &min_diameter.edit, Unit::Length);
            add("Maximum via diameter", &max_diameter.edit, Unit::Length);
            add("Minimum via hole", &min_hole.edit, Unit::Length);
            add("Maximum via hole", &max_hole.edit, Unit::Length);
        }
        Fields::Orientation { .. } | Fields::PermittedLayers { .. } | Fields::ViasUnderSmd { .. } | Fields::Custom { .. } | Fields::Bool { .. } => {}
    }
    list
}

#[derive(Clone, Copy)]
pub(super) enum Unit {
    Length,
    Time,
    Count,
}

impl Unit {
    fn error(self, input: &str) -> Option<&'static str> {
        let input = input.trim();
        let end = input.find(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | ',' | '-' | '+')).unwrap_or(input.len());
        let suffix = input[end..].trim().to_lowercase();
        let valid_unit = match self {
            Unit::Length => matches!(suffix.as_str(), "" | "mm" | "um" | "µm" | "μm" | "cm" | "mil" | "mils" | "thou" | "in" | "\"" | "oz"),
            Unit::Time => matches!(suffix.as_str(), "" | "ps" | "fs"),
            Unit::Count => suffix.is_empty(),
        };
        if !valid_unit {
            return Some(match self {
                Unit::Count => "Enter a whole number above 0.",
                Unit::Length => "Enter a length above 0.",
                Unit::Time => "Enter a delay above 0.",
            });
        }
        match validate_numeric_text(&input[..end], false, matches!(self, Unit::Count)) {
            NumericCtrlState::Valid => None,
            NumericCtrlState::NotInteger => Some("Enter a whole number above 0."),
            _ => Some("Enter a value above 0."),
        }
    }
}

pub(super) enum Problem {
    Name(&'static str),
    Field(usize, &'static str),
    Syntax(usize, String),
    Constraint(String),
}

impl Problem {
    pub(super) fn reason(&self) -> String {
        match self {
            Self::Name(message) | Self::Field(_, message) => (*message).to_owned(),
            Self::Syntax(line, message) => format!("Line {line}: {message}"),
            Self::Constraint(message) => message.clone(),
        }
    }
}

#[derive(Clone)]
pub struct RowDraft {
    pub op: BoolOperator,
    pub target: ObjectTarget,
    pub kind: ConditionType,
    pub value: TextEdit,
    kept: Vec<(ConditionType, String)>,
}

impl RowDraft {
    pub fn new(op: BoolOperator, target: ObjectTarget, kind: ConditionType, value: TextEdit) -> RowDraft {
        RowDraft { op, target, kind, value, kept: Vec::new() }
    }

    pub fn choose(&mut self, kind: ConditionType) {
        if kind == self.kind {
            return;
        }
        self.kept.retain(|(k, _)| *k != self.kind);
        self.kept.push((self.kind, std::mem::take(&mut self.value.text)));
        let value = self.kept.iter().find(|(k, _)| *k == kind).map(|(_, text)| text.clone()).unwrap_or_default();
        self.kind = kind;
        self.value = TextEdit::new(value);
    }
}

#[derive(Clone)]
pub struct Draft {
    pub id: usize,
    pub panel: ConstraintName,
    pub title: String,
    pub name: TextEdit,
    pub comment: TextEdit,
    pub selector: LayerSelector,
    pub layer: usize,
    pub rows: Vec<RowDraft>,
    pub two_objects: bool,
    pub fields: Fields,
    pub read_only: bool,
    pub edited: bool,
}

impl Draft {
    pub fn load(id: usize, panel: ConstraintName, title: &str, data: &ConstraintData, board: &Board, units: EdaUnits, read_only: bool) -> Draft {
        let base = &data.base;
        let selector = LayerSelector::new(board, panel);
        let layer = selector.selection_of(&base.layers, &base.layer_source);
        let rows = parse_condition(&base.rule_condition)
            .into_iter()
            .map(|row| RowDraft::new(row.op, row.target, row.kind, TextEdit::new(&row.value)))
            .collect();
        Draft {
            id,
            panel,
            title: title.to_string(),
            name: TextEdit::new(&base.rule_name),
            comment: TextEdit::new(&base.comment),
            selector,
            layer,
            rows,
            two_objects: constraint_needs_two_objects(panel),
            fields: if read_only { Fields::Custom { text: TextEdit::new(&base.original_rule_text) } } else { fields_of(&data.kind, units) },
            read_only,
            edited: false,
        }
    }

    pub fn condition_rows(&self) -> Vec<ConditionRow> {
        self.rows.iter().map(|row| ConditionRow { op: row.op, target: row.target, kind: row.kind, value: row.value.text.clone() }).collect()
    }

    pub fn apply(&self, data: &mut ConstraintData, board: &Board, units: EdaUnits) {
        apply_fields(&self.fields, &mut data.kind, units);
        let custom = matches!(data.kind, ConstraintKind::CustomRule(_));
        let base = &mut data.base;
        base.rule_name = self.name.text.clone();
        base.comment = self.comment.text.clone();
        base.layers = self.selector.layers(self.layer);
        base.layer_source = self.selector.layer_source(self.layer, board);
        let condition = build_condition(&self.condition_rows(), self.two_objects);
        base.rule_condition = condition.clone();
        let context = RuleGenerationContext {
            rule_name: self.name.text.clone(),
            comment: self.comment.text.clone(),
            condition_expression: condition,
            layer_clause: self.selector.layer_clause(self.layer, board),
            constraint_code: base.constraint_code,
        };
        data.base.generated_rule = if custom { self.custom_rule_text() } else { data.generate_rule(&context) };
    }

    pub fn validate(&self, name_unique: bool, data: &ConstraintData, board: &Board, units: EdaUnits) -> Option<String> {
        self.problem(name_unique, data, board, units).map(|problem| format_error_message(1, &problem.reason()))
    }

    pub(super) fn problem(&self, name_unique: bool, data: &ConstraintData, board: &Board, units: EdaUnits) -> Option<Problem> {
        if self.read_only {
            return None;
        }
        if self.name.text.trim().is_empty() {
            return Some(Problem::Name("Enter a rule name."));
        }
        if !name_unique {
            return Some(Problem::Name("Choose a unique rule name."));
        }
        for (index, (_, edit, unit)) in text_fields(&self.fields, &self.title).into_iter().enumerate() {
            if let Some(message) = unit.error(&edit.text) {
                return Some(Problem::Field(index, message));
            }
        }
        if let Fields::Custom { text } = &self.fields {
            if text.text.trim().is_empty() {
                return Some(Problem::Syntax(1, "Enter a constraint or copy an example.".into()));
            }
            let source = format!("(version 1)\n{}", self.custom_rule_text());
            if let Err(error) = check_board_rules_text(board, &source, "Rule text") {
                let header = 2 + self.comment.text.split('\n').filter(|line| !line.is_empty()).count();
                let line = (error.line_number as usize).saturating_sub(header).clamp(1, text.text.split('\n').count());
                let message = error.message.trim_start_matches("ERROR: ").to_owned();
                return Some(Problem::Syntax(line, message));
            }
            return None;
        }
        let mut checked = ConstraintData::new(&self.name.text, data.kind.clone());
        apply_fields(&self.fields, &mut checked.kind, units);
        checked.validate().errors.into_iter().next().map(Problem::Constraint)
    }

    fn custom_rule_text(&self) -> String {
        let Fields::Custom { text } = &self.fields else { return String::new() };
        if text.text.trim_end().is_empty() {
            return String::new();
        }
        let mut rule = format!("(rule \"{}\"\n", self.name.text.replace('"', "\\\""));
        for line in self.comment.text.split('\n').filter(|line| !line.is_empty()) {
            rule.push_str(&format!("\t# {line}\n"));
        }
        rule.push_str(&text.text);
        rule.push(')');
        rule
    }
}

fn fields_of(kind: &ConstraintKind, units: EdaUnits) -> Fields {
    let length = |mm: f64| Value::length(mm, units);
    match kind {
        ConstraintKind::NumericInput(numeric) if numeric.is_integer_only() => {
            Fields::Numeric { value: TextEdit::new(format!("{}", numeric.numeric_input_value as i32)), integer: true }
        }
        ConstraintKind::NumericInput(numeric) => Fields::Numeric { value: length(numeric.numeric_input_value).edit, integer: false },
        ConstraintKind::BoolInput(value) => Fields::Bool { value: *value },
        ConstraintKind::CustomRule(text) => {
            Fields::Custom { text: TextEdit::new(if text.is_empty() { CUSTOM_RULE_PLACEHOLDER } else { text }) }
        }
        ConstraintKind::AbsoluteLengthTwo(data) => {
            let shown = |v: f64| if data.is_time_domain { Value::time(v) } else { length(v) };
            Fields::AbsoluteLength { opt: shown(data.opt_length), tolerance: shown(data.tolerance), time_domain: data.is_time_domain }
        }
        ConstraintKind::MatchedLengthDiffPair(data) => Fields::MatchedLength {
            opt: length(data.length.opt_length),
            tolerance: length(data.length.tolerance),
            max_skew: length(data.max_skew),
            within_diff_pairs: data.within_diff_pairs,
        },
        ConstraintKind::AllowedOrientation(data) => Fields::Orientation {
            allowed: [data.allow_zero_degrees, data.allow_ninety_degrees, data.allow_one_eighty_degrees, data.allow_two_seventy_degrees],
            all: data.allow_all_degrees,
        },
        ConstraintKind::MinimumTextHeightThickness(data) => {
            Fields::TextHeight { height: length(data.min_text_height), thickness: length(data.min_text_thickness) }
        }
        ConstraintKind::PermittedLayers(data) => Fields::PermittedLayers { top: data.top_layer, bottom: data.bottom_layer },
        ConstraintKind::RoutingWidth(data) => Fields::RoutingWidth { opt: length(data.opt_width), tolerance: length(data.width_tolerance) },
        ConstraintKind::RoutingDiffPair(data) => Fields::DiffPair {
            opt_width: length(data.opt_width),
            width_tolerance: length(data.width_tolerance),
            opt_gap: length(data.opt_gap),
            gap_tolerance: length(data.gap_tolerance),
            max_uncoupled: length(data.max_uncoupled_length),
        },
        ConstraintKind::ViaStyle(data) => Fields::ViaStyle {
            min_diameter: length(data.min_via_diameter),
            max_diameter: length(data.max_via_diameter),
            min_hole: length(data.min_via_hole_size),
            max_hole: length(data.max_via_hole_size),
            via_type: data.via_type,
        },
        ConstraintKind::ViasUnderSmd(data) => Fields::ViasUnderSmd {
            disallow: [data.disallow_through_vias, data.disallow_micro_vias, data.disallow_blind_vias, data.disallow_buried_vias],
        },
    }
}

fn apply_fields(fields: &Fields, kind: &mut ConstraintKind, units: EdaUnits) {
    match (fields, kind) {
        (Fields::Numeric { value, integer: true }, ConstraintKind::NumericInput(numeric)) => {
            let typed = value.text.trim_matches(char::is_whitespace);
            numeric.numeric_input_value = kelvin_engine::pcb::drc::rule_editor::validators::wx_to_long(typed).unwrap_or(0) as f64;
        }
        (Fields::Numeric { value, integer: false }, ConstraintKind::NumericInput(numeric)) => {
            numeric.numeric_input_value = Value { edit: value.clone() }.mm(units);
        }
        (Fields::Bool { value }, ConstraintKind::BoolInput(data)) => *data = *value,
        (Fields::Custom { text }, ConstraintKind::CustomRule(data)) => *data = text.text.clone(),
        (Fields::AbsoluteLength { opt, tolerance, time_domain }, ConstraintKind::AbsoluteLengthTwo(data)) => {
            data.is_time_domain = *time_domain;
            let read = |v: &Value| if *time_domain { v.ps() } else { v.mm(units) };
            data.opt_length = read(opt);
            data.tolerance = read(tolerance);
        }
        (Fields::MatchedLength { opt, tolerance, max_skew, within_diff_pairs }, ConstraintKind::MatchedLengthDiffPair(data)) => {
            data.length.opt_length = opt.mm(units);
            data.length.tolerance = tolerance.mm(units);
            data.max_skew = max_skew.mm(units);
            data.within_diff_pairs = *within_diff_pairs;
        }
        (Fields::Orientation { allowed, .. }, ConstraintKind::AllowedOrientation(data)) => {
            data.allow_zero_degrees = allowed[0];
            data.allow_ninety_degrees = allowed[1];
            data.allow_one_eighty_degrees = allowed[2];
            data.allow_two_seventy_degrees = allowed[3];
            data.allow_all_degrees = allowed.iter().all(|&a| a);
        }
        (Fields::TextHeight { height, thickness }, ConstraintKind::MinimumTextHeightThickness(data)) => {
            data.min_text_height = height.mm(units);
            data.min_text_thickness = thickness.mm(units);
        }
        (Fields::PermittedLayers { top, bottom }, ConstraintKind::PermittedLayers(data)) => {
            data.top_layer = *top;
            data.bottom_layer = *bottom;
        }
        (Fields::RoutingWidth { opt, tolerance }, ConstraintKind::RoutingWidth(data)) => {
            data.opt_width = opt.mm(units);
            data.width_tolerance = tolerance.mm(units);
        }
        (Fields::DiffPair { opt_width, width_tolerance, opt_gap, gap_tolerance, max_uncoupled }, ConstraintKind::RoutingDiffPair(data)) => {
            data.opt_width = opt_width.mm(units);
            data.width_tolerance = width_tolerance.mm(units);
            data.opt_gap = opt_gap.mm(units);
            data.gap_tolerance = gap_tolerance.mm(units);
            data.max_uncoupled_length = max_uncoupled.mm(units);
        }
        (Fields::ViaStyle { min_diameter, max_diameter, min_hole, max_hole, via_type }, ConstraintKind::ViaStyle(data)) => {
            data.min_via_diameter = min_diameter.mm(units);
            data.max_via_diameter = max_diameter.mm(units);
            data.min_via_hole_size = min_hole.mm(units);
            data.max_via_hole_size = max_hole.mm(units);
            data.via_type = *via_type;
        }
        (Fields::ViasUnderSmd { disallow }, ConstraintKind::ViasUnderSmd(data)) => {
            data.disallow_through_vias = disallow[0];
            data.disallow_micro_vias = disallow[1];
            data.disallow_blind_vias = disallow[2];
            data.disallow_buried_vias = disallow[3];
        }
        _ => unreachable!("a panel's fields belong to its constraint data"),
    }
}

pub fn switch_time_domain(fields: &mut Fields, units: EdaUnits) {
    let Fields::AbsoluteLength { opt, tolerance, time_domain } = fields else { return };
    let read = |v: &Value| if *time_domain { v.ps() } else { v.mm(units) };
    let (opt_value, tolerance_value) = (read(opt), read(tolerance));
    *time_domain = !*time_domain;
    let shown = |v: f64| if *time_domain { Value::time(v) } else { Value::length(v, units) };
    *opt = shown(opt_value);
    *tolerance = shown(tolerance_value);
}
