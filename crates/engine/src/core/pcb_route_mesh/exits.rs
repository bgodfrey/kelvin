use super::super::pcb_route_check::Joins;
use super::web::Web;
use super::{Change, Checkpoints, Desk, Inspection, Mesh, lay};

pub(super) fn recover(desk: &Desk<'_>, mesh: &mut Mesh<'_>, pass: Inspection, checkpoints: &mut Checkpoints) {
    let mut pass = pass;
    if pass.checked.board_open > super::spacing::EAGER_SURFACE && desk.request.plan.full_check {
        let improving = checkpoints.held_open().is_some_and(|old| pass.checked.open < old);
        if !desk.offer(pass.checked.clone(), checkpoints) {
            return;
        }
        desk.close_gaps(mesh, &mut pass, checkpoints);
        if !mesh.job.cancelled() {
            super::limited::extend(desk, mesh, checkpoints, improving, &pass.laid);
            super::detour::extend(desk, mesh, checkpoints);
        }
    } else {
        desk.submit(mesh, pass.checked.clone(), checkpoints);
    }
    let Inspection { checked, laid: original, board: start } = pass;
    if checkpoints.held_open() != Some(checked.open) || mesh.job.cancelled() {
        return;
    }
    let spec = desk.request.spec.borrow();
    let mut queue: Vec<_> = mesh.nets.iter().enumerate().filter_map(|(index, net)| {
        (!net.poured && net.groups > 1 && spec.net(net.code).is_some_and(|n| n.partner.is_none() && n.length.is_empty() && !n.counted)
            && Web::of(net, mesh.lattice, &net.paths).open() > 0).then_some(index)
    }).collect();
    drop(spec);
    let before = Joins::new(&start);
    let unreachable = std::mem::take(&mut mesh.unreachable);
    std::mem::swap(&mut mesh.history, &mut mesh.calm);
    let mut changes = Vec::new();
    while !queue.is_empty() && !mesh.job.cancelled() {
        let batch = mesh.batch(&mut queue, true, false);
        for &index in &batch {
            mesh.lift(index);
        }
        let found = mesh.each(&batch, |mesh, index, scratch| mesh.connect(index, mesh.nets[index].paths.clone(), 60_000, scratch).paths);
        for (index, paths) in batch.into_iter().zip(found) {
            mesh.place(index);
            let net = &mesh.nets[index];
            if paths.len() > net.paths.len() {
                changes.push(Change { net: index, before: net.paths.clone(), after: paths });
            }
        }
    }
    std::mem::swap(&mut mesh.history, &mut mesh.calm);
    mesh.unreachable = unreachable;
    let mut pending = mesh.apply(changes);
    while !pending.is_empty() && !mesh.job.cancelled() {
        let laid = lay::relayout(mesh, desk.base, &original);
        let mut verdict = desk.judge.placed(mesh, &laid);
        if verdict.faults() == 0 {
            let Some(board) = desk.judge.pour(&laid) else { return };
            let poured = desk.judge.poured(mesh, &laid, &board);
            match desk.finish(mesh, &laid, &board, poured, false) {
                Some(Ok(checked)) => {
                    let after = Joins::new(&board);
                    if before.lost_pad(&after).is_none() && desk.offer(checked.clone(), checkpoints) {
                        desk.supply_pads(mesh, &laid, &board, &checked, checkpoints);
                        return;
                    }
                    break;
                }
                Some(Err(rejected)) => verdict = rejected,
                None => return,
            }
        }
        let (undo, mut keep): (Vec<_>, Vec<_>) = pending.into_iter().partition(|change| verdict.bad.iter().any(|&(net, _)| net == change.net));
        if undo.is_empty() {
            pending = keep;
            break;
        }
        mesh.revert(&undo, &mut keep);
        pending = keep;
    }
    mesh.revert(&pending, &mut Vec::new());
    desk.supply_pads(mesh, &original, &start, &checked, checkpoints);
}
