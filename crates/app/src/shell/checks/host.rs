// Port of Backplane's KiCad 10.99 (backplane-kicad-v10.99.0-bp.17.3) pcbnew/api/api_handler_pcb_tasks.cpp and
// eeschema/api/api_handler_sch_tasks.cpp (the checks of RunChecks).

use std::sync::Arc;

use kelvin_engine::pcb::drc::marker_list::DrcMarker;
use kelvin_engine::progress_reporter::ProgressReporter;
use kelvin_engine::sch::erc::marker_list::ErcMarker;

use super::Checker;
use crate::shell::State;

pub enum Found<'a> {
    Design(&'a DrcMarker),
    Electrical(&'a ErcMarker),
}

impl State {
    pub(crate) fn check_for_the_host(&mut self, checker: Checker, refill: bool, parity: bool) -> Option<Arc<ProgressReporter>> {
        let parity = parity && self.engine.as_ref().is_some_and(|engine| engine.design().schematic.is_some());
        let own = (self.checks.refill_zones, self.checks.test_footprints, self.ui.pcbnew.drc_report_all_track_errors);
        (self.checks.refill_zones, self.checks.test_footprints, self.ui.pcbnew.drc_report_all_track_errors) = (refill, parity, false);
        self.checks.for_the_host = true;
        match checker {
            Checker::Electrical => self.run_erc(),
            Checker::Design => self.run_drc(),
        }
        self.checks.for_the_host = false;
        (self.checks.refill_zones, self.checks.test_footprints, self.ui.pcbnew.drc_report_all_track_errors) = own;
        self.checks.running.as_ref().map(|running| Arc::clone(&running.progress))
    }

    pub(crate) fn checked_for_the_host(&mut self, checker: Checker, progress: &Arc<ProgressReporter>) -> Option<Result<(), String>> {
        if self.checks.running.as_ref().is_some_and(|running| Arc::ptr_eq(&running.progress, progress)) {
            return None;
        }
        self.checks_follow_view(self.ui.view);
        if let Some(problem) = self.checks.problem.as_ref().filter(|problem| problem.checker == checker) {
            return Some(Err(problem.text.clone()));
        }
        let current = self.engine.as_ref().map(|engine| engine.stamp());
        let whole = progress.is_cancelled() || (current.is_some() && self.checks.ran_for(checker).is_some());
        Some(if whole { Ok(()) } else { Err("The document changed while the check ran.".to_owned()) })
    }

    pub(crate) fn found_markers(&mut self, checker: Checker) -> Vec<(u32, Found<'_>)> {
        self.checks.list_ids(checker);
        let checks = &self.checks;
        let ids = (0..).map_while(|index| checks.id_at(checker, index));
        match checker {
            Checker::Design => ids.zip(checks.drc.iter().flat_map(|finished| &finished.markers.markers).map(Found::Design)).collect(),
            Checker::Electrical => ids.zip(checks.erc.iter().flat_map(|finished| &finished.markers.markers).map(Found::Electrical)).collect(),
        }
    }

    pub(crate) fn mark_as_clicked(&mut self, checker: Checker, id: u32) {
        self.show_checker(checker);
        self.ui.selected_violation = Some(id);
        self.sync_marker_path();
    }
}
