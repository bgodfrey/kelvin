use std::collections::BTreeSet;
use std::sync::Arc;

use crate::ax::Names;
use crate::core::pcb_route_auto::planes;
use crate::ax::region::{Named, Region, RuleReach, board_reach, frame};
use crate::geom::box2::Box2I;
use crate::kiid::Kiid;
use crate::libeval::drc_rule::{DrcConstraintType, Severity};
use crate::pcb::expr::item::ItemId;
use crate::pcb::drc::cache::{RunCaches, max_clearance_value};
use crate::pcb::drc::code::DrcCode;
use crate::pcb::drc::job::{BoardSettings, DrcBoard};
use crate::pcb::drc::report::{MarkerLayer, Violation};
use crate::pcb::layer::Lset;
use crate::pcb::track::BoardTrack;

use super::{Board, Job, RouterInputs, run_violations, violations};

fn local_code(code: DrcCode) -> bool {
    super::SIZES.contains(&code) || (super::PLACEMENT.contains(&code) && code != DrcCode::SoldermaskBridge)
}

pub(in crate::core) struct Window<'a> {
    board: Board,
    frame: Board,
    named: Named,
    settings: BoardSettings,
    caches: Arc<RunCaches>,
    inputs: &'a RouterInputs,
    names: Names,
    reach: RuleReach,
    halo: i32,
}

struct WindowResult {
    violations: Vec<Violation>,
    undecided: Vec<DrcCode>,
    stale_zones: Vec<u32>,
}

impl<'a> Window<'a> {
    pub(in crate::core) fn new(board: &'a Board, inputs: &'a RouterInputs) -> Self {
        Self::for_edit(board, inputs, None).expect("no proposed copper to reject")
    }

    pub(in crate::core) fn for_edit(board: &'a Board, inputs: &'a RouterInputs, added: Option<&BTreeSet<Kiid>>) -> Result<Self, String> {
        let file = inputs.board_file();
        let mut full = board.clone();
        crate::pcb::text_vars::set_project_from(&mut full, file, inputs.project_file());
        full.synchronize_properties();
        let settings = BoardSettings::for_board(file, &full, inputs.project_file());
        let mut drc = DrcBoard::with_loaded_settings(file, full, inputs.project_file().cloned(), settings.clone(), false, None);
        drc.connectivity.rebuild_ratsnest(&mut drc.board);
        let expr = drc.expr_board();
        let engine = match inputs.rules() {
            Some(rules) => drc.engine_with_rules(&expr, rules.text.as_deref(), &rules.name),
            None => drc.engine(&expr),
        };
        if let Some(added) = added {
            for (index, item) in board.tracks.iter().enumerate() {
                if item.net() > 0 && item.net() != drc.board.tracks[index].net() {
                    return Err("copper changed net".into());
                }
                let BoardTrack::Track(track) = item else { continue };
                if !added.contains(&track.uuid) {
                    continue;
                }
                let width = engine.eval_rules(&expr, DrcConstraintType::TrackWidth, Some(ItemId::Track(index as u32)), None, track.layer);
                if width.value.has_opt() && width.value.opt() != track.width
                    && width.parent_rule.is_some_and(|key| !engine.rules[key].is_implicit())
                    && width.severity(&engine) != Severity::Ignore
                {
                    return Err("explicit track width".into());
                }
            }
        }
        let text = inputs.rules().and_then(|rules| rules.text.as_deref());
        let mut reach = RuleReach::of(text);
        reach.read(&crate::pcb::component_class::ComponentClassSettings::load(inputs.project_file()).custom_conditions());
        if inputs.rules().is_none() || reach.reads_places() || text.is_some_and(|text| text.contains("${")) {
            reach.local = false;
        }
        let clearance = max_clearance_value(&engine, &expr).max(board_reach(board));
        let width = board
            .tracks
            .iter()
            .map(|track| match track {
                BoardTrack::Track(track) => track.width,
                BoardTrack::Via(via) => via.padstack.unique_layers().into_iter().map(|layer| via.width(layer)).max().unwrap_or_default(),
            })
            .max()
            .unwrap_or_default();
        let drill_radius = board.footprints.iter().flat_map(|fp| fp.pads.iter()).map(|pad| {
            let drill = pad.padstack.drill.size;
            drill.x.max(drill.y).saturating_add(1) / 2
        }).max().unwrap_or_default();
        let halo = clearance.saturating_add(width.max(drill_radius)).saturating_add(board.design.max_error.saturating_mul(2));
        drop(engine);
        drop(expr);
        let board = drc.board;
        let named = reach.named(&board);
        let frame = frame(&board);
        Ok(Self { board, frame, named, settings, caches: Arc::default(), inputs, names: Names::default(), reach, halo })
    }

    pub(in crate::core) fn check_edit(&self, rect: Box2I, codes: &[DrcCode], job: &Job) -> Result<Vec<Violation>, String> {
        let mut found = self.check_window(rect.inflated_by(self.halo), self.board.enabled_layers, codes, job);
        if !job.cancelled() && (!found.undecided.is_empty() || !found.stale_zones.is_empty()) {
            let (candidate, refreshed) = planes::prepare(&self.board, self.inputs, job)?;
            let filled: Vec<_> = candidate.zones.iter().enumerate().filter(|(_, z)| z.is_filled).map(|(index, _)| index as u32).collect();
            if refreshed != 0 {
                found.violations.clear();
                found.undecided = codes.to_vec();
            }
            found.violations.extend(violations(self.inputs.board_file(), self.inputs.project_file(), self.inputs.rules(), candidate, Some(&found.undecided), &filled, job));
        }
        if job.cancelled() {
            return Err("window check stopped".into());
        }
        Ok(found.violations)
    }

    fn check_window(&self, rect: Box2I, layers: Lset, codes: &[DrcCode], job: &Job) -> WindowResult {
        let (undecided, local): (Vec<_>, Vec<_>) = codes.iter().copied().partition(|code| !local_code(*code) || !self.reach.local);
        let mut result = WindowResult { violations: Vec::new(), undecided, stale_zones: Vec::new() };
        if local.is_empty() {
            return result;
        }
        let region = Region::of_boxes(vec![rect]);
        let members = region.members(&self.board, &self.named, &self.names, self.halo);
        let board = region.build(&self.board, &self.frame, &members);
        let mut hidden = members.hidden;
        for (index, zone) in board.zones.iter().enumerate() {
            if !hidden[index] && planes::needs_fill(zone, self.board.enabled_layers) {
                result.stale_zones.push(index as u32);
                hidden[index] = true;
            }
        }
        let drc = DrcBoard::with_loaded_settings(self.inputs.board_file(), board, self.inputs.project_file().cloned(), self.settings.clone(), true, None);
        let found = run_violations(drc, self.inputs.rules(), Some(&local), hidden, Some(self.caches.clone()), job);
        if job.cancelled() {
            result.undecided.extend(local);
            return result;
        }
        result.violations = found
            .into_iter()
            .filter(|v| {
                rect.contains(v.position)
                    && match v.layer {
                        MarkerLayer::Board(layer) => layer.0 < 0 || layers.contains(layer),
                        MarkerLayer::DrawingSheet => true,
                    }
            })
            .collect();
        result
    }
}

#[cfg(test)]
mod tests;
