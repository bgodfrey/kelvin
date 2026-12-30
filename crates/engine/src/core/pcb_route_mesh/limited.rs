use std::collections::BTreeSet;

use crate::pcb::layer::F_CU;

use super::super::pcb_route_check::Joins;
use super::{Checkpoints, Desk, Mesh, couples, lay};

pub(super) fn extend(desk: &Desk<'_>, mesh: &mut Mesh<'_>, checkpoints: &mut Checkpoints, improving: bool, previous: &[lay::Laid]) {
    let request = desk.request;
    let mut spec = request.spec.borrow_mut();
    let mut pending = BTreeSet::new();
    for c in &request.plan.connections {
        if spec.net(c.net).is_some_and(|n| n.counted && n.partner.is_some()) && spec.limits_pair_delay(c.net, F_CU, c.from) {
            pending.insert(c.net);
        }
    }
    let nets: BTreeSet<_> = pending
        .iter()
        .copied()
        .filter(|&net| spec.net(net).and_then(|n| n.partner).is_some_and(|other| pending.contains(&other)))
        .collect();
    drop(spec);
    if nets.is_empty() {
        return;
    }
    let Some(board) = desk.judge.pour(&lay::relayout(mesh, desk.base, previous)) else { return };
    let before = Joins::new(&board);
    if !before.unconnected_nets().any(|net| nets.contains(&net)) {
        return;
    }
    let dense = request.plan.connections.len() > super::DENSE;
    let Ok(extras) = couples::couples(&board, request.inputs, request.plan, &nets, dense, mesh.job) else { return };
    let mut kept = desk.couples.to_vec();
    for extra in &extras {
        let trial = couples::with_couples(&board, &[extra]);
        if couples::tips(&trial, trial.tracks.len() - board.tracks.len()).is_empty() {
            kept.push(extra);
        }
    }
    while kept.len() > desk.couples.len() && !mesh.job.cancelled() {
        let base = couples::with_couples(request.base, &kept);
        let judge = desk.judge.over(&base, couples::owners(&kept));
        let updated = Desk { request, base: &base, couples: &kept, judge };
        let laid = lay::relayout(mesh, &base, previous);
        let mut verdict = updated.judge.placed(mesh, &laid);
        if verdict.faults() == 0 {
            let Some(poured) = updated.judge.pour(&laid) else { return };
            verdict = updated.judge.poured(mesh, &laid, &poured);
            match updated.finish(mesh, &laid, &poured, verdict, false) {
                Some(Ok(checked)) => {
                    let after = Joins::new(&poured);
                    let gained = request.plan.connections.iter().any(|c| {
                        nets.contains(&c.net) && !before.joined(c.source, c.target) && after.joined(c.source, c.target)
                    });
                    if gained && before.lost_pad(&after).is_none() && updated.offer(checked, checkpoints) && improving {
                        super::ordinary::extend(&updated, mesh, checkpoints, &after, &poured);
                    }
                    return;
                }
                Some(Err(rejected)) => verdict = rejected,
                None => return,
            }
        }
        let size = kept.len();
        kept = kept
            .iter()
            .enumerate()
            .filter(|(i, _)| *i < desk.couples.len() || !verdict.couples.contains(i))
            .map(|(_, c)| *c)
            .collect();
        if kept.len() == size {
            return;
        }
    }
}
