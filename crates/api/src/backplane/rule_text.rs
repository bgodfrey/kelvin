// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/drc/drc_rule.cpp (FormatRuleFromProto, DRC_CONSTRAINT::ToProto)
// and API_HANDLER_PCB::rulesToProto of pcbnew/api/api_handler_pcb.cpp.

use kelvin_engine::libeval::drc_rule::{ConstraintOption, DrcConstraintType, Severity, ZoneConnection};
use kelvin_engine::pcb::drc::rule_editor::rule_loader::DrcRuleLoader;
use kelvin_engine::pcb::drc::rule_editor::{Constraint, Rule};
use kelvin_engine::pcb::layer::{PcbLayerId, UNDEFINED_LAYER};
use kelvin_engine::pcb::units::{format_double2str, format_internal_units};

use crate::enums::{layer_from_proto, layer_to_proto};
use crate::kiapi::board as kb;
use crate::kiapi::board::custom_rule::LayerCondition;
use crate::kiapi::board::custom_rule_constraint::Value;
use crate::kiapi::board::types as bt;
use crate::kiapi::common::types as ct;
use kb::CustomRuleConstraintOption as Opt;
use kb::CustomRuleConstraintType as Kind;
use kb::CustomRuleDisallowType as Disallow;

const IU_PER_PS: f64 = 1e6;

const KINDS: &[(Kind, DrcConstraintType, &str)] = &[
    (Kind::CrctClearance, DrcConstraintType::Clearance, "clearance"),
    (Kind::CrctCreepage, DrcConstraintType::Creepage, "creepage"),
    (Kind::CrctHoleClearance, DrcConstraintType::HoleClearance, "hole_clearance"),
    (Kind::CrctHoleToHole, DrcConstraintType::HoleToHole, "hole_to_hole"),
    (Kind::CrctEdgeClearance, DrcConstraintType::EdgeClearance, "edge_clearance"),
    (Kind::CrctHoleSize, DrcConstraintType::HoleSize, "hole_size"),
    (Kind::CrctCourtyardClearance, DrcConstraintType::CourtyardClearance, "courtyard_clearance"),
    (Kind::CrctSilkClearance, DrcConstraintType::SilkClearance, "silk_clearance"),
    (Kind::CrctTextHeight, DrcConstraintType::TextHeight, "text_height"),
    (Kind::CrctLineWidth, DrcConstraintType::TextThickness, "line_width"),
    (Kind::CrctTrackWidth, DrcConstraintType::TrackWidth, "track_width"),
    (Kind::CrctTrackSegmentLength, DrcConstraintType::TrackSegmentLength, "track_segment_length"),
    (Kind::CrctAnnularWidth, DrcConstraintType::AnnularWidth, "annular_width"),
    (Kind::CrctZoneConnection, DrcConstraintType::ZoneConnection, "zone_connection"),
    (Kind::CrctThermalReliefGap, DrcConstraintType::ThermalReliefGap, "thermal_relief_gap"),
    (Kind::CrctThermalSpokeWidth, DrcConstraintType::ThermalSpokeWidth, "thermal_spoke_width"),
    (Kind::CrctMinResolvedSpokes, DrcConstraintType::MinResolvedSpokes, "min_resolved_spokes"),
    (Kind::CrctSolderMaskExpansion, DrcConstraintType::SolderMaskExpansion, "solder_mask_expansion"),
    (Kind::CrctSolderPasteAbsMargin, DrcConstraintType::SolderPasteAbsMargin, "solder_paste_abs_margin"),
    (Kind::CrctSolderPasteRelMargin, DrcConstraintType::SolderPasteRelMargin, "solder_paste_rel_margin"),
    (Kind::CrctDisallow, DrcConstraintType::Disallow, "disallow"),
    (Kind::CrctViaDiameter, DrcConstraintType::ViaDiameter, "via_diameter"),
    (Kind::CrctLength, DrcConstraintType::Length, "length"),
    (Kind::CrctSkew, DrcConstraintType::Skew, "skew"),
    (Kind::CrctDiffPairGap, DrcConstraintType::DiffPairGap, "diff_pair_gap"),
    (Kind::CrctMaxUncoupled, DrcConstraintType::MaxUncoupled, "diff_pair_uncoupled"),
    (Kind::CrctDiffPairIntraSkew, DrcConstraintType::DiffPairIntraSkew, "skew"),
    (Kind::CrctViaCount, DrcConstraintType::ViaCount, "via_count"),
    (Kind::CrctPhysicalClearance, DrcConstraintType::PhysicalClearance, "physical_clearance"),
    (Kind::CrctPhysicalHoleClearance, DrcConstraintType::PhysicalHoleClearance, "physical_hole_clearance"),
    (Kind::CrctAssertion, DrcConstraintType::Assertion, "assertion"),
    (Kind::CrctConnectionWidth, DrcConstraintType::ConnectionWidth, "connection_width"),
    (Kind::CrctTrackAngle, DrcConstraintType::TrackAngle, "track_angle"),
    (Kind::CrctViaDangling, DrcConstraintType::ViaDangling, "via_dangling"),
    (Kind::CrctBridgedMask, DrcConstraintType::BridgedMask, "bridged_mask"),
    (Kind::CrctSolderMaskSliver, DrcConstraintType::SolderMaskSliver, "solder_mask_sliver"),
    (Kind::CrctNetChainLength, DrcConstraintType::Null, "net_chain_length"),
    (Kind::CrctNetChainStubLength, DrcConstraintType::Null, "stub_length"),
    (Kind::CrctNetChainReturnPath, DrcConstraintType::Null, "return_path"),
    (Kind::CrctMicroviaStackDepth, DrcConstraintType::MicroviaStackDepth, "microvia_stack_depth"),
    (Kind::CrctHoleAspectRatio, DrcConstraintType::HoleAspectRatio, "hole_aspect_ratio"),
];

