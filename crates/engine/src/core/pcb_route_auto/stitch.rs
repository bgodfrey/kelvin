use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use super::power::island_contact;
use super::{CommandError, Connection, Entry, FieldStats, Job, Layers, Plan, PnsMode, RouterInputs, Spec, Worlds, layers_of, planes, settle, try_connection};
use crate::core::pcb_route_limits::{apart, replaced};
use crate::core::pcb_route_verify::{BaseFills, board_with, is_clean};
use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::pcb::connectivity::{ConnectivityData, UnconnectedEdge};

const ROUNDS: usize = 3;

pub(super) struct Pass<'a> {
    pub(super) plan: &'a Plan,
    pub(super) base: &'a Board,
    pub(super) inputs: &'a RouterInputs,
    pub(super) rules: &'a RefCell<Spec>,
    pub(super) fills: &'a mut BaseFills,
    pub(super) job: &'a Job,
}

fn ends(board: &Board, data: &ConnectivityData, edge: &UnconnectedEdge) -> Option<Connection> {
    let mut source = (edge.source, edge.source_pos);
    let mut target = (edge.target, edge.target_pos);
    if let Some((pad, zone)) = planes::drop_ends(board, edge.source, edge.target) {
        let at = if edge.source == pad { edge.source_pos } else { edge.target_pos };
        return Some(Connection { net: edge.net, source: pad, target: ItemRef::Zone(zone), from: at, to: at, length: 0 });
    }
    let other = [target.1, source.1];
    for (end, other) in [&mut source, &mut target].into_iter().zip(other) {
        if matches!(end.0, ItemRef::Zone(_)) {
            let island = UnconnectedEdge { source: end.0, source_pos: end.1, target_pos: other, ..*edge };
            *end = island_contact(board, data, &island, end.0)?;
        }
    }
    let length = apart(source.1, target.1) as i64;
    Some(Connection { net: edge.net, source: source.0, target: target.0, from: source.1, to: target.1, length })
}

impl Pass<'_> {
    pub(super) fn lay(&mut self, log: &mut Vec<Entry>, board: &Board, connections: &[Connection], of: Vec<usize>) -> Result<bool, CommandError> {
        let world = self.plan.world_board(board);
        let mut tool = self.inputs.build(&world)?;
        tool.use_command_settings();
        let mut worlds = Worlds::new(tool, self.inputs, world, self.job);
        worlds.rules = Some(self.rules);
        let protected: BTreeSet<_> = self.base.tracks.iter().filter(|track| !self.plan.movable(self.base, track)).map(|track| track.uuid()).collect();
        let mut stats = FieldStats::default();
        let mut added = false;
        for connection in connections {
            if self.job.cancelled() {
                break;
            }
            let layers = Layers {
                source: layers_of(board, connection.source),
                target: layers_of(board, connection.target),
                middle: self.plan.searched_layers().to_vec(),
                planes: self.plan.planes().to_vec(),
                vias: self.plan.vias,
                bias: None,
                avoid_pour: None,
            };
            let Ok(changes) = try_connection(&mut worlds, board, connection, &layers, self.plan, PnsMode::Walkaround, &mut stats) else { continue };
            if changes.iter().filter_map(replaced).any(|id| protected.contains(&id)) {
                worlds.forget(&changes).map_err(CommandError::Refused)?;
                continue;
            }
            log.push(Entry { of: of.clone(), changes, narrowed: None });
            added = true;
        }
        Ok(added)
    }

    fn connect(&mut self, log: &[Entry], index: usize) -> Result<Option<Vec<Entry>>, CommandError> {
        let mut trial = log.to_vec();
        let board = board_with(self.base, &trial);
        if !self.lay(&mut trial, &board, &[self.plan.connections[index]], vec![index])? {
            return Ok(None);
        }
        self.settled(trial)
    }

    pub(super) fn settled(&mut self, mut trial: Vec<Entry>) -> Result<Option<Vec<Entry>>, CommandError> {
        let mut tried = BTreeSet::new();
        for _ in 0..=ROUNDS {
            if self.job.cancelled() {
                break;
            }
            if is_clean(self.plan, self.base, self.inputs, &trial, self.fills, self.job) {
                let read = settle(self.plan, self.base, self.inputs, &mut trial, &mut BTreeMap::new(), self.job);
                return Ok((read.unjoined == 0 && read.dangling_removed == 0 && !self.job.cancelled()).then_some(trial));
            }
            let Some((filled, nets)) = self.fills.severed.take() else { break };
            if let Some(entry) = super::rejoin::stitch(self.plan, self.base, self.inputs, &trial, &filled, &nets, self.rules, self.job)? {
                trial.push(entry);
                continue;
            }
            let data = ConnectivityData::build(&mut filled.clone());
            let mut edges: Vec<Connection> = data.unconnected_edges().iter().filter(|edge| nets.contains(&edge.net)).filter_map(|edge| ends(&filled, &data, edge)).collect();
            edges.retain(|c| tried.insert((c.net, c.from.x, c.from.y, c.to.x, c.to.y)));
            edges.sort_by_key(|c| (c.length, c.net, c.from.x, c.from.y, c.to.x, c.to.y));
            if !self.lay(&mut trial, &filled, &edges, Vec::new())? {
                break;
            }
        }
        Ok(None)
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn recover(plan: &Plan, base: &Board, inputs: &RouterInputs, log: &mut Vec<Entry>, failed: &mut BTreeMap<usize, String>, rules: &RefCell<Spec>, fills: &mut BaseFills, job: &Job) -> Result<bool, CommandError> {
    if !plan.field || !plan.vias || !plan.full_check || plan.repair.is_some() {
        return Ok(false);
    }
    let mut pass = Pass { plan, base, inputs, rules, fills, job };
    let mut recovered = false;
    let cut: Vec<usize> = failed.iter().filter(|(index, reason)| reason.starts_with("PlaneSplit") && !plan.windows.contains_key(&plan.connections[**index].net)).map(|(&index, _)| index).collect();
    for index in cut {
        if job.cancelled() {
            break;
        }
        if let Some(trial) = pass.connect(log, index)? {
            *log = trial;
            failed.remove(&index);
            recovered = true;
        }
    }
    Ok(recovered)
}
