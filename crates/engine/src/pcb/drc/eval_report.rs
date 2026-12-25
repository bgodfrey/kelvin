// Port of KiCad 10.0.8 pcbnew/drc/drc_engine.cpp (the reportConstraintHeader lambda of EvalRules and the REPORT texts)
// and PrintZoneConnection of pcbnew/zones.h.

use crate::libeval::drc_rule::{DrcConstraintType, ZoneConnection};
use crate::libeval::units::{EdaDataType, EdaUnits, PCB_IU_SCALE};
use crate::properties::units::message_text_from_value;

use super::engine::{DrcEngine, EngineConstraint};
use crate::font::strings::escape_html;

pub fn print_zone_connection(connection: ZoneConnection) -> &'static str {
    match connection {
        ZoneConnection::Inherited => "inherited",
        ZoneConnection::None => "none",
        ZoneConnection::Thermal => "thermal reliefs",
        ZoneConnection::Full => "solid",
        ZoneConnection::ThtThermal => "thermal reliefs for PTH",
    }
}

pub fn message_text(value: i32) -> String {
    message_text_from_value(&PCB_IU_SCALE, EdaUnits::Mm, f64::from(value), true, EdaDataType::Distance)
}


fn undefined() -> String {
    "<i>undefined</i>".to_string()
}

impl DrcEngine {
    pub(super) fn constraint_header(&self, c: &EngineConstraint) -> Vec<String> {
        use DrcConstraintType::*;
        let rule = &self.rules[c.rule];
        let source = self.source_constraint(c);
        let implicit = rule.is_implicit();
        let name = escape_html(&rule.constraint_name());
        let value = source.value;
        let min = || message_text(value.min());
        let opt = || message_text(value.opt());
        let max = || message_text(value.max());
        let text = match source.ty {
            Clearance | CourtyardClearance | SilkClearance | HoleClearance | EdgeClearance | PhysicalClearance
            | PhysicalHoleClearance => format!("Checking {name} clearance: {}.", min()),
            Creepage => format!("Checking {name} creepage: {}.", min()),
            MaxUncoupled => format!("Checking {name} max uncoupled length: {}.", max()),
            Skew => format!("Checking {name} max skew: {}.", max()),
            ThermalReliefGap => format!("Checking {name} gap: {}.", min()),
            ThermalSpokeWidth => format!("Checking {name} thermal spoke width: {}.", opt()),
            SolderMaskExpansion => format!("Checking {name} solder mask expansion: {}.", opt()),
            SolderPasteAbsMargin => format!("Checking {name} solder paste absolute clearance: {}.", opt()),
            SolderPasteRelMargin => format!("Checking {name} solder paste relative clearance: {}.", opt()),
            MinResolvedSpokes => {
                format!(
                    "Checking {name} min spoke count: {}.",
                    message_text_from_value(&PCB_IU_SCALE, EdaUnits::Unscaled, f64::from(value.min()), true, EdaDataType::Distance)
                )
            }
            MicroviaStackDepth => {
                format!(
                    "Checking {name} max microvia stack depth: {}.",
                    message_text_from_value(&PCB_IU_SCALE, EdaUnits::Unscaled, value.max() as f64, true, EdaDataType::Distance)
                )
            }
            HoleAspectRatio => format!("Checking {name} max hole aspect ratio: {:.3}.", f64::from(value.max()) / 1000.0),
            ZoneConnection => format!("Checking {name} zone connection: {}.", print_zone_connection(source.zone_connection)),
            TrackWidth | AnnularWidth | ViaDiameter | HoleSize | TextHeight | TextThickness | DiffPairGap | Length
            | ConnectionWidth | HoleToHole => {
                if implicit {
                    match source.ty {
                        TrackWidth if value.has_opt() => format!("Checking {name} track width: opt {}.", opt()),
                        TrackWidth if value.has_min() => format!("Checking {name} track width: min {}.", min()),
                        TrackWidth => return vec![String::new()],
                        AnnularWidth => format!("Checking {name} annular width: min {}.", opt()),
                        ViaDiameter if value.has_opt() => format!("Checking {name} via diameter: opt {}.", opt()),
                        ViaDiameter if value.has_min() => format!("Checking {name} via diameter: min {}.", min()),
                        ViaDiameter => return vec![String::new()],
                        HoleSize if value.has_opt() => format!("Checking {name} hole size: opt {}.", opt()),
                        HoleSize if value.has_min() => format!("Checking {name} hole size: min {}.", min()),
                        HoleSize => return vec![String::new()],
                        TextHeight | TextThickness | ConnectionWidth => format!("Checking {name}: min {}.", min()),
                        DiffPairGap if value.has_opt() => format!("Checking {name} diff pair gap: opt {}.", opt()),
                        DiffPairGap if value.has_min() => format!("Checking {name} clearance: min {}.", min()),
                        DiffPairGap => return vec![String::new()],
                        HoleToHole => format!("Checking {name} hole to hole: min {}.", min()),
                        _ => format!("Checking {name}."),
                    }
                } else {
                    format!(
                        "Checking {name}: min {}; opt {}; max {}.",
                        if value.has_min() { min() } else { undefined() },
                        if value.has_opt() { opt() } else { undefined() },
                        if value.has_max() { max() } else { undefined() },
                    )
                }
            }
            _ => format!("Checking {name}."),
        };
        vec![String::new(), text]
    }
}
