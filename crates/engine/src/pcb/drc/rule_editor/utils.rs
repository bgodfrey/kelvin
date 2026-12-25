// Port of KiCad 10.0.8 pcbnew/drc/rule_editor/drc_rule_editor_utils.cpp (the code maps, the panel kinds, ParseRules, SaveRules, and the layer filtering).

use super::constraint_data::NumericInput;
use super::enums::{ConstraintName, LayerCategory};

const CODE_MAP: [(ConstraintName, &str); 28] = [
    (ConstraintName::MinimumClearance, "clearance"),
    (ConstraintName::CreepageDistance, "creepage"),
    (ConstraintName::MinimumConnectionWidth, "connection_width"),
    (ConstraintName::CopperToHoleClearance, "hole_clearance"),
    (ConstraintName::MinimumThermalReliefSpokeCount, "min_resolved_spokes"),
    (ConstraintName::MinimumAnnularWidth, "annular_width"),
    (ConstraintName::CopperToEdgeClearance, "edge_clearance"),
    (ConstraintName::CourtyardClearance, "courtyard_clearance"),
    (ConstraintName::PhysicalClearance, "physical_clearance"),
    (ConstraintName::MinimumDrillSize, "hole_size"),
    (ConstraintName::HoleSize, "hole_size"),
    (ConstraintName::HoleToHoleDistance, "hole_to_hole"),
    (ConstraintName::MinimumViaDiameter, "via_diameter"),
    (ConstraintName::ViaStyle, "via_style"),
    (ConstraintName::MinimumTextHeightAndThickness, "text_height"),
    (ConstraintName::SilkToSilkClearance, "silk_clearance"),
    (ConstraintName::SilkToSoldermaskClearance, "silk_clearance"),
    (ConstraintName::MinimumSoldermaskSliver, "solder_mask_sliver"),
    (ConstraintName::SoldermaskExpansion, "solder_mask_expansion"),
    (ConstraintName::SolderpasteExpansion, "solder_paste_abs_margin"),
    (ConstraintName::MatchedLengthDiffPair, "length"),
    (ConstraintName::RoutingDiffPair, "diff_pair_gap"),
    (ConstraintName::RoutingWidth, "track_width"),
    (ConstraintName::MaximumViaCount, "via_count"),
    (ConstraintName::AbsoluteLength, "length"),
    (ConstraintName::PermittedLayers, "permitted_layers"),
    (ConstraintName::AllowedOrientation, "allowed_orientation"),
    (ConstraintName::ViasUnderSmd, "disallow_via"),
];

pub fn get_constraint_code(constraint_type: ConstraintName) -> &'static str {
    CODE_MAP.iter().find(|(ty, _)| *ty == constraint_type).map_or("", |(_, code)| code)
}

pub fn is_numeric_input_type(constraint_type: ConstraintName) -> bool {
    use ConstraintName as P;
    matches!(
        constraint_type,
        P::CopperToEdgeClearance
            | P::CopperToHoleClearance
            | P::CourtyardClearance
            | P::PhysicalClearance
            | P::CreepageDistance
            | P::HoleSize
            | P::HoleToHoleDistance
            | P::MatchedLengthDiffPair
            | P::MaximumViaCount
            | P::MinimumAnnularWidth
            | P::MinimumClearance
            | P::MinimumConnectionWidth
            | P::MinimumSoldermaskSliver
            | P::MinimumThermalReliefSpokeCount
            | P::MinimumDrillSize
            | P::MinimumViaDiameter
            | P::SilkToSilkClearance
            | P::SilkToSoldermaskClearance
            | P::SoldermaskExpansion
            | P::SolderpasteExpansion
    )
}

pub fn create_numeric_constraint_data(constraint_type: ConstraintName) -> NumericInput {
    use ConstraintName as P;
    let panel = match constraint_type {
        P::CopperToEdgeClearance
        | P::CopperToHoleClearance
        | P::CourtyardClearance
        | P::PhysicalClearance
        | P::CreepageDistance
        | P::HoleSize
        | P::HoleToHoleDistance
        | P::MaximumViaCount
        | P::MinimumAnnularWidth
        | P::MinimumClearance
        | P::MinimumConnectionWidth
        | P::MinimumSoldermaskSliver
        | P::MinimumThermalReliefSpokeCount
        | P::MinimumDrillSize
        | P::MinimumViaDiameter
        | P::SilkToSilkClearance
        | P::SilkToSoldermaskClearance
        | P::SoldermaskExpansion
        | P::SolderpasteExpansion => Some(constraint_type),
        _ => None,
    };
    NumericInput { panel, numeric_input_value: 0.0 }
}

pub fn format_error_message(error_count: i32, error_message: &str) -> String {
    format!("{error_count}. {error_message}\n")
}

pub fn get_layer_category_for_constraint(constraint_type: ConstraintName) -> LayerCategory {
    use ConstraintName as P;
    match constraint_type {
        P::MinimumClearance
        | P::CreepageDistance
        | P::CopperToHoleClearance
        | P::CopperToEdgeClearance
        | P::ViaStyle
        | P::MinimumViaDiameter
        | P::MinimumAnnularWidth
        | P::MinimumConnectionWidth
        | P::RoutingWidth
        | P::RoutingDiffPair
        | P::MinimumThermalReliefSpokeCount
        | P::MatchedLengthDiffPair
        | P::AbsoluteLength => LayerCategory::CopperOnly,
        P::SilkToSilkClearance => LayerCategory::SilkscreenOnly,
        P::MinimumSoldermaskSliver | P::SoldermaskExpansion => LayerCategory::SoldermaskOnly,
        P::SolderpasteExpansion => LayerCategory::SolderpasteOnly,
        P::CourtyardClearance | P::SilkToSoldermaskClearance | P::ViasUnderSmd | P::AllowedOrientation => LayerCategory::TopBottomAny,
        P::PhysicalClearance | P::HoleSize | P::HoleToHoleDistance | P::MinimumDrillSize | P::MinimumTextHeightAndThickness => {
            LayerCategory::GeneralAnyLayer
        }
        P::MaximumViaCount | P::PermittedLayers | P::CustomRule => LayerCategory::NoLayerSelector,
    }
}

pub fn translate_top_bottom_layer(constraint_type: ConstraintName, is_top: bool) -> String {
    match constraint_type {
        ConstraintName::CourtyardClearance => format!("(layer \"{}\")", if is_top { "F.CrtYd" } else { "B.CrtYd" }),
        ConstraintName::SilkToSoldermaskClearance => format!(
            "(condition \"A.Layer == '{}' && B.Layer == '{}'\")",
            if is_top { "F.SilkS" } else { "B.SilkS" },
            if is_top { "F.Mask" } else { "B.Mask" }
        ),
        ConstraintName::ViasUnderSmd | ConstraintName::AllowedOrientation => {
            format!("(layer \"{}\")", if is_top { "F.Cu" } else { "B.Cu" })
        }
        _ => String::new(),
    }
}
