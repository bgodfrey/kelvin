// Port of KiCad 10.0.8 pcbnew/drc/drc_rule_parser.cpp and pcbnew/drc/drc_rule_parser.h.

use std::sync::{Arc, Mutex};

use super::compiler::Compiler;
use super::dsn::{DsnLexer, DsnParseError, Kw, Tok};
use super::drc_rule::{
    ComponentClassAssignmentRule, ConstraintOption, DRC_DISALLOW_BLIND_VIAS, DRC_DISALLOW_BURIED_VIAS, DRC_DISALLOW_FOOTPRINTS,
    DRC_DISALLOW_GRAPHICS, DRC_DISALLOW_HOLES, DRC_DISALLOW_MICRO_VIAS, DRC_DISALLOW_PADS, DRC_DISALLOW_TEXTS,
    DRC_DISALLOW_THROUGH_VIAS, DRC_DISALLOW_TRACKS, DRC_DISALLOW_ZONES, DrcConstraint, DrcConstraintType, DrcRule,
    DrcRuleCondition, ExprEvaluator, ExprHost, Reporter, Severity, ZoneConnection, is_component_class_selector, split_at_bar,
};
use super::layers::{LayerSet, RESCUE, layers_matching};
use super::units::{EdaDataType, EdaUnits, PcbUnitResolver, PcbUnitlessResolver, get_type_from_units, wild_compare_string};
use super::vm::{EnvFamily, ErrorCallback};
use crate::geom::util::ki_round;

pub const DRC_RULE_FILE_VERSION: i32 = 20200610;

type Fallible<T> = Result<T, DsnParseError>;

pub fn condition_texts(source: &str) -> Vec<String> {
    let mut lexer = DsnLexer::new(source, "");
    let mut conditions = Vec::new();
    let mut after_condition = false;
    while let Ok(token) = lexer.next_tok() {
        if token == Tok::Eof {
            break;
        }
        if after_condition && token.is_symbol() {
            conditions.push(lexer.cur_str());
        }
        after_condition = token == Tok::Keyword(Kw::Condition) || token == Tok::Keyword(Kw::Assertion);
    }
    conditions
}

pub struct DrcRulesParser<'h, F: EnvFamily> {
    lexer: DsnLexer,
    host: &'h dyn ExprHost<F>,
    pub required_version: i32,
    pub too_recent: bool,
    reporter: Option<Reporter>,
    layer_names: Vec<(String, i32)>,
}

const CONSTRAINT_TYPES_WITHOUT_SLIVER: &str = "assertion, clearance, hole_clearance, edge_clearance, physical_clearance, physical_hole_clearance, courtyard_clearance, silk_clearance, hole_size, hole_to_hole, track_width, track_angle, track_segment_length, annular_width, disallow, zone_connection, thermal_relief_gap, thermal_spoke_width, min_resolved_spokes, solder_mask_expansion, solder_paste_abs_margin, solder_paste_rel_margin, length, skew, via_count, via_dangling, via_diameter, diff_pair_gap or diff_pair_uncoupled";

const CONSTRAINT_TYPES: &str = "assertion, clearance, hole_clearance, edge_clearance, physical_clearance, physical_hole_clearance, courtyard_clearance, silk_clearance, hole_size, hole_to_hole, track_width, track_angle, track_segment_length, annular_width, disallow, zone_connection, thermal_relief_gap, thermal_spoke_width, min_resolved_spokes, solder_mask_expansion, solder_mask_sliver, solder_paste_abs_margin, solder_paste_rel_margin, length, skew, via_count, via_dangling, via_diameter, diff_pair_gap, diff_pair_uncoupled or bridged_mask";

fn expected_types(types: &str) -> String {
    if crate::backplane::compatible() { types.replace("min_resolved_spokes, ", "min_resolved_spokes, microvia_stack_depth, hole_aspect_ratio, ") } else { types.to_string() }
}

