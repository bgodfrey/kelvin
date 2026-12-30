mod sliver;

use std::collections::BTreeSet;

use super::super::pcb_route_check::Joins;
use super::{Board, Change, Checkpoints, Desk, Inspection, Mesh, web::Web};

pub(super) fn rejoin(mesh: &mut Mesh<'_>) -> Vec<Change> {
    let mut kept = Vec::new();
    let mut queue: Vec<_> = mesh.nets.iter().enumerate().filter_map(|(index, net)| {
        if net.poured || net.tries == 0 {
            return None;
        }
        let web = Web::of(net, mesh.lattice, &net.paths);
        (web.open() > 0 && web.parts().len() > 1).then_some(index)
    }).collect();
    queue.sort_by_key(|&index| mesh.nets[index].bounds(mesh.lattice).map_or(0, |bounds| bounds.span()));
    std::mem::swap(&mut mesh.history, &mut mesh.calm);
    while !queue.is_empty() && !mesh.job.cancelled() {
        let batch = mesh.batch(&mut queue, true, false);
        for &index in &batch {
            mesh.lift(index);
        }
        let changes = mesh.each(&batch, |mesh, index, scratch| {
            let net = &mesh.nets[index];
            let after = mesh.connect(index, net.paths.clone(), 60_000, scratch).paths;
            (after.len() > net.paths.len() && Web::of(net, mesh.lattice, &after).open() < Web::of(net, mesh.lattice, &net.paths).open())
                .then(|| Change { net: index, before: net.paths.clone(), after })
        });
        for index in batch {
            mesh.place(index);
        }
        kept.extend(mesh.apply(changes.into_iter().flatten().collect()));
    }
    std::mem::swap(&mut mesh.history, &mut mesh.calm);
    kept
}

pub(super) fn extend(desk: &Desk<'_>, mesh: &mut Mesh<'_>, checkpoints: &mut Checkpoints, before: &Joins, board: &Board) {
    let original = mesh.nets.clone();
    let unreachable = mesh.unreachable.clone();
    attempt(desk, mesh, checkpoints, before, board);
    mesh.adopt(original);
    mesh.unreachable = unreachable;
}

fn attempt(desk: &Desk<'_>, mesh: &mut Mesh<'_>, checkpoints: &mut Checkpoints, before: &Joins, board: &Board) {
    let mut changes = rejoin(mesh);
    let shifted = !changes.is_empty() && sliver::repair(desk, mesh, board);

    for _ in 0..5 {
        if changes.is_empty() || mesh.job.cancelled() {
            break;
        }
        let verdict = match desk.inspect(mesh, false) {
            Some(Ok(Inspection { checked, board: next, .. })) => {
                if before.lost_pad(&Joins::new(&next)).is_none() && (!shifted || sliver::slivers(desk, &next).is_empty()) && !mesh.job.cancelled() {
                    desk.offer(checked, checkpoints);
                }
                break;
            }
            Some(Err(verdict)) => verdict,
            None => break,
        };
        let mut named: BTreeSet<_> = verdict.bad.iter().map(|&(index, _)| index).collect();
        if !changes.iter().any(|c| named.contains(&c.net)) {
            for scar in verdict.scars {
                for (index, slot) in mesh.passing(0, scar.layers, scar.at, scar.reach) {
                    if changes.iter().any(|c| c.net == index && slot >= c.before.len()) {
                        named.insert(index);
                    }
                }
            }
        }
        let (undo, mut rest): (Vec<_>, Vec<_>) = changes.into_iter().partition(|change| named.contains(&change.net));
        if undo.is_empty() {
            break;
        }
        mesh.revert(&undo, &mut rest);
        changes = rest;
    }
}
