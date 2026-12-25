// Port of KiCad 10.0.8 qa/tests/pcbnew/drc/ (test_drc_regressions.cpp,
// test_drc_via_dangling.cpp, test_drc_error_limit.cpp, test_drc_keepout_disallow.cpp,
// test_drc_incorrect_text_mirror.cpp, test_drc_annular_overlap_issue24340.cpp, test_drc_issue24525.cpp,
// test_drc_issue24211.cpp DRCIssue24211ComponentClassesAfterLoad).

use std::path::PathBuf;

use crate::libeval::drc_rule::Severity;
use crate::libeval::units::EdaUnits;

use super::super::zone_fill::{fill, with_board_rules, FillRules};
use super::code::DrcCode;
use super::job::DrcBoard;
use super::provider::RunOptions;
use super::report::Violation;
use super::run::run_tests;

pub(super) fn qa_board(name: &str) -> DrcBoard {
    let root = PathBuf::from(std::env::var("KELVIN_REF").expect("KELVIN_REF is set in .cargo/config.toml"));
    let path = root.join("kicad/qa/data/pcbnew").join(format!("{name}.kicad_pcb"));
    DrcBoard::load(&path).unwrap_or_else(|error| panic!("{name}: {error}"))
}

pub(super) fn fill_zones(drc: &mut DrcBoard) {
    fill_zones_with(drc, true);
}

pub(super) fn fill_zones_with(drc: &mut DrcBoard, iterative_refill: bool) {
    let path = std::path::absolute(&drc.path).expect("a test board path is absolute");
    with_board_rules(&mut drc.board, &path, |board, rules| {
        fill(board, &FillRules { iterative_refill, ..*rules }, &(0..board.zones.len() as u32).collect::<Vec<_>>())
    });
}

pub(super) fn run(drc: &mut DrcBoard) -> Vec<Violation> {
    drc.rebuild_connectivity();
    let board = drc.expr_board();
    let engine = drc.engine(&board);
    run_tests(&engine, &board, &drc.state, RunOptions { units: EdaUnits::Mm, report_all_track_errors: true, test_footprints: false }, None)
}

pub(super) fn ignore(drc: &mut DrcBoard, codes: &[DrcCode]) {
    for &code in codes {
        drc.design.set_severity(code, Severity::Ignore);
    }
}