fn constraint_type(kw: Kw) -> Option<DrcConstraintType> {
    use DrcConstraintType as C;
    Some(match kw {
        Kw::Assertion => C::Assertion,
        Kw::Clearance => C::Clearance,
        Kw::Creepage => C::Creepage,
        Kw::HoleClearance => C::HoleClearance,
        Kw::EdgeClearance => C::EdgeClearance,
        Kw::HoleSize => C::HoleSize,
        Kw::HoleToHole => C::HoleToHole,
        Kw::CourtyardClearance => C::CourtyardClearance,
        Kw::SilkClearance => C::SilkClearance,
        Kw::TextHeight => C::TextHeight,
        Kw::TextThickness => C::TextThickness,
        Kw::TrackWidth => C::TrackWidth,
        Kw::TrackAngle => C::TrackAngle,
        Kw::TrackSegmentLength => C::TrackSegmentLength,
        Kw::ConnectionWidth => C::ConnectionWidth,
        Kw::AnnularWidth => C::AnnularWidth,
        Kw::ViaDiameter => C::ViaDiameter,
        Kw::ViaDangling => C::ViaDangling,
        Kw::ZoneConnection => C::ZoneConnection,
        Kw::ThermalReliefGap => C::ThermalReliefGap,
        Kw::ThermalSpokeWidth => C::ThermalSpokeWidth,
        Kw::MinResolvedSpokes => C::MinResolvedSpokes,
        Kw::SolderMaskExpansion => C::SolderMaskExpansion,
        Kw::SolderMaskSliver => C::SolderMaskSliver,
        Kw::SolderPasteAbsMargin => C::SolderPasteAbsMargin,
        Kw::SolderPasteRelMargin => C::SolderPasteRelMargin,
        Kw::Disallow => C::Disallow,
        Kw::Length => C::Length,
        Kw::ReturnPath => C::ReturnPath,
        Kw::StubLength => C::StubLength,
        Kw::Skew => C::Skew,
        Kw::ViaCount => C::ViaCount,
        Kw::DiffPairGap => C::DiffPairGap,
        Kw::DiffPairUncoupled => C::MaxUncoupled,
        Kw::PhysicalClearance => C::PhysicalClearance,
        Kw::PhysicalHoleClearance => C::PhysicalHoleClearance,
        Kw::BridgedMask => C::BridgedMask,
        Kw::MicroviaStackDepth if crate::backplane::compatible() => C::MicroviaStackDepth,
        Kw::HoleAspectRatio if crate::backplane::compatible() => C::HoleAspectRatio,
        _ => return None,
    })
}

impl<'h, F: EnvFamily> DrcRulesParser<'h, F> {
    pub fn new(source: &str, source_description: &str, host: &'h dyn ExprHost<F>) -> DrcRulesParser<'h, F> {
        DrcRulesParser {
            lexer: DsnLexer::new(source, source_description),
            host,
            required_version: 0,
            too_recent: false,
            reporter: None,
            layer_names: Vec::new(),
        }
    }

    pub fn with_layer_names(mut self, names: impl IntoIterator<Item = (String, i32)>) -> DrcRulesParser<'h, F> {
        self.layer_names.extend(names);
        self
    }

    fn next_tok(&mut self) -> Fallible<Tok> {
        self.lexer.next_tok()
    }

    fn report_error(&mut self, message: &str, offset: i32) -> Fallible<()> {
        let (first, rest) = split_at_bar(message);
        match &self.reporter {
            Some(reporter) => {
                reporter.report(
                    &format!("ERROR: <a href='{}:{}'>{}</a>{}", self.lexer.cur_line_number(), self.lexer.cur_offset() + offset, first, rest),
                    Severity::Error,
                );
                Ok(())
            }
            None => Err(self.lexer.parse_error(&format!("ERROR: {first}{rest}"), self.lexer.cur_offset() + offset)),
        }
    }