const DISALLOWED: &[(Disallow, &str)] = &[
    (Disallow::CrdtThroughVias, "through_via"),
    (Disallow::CrdtMicroVias, "micro_via"),
    (Disallow::CrdtBlindVias, "blind_via"),
    (Disallow::CrdtBuriedVias, "buried_via"),
    (Disallow::CrdtTracks, "track"),
    (Disallow::CrdtPads, "pad"),
    (Disallow::CrdtZones, "zone"),
    (Disallow::CrdtTexts, "text"),
    (Disallow::CrdtGraphics, "graphic"),
    (Disallow::CrdtHoles, "hole"),
    (Disallow::CrdtFootprints, "footprint"),
];

const OPTIONS: [(ConstraintOption, Opt); 3] = [
    (ConstraintOption::SkewWithinDiffPairs, Opt::CrcoSkewWithinDiffPairs),
    (ConstraintOption::SpaceDomain, Opt::CrcoSpaceDomain),
    (ConstraintOption::TimeDomain, Opt::CrcoTimeDomain),
];

fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

fn numeric_text(constraint: &kb::CustomRuleConstraint, value: i32) -> String {
    match constraint.r#type() {
        Kind::CrctTrackAngle => format!("{value}deg"),
        Kind::CrctHoleAspectRatio => format_double2str(f64::from(value) / 1000.0),
        Kind::CrctViaCount | Kind::CrctMinResolvedSpokes | Kind::CrctViaDangling | Kind::CrctBridgedMask | Kind::CrctMicroviaStackDepth => value.to_string(),
        _ if constraint.options().any(|option| option == Opt::CrcoTimeDomain) => format!("{}ps", format_double2str(f64::from(value) / IU_PER_PS)),
        _ => format!("{}mm", format_internal_units(value)),
    }
}

