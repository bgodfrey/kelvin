use std::cell::RefCell;

use crate::pcb::board::Board;
use crate::pcb::board_connected_item::ItemRef;
use crate::router::pns_kicad_iface::BoardChange;

use super::{Entry, Job, Laid, Plan, RouterInputs, Spec, Worlds, apply_to_board, field_route, octile_length};
use super::super::pcb_route_tune::{Tuned, open_edges, tune};
use super::super::pcb_route_verify::board_with;

pub(super) fn reverse(plan: &Plan, base: &Board, inputs: &RouterInputs, laid: &mut Laid, index: usize, rules: &RefCell<Spec>, job: &Job) -> bool {
    let mut connection = plan.connections[index];
    let net = connection.net;
    if !matches!((connection.source, connection.target), (ItemRef::Pad { .. }, ItemRef::Pad { .. }))
        || rules.borrow().net(net).is_some_and(|spec| spec.partner.is_some())
        || base.tracks.iter().any(|item| item.net() == net)
    {
        return false;
    }
    let windows = &plan.windows[&net];
    let Some(max) = windows[0].max else { return false };
    let mut alternate = plan.clone();
    alternate.retry_max = Some(max);
    let slack = max.saturating_sub(octile_length(connection.from, connection.to));
    alternate.cap_via_cost((slack / 2).max(3_000_000));
    std::mem::swap(&mut connection.source, &mut connection.target);
    std::mem::swap(&mut connection.from, &mut connection.to);
    let mut layers = plan.layers_for[index].clone();
    std::mem::swap(&mut layers.source, &mut layers.target);
    let mut board = board_with(base, &laid.log);
    let Ok(mut tool) = inputs.build(&plan.world_board(&board)) else { return false };
    if job.cancelled() {
        return false;
    }
    tool.use_command_settings();
    let mut trial = Worlds::new(tool, inputs, plan.world_board(base), job);
    trial.rules = Some(rules);
    trial.kept = laid.log.iter().flat_map(|entry| entry.changes.iter().cloned()).collect();
    let Ok(candidate) = field_route(&mut trial, base, &connection, &layers, &alternate, &mut laid.field) else { return false };
    drop(trial);
    let own = |changes: &[BoardChange]| !changes.is_empty() && changes.iter().all(|change| matches!(change, BoardChange::Add { item, .. } if item.net() == net));
    if job.cancelled() || !own(&candidate) {
        return false;
    }
    let Ok(Tuned::Reached { changes, .. }) = tune(&board, inputs, &candidate, net, windows, job) else { return false };
    if job.cancelled() || !own(&changes) {
        return false;
    }
    apply_to_board(&mut board, &changes);
    if open_edges(&board, net) != 0 || job.cancelled() {
        return false;
    }
    laid.tool = None;
    laid.log.push(Entry { of: vec![index], changes, narrowed: laid.field.narrowing.take() });
    laid.failed.remove(&index);
    true
}
