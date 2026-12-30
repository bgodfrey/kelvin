use crate::kiid::Kiid;
use crate::pcb::track::BoardTrack;

use super::args::Args;
use super::commit::Commit;
use super::design::{DocId, Item, List, Slot};
use super::pcb_item::BoardItem;
use super::CommandError;

pub(super) fn zone_fill(commit: &mut Commit, _args: &Args) -> Result<(), CommandError> {
    let job = commit.run_job_arc();
    fill_zones(commit, crate::progress_reporter::ProgressReporter::watching(move || job.stop() != super::job::Stop::Run))
}

pub(super) fn fill_zones(commit: &mut Commit, progress: crate::progress_reporter::ProgressReporter) -> Result<(), CommandError> {
    fill(commit, progress, None)
}

pub(super) fn fill(commit: &mut Commit, progress: crate::progress_reporter::ProgressReporter, subset: Option<&[u32]>) -> Result<(), CommandError> {
    let Some((path, board)) = &commit.design().board else {
        return Err(CommandError::Refused("the project has no board".to_string()));
    };
    crate::pcb::zone_fill::set_fill_memo_enabled(true);
    let mut filled = (**board).clone();
    let rules = commit.design().rules_source();
    let report = if let Some(indices) = subset {
        crate::pcb::zone_fill::fill_board_zones_subset_with_progress(&mut filled, path, commit.project_file().ok(), indices, &progress, rules.text, &rules.name)
    } else if commit.design().keep_nets_on_commit {
        crate::pcb::zone_fill::fill_board_zones_without_teardrops_with_progress(&mut filled, path, commit.project_file().ok(), &progress, rules.text, &rules.name)
    } else {
        crate::pcb::zone_fill::fill_board_zones_with_progress(&mut filled, path, commit.project_file().ok(), &progress, rules.text, &rules.name)
    };
    let zones = subset.map_or_else(|| board.zones.iter().filter(|zone| !zone.is_rule_area).count(), |zones| zones.len());
    let refused: Vec<String> = report
        .refused
        .iter()
        .map(|zone| {
            board
                .zones
                .iter()
                .find(|existing| &existing.uuid == zone)
                .map_or_else(|| zone.to_string(), |existing| if existing.name.is_empty() { zone.to_string() } else { existing.name.clone() })
        })
        .collect();
    if let Some(error) = &report.rules_error {
        return Err(CommandError::Refused(format!("the zones were not filled, the custom rules do not compile: {error}")));
    }
    if progress.is_cancelled() {
        return Err(CommandError::Refused("the zone fill was stopped: no zone changed".to_string()));
    }
    merge_filled(commit, &filled)?;
    let mut output = serde_json::json!({ "zones": zones, "refused": refused, "refill_converged": report.refill_converged });
    if !report.refused.is_empty() {
        output["warnings"] = serde_json::json!(report.refused.iter().map(|&zone| crate::pcb::zone_fill::kept_zone_warning(&filled, zone)).collect::<Vec<_>>());
    }
    commit.output(output);
    Ok(())
}

pub(super) fn report_refused(commit: &mut Commit, filled: &crate::pcb::board::Board, report: &crate::pcb::zone_fill::FillReport) {
    if !report.refused.is_empty() {
        let warnings: Vec<String> = report.refused.iter().map(|&zone| crate::pcb::zone_fill::kept_zone_warning(filled, zone)).collect();
        commit.output(serde_json::json!({ "warnings": warnings }));
    }
}

pub(super) fn zone_merge_filled(commit: &mut Commit, _args: &Args) -> Result<(), CommandError> {
    let Some(filled) = commit.take_pending_fill() else {
        return Err(CommandError::Refused("no filled board was handed over".to_string()));
    };
    merge_filled(commit, &filled)
}

fn filled_alike(old: &crate::pcb::footprint::Footprint, new: &crate::pcb::footprint::Footprint) -> bool {
    if old == new {
        return true;
    }
    let forced = |footprint: &crate::pcb::footprint::Footprint| {
        let mut footprint = footprint.clone();
        for pad in &mut footprint.pads {
            pad.zone_layer_overrides.drop_unforced();
        }
        footprint
    };
    forced(old) == forced(new)
}

pub(super) fn merge_filled(commit: &mut Commit, filled: &crate::pcb::board::Board) -> Result<(), CommandError> {
    let Some((_, board)) = &commit.design().board else {
        return Err(CommandError::Refused("the project has no board".to_string()));
    };
    let mut changes: Vec<(Slot, BoardItem)> = Vec::new();
    let old_pours = board.zones.iter().enumerate().filter(|(_, zone)| !zone.is_teardrop_area());
    let new_pours = filled.zones.iter().filter(|zone| !zone.is_teardrop_area());
    for ((index, old), new) in old_pours.zip(new_pours) {
        if old != new {
            changes.push((Slot { list: List::Zones, index }, BoardItem::Zone(crate::pcb::zone::Zone::clone(new))));
        }
    }
    let old_teardrops: Vec<_> = board.zones.iter().enumerate().filter(|(_, zone)| zone.is_teardrop_area()).collect();
    let rebuilt_teardrops: Vec<_> = filled.zones.iter().filter(|zone| zone.is_teardrop_area()).collect();
    let teardrops_changed = old_teardrops.iter().map(|(_, zone)| *zone).ne(rebuilt_teardrops.iter().copied());
    let stale_teardrops: Vec<(Slot, Kiid)> =
        if teardrops_changed { old_teardrops.iter().rev().map(|&(index, zone)| (Slot { list: List::Zones, index }, zone.uuid)).collect() } else { Vec::new() };
    let new_teardrops: Vec<BoardItem> =
        if teardrops_changed { rebuilt_teardrops.iter().map(|zone| BoardItem::Zone(crate::pcb::zone::Zone::clone(zone))).collect() } else { Vec::new() };
    for (index, (old, new)) in board.tracks.iter().zip(&filled.tracks).enumerate() {
        if let (BoardTrack::Via(_), BoardTrack::Via(_)) = (old, new)
            && old != new
        {
            changes.push((Slot { list: List::Tracks, index }, BoardItem::Track(new.clone())));
        }
    }
    for (index, (old, new)) in board.footprints.iter().zip(&filled.footprints).enumerate() {
        if !filled_alike(old, new) {
            changes.push((Slot { list: List::Footprints, index }, BoardItem::Footprint(crate::pcb::footprint::Footprint::clone(new))));
        }
    }
    for (slot, item) in changes {
        commit.replace_slot(DocId::Board, slot, Item::Board(item));
    }
    for (slot, id) in stale_teardrops {
        if commit.design().find(id).len() == 1 {
            commit.remove(DocId::Board, id)?;
        } else {
            commit.remove_slot(DocId::Board, slot)?;
        }
    }
    for item in new_teardrops {
        commit.append(DocId::Board, Item::Board(item))?;
    }
    commit.teardrops_are_current();
    Ok(())
}