    fn report_deprecation(&mut self, old_token: &str, new_token: &str) {
        if let Some(reporter) = &self.reporter {
            reporter.report(&format!("The '{old_token}' keyword has been deprecated.  Please use '{new_token}' instead."), Severity::Warning);
        }
    }

    fn check_unresolved_text_variable(&mut self) -> Fallible<bool> {
        let text = self.lexer.cur_str();
        let mut search_from = 0;
        while let Some(found) = text[search_from..].find("${") {
            let pos = search_from + found;
            if let Some(end) = text[pos + 2..].find('}') && is_component_class_selector(&text[pos + 2..pos + 2 + end]) {
                search_from = pos + 2;
                continue;
            }
            self.report_error("Unresolved text variable", pos as i32)?;
            return Ok(true);
        }
        Ok(false)
    }

    fn parse_unknown(&mut self) -> Fallible<()> {
        let mut depth = 1;
        loop {
            match self.next_tok()? {
                Tok::Eof => return Ok(()),
                Tok::Left => depth += 1,
                Tok::Right => {
                    depth -= 1;
                    if depth == 0 {
                        return Ok(());
                    }
                }
                _ => {}
            }
        }
    }

    fn expected(&mut self, expected_tokens: &str) -> Fallible<()> {
        let message = if self.lexer.cur_str().starts_with("${") {
            "Unresolved text variable.".to_string()
        } else {
            format!("Unrecognized item '{}'.| Expected {}.", self.lexer.cur_str(), expected_tokens)
        };
        self.report_error(&message, 0)?;
        self.parse_unknown()
    }

