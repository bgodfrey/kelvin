use std::collections::BTreeSet;

use crate::core::{CommandError, Engine};
use crate::libeval::drc_rule::Severity;
use crate::libeval::units::EdaUnits;
use crate::pcb::board::Board;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::drc::engine::DrcEngine;
use crate::pcb::drc::job::DrcBoard;
use crate::pcb::drc::provider::RunOptions;
use crate::pcb::drc::report::{effective_exclusions, resolve_exclusions};
use crate::pcb::drc::run::run_tests;

use super::super::pcb_route_guard::layer_of;
use super::SignalFinding;

const CHECKS: [DrcCode; 2] = [DrcCode::NetChainReturnPath, DrcCode::NetChainStubLength];

pub(super) fn findings(engine: &Engine, board: &Board) -> Result<Vec<SignalFinding>, CommandError> {
    let design = engine.design();
    let rules = design.rules_source();
    if board.kicad11.as_ref().is_none_or(|origin| origin.net_chains.is_empty())
        || !rules.text.is_some_and(|text| text.contains("return_path") || text.contains("stub_length")) {
        return Ok(Vec::new());
    }
    let (path, _) = design.board.as_ref().expect("the query has an open board");
    let mut drc = DrcBoard::new(path, board.clone(), engine.project.as_ref().map(|project| project.file.clone()));
    for code in DrcCode::ALL.into_iter().filter(|code| !CHECKS.contains(code)) {
        drc.design.set_severity(code, Severity::Ignore);
    }
    let expr = drc.expr_board();
    let (mut checker, error) = DrcEngine::with_rules_text(&expr, rules.text, &rules.name);
    if let Some(error) = error {
        return Err(CommandError::Refused(error.to_string()));
    }
    checker.skip_ignored_providers();
    checker.report_every_error();
    let options = RunOptions { units: EdaUnits::Mm, report_all_track_errors: true, test_footprints: false };
    let mut found = run_tests(&checker, &expr, &drc.state, options, None);
    resolve_exclusions(&mut found, &effective_exclusions(&expr));
    Ok(found.into_iter().filter(|issue| CHECKS.contains(&issue.code) && !issue.is_treated_as_excluded(&drc.design) && issue.severity(&drc.design) != Severity::Ignore).map(|issue| {
        let nets: BTreeSet<_> = issue.items.iter().filter_map(|id| expr.item_by_uuid(id)?.net(&drc.board)).map(|code| drc.board.net_name(code)).collect();
        SignalFinding {
            kind: issue.code.settings_key(),
            nets: nets.into_iter().map(str::to_owned).collect(),
            at: issue.position,
            layer: layer_of(&issue).map(|layer| board.layer_name(layer)).unwrap_or_default(),
            rule: issue.rule.as_ref().map(|rule| rule.name.clone()),
            severity: issue.severity(&drc.design),
            message: issue.error_message().to_owned(),
        }
    }).collect())
}
