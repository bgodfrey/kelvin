use std::collections::VecDeque;

use crate::geom::V2;
use crate::kiid::Kiid;

use super::super::pns_item::ItemId;

const PUSH_GRID: f64 = 50_000.0;
const PUSH_LIMIT: usize = 400;

#[derive(Clone, Debug)]
pub struct PartBody {
    pub uuid: Kiid,
    pub solids: Vec<ItemId>,
    pub outlines: [Vec<V2>; 2],
    pub locked: bool,
}

fn span(outline: &[V2], offset: V2, axis: (f64, f64)) -> (f64, f64) {
    outline.iter().map(|point| f64::from(point.x + offset.x) * axis.0 + f64::from(point.y + offset.y) * axis.1).fold((f64::MAX, f64::MIN), |(low, high), at| (low.min(at), high.max(at)))
}

fn way_out(pusher: &[V2], pusher_at: V2, pushed: &[V2], pushed_at: V2) -> Option<V2> {
    if pusher.len() < 3 || pushed.len() < 3 {
        return None;
    }
    let mut best: Option<(f64, (f64, f64))> = None;
    for outline in [pusher, pushed] {
        for (index, from) in outline.iter().enumerate() {
            let to = outline[(index + 1) % outline.len()];
            let (dx, dy) = (f64::from(to.x - from.x), f64::from(to.y - from.y));
            let length = dx.hypot(dy);
            if length < 1.0 {
                continue;
            }
            let axis = (dy / length, -dx / length);
            let (a, b) = (span(pusher, pusher_at, axis), span(pushed, pushed_at, axis));
            let (forward, backward) = (a.1 - b.0, b.1 - a.0);
            if forward <= 1.0 || backward <= 1.0 {
                return None;
            }
            let (depth, axis) = if forward <= backward { (forward, axis) } else { (backward, (-axis.0, -axis.1)) };
            if best.is_none_or(|(least, _)| depth < least - 1.0) {
                best = Some((depth, axis));
            }
        }
    }
    best.map(|(depth, axis)| {
        let away = |along: f64| if (along * depth).abs() < 1.0 { 0 } else { ((along * depth).abs() / PUSH_GRID).ceil() as i32 * (PUSH_GRID as i32) * along.signum() as i32 };
        V2::new(away(axis.0), away(axis.1))
    })
}

pub(super) fn make_room(bodies: &[PartBody], dragged: usize, delta: V2) -> Result<Vec<V2>, Kiid> {
    let mut offsets = vec![V2::ZERO; bodies.len()];
    offsets[..dragged].fill(delta);
    let mut pushing: VecDeque<usize> = (0..dragged).collect();
    let mut pushes = 0;
    while let Some(pusher) = pushing.pop_front() {
        for pushed in dragged..bodies.len() {
            if pushed == pusher {
                continue;
            }
            let side = |side: usize| way_out(&bodies[pusher].outlines[side], offsets[pusher], &bodies[pushed].outlines[side], offsets[pushed]);
            let Some(push) = side(0).or_else(|| side(1)) else { continue };
            pushes += 1;
            if bodies[pushed].locked || pushes > PUSH_LIMIT {
                return Err(bodies[pushed].uuid);
            }
            offsets[pushed] += push;
            pushing.push_back(pushed);
        }
    }
    Ok(offsets)
}
