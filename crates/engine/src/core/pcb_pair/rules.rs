use std::collections::{BTreeMap, BTreeSet};

use crate::kiid::Kiid;
use crate::libeval::drc_rule::Severity;
use crate::pcb::board::Board;
use crate::pcb::design_settings::BoardDesignSettings;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::track::BoardTrack;

use super::super::job::Job;
use super::super::pcb_route::RouterInputs;
use super::super::pcb_route_spec::Spec;
use super::super::pcb_route_verify::violations;
use super::gate::Link;

const CODES: [DrcCode; 4] = [DrcCode::DiffPairGapOutOfRange, DrcCode::DiffPairUncoupledLengthTooLong, DrcCode::SkewOutOfRange, DrcCode::ViaCountOutOfRange];

pub(super) fn breaking(board: &Board, inputs: &RouterInputs, design: &BoardDesignSettings, (spec, links): (&Spec, &[Link]), laid: &[Vec<BoardTrack>], job: &Job) -> BTreeSet<usize> {
    let owner: BTreeMap<Kiid, usize> = laid.iter().enumerate().flat_map(|(link, copper)| copper.iter().map(move |item| (item.uuid(), link))).collect();
    if owner.is_empty() {
        return BTreeSet::new();
    }
    let mut trial = board.clone();
    trial.tracks.extend(laid.iter().flatten().cloned());
    let within_pair = |link: usize| links[link].nets.iter().any(|&net| spec.net(net).and_then(|net| net.skew.as_ref()).is_some_and(|skew| skew.within_pair));
    let found = violations(inputs.board_file(), inputs.project_file(), inputs.rules(), trial, Some(&CODES), &[], job);
    let errors = found.iter().filter(|violation| violation.severity(design) == Severity::Error);
    errors.flat_map(|violation| {
        let named = violation.items.iter().filter_map(|id| owner.get(id).copied());
        named.filter(|&link| violation.code != DrcCode::SkewOutOfRange || within_pair(link)).collect::<Vec<_>>()
    }).collect()
}
