use std::path::Path;

use crate::project::project_file::ProjectFile;

use super::super::board::Board;
use super::super::drc::engine::RulesError;
use super::{memo::Pass, with_rules_texts, FillReport};

pub(crate) fn identify_t_fillets(board: &mut Board, path: &Path, project: &ProjectFile) -> Result<(), RulesError> {
    use super::super::zone::{TeardropType, Zone};

    if board.legacy_teardrops || !board.zones.iter().any(|zone| zone.teardrop_type == TeardropType::TrackEnd) {
        return Ok(());
    }
    // Forced by KiCad: track-end zones have neither UUID nor name on disk. Match the saved outlines before any edit changes the junction.
    let mut rebuilt = board.clone();
    let (text, name) = super::rules_file_text(path);
    update_board_teardrops(&mut rebuilt, path, project, text.as_deref(), &name, &Default::default())?;
    let key = |zone: &Zone| (zone.first_layer(), zone.net, zone.outline.iter().map(|chain| chain.points.clone()).collect::<Vec<_>>());
    let mut fillets: std::collections::HashSet<_> = rebuilt.zones.iter().filter(|zone| zone.t_junction).map(|zone| key(zone)).collect();
    for zone in board.zones.iter_mut().filter(|zone| zone.teardrop_type == TeardropType::TrackEnd) {
        zone.t_junction = fillets.remove(&key(zone));
    }
    Ok(())
}

pub fn update_board_teardrops_after_edit(
    board: &mut Board,
    path: &Path,
    project: Option<&ProjectFile>,
    rules_text: Option<&str>,
    rules_name: &str,
    anchors: &std::collections::BTreeMap<crate::kiid::Kiid, super::super::teardrop::ZoneAnchors>,
    edit: super::super::teardrop::TeardropEdit,
    other_ids: &std::collections::BTreeSet<crate::kiid::Kiid>,
) -> Result<(), RulesError> {
    let mut outcome = Ok(());
    with_rules_texts(Pass::Whole, board, path, project, rules_text, rules_name, |board, rules| {
        outcome = super::super::teardrop::update_teardrops_after_edit(board, rules, anchors, edit, other_ids);
        FillReport::done(true, Vec::new())
    });
    outcome
}

pub fn update_board_teardrops(
    board: &mut Board,
    path: &Path,
    project: &ProjectFile,
    rules_text: Option<&str>,
    rules_name: &str,
    other_ids: &std::collections::BTreeSet<crate::kiid::Kiid>,
) -> Result<(), RulesError> {
    let mut outcome = Ok(());
    with_rules_texts(Pass::Whole, board, path, Some(project), rules_text, rules_name, |board, rules| {
        outcome = super::super::teardrop::update_teardrops_with(board, rules, other_ids).map(drop);
        FillReport::done(true, Vec::new())
    });
    outcome
}
