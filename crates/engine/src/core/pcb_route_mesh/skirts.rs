mod rectangle;

use crate::geom::V2;
use crate::pcb::board::Board;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::pad::PadAttrib;
use crate::pcb::track::{BoardTrack, Track};

use super::super::pcb_escape::chip::signal_stack;
use super::super::pcb_escape::laid::through_via;
use super::super::pcb_escape::problem::Rules;
use super::super::pcb_route_limits::{CopperIds, ViaBan};
use super::Spec;
use super::couples::Couple;

fn lines(pair: &Couple) -> impl Iterator<Item = &Track> {
    pair.copper.iter().filter_map(|item| match item {
        BoardTrack::Track(t) if !t.locked && t.mid.is_none() => Some(t),
        _ => None,
    })
}

fn next<'a>(pair: &'a Couple, line: &Track, at: V2) -> Option<(&'a Track, V2)> {
    let mut ends = pair.copper.iter().filter_map(|item| match item {
        BoardTrack::Track(t) if t.net == line.net && t.layer == line.layer && t.uuid != line.uuid && (t.start == at || t.end == at) => Some(t),
        _ => None,
    });
    let t = ends.next()?;
    if t.locked || t.mid.is_some() || t.width != line.width || ends.next().is_some() {
        return None;
    }
    Some((t, if t.start == at { t.end } else { t.start }))
}

fn replace(items: &mut Vec<BoardTrack>, line: &Track, path: &[V2], ids: &mut CopperIds) {
    items.retain(|item| item.uuid() != line.uuid);
    append(items, line, path, ids);
}

fn append(items: &mut Vec<BoardTrack>, line: &Track, path: &[V2], ids: &mut CopperIds) {
    for points in path.windows(2) {
        let mut item = BoardTrack::Track(Track { start: points[0], end: points[1], ..line.clone() });
        ids.assign(&mut item);
        items.push(item);
    }
}

fn moved(pair: &Couple, rails: [&Track; 2], bend: V2, offset: i32, clearance: i32, ids: &mut CopperIds) -> Option<Vec<BoardTrack>> {
    let mut copper = pair.copper.clone();
    let pitch = rails[0].start.x - rails[1].start.x;
    let turn = bend.x - rails[0].start.x;
    for (i, line) in rails.into_iter().enumerate() {
        let a = line.start;
        let b = line.end;
        let (_, before) = next(pair, line, a)?;
        let (_, after) = next(pair, line, b)?;
        if a.x <= before.x || ((a.x - before.x) - (a.y - before.y)).abs() > 1 || after.x <= b.x || after.x - b.x != after.y - b.y {
            return None;
        }
        let start = a + V2::new(offset, offset);
        let end = b + if after.x - b.x > turn { V2::new(turn, turn) } else { V2::new(turn, 0) };
        let skew = if i == 0 { 0 } else { (f64::from(pitch) * (std::f64::consts::SQRT_2 - 1.0)).round() as i32 };
        let lower = V2::new(end.x, bend.y - clearance - skew);
        let upper = lower + V2::new(offset - turn, turn - offset);
        if upper.y <= start.y || lower.y >= end.y {
            return None;
        }
        let mut joints = vec![(a, start), (b, end)];
        if end.y == b.y {
            let last = lines(pair).find(|t| t.start == after && t.layer == line.layer && t.net == line.net)?;
            if last.end.y != after.y || last.end.x <= after.x + turn {
                return None;
            }
            joints.push((after, after + V2::new(turn, 0)));
        }
        for item in &mut copper {
            if let BoardTrack::Track(t) = item && !t.locked && t.mid.is_none() && t.net == line.net && t.layer == line.layer && t.uuid != line.uuid {
                for point in [&mut t.start, &mut t.end] {
                    if let Some((_, new)) = joints.iter().find(|(old, _)| old == point) {
                        *point = *new;
                    }
                }
            }
        }
        replace(&mut copper, line, &[start, upper, lower, end], ids);
    }
    Some(copper)
}