fn constraint_text(constraint: &kb::CustomRuleConstraint) -> Result<String, String> {
    let kind = constraint.r#type();
    let token = KINDS.iter().find(|(known, ..)| *known == kind).map(|(.., token)| *token).ok_or("Unsupported custom rule constraint type")?;
    let mut text = format!("\t(constraint {token}");
    if let Some(name) = constraint.name.as_deref().filter(|name| !name.is_empty()) {
        text += &format!(" (name {})", quoted(name));
    }
    match &constraint.value {
        value if kind == Kind::CrctMinResolvedSpokes => {
            let min = if let Some(Value::Numeric(numeric)) = value { numeric.min.unwrap_or_default() } else { 0 };
            text += &format!(" {min}");
        }
        Some(Value::Disallow(disallow)) => {
            for given in disallow.types() {
                text.extend(DISALLOWED.iter().filter(|(known, _)| *known == given).map(|(_, name)| format!(" {name}")));
            }
        }
        Some(Value::ZoneConnection(style)) => {
            text += match bt::ZoneConnectionStyle::try_from(*style) {
                Ok(bt::ZoneConnectionStyle::ZcsFull) => " solid",
                Ok(bt::ZoneConnectionStyle::ZcsThermal) => " thermal_reliefs",
                Ok(bt::ZoneConnectionStyle::ZcsNone) => " none",
                _ => return Err("Unsupported zone connection style".to_string()),
            }
        }
        Some(Value::AssertionExpression(expression)) => text += &format!(" {}", quoted(expression)),
        Some(Value::ReturnPath(path)) => {
            for (key, value) in [("layer", &path.reference_layer), ("net", &path.reference_net)] {
                if !value.is_empty() {
                    text += &format!(" ({key} {})", quoted(value));
                }
            }
        }
        Some(Value::Numeric(numeric)) => {
            for (key, value) in [("min", numeric.min), ("opt", numeric.opt), ("max", numeric.max)] {
                if let Some(value) = value {
                    text += &format!(" ({key} {})", numeric_text(constraint, value));
                }
            }
        }
        None => {}
    }
    if kind == Kind::CrctDiffPairIntraSkew || constraint.options().any(|option| option == Opt::CrcoSkewWithinDiffPairs) {
        text += " (within_diff_pairs)";
    }
    Ok(text + ")\n")
}

pub(super) fn format_rule(rule: &kb::CustomRule) -> Result<String, String> {
    if rule.name.is_empty() {
        return Err("Rules must have a name".to_string());
    }
    let mut text = format!("(rule {}\n", quoted(&rule.name));
    if let Some(comments) = rule.comments.as_deref().filter(|comments| !comments.is_empty()) {
        text.extend(comments.split('\n').map(|line| format!("\t# {line}\n")));
    }
    if !rule.condition.is_empty() {
        text += &format!("\t(condition {})\n", quoted(&rule.condition));
    }
    match &rule.layer_condition {
        Some(LayerCondition::LayerMode(mode)) => match kb::CustomRuleLayerMode::try_from(*mode) {
            Ok(kb::CustomRuleLayerMode::CrlmOuter) => text += "\t(layer outer)\n",
            Ok(kb::CustomRuleLayerMode::CrlmInner) => text += "\t(layer inner)\n",
            _ => {}
        },
        Some(LayerCondition::SingleLayer(layer)) => {
            let layer = layer_from_proto(*layer);
            if layer.0 <= UNDEFINED_LAYER.0 {
                return Err("Invalid single_layer value in custom rule".to_string());
            }
            text += &format!("\t(layer \"{}\")\n", layer.standard_name());
        }
        None => {}
    }
    for constraint in &rule.constraints {
        text += &constraint_text(constraint)?;
    }
    let severity = match rule.severity() {
        ct::RuleSeverity::RsWarning => "warning",
        ct::RuleSeverity::RsError => "error",
        ct::RuleSeverity::RsExclusion => "exclusion",
        ct::RuleSeverity::RsIgnore => "ignore",
        _ => "",
    };
    if !severity.is_empty() {
        text += &format!("\t(severity {severity})\n");
    }
    Ok(text + ")\n")
}