    fn parse_expression(&mut self) -> Fallible<String> {
        let mut expr = String::new();
        let mut depth = 1;
        loop {
            let token = self.next_tok()?;
            if token == Tok::Eof {
                break;
            }
            if token == Tok::Left {
                depth += 1;
            }
            if token == Tok::Right {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            if !expr.is_empty() {
                expr.push_str(&self.lexer.cur_separator());
            }
            self.check_unresolved_text_variable()?;
            expr.push_str(&self.lexer.cur_str());
        }
        Ok(expr)
    }

    fn compile_condition(&mut self, text: &str) -> (DrcRuleCondition<F>, bool) {
        let mut condition = DrcRuleCondition::new(text);
        let ok = condition.compile(self.host, self.reporter.as_ref(), self.lexer.cur_line_number(), self.lexer.cur_offset());
        (condition, ok)
    }

    pub fn parse(&mut self, reporter: Option<&Reporter>) -> Fallible<Vec<DrcRule<F>>> {
        self.parse_statements(reporter, Kw::Rule, "rule or version", Self::parse_drc_rule)
    }

    pub fn parse_component_class_assignment_rules(&mut self, reporter: Option<&Reporter>) -> Fallible<Vec<Option<ComponentClassAssignmentRule<F>>>> {
        self.parse_statements(reporter, Kw::AssignComponentClass, "assign_component_class or version", Self::parse_component_class_assignment)
    }

    fn parse_statements<R>(&mut self, reporter: Option<&Reporter>, statement: Kw, expected: &str, parse_statement: fn(&mut Self) -> Fallible<R>) -> Fallible<Vec<R>> {
        let mut rules = Vec::new();
        let mut have_version = false;
        self.reporter = reporter.cloned();

        let mut token = self.next_tok()?;
        while token != Tok::Eof {
            if statement == Kw::Rule && self.check_unresolved_text_variable()? {
                token = self.next_tok()?;
                continue;
            }

            if token != Tok::Left {
                self.report_error("Missing '('.", 0)?;
            }

            token = self.next_tok()?;

            if !have_version && token != Tok::Keyword(Kw::Version) {
                self.report_error("Missing version statement.", 0)?;
                have_version = true;
            }

            match token {
                Tok::Keyword(Kw::Version) => {
                    have_version = true;
                    token = self.next_tok()?;
                    self.parse_version(token)?;
                }
                Tok::Keyword(keyword) if keyword == statement => rules.push(parse_statement(self)?),
                Tok::Eof => self.report_error("Incomplete statement.", 0)?,
                _ => self.expected(expected)?,
            }

            token = self.next_tok()?;
        }

        self.finish_reporting();
        Ok(rules)
    }

    fn parse_version(&mut self, token: Tok) -> Fallible<()> {
        match token {
            Tok::Right => self.report_error("Missing version number.", 0),
            Tok::Number => {
                self.required_version = strtol(&self.lexer.cur_str());
                self.too_recent = self.required_version > DRC_RULE_FILE_VERSION;
                if self.next_tok()? != Tok::Right {
                    self.report_error("Missing ')'.", 0)?;
                }
                Ok(())
            }
            _ => self.expected("version number"),
        }
    }

    fn finish_reporting(&mut self) {
        if let Some(reporter) = &self.reporter && !reporter.has_message() {
            reporter.report("No errors found.", Severity::Info);
        }
        self.reporter = None;
    }

    fn parse_condition_clause(&mut self, token: Tok) -> Fallible<Option<DrcRuleCondition<F>>> {
        match token {
            Tok::Right => {
                self.report_error("Missing condition expression.", 0)?;
                Ok(None)
            }
            t if t.is_symbol() => {
                self.check_unresolved_text_variable()?;
                let text = self.lexer.cur_str();
                let (condition, ok) = self.compile_condition(&text);
                if !ok {
                    self.report_error(&format!("Could not parse expression '{}'.", self.lexer.cur_str()), 0)?;
                }
                if self.next_tok()? != Tok::Right {
                    self.report_error("Missing ')'.", 0)?;
                }
                Ok(Some(condition))
            }
            _ => {
                self.expected("quoted expression")?;
                Ok(None)
            }
        }
    }

    fn parse_drc_rule(&mut self) -> Fallible<DrcRule<F>> {
        let mut rule = DrcRule::default();

        let mut token = self.next_tok()?;
        if !token.is_symbol() {
            self.report_error("Missing rule name.", 0)?;
        }
        self.check_unresolved_text_variable()?;
        rule.name = self.lexer.cur_str();

        token = self.next_tok()?;
        while token != Tok::Right && token != Tok::Eof {
            if self.check_unresolved_text_variable()? {
                token = self.next_tok()?;
                continue;
            }

            if token != Tok::Left {
                self.report_error("Missing '('.", 0)?;
            }

            token = self.next_tok()?;

            match token {
                Tok::Keyword(Kw::Constraint) => self.parse_constraint(&mut rule)?,
                Tok::Keyword(Kw::Condition) => {
                    token = self.next_tok()?;
                    if let Some(condition) = self.parse_condition_clause(token)? {
                        rule.condition = Some(condition);
                    }
                }
                Tok::Keyword(Kw::Layer) => {
                    if rule.layer_condition != LayerSet::all_layers_mask() {
                        self.report_error("'layer' keyword already present.", 0)?;
                    }
                    rule.layer_condition = self.parse_layer(&mut rule.layer_source)?;
                }
                Tok::Keyword(Kw::Severity) => rule.severity = self.parse_severity()?,
                Tok::Eof => {
                    self.report_error("Incomplete statement.", 0)?;
                    return Ok(rule);
                }
                _ => self.expected("constraint, condition, or disallow")?,
            }

            token = self.next_tok()?;
        }

        if self.lexer.cur_tok() != Tok::Right {
            self.report_error("Missing ')'.", 0)?;
        }

        Ok(rule)
    }

    fn parse_component_class_assignment(&mut self) -> Fallible<Option<ComponentClassAssignmentRule<F>>> {
        let mut condition = None;

        let mut token = self.next_tok()?;
        if !token.is_symbol() {
            self.report_error("Missing component class name.", 0)?;
        }
        self.check_unresolved_text_variable()?;
        let component_class = self.lexer.cur_str();

        token = self.next_tok()?;
        while token != Tok::Right && token != Tok::Eof {
            if token != Tok::Left {
                self.report_error("Missing '('.", 0)?;
            }

            token = self.next_tok()?;

            match token {
                Tok::Keyword(Kw::Condition) => {
                    token = self.next_tok()?;
                    if let Some(parsed) = self.parse_condition_clause(token)? {
                        condition = Some(parsed);
                    }
                }
                Tok::Eof => {
                    self.report_error("Incomplete statement.", 0)?;
                    return Ok(None);
                }
                _ => self.expected("condition")?,
            }

            token = self.next_tok()?;
        }

        if self.lexer.cur_tok() != Tok::Right {
            self.report_error("Missing ')'.", 0)?;
        }

        Ok(Some(ComponentClassAssignmentRule { component_class, condition }))
    }

    fn token_or_string_token(&self, token: Tok) -> Tok {
        if token == Tok::Str { self.lexer.cur_str_as_token() } else { token }
    }

    fn parse_constraint(&mut self, rule: &mut DrcRule<F>) -> Fallible<()> {
        let mut c: DrcConstraint<F> = DrcConstraint::new(DrcConstraintType::Null);
        let mut units_type = EdaDataType::Unitless;

        let mut token = self.next_tok()?;

        if self.check_unresolved_text_variable()? {
            return Ok(());
        }

        match token {
            Tok::Keyword(Kw::MechanicalClearance) => {
                self.report_deprecation("mechanical_clearance", "physical_clearance");
                token = Tok::Keyword(Kw::PhysicalClearance);
            }
            Tok::Keyword(Kw::MechanicalHoleClearance) => {
                self.report_deprecation("mechanical_hole_clearance", "physical_hole_clearance");
                token = Tok::Keyword(Kw::PhysicalHoleClearance);
            }
            Tok::Keyword(Kw::Hole) => {
                self.report_deprecation("hole", "hole_size");
                token = Tok::Keyword(Kw::HoleSize);
            }
            _ if crate::backplane::compatible() && token.is_symbol() && self.lexer.cur_str() == "line_width" => token = Tok::Keyword(Kw::TextThickness),
            Tok::Right | Tok::Eof => {
                self.report_error(&format!("Missing constraint type.|  Expected {}.", expected_types(CONSTRAINT_TYPES_WITHOUT_SLIVER)), 0)?;
                return Ok(());
            }
            _ => {}
        }

        let Some(ty) = (match token {
            Tok::Keyword(kw) => constraint_type(kw),
            _ => None,
        }) else {
            self.expected(&expected_types(CONSTRAINT_TYPES))?;
            return Ok(());
        };
        c.ty = ty;

        if rule.find_constraint(c.ty).is_some() {
            self.report_error(&format!("Rule already has a '{}' constraint.", self.lexer.cur_str()), 0)?;
        }

        use DrcConstraintType as C;
        let unitless = matches!(c.ty, C::ViaCount | C::MinResolvedSpokes | C::TrackAngle | C::ViaDangling | C::BridgedMask | C::MicroviaStackDepth | C::HoleAspectRatio);
        let allows_time_domain = matches!(c.ty, C::Length | C::Skew | C::StubLength);

        if c.ty == C::ReturnPath {
            while self.next_tok()? == Tok::Left {
                let key = self.next_tok()?;
                let field = match key {
                    Tok::Keyword(Kw::Layer) => &mut c.reference_layer,
                    Tok::Keyword(Kw::Net) => &mut c.reference_net,
                    _ => {
                        self.expected("layer or net")?;
                        return Ok(());
                    }
                };
                let value = self.next_tok()?;
                if !value.is_symbol() && value != Tok::Number {
                    self.expected("layer name or net pattern")?;
                    return Ok(());
                }
                *field = self.lexer.cur_str();
                if self.next_tok()? != Tok::Right {
                    self.report_error("Missing ')'.", 0)?;
                    return Ok(());
                }
            }
            if self.lexer.cur_tok() != Tok::Right {
                self.report_error("Missing ')'.", 0)?;
            }
            rule.constraints.push(c);
            return Ok(());
        } else if c.ty == C::Disallow {
            token = self.next_tok()?;
            while token != Tok::Right {
                token = self.token_or_string_token(token);
                match token {
                    Tok::Keyword(Kw::Track) => c.disallow_flags |= DRC_DISALLOW_TRACKS,
                    Tok::Keyword(Kw::Via) => {
                        c.disallow_flags |= DRC_DISALLOW_THROUGH_VIAS | DRC_DISALLOW_BLIND_VIAS | DRC_DISALLOW_BURIED_VIAS | DRC_DISALLOW_MICRO_VIAS;
                    }
                    Tok::Keyword(Kw::ThroughVia) => c.disallow_flags |= DRC_DISALLOW_THROUGH_VIAS,
                    Tok::Keyword(Kw::BlindVia) => c.disallow_flags |= DRC_DISALLOW_BLIND_VIAS,
                    Tok::Keyword(Kw::BuriedVia) => c.disallow_flags |= DRC_DISALLOW_BURIED_VIAS,
                    Tok::Keyword(Kw::MicroVia) => c.disallow_flags |= DRC_DISALLOW_MICRO_VIAS,
                    Tok::Keyword(Kw::Pad) => c.disallow_flags |= DRC_DISALLOW_PADS,
                    Tok::Keyword(Kw::Zone) => c.disallow_flags |= DRC_DISALLOW_ZONES,
                    Tok::Keyword(Kw::Text) => c.disallow_flags |= DRC_DISALLOW_TEXTS,
                    Tok::Keyword(Kw::Graphic) => c.disallow_flags |= DRC_DISALLOW_GRAPHICS,
                    Tok::Keyword(Kw::Hole) => c.disallow_flags |= DRC_DISALLOW_HOLES,
                    Tok::Keyword(Kw::Footprint) => c.disallow_flags |= DRC_DISALLOW_FOOTPRINTS,
                    Tok::Eof => {
                        self.report_error("Missing ')'.", 0)?;
                        return Ok(());
                    }
                    _ => {
                        self.expected("track, via, through_via, blind_via, micro_via, buried_via, pad, zone, text, graphic, hole, or footprint.")?;
                        return Ok(());
                    }
                }
                token = self.next_tok()?;
            }

            if self.lexer.cur_tok() != Tok::Right {
                self.report_error("Missing ')'.", 0)?;
            }

            rule.constraints.push(c);
            return Ok(());
        } else if c.ty == C::ZoneConnection {
            token = self.next_tok()?;
            token = self.token_or_string_token(token);

            match token {
                Tok::Keyword(Kw::Solid) => c.zone_connection = ZoneConnection::Full,
                Tok::Keyword(Kw::ThermalReliefs) => c.zone_connection = ZoneConnection::Thermal,
                Tok::Keyword(Kw::None) => c.zone_connection = ZoneConnection::None,
                Tok::Eof => {
                    self.report_error("Missing ')'.", 0)?;
                    return Ok(());
                }
                _ => {
                    self.expected("solid, thermal_reliefs or none.")?;
                    return Ok(());
                }
            }

            if self.next_tok()? != Tok::Right {
                self.report_error("Missing ')'.", 0)?;
            }

            rule.constraints.push(c);
            return Ok(());
        } else if c.ty == C::MinResolvedSpokes {
            token = self.next_tok()?;

            if token == Tok::Number {
                c.value.set_min(strtol(&self.lexer.cur_str()));
                if self.next_tok()? != Tok::Right {
                    self.report_error("Missing ')'.", 0)?;
                }
            } else {
                self.expected("number")?;
            }

            rule.constraints.push(c);
            return Ok(());
        } else if c.ty == C::Assertion {
            token = self.next_tok()?;

            if token == Tok::Right {
                self.report_error("Missing assertion expression.", 0)?;
            }

            if token.is_symbol() {
                let text = self.lexer.cur_str();
                c.test = Some(self.compile_condition(&text).0);
                if self.next_tok()? != Tok::Right {
                    self.report_error("Missing ')'.", 0)?;
                }
            } else {
                self.expected("quoted expression")?;
            }

            rule.constraints.push(c);
            return Ok(());
        }

        token = self.next_tok()?;
        while token != Tok::Right && token != Tok::Eof {
            if token != Tok::Left {
                self.report_error("Missing '('.", 0)?;
            }

            token = self.next_tok()?;

            match token {
                Tok::Keyword(Kw::WithinDiffPairs) => {
                    if c.ty == C::Skew {
                        c.set_option(ConstraintOption::SkewWithinDiffPairs);
                    } else {
                        self.report_error("within_diff_pairs option invalid for constraint type.", 0)?;
                    }
                    if self.next_tok()? != Tok::Right {
                        self.report_error("Missing ')'.", 0)?;
                    }
                }
                Tok::Keyword(kw @ (Kw::Min | Kw::Max | Kw::Opt)) => {
                    let offset = self.lexer.cur_offset() + kw.text().len() as i32;
                    let expr = self.parse_expression()?;

                    if expr.is_empty() {
                        self.report_error(&format!("Missing {} value.", kw.text()), 0)?;
                    } else {
                        let degrees = c.ty == C::TrackAngle && crate::backplane::compatible();
                        let (value, units) = self.parse_value_with_units(offset, &expr, unitless && !(degrees && expr.contains("deg")), c.ty == C::HoleAspectRatio)?;
                        let units = if degrees { EdaUnits::Degrees } else { units };
                        self.validate_and_set_value_with_units(&mut c, &mut units_type, allows_time_domain, value, units, kw)?;
                    }
                }
                Tok::Eof => {
                    self.report_error("Incomplete statement.", 0)?;
                    return Ok(());
                }
                _ => self.expected("min, max, opt, or within_diff_pairs")?,
            }

            token = self.next_tok()?;
        }

        rule.constraints.push(c);
        Ok(())
    }

    fn validate_and_set_value_with_units(
        &mut self,
        c: &mut DrcConstraint<F>,
        units_type: &mut EdaDataType,
        allows_time_domain: bool,
        value: i32,
        units: EdaUnits,
        which: Kw,
    ) -> Fallible<()> {
        let units_type_tmp = get_type_from_units(units);

        if !allows_time_domain && units_type_tmp == EdaDataType::Time {
            self.report_error("Time based units not allowed for constraint type.", 0)?;
        }

        if (c.value.has_min() || c.value.has_max() || c.value.has_opt()) && *units_type != units_type_tmp {
            self.report_error("Mixed units for constraint values.", 0)?;
        }

        *units_type = units_type_tmp;
        match which {
            Kw::Min => c.value.set_min(value),
            Kw::Max => c.value.set_max(value),
            _ => c.value.set_opt(value),
        }

        if allows_time_domain {
            if *units_type == EdaDataType::Time {
                c.set_option(ConstraintOption::TimeDomain);
                c.clear_option(ConstraintOption::SpaceDomain);
            } else {
                c.set_option(ConstraintOption::SpaceDomain);
                c.clear_option(ConstraintOption::TimeDomain);
            }
        }

        Ok(())
    }

    fn parse_value_with_units(&mut self, offset: i32, expr: &str, unitless: bool, ratio: bool) -> Fallible<(i32, EdaUnits)> {
        let failure: Arc<Mutex<Option<DsnParseError>>> = Arc::default();
        let reporter = self.reporter.clone();
        let line_number = self.lexer.cur_line_number();
        let throw_offset = self.lexer.cur_offset() + offset;
        let template = self.lexer.parse_error("", throw_offset);

        let sink = failure.clone();
        let callback: ErrorCallback = Box::new(move |message, error_offset| {
            let (first, rest) = split_at_bar(message);
            match &reporter {
                Some(reporter) => reporter.report(&format!("ERROR: <a href='{}:{}'>{}</a>{}", line_number, offset + error_offset, first, rest), Severity::Error),
                None => {
                    sink.lock().expect("the lock is not poisoned").get_or_insert(DsnParseError { message: format!("ERROR: {first}{rest}"), ..template.clone() });
                }
            }
        });

        let compiler: Compiler<F> = Compiler::new(if unitless { Box::new(PcbUnitlessResolver) } else { Box::new(PcbUnitResolver) });
        let mut evaluator = ExprEvaluator::new(compiler);
        evaluator.set_error_callback(callback);

        let ok = evaluator.evaluate(expr, self.host);
        if let Some(error) = failure.lock().expect("the lock is not poisoned").take() {
            return Err(error);
        }

        let result = if ratio { ki_round(evaluator.result_as_double * 1000.0) } else { evaluator.result };
        Ok(if ok { (result, evaluator.units) } else { (0, EdaUnits::Unscaled) })
    }

    fn parse_layer(&mut self, source: &mut String) -> Fallible<LayerSet> {
        let token = self.next_tok()?;
        let mut layers = LayerSet::default();

        match token {
            Tok::Right => {
                self.report_error("Missing layer name or type.", 0)?;
                return Ok(LayerSet::all_cu_mask());
            }
            Tok::Keyword(Kw::Outer) => {
                *source = Kw::Outer.text().to_string();
                layers = LayerSet::external_cu_mask();
            }
            Tok::Keyword(Kw::Inner) => {
                *source = Kw::Inner.text().to_string();
                layers = LayerSet::internal_cu_mask();
            }
            _ => {
                let layer_name = self.lexer.cur_str();
                let mut matched = layers_matching(&layer_name);
                for (name, layer) in &self.layer_names {
                    if wild_compare_string(&layer_name, name, true) {
                        matched.set(*layer);
                    }
                }
                if matched.any() {
                    *source = layer_name.clone();
                    layers = matched;
                }

                if !layers.any() {
                    if !self.check_unresolved_text_variable()? {
                        self.report_error(&format!("Unrecognized layer '{layer_name}'."), 0)?;
                    }
                    layers.set(RESCUE);
                }
            }
        }

        if self.next_tok()? != Tok::Right {
            self.report_error("Missing ')'.", 0)?;
        }

        Ok(layers)
    }

    fn parse_severity(&mut self) -> Fallible<Severity> {
        let token = self.next_tok()?;

        if token == Tok::Right || token == Tok::Eof {
            self.report_error("Missing severity name.", 0)?;
            return Ok(Severity::Undefined);
        }

        let mut severity = Severity::Undefined;
        match token {
            Tok::Keyword(Kw::Ignore) => severity = Severity::Ignore,
            Tok::Keyword(Kw::Warning) => severity = Severity::Warning,
            Tok::Keyword(Kw::Error) => severity = Severity::Error,
            Tok::Keyword(Kw::Exclusion) => severity = Severity::Exclusion,
            _ => self.expected("ignore, warning, error, or exclusion")?,
        }

        if self.next_tok()? != Tok::Right {
            self.report_error("Missing ')'.", 0)?;
        }

        Ok(severity)
    }
}

fn strtol(text: &str) -> i32 {
    let trimmed = text.trim_start();
    let (sign, digits) = match trimmed.strip_prefix('-') {
        Some(rest) => (-1i64, rest),
        None => (1, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
    (sign * digits[..end].parse::<i64>().unwrap_or(0)).clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}
