use super::super::{lattice::Lattice, walls::OPEN};
use crate::pcb::connectivity::items::ZoneLayer;

pub(super) fn bands(grid: &Lattice, fill: &ZoneLayer, reach: i32, outside: bool, mut visit: impl FnMut(i32, i32, i32)) {
    if !fill.has_valid_outline() {
        return;
    }
    let bounds = fill.outline().bbox(0);
    let pitch = f64::from(grid.pitch);
    let x = |v| (f64::from(v) - f64::from(grid.origin.x)) / pitch;
    let y = |v| (f64::from(v) - f64::from(grid.origin.y)) / pitch;
    let margin = f64::from(reach) / pitch;
    let left = ((x(bounds.left()) - margin).ceil() as i32).max(0);
    let right = ((x(bounds.right()) + margin).floor() as i32).min(grid.nx as i32 - 1);
    let top = ((y(bounds.top()) - margin).ceil() as i32).max(0);
    let bottom = ((y(bounds.bottom()) + margin).floor() as i32).min(grid.ny as i32 - 1);
    if left > right || top > bottom {
        return;
    }
    let mut rows = vec![Vec::new(); (bottom - top + 1) as usize];
    for chain in fill.fill().cpolygon(fill.subpoly_index) {
        let ring = chain.cpoints();
        for (a, b) in ring.iter().zip(ring.iter().cycle().skip(1)) {
            let (a, b) = if a.y <= b.y { (a, b) } else { (b, a) };
            let (ax, ay, bx, by) = (x(a.x), y(a.y), x(b.x), y(b.y));
            let at = |v: f64| ax + (bx - ax) * ((v - ay) / (by - ay)).clamp(0.0, 1.0);
            for j in top.max((ay - margin).ceil() as i32)..=bottom.min((by + margin).floor() as i32) {
                let row = &mut rows[(j - top) as usize];
                let v = f64::from(j);
                let (p, q) = if a.y == b.y { (ax, bx) } else { (at(v - margin), at(v + margin)) };
                row.push(((p.min(q) - margin).ceil() as i32, 1, false));
                row.push(((p.max(q) + margin).floor() as i32 + 1, -1, ay <= v && v < by));
            }
        }
    }
    for (j, mut row) in rows.into_iter().enumerate() {
        row.sort_unstable();
        let y = top + j as i32;
        let (mut start, mut depth, mut inside) = (left, 0, false);
        for (end, delta, cross) in row {
            if (if outside { inside || depth > 0 } else { inside && depth == 0 }) && start.max(left) < end.min(right + 1) {
                visit(y, start.max(left), end.min(right + 1));
            }
            start = end;
            depth += delta;
            inside ^= cross;
        }
    }
}

pub(super) fn interior(grid: &Lattice, layer: usize, fill: &ZoneLayer, clear: &[u16], width: i32, points: &mut Vec<u32>) {
    let step = 1 + grid.nx.max(grid.ny) / 32;
    let mut samples = [(None, None); 1024];
    bands(grid, fill, (width / 2).max(80_000) + grid.pitch, false, |y, start, end| {
        for x in start..end {
            let node = grid.node(layer, x, y);
            if clear[node as usize] == OPEN {
                let slot = &mut samples[y as usize / step * 32 + x as usize / step];
                slot.0.get_or_insert(node);
                slot.1 = Some(node);
            }
        }
    });
    for (first, last) in samples {
        points.extend(first);
        if first != last {
            points.extend(last);
        }
    }
}
