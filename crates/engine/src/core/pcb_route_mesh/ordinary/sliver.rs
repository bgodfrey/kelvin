use crate::pcb::drc::{code::DrcCode, report::Violation};
use super::super::super::{pcb_route_guard::layer_of, pcb_route_verify::violations};
use super::super::{Board, Change, Desk, Mesh, walls::OPEN};

pub(super) fn slivers(desk: &Desk<'_>, board: &Board) -> Vec<Violation> {
    let inputs = desk.request.inputs;
    let filled: Vec<_> = (0..board.zones.len() as u32).collect();
    violations(&desk.request.plan.file, inputs.project_file(), inputs.rules(), board.clone(), Some(&[DrcCode::CopperSliver]), &filled, desk.request.job)
}

fn extend_via(mesh: &Mesh<'_>, board: &Board, issue: &Violation) -> Option<Change> {
    let grid = mesh.lattice;
    let layer = layer_of(issue)?;
    let room = board.zones.iter().filter(|z| !z.is_rule_area && z.layers.contains(layer)).map(|z| z.clearance + z.min_thickness).max()?;
    let side = grid.layer_index(layer)?;
    let at = grid.nearest(issue.position);
    let (index, slot) = mesh.closest(0, side..side + 1, at, Some(room / grid.pitch + 3))?;
    let net = &mesh.nets[index];
    let path = &net.paths[slot];
    let reach = (room + mesh.styles[net.style].via.0 / 2) / grid.pitch + 1;
    let (i, hole, _) = path.nodes.windows(2).enumerate().filter(|(_, pair)| grid.stacked(pair[0], pair[1])).zip(&path.bores).map(|((i, pair), &hole)| {
        let (_, x, y) = grid.split(pair[0]);
        (i, hole, (x - at.0).pow(2) + (y - at.1).pow(2))
    }).filter(|&(_, _, d)| d <= reach * reach).min_by_key(|&(_, _, d)| d)?;
    let (a, x, y) = grid.split(path.nodes[i]);
    let (b, ..) = grid.split(path.nodes[i + 1]);
    let next = if side == a { i + 2 } else if side == b { i.checked_sub(1)? } else { return None };
    let (_, u, v) = grid.split(*path.nodes.get(next)?);
    let (x, y) = (2 * x - u, 2 * y - v);
    if !grid.holds(x, y) || path.thin[i] || path.thin[i + 1] {
        return None;
    }
    let walls = &mesh.walls[net.style];
    let allowed = |owner: u16| owner == OPEN || i32::from(owner) == net.code;
    let nodes = [grid.node(a, x, y), grid.node(b, x, y)];
    let via = match hole {
        0 => &walls.via,
        1 => walls.small.as_ref()?,
        _ => return None,
    };
    if !allowed(via[grid.spot(x, y)]) || !nodes.iter().all(|&node| allowed(walls.track[node as usize])) {
        return None;
    }
    let mut after = net.paths.clone();
    after[slot].nodes.splice(i + 1..i + 1, nodes);
    after[slot].thin.splice(i + 1..i + 1, [false; 2]);
    Some(Change { net: index, before: net.paths.clone(), after })
}

pub(super) fn repair(desk: &Desk<'_>, mesh: &mut Mesh<'_>, board: &Board) -> bool {
    let found = slivers(desk, board);
    let [issue] = found.as_slice() else { return false };
    let Some(change) = extend_via(mesh, board, issue) else { return false };
    !mesh.apply(vec![change]).is_empty()
}