fn along(board: &Board, pair: &Couple, adjacent: &Couple, line: &Track, turns: usize) -> Option<Vec<Couple>> {
    let a = line.start;
    let b = line.end;
    let mate = lines(pair).find(|t| t.net != line.net && t.layer == line.layer && t.width == line.width && t.start.x == t.end.x && t.start.x < a.x &&
        (t.start.y - a.y).abs() < a.x - t.start.x && (t.end.y - b.y).abs() < a.x - t.start.x)?;
    let pitch = a.x - mate.start.x;
    let near_end = b.y.saturating_sub(pitch.saturating_mul(10));
    let side = lines(adjacent).filter(|t| t.layer == line.layer && t.width == line.width && t.start.x == t.end.x && t.start.x > a.x &&
        t.end.y.min(t.start.y) <= a.y && t.start.y.max(t.end.y) > near_end).min_by_key(|t| t.start.x)?;
    let edge = side.start.x;
    let clearance = board.zones.iter().filter(|z| !z.is_rule_area && z.layers.contains(line.layer) && z.net != line.net)
        .find(|z| z.outline.iter().any(|chain| (0..chain.points.len()).any(|i| {
            let v = [chain.points[i], chain.points[(i + 1) % chain.points.len()]].map(|p| rotate(p, turns));
            v[0].x == v[1].x && v[0].x > a.x + z.clearance + z.min_thickness &&
            v[0].x < edge && v.iter().all(|p| p.y > a.y && p.y < b.y)
        })))?.clearance;
    let offset = edge - a.x - line.width * 3 / 2 - clearance;
    let via = adjacent.copper.iter().find_map(|item| match item {
        BoardTrack::Via(v) if v.net == side.net && v.pos.x > a.x && v.pos.x < edge && v.pos.y < b.y && v.pos.y > near_end => Some(v),
        _ => None,
    })?;
    let radius = via.width(line.layer) / 2;
    let turn = via.pos - V2::new(radius + line.width / 2 + clearance, 0);
    if turn.x <= a.x || turn.x >= a.x + offset {
        return None;
    }
    let approach = lines(adjacent).find(|t| t.layer == line.layer && t.net != side.net && t.start.x == via.pos.x && t.start.y > via.pos.y && t.start.y < b.y &&
        t.end.x - t.start.x == t.start.y - t.end.y && t.end.x > edge)?;
    let step = radius + line.width;
    if approach.end.x - approach.start.x <= step || !adjacent.copper.iter().any(|item| matches!(item, BoardTrack::Via(v) if v.net == approach.net && v.pos == approach.start)) {
        return None;
    }
    let mut ids = CopperIds::new(board, []);
    let shifted = moved(pair, [line, mate], turn, offset, clearance, &mut ids)?;
    let mut other = adjacent.copper.clone();
    let knee = approach.start - V2::new(0, step);
    replace(&mut other, approach, &[approach.start, knee, knee + V2::new(step, 0), approach.end], &mut ids);
    Some(vec![Couple { nets: pair.nets, copper: shifted }, Couple { nets: adjacent.nets, copper: other }])
}

fn rotate(mut p: V2, turns: usize) -> V2 {
    for _ in 0..turns {
        p = p.perpendicular();
    }
    p
}

fn rotate_tracks(pairs: &mut [Couple], turns: usize) {
    for item in pairs.iter_mut().flat_map(|p| &mut p.copper) {
        match item {
            BoardTrack::Via(v) => v.pos = rotate(v.pos, turns),
            BoardTrack::Track(t) => {
                t.start = rotate(t.start, turns);
                t.end = rotate(t.end, turns);
                t.mid = t.mid.map(|p| rotate(p, turns));
            }
        }
    }
}

fn trim_hook(group: &mut [Couple], ids: &mut CopperIds) {
    let pair = &Couple { nets: group[0].nets, copper: group.iter().flat_map(|p| p.copper.iter().cloned()).collect() };
    let hook = lines(pair).filter(|t| t.start.x == t.end.x && t.start.y > t.end.y).find_map(|line| {
        let a = line.end;
        let mut at = a;
        let mut last = line;
        let mut remove = Vec::new();
        for _ in 0..pair.copper.len() {
            let (segment, to) = next(pair, last, at)?;
            if to.x < at.x || remove.contains(&segment.uuid) {
                return None;
            }
            remove.push(segment.uuid);
            if let Some(via) = pair.copper.iter().find_map(|item| match item {
                BoardTrack::Via(v) if v.net == line.net && v.pos == to => Some(v),
                _ => None,
            }) {
                let rise = a.y - to.y;
                if rise > 0 && rise < to.x - a.x && to.x - a.x <= 2 * via.width(line.layer) && at.y < to.y && remove.len() > 2 {
                    return Some((line.clone(), remove, [a, a + V2::new(rise, -rise), to]));
                }
                return None;
            }
            last = segment;
            at = to;
        }
        None
    });
    if let Some((line, remove, path)) = hook {
        for section in group {
            let owner = section.copper.iter().any(|item| item.uuid() == line.uuid);
            section.copper.retain(|item| !remove.contains(&item.uuid()));
            if owner {
                append(&mut section.copper, &line, &path, ids);
            }
        }
    }
}

