use crate::core::pcb_route_limits::CopperIds;
use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::track::Track;

use super::{Couple, lines, next, replace, rotate};

struct Crossing {
    side: i32,
    top: i32,
    bottom: i32,
    room: i32,
}

fn crossing(board: &Board, line: &Track, other: &Track, turns: usize) -> Option<Crossing> {
    for zone in &board.zones {
        if zone.is_rule_area || !zone.layers.contains(line.layer) || [line.net, other.net].contains(&zone.net) {
            continue;
        }
        for chain in &zone.outline {
            let mut points = chain.points.as_slice();
            if points.len() == 5 && points.first() == points.last() {
                points = &points[..4];
            }
            let &[a, b, c, d] = points else { continue };
            let [a, b, c, d] = [a, b, c, d].map(|p| rotate(p, turns));
            let axial = |u: V2, v: V2| (u.x == v.x) != (u.y == v.y);
            if !axial(a, b) || !axial(b, c) || a - b != d - c {
                continue;
            }
            let (side, right) = (a.x.min(c.x), a.x.max(c.x));
            let (top, bottom) = (a.y.min(c.y), a.y.max(c.y));
            if side < other.start.x && line.start.x < right && line.start.y.max(other.start.y) < top && line.end.y.min(other.end.y) > bottom {
                return Some(Crossing { side, top, bottom, room: zone.clearance + (line.width + 1) / 2 });
            }
        }
    }
    None
}

pub(super) fn around(board: &Board, pair: &Couple, line: &Track, turns: usize) -> Option<Couple> {
    let mate = lines(pair)
        .filter(|t| t.net != line.net && t.layer == line.layer && t.width == line.width && t.start.x == t.end.x && t.start.x < line.start.x)
        .filter(|t| (t.start.y - line.start.y).abs() < line.start.x - t.start.x && (t.end.y - line.end.y).abs() < line.start.x - t.start.x)
        .min_by_key(|t| line.start.x - t.start.x)?;
    let pitch = line.start.x - mate.start.x;
    if pitch <= line.width || pitch > line.width * 5 || line.end.y - line.start.y <= 12 * pitch {
        return None;
    }
    let Crossing { side, top, bottom, room } = crossing(board, line, mate, turns)?;
    let diagonal = |d| (f64::from(d) * std::f64::consts::SQRT_2).ceil() as i32;
    let join = line.end.y - line.end.x - 2 * pitch - line.width;
    let height = bottom - side + diagonal(room + pitch / 2);
    let level = line.end.y - 10 * pitch - line.width;
    if height - join < pitch {
        return None;
    }
    let mut copper = pair.copper.clone();
    let mut ids = CopperIds::new(board, []);
    for (i, rail) in [line, mate].into_iter().enumerate() {
        let shift = i as i32 * pitch;
        let offset = i as i32 * diagonal(pitch);
        let x = side - room - pitch - line.width - shift;
        let mut at = rail.start;
        let mut previous = rail;
        while at.x - rail.start.x <= pitch {
            let (edge, to) = next(pair, previous, at)?;
            if to.x <= at.x || ((to.x - at.x) + (to.y - at.y)).abs() > 1 {
                return None;
            }
            copper.retain(|t| t.uuid() != edge.uuid);
            at = to;
            previous = edge;
        }
        let begin = at.y + (at.x - x);
        let exit = x + height + offset;
        let y = level + shift;
        let start = y - height - offset;
        let finish = y - join - offset;
        let end = rail.end.x + join + offset;
        if begin >= top || begin >= exit || exit >= y || finish >= rail.end.x || end >= rail.end.y {
            return None;
        }
        replace(&mut copper, rail, &[at, V2::new(x, begin), V2::new(x, exit), V2::new(start, y), V2::new(finish, y), V2::new(rail.end.x, end), rail.end], &mut ids);
    }
    Some(Couple { nets: pair.nets, copper })
}
