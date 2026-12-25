// Port of KiCad 10.0.8 pcbnew/drc/rule_editor/drc_rule_editor_enums.h.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationResult {
    pub is_valid: bool,
    pub errors: Vec<String>,
}

impl Default for ValidationResult {
    fn default() -> Self {
        ValidationResult { is_valid: true, errors: Vec::new() }
    }
}

impl ValidationResult {
    pub fn add_error(&mut self, error: &str) {
        self.is_valid = false;
        self.errors.push(error.to_string());
    }

    pub fn merge(&mut self, other: &ValidationResult) {
        if !other.is_valid {
            self.is_valid = false;
            self.errors.extend(other.errors.iter().cloned());
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    KiCad,
    Kelvin,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RuleGenerationContext {
    pub rule_name: String,
    pub comment: String,
    pub condition_expression: String,
    pub layer_clause: String,
    pub constraint_code: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ConstraintName {
    MinimumClearance,
    CreepageDistance,
    MinimumConnectionWidth,
    CopperToHoleClearance,
    MinimumThermalReliefSpokeCount,
    MinimumAnnularWidth,
    CopperToEdgeClearance,
    CourtyardClearance,
    PhysicalClearance,
    MinimumDrillSize,
    HoleSize,
    HoleToHoleDistance,
    MinimumViaDiameter,
    ViaStyle,
    MinimumTextHeightAndThickness,
    SilkToSilkClearance,
    SilkToSoldermaskClearance,
    MinimumSoldermaskSliver,
    SoldermaskExpansion,
    SolderpasteExpansion,
    MatchedLengthDiffPair,
    RoutingDiffPair,
    RoutingWidth,
    MaximumViaCount,
    AbsoluteLength,
    PermittedLayers,
    AllowedOrientation,
    ViasUnderSmd,
    CustomRule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerCategory {
    CopperOnly,
    SilkscreenOnly,
    SoldermaskOnly,
    SolderpasteOnly,
    TopBottomAny,
    GeneralAnyLayer,
    NoLayerSelector,
}