fn corner(board: &Board, pair: &Couple, line: &Track, turns: usize) -> Option<Couple> {
    let a = line.end;
    let b = line.start;
    let mate = lines(pair).find(|t| t.net != line.net && t.layer == line.layer && t.width == line.width && t.start.x == t.end.x && t.start.x < a.x &&
        (t.end.y - a.y).abs() < a.x - t.start.x && (t.start.y - b.y).abs() < a.x - t.start.x)?;
    let pitch = a.x - mate.start.x;
    let (edge, top) = board.zones.iter().filter(|z| !z.is_rule_area && z.layers.contains(line.layer) && !pair.nets.contains(&z.net))
        .flat_map(|z| &z.outline).flat_map(|chain| (0..chain.points.len()).map(move |i| [chain.points[(i + chain.points.len() - 1) % chain.points.len()], chain.points[i], chain.points[(i + 1) % chain.points.len()]])).find_map(|points| {
            let [p, q, r] = points.map(|p| rotate(p, turns));
            let (u, v) = if p.x == q.x { (p, r) } else { (r, p) };
            (u.x == q.x && u.y > b.y && q.x > a.x && q.y < b.y && v.y > a.y && q.x - v.x == q.y - v.y && q.x > v.x).then_some((q.x, v.y))
        })?;
    let offset = edge + pitch - a.x;
    let mut copper = pair.copper.clone();
    let mut ids = CopperIds::new(board, []);
    for rail in [line, mate] {
        let mut at = rail.start;
        let mut last = rail;
        while at.x <= rail.start.x + offset {
            let (segment, to) = next(pair, last, at)?;
            if to.x <= at.x || ((to.x - at.x) - (to.y - at.y)).abs() > 1 {
                return None;
            }
            last = segment;
            copper.retain(|t| t.uuid() != last.uuid);
            at = to;
        }
        let knee = V2::new(rail.end.x, top - (edge - a.x) + line.width + rail.start.y - b.y);
        let end = V2::new(rail.start.x + offset, at.y - (at.x - rail.start.x - offset));
        if knee.y <= rail.end.y || knee.y + offset >= end.y {
            return None;
        }
        replace(&mut copper, rail, &[rail.end, knee, knee + V2::new(offset, offset), end, at], &mut ids);
    }
    Some(Couple { nets: pair.nets, copper })
}

fn transfer(board: &Board, pair: &Couple, rails: [&Track; 2], target: PcbLayerId, turns: usize, spec: &mut Spec, ids: &mut CopperIds) -> Option<Couple> {
    let mut copper = pair.copper.clone();
    for (index, rail) in rails.into_iter().enumerate() {
        let mut at = rail.end;
        let mut last = rail;
        let world = |p| rotate(p, (4 - turns) % 4);
        let mut moved = std::collections::BTreeSet::new();
        let mut landed = false;
        for _ in 0..pair.copper.len() {
            let (segment, to) = next(pair, last, at)?;
            if segment.uuid == rail.uuid || !moved.insert(segment.uuid) {
                return None;
            }
            at = to;
            last = segment;
            if let Some(via) = pair.copper.iter().find_map(|item| match item {
                BoardTrack::Via(v) if v.net == rail.net && v.pos == at => Some(v),
                _ => None,
            }) {
                let layers = via.layer_set(board.copper_layer_count, false, false);
                landed = layers.contains(rail.layer) && layers.contains(target);
                break;
            }
            if board.footprints.iter().flat_map(|f| &f.pads).any(|pad| pad.net == rail.net && pad.pos == world(at)
                && pad.attribute == PadAttrib::Pth && pad.is_on_layer(rail.layer) && pad.is_on_layer(target)) {
                landed = true;
                break;
            }
        }
        if !landed {
            return None;
        }
        for item in &mut copper {
            if let BoardTrack::Track(t) = item && moved.contains(&t.uuid) {
                t.layer = target;
                ids.assign(item);
            }
        }
        let sizes = spec.sizes(rail.net, rail.layer, world(rail.end));
        let via = sizes.via_diameter;
        let drill = sizes.via_drill;
        let width = rail.width;
        let lead = via * 2;
        let spread = via + width;
        let start = rail.end + V2::new(lead, lead);
        let end = start + V2::new(spread, spread);
        let site = if index == 0 { V2::new(start.x, end.y) } else { V2::new(end.x, start.y) };
        if end.x >= rail.start.x || !spec.permits_via(rail.net, world(site), via, drill)
            || !ViaBan::of(board, &[], via, drill, sizes.clearance).clear(world(site)) {
            return None;
        }
        replace(&mut copper, rail, &[rail.start, end, site], ids);
        append(&mut copper, &Track { layer: target, ..rail.clone() }, &[site, start, rail.end], ids);
        let rules = Rules { via, drill, width, clearance: sizes.clearance, hole_gap: 0, hole_clearance: 0 };
        let mut hole = BoardTrack::Via(through_via(site, rail.net, &rules));
        ids.assign(&mut hole);
        copper.push(hole);
    }
    Some(Couple { nets: pair.nets, copper })
}

