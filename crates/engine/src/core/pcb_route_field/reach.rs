use super::{DX, DY, Field, VIA_NEAR_END, Window};

type Spot = (u8, i32, i32);

pub(super) struct Sealed {
    pub(super) seen: usize,
    pub(super) cut: bool,
}

pub(super) fn sealed(field: &mut Field<'_>, window: Window, goal: (i32, i32), is_target: &[bool], floor: i32, cap: usize) -> Option<Sealed> {
    let request = field.request;
    let mut fronts: [Vec<Spot>; 2] = [Vec::new(), Vec::new()];
    let sources: Vec<u8> = request.source.iter().filter_map(|&layer| request.layers.iter().position(|&known| known == layer)).map(|index| index as u8).collect();
    let targets: Vec<u8> = (0..request.layers.len() as u8).filter(|&layer| is_target[layer as usize]).collect();
    for (side, layers, (x, y)) in [(0, &sources, (0, 0)), (1, &targets, goal)] {
        for &layer in layers {
            if enter(field, &mut fronts[side], side, (layer, x, y), floor) {
                return None;
            }
        }
    }
    if fronts[0].is_empty() {
        return None;
    }
    let near = VIA_NEAR_END / field.pitch;
    let (mut seen, mut cut) = (0, [false; 2]);
    loop {
        let side = usize::from(fronts[1].len() < fronts[0].len());
        let Some((layer, x, y)) = fronts[side].pop() else { return Some(Sealed { seen, cut: cut[side] }) };
        seen += 1;
        if seen > cap || seen & 0xFFF == 0 && request.job.cancelled() {
            return None;
        }
        for direction in 0..8 {
            let (nx, ny) = (x + DX[direction], y + DY[direction]);
            if nx < window.min_x || nx > window.max_x || ny < window.min_y || ny > window.max_y {
                cut[side] = true;
                continue;
            }
            if enter(field, &mut fronts[side], side, (layer, nx, ny), floor) {
                return None;
            }
        }
        let far_from_ends = x.abs().max(y.abs()) >= near && (x - goal.0).abs().max((y - goal.1).abs()) >= near;
        if request.vias && far_from_ends && field.via_slack(x, y) >= floor && field.via_allowed(x, y) {
            for other in (0..request.layers.len() as u8).filter(|&other| other != layer) {
                if enter(field, &mut fronts[side], side, (other, x, y), floor) {
                    return None;
                }
            }
        }
    }
}

fn enter(field: &mut Field<'_>, front: &mut Vec<Spot>, side: usize, (layer, x, y): Spot, floor: i32) -> bool {
    let (tile, slot) = field.at(layer, x, y);
    let cell = &mut field.tiles[tile][slot];
    let mark = side as u32;
    if cell.slack < floor || cell.cost == mark {
        return false;
    }
    if cell.cost != u32::MAX {
        return true;
    }
    cell.cost = mark;
    front.push((layer, x, y));
    false
}
