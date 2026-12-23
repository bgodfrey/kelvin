use crate::pcb::zone::Zone;
use super::refused_zone_warning;
use crate::kicad11::blocks_fill;
use super::super::drc::engine::{DrcEngine, RulesError};
use super::super::connectivity::ConnectivityData;
use super::super::board::Board;
use super::{expr_board, FillRules};
use crate::kiid::Kiid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FillReport {
    pub refill_converged: bool,
    pub refused: Vec<Kiid>,
    pub rules_error: Option<String>,
}

impl FillReport {
    pub fn done(refill_converged: bool, refused: Vec<Kiid>) -> FillReport {
        FillReport { refill_converged, refused, rules_error: None }
    }

    pub fn rules_refusal(&self, what: &str) -> Option<String> {
        self.rules_error.as_ref().map(|error| format!("{what}, the custom rules do not compile: {error}"))
    }

    pub(super) fn refusing(error: &RulesError) -> FillReport {
        FillReport { refill_converged: true, refused: Vec::new(), rules_error: Some(error.to_string()) }
    }
}

pub(super) fn unread_reason(board: &Board, zone: &Zone) -> Option<String> {
    blocks_fill(&board.unread(), &zone.layers.seq())
}

pub fn kept_zone_warning(board: &Board, zone: Kiid) -> String {
    match board.zones.iter().find(|existing| existing.uuid == zone).and_then(|existing| unread_reason(board, existing)) {
        Some(reason) => format!("Zone {zone} was not refilled, because Kelvin does not read these items of the KiCad 11 file and the fill would be wrong: {reason}. Its saved fill is kept."),
        None => refused_zone_warning(zone),
    }
}

pub(crate) fn validate_rules(board: &Board, rules: &FillRules) -> Result<(), RulesError> {
    let connectivity = ConnectivityData::default();
    let expr = expr_board(board, rules, &connectivity);
    match DrcEngine::with_rules_text(&expr, rules.rules_text, rules.rules_name).1 {
        Some(error) => Err(error),
        None => Ok(()),
    }
}