fn diagonal(board: &Board, pair: &Couple, line: &Track, turns: usize, spec: &mut Spec) -> Option<Vec<Couple>> {
    let intercept = |p: V2| i64::from(p.y) - i64::from(p.x);
    let mate = lines(pair).filter(|t| t.net != line.net && t.layer == line.layer && t.width == line.width &&
        t.start.x > t.end.x && intercept(t.start) == intercept(t.end) && intercept(t.start) < intercept(line.start) &&
        t.end.x < line.start.x && t.start.x > line.end.x).max_by_key(|t| intercept(t.start))?;
    let pitch = ((intercept(line.start) - intercept(mate.start)) as f64 / std::f64::consts::SQRT_2).round() as i32;
    if pitch < line.width || pitch > line.width.saturating_mul(4) {
        return None;
    }
    let margin = pitch * 3;
    let zones = board.zones.iter().filter(|z| !z.is_rule_area && z.layers.contains(line.layer) && !pair.nets.contains(&z.net));
    let (right, top, step) = zones.flat_map(|z| &z.outline).find_map(|chain| {
        let points = || chain.points.iter().map(|&p| rotate(p, turns));
        let right = points().map(|p| p.x).max()?;
        let top = points().map(|p| p.y).min()?;
        let near = points().map(intercept).min()?;
        let far = points().map(intercept).max()?;
        if near >= intercept(mate.start) || far <= intercept(line.start) || right >= line.start.x || top <= line.end.y {
            return None;
        }
        Some((right, top, i32::try_from(intercept(line.start) - near).ok()?))
    })?;
    let mut copper = pair.copper.clone();
    let mut ids = CopperIds::new(board, []);
    let h = top.midpoint(line.end.y);
    let mut leads = Vec::new();
    for (rail, shift) in [(line, 0), (mate, pitch)] {
        let y = h - shift;
        let x = right + margin + shift;
        let d = i32::try_from(intercept(rail.end)).ok()?;
        let first = V2::new(y - d, y);
        let last = V2::new(x, x + d);
        let across = first + V2::new(step + margin, 0);
        let down = last - V2::new(0, step + margin);
        if first.x <= rail.end.x || across.x >= down.x || last.x >= rail.start.x {
            return None;
        }
        replace(&mut copper, rail, &[rail.start, last, down, across, first, rail.end], &mut ids);
        if let Some(BoardTrack::Track(t)) = copper.last() {
            leads.push(t.clone());
        }
    }
    let mut routes = vec![Couple { nets: pair.nets, copper }];
    let [left, right] = leads.as_slice() else { return None };
    let mut layers = signal_stack(board);
    layers.retain(|&layer| layer != line.layer && !layer.is_external_copper());
    layers.sort_by_key(|layer| (layer.0 - line.layer.0).abs());
    for layer in layers {
        if let Some(route) = transfer(board, &routes[0], [left, right], layer, turns, spec, &mut ids) {
            routes.push(route);
        }
    }
    Some(routes)
}

pub(super) fn adjust(board: &Board, mut rejected: Vec<Couple>, spec: &mut Spec) -> (Vec<Vec<Couple>>, Vec<Vec<Couple>>) {
    let mut detours = Vec::new();
    let mut repairs = Vec::new();
    for turns in 0..4 {
        for pair in &rejected {
            for line in lines(pair) {
                let mut retry = if line.start.x != line.end.x {
                    let delta = line.start - line.end;
                    if delta.x <= 0 || delta.x != delta.y {
                        continue;
                    }
                    if let Some(routes) = diagonal(board, pair, line, turns, spec) {
                        for route in routes {
                            let mut group = vec![route];
                            rotate_tracks(&mut group, (4 - turns) % 4);
                            detours.push(group);
                        }
                    }
                    continue;
                } else if line.start.y < line.end.y {
                    if let Some(change) = rectangle::around(board, pair, line, turns) {
                        let mut group = vec![change];
                        rotate_tracks(&mut group, (4 - turns) % 4);
                        repairs.push(group);
                    }
                    let Some(group) = rejected.iter().filter(|other| other.nets != pair.nets)
                        .find_map(|other| along(board, pair, other, line, turns)) else { continue };
                    group
                } else {
                    let Some(changed) = corner(board, pair, line, turns) else { continue };
                    let mut group = vec![changed];
                    group.extend(rejected.iter().filter(|p| p.nets == pair.nets && !std::ptr::eq(*p, pair)).cloned());
                    let mut ids = CopperIds::new(board, []);
                    trim_hook(&mut group, &mut ids);
                    group
                };
                rotate_tracks(&mut retry, (4 - turns) % 4);
                repairs.push(retry);
            }
        }
        rotate_tracks(&mut rejected, 1);
    }
    (repairs, detours)
}