fn constraint_message(constraint: &Constraint) -> kb::CustomRuleConstraint {
    let kind = KINDS.iter().find(|(_, known, _)| *known == constraint.ty && constraint.ty != DrcConstraintType::Null).map_or(Kind::CrctUnknown, |(kind, ..)| *kind);
    let value = match constraint.ty {
        DrcConstraintType::Disallow => {
            let types = DISALLOWED.iter().enumerate().filter(|(bit, _)| constraint.disallow_flags & 1 << bit != 0).map(|(_, (kind, _))| *kind as i32).collect();
            Some(Value::Disallow(kb::CustomRuleDisallowSettings { types }))
        }
        DrcConstraintType::ZoneConnection => Some(Value::ZoneConnection(match constraint.zone_connection {
            ZoneConnection::Inherited => bt::ZoneConnectionStyle::ZcsInherited,
            ZoneConnection::None => bt::ZoneConnectionStyle::ZcsNone,
            ZoneConnection::Thermal => bt::ZoneConnectionStyle::ZcsThermal,
            ZoneConnection::Full => bt::ZoneConnectionStyle::ZcsFull,
            ZoneConnection::ThtThermal => bt::ZoneConnectionStyle::ZcsPthThermal,
        } as i32)),
        DrcConstraintType::Assertion => constraint.test.as_ref().map(|test| Value::AssertionExpression(test.expression().to_string())),
        _ => {
            let value = &constraint.value;
            Some(Value::Numeric(ct::MinOptMax {
                min: value.has_min().then(|| value.min()),
                opt: value.has_opt().then(|| value.opt()),
                max: value.has_max().then(|| value.max()),
            }))
        }
    };
    kb::CustomRuleConstraint {
        r#type: kind as i32,
        name: Some(constraint.name().to_string()).filter(|name| !name.is_empty()),
        options: OPTIONS.iter().filter(|(option, _)| constraint.get_option(*option)).map(|(_, option)| *option as i32).collect(),
        value,
    }
}

pub(super) fn severity_message(severity: Severity) -> ct::RuleSeverity {
    match severity {
        Severity::Undefined => ct::RuleSeverity::RsUndefined,
        Severity::Info => ct::RuleSeverity::RsInfo,
        Severity::Exclusion => ct::RuleSeverity::RsExclusion,
        Severity::Action => ct::RuleSeverity::RsAction,
        Severity::Warning => ct::RuleSeverity::RsWarning,
        Severity::Error => ct::RuleSeverity::RsError,
        Severity::Ignore => ct::RuleSeverity::RsIgnore,
        Severity::Debug => ct::RuleSeverity::RsDebug,
    }
}

pub(super) fn rules_message(content: &str, rules: &[Rule]) -> Vec<kb::CustomRule> {
    rules
        .iter()
        .map(|rule| {
            let comment = DrcRuleLoader::extract_rule_comment(&DrcRuleLoader::extract_rule_text(content, &rule.name, 0));
            let layer_condition = match rule.layer_source.to_lowercase().as_str() {
                "" => None,
                "outer" => Some(LayerCondition::LayerMode(kb::CustomRuleLayerMode::CrlmOuter as i32)),
                "inner" => Some(LayerCondition::LayerMode(kb::CustomRuleLayerMode::CrlmInner as i32)),
                _ => PcbLayerId::name_to_layer(&rule.layer_source).filter(|layer| layer.0 > UNDEFINED_LAYER.0).map(|layer| LayerCondition::SingleLayer(layer_to_proto(layer))),
            };
            kb::CustomRule {
                condition: rule.condition.as_ref().map(|condition| condition.expression().to_string()).unwrap_or_default(),
                constraints: rule.constraints.iter().map(constraint_message).collect(),
                severity: severity_message(rule.severity) as i32,
                name: rule.name.clone(),
                comments: Some(comment).filter(|comment| !comment.is_empty()),
                layer_condition,
            }
        })
        .collect()
}
