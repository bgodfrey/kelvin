use super::{Board, BoardTrack, FabError, HashSet, Kiid, V2};
use crate::geom::shape_arc::ShapeArc;
use crate::pcb::track::Track;

pub(super) fn trace(board: &Board, id: Kiid) -> Result<&Track, FabError> {
    board
        .tracks
        .iter()
        .find_map(|item| match item {
            BoardTrack::Track(track) if track.uuid == id && track.start != track.end => Some(track),
            _ => None,
        })
        .ok_or_else(|| FabError::Invalid(format!("select a trace of nonzero length ({id})")))
}

fn chain(board: &Board, first: &Track, used: &mut HashSet<Kiid>) -> Vec<V2> {
    used.insert(first.uuid);
    let mut pieces = std::collections::VecDeque::from([(first, false)]);
    for front in [false, true] {
        let mut end = if front { first.start } else { first.end };
        loop {
            let mut next = board.tracks.iter().filter_map(|item| match item {
                BoardTrack::Track(t) if t.net == first.net && t.layer == first.layer && !used.contains(&t.uuid) && t.start != t.end && (t.start == end || t.end == end) => Some(t),
                _ => None,
            });
            let Some(t) = next.next() else { break };
            if next.next().is_some() {
                break;
            }
            used.insert(t.uuid);
            let reverse = t.end == end;
            end = if reverse { t.start } else { t.end };
            if front {
                pieces.push_front((t, !reverse));
            } else {
                pieces.push_back((t, reverse));
            }
        }
    }
    let mut path = Vec::new();
    for (t, reverse) in pieces {
        let (a, b) = if reverse { (t.end, t.start) } else { (t.start, t.end) };
        path.push(a);
        if let Some(mid) = t.mid {
            path.extend_from_slice(ShapeArc::new(a, mid, b, t.width).convert_to_polyline(5_000, None).cpoints());
        }
        path.push(b);
    }
    path.dedup();
    path
}

pub(super) fn fence(board: &Board, track: &Track, offset: i32, spacing: i32, used: &mut HashSet<Kiid>) -> Result<Vec<V2>, FabError> {
    let path = chain(board, track, used);
    let normals: Vec<_> = path
        .windows(2)
        .map(|pair| {
            let dx = f64::from(pair[1].x) - f64::from(pair[0].x);
            let dy = f64::from(pair[1].y) - f64::from(pair[0].y);
            let length = dx.hypot(dy);
            (-dy / length, dx / length)
        })
        .collect();
    let mut points = Vec::new();
    for side in [-1.0, 1.0] {
        let row: Vec<_> = path
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let (x, y) = normals[i.saturating_sub(1)];
                let (u, v) = normals[i.min(normals.len() - 1)];
                let scale = side * f64::from(offset) / (1.0 + x * u + y * v).max(0.125);
                (f64::from(p.x) + (x + u) * scale, f64::from(p.y) + (y + v) * scale)
            })
            .collect();
        let mut distances = vec![0.0];
        for pair in row.windows(2) {
            distances.push(distances.last().unwrap() + (pair[1].0 - pair[0].0).hypot(pair[1].1 - pair[0].1));
        }
        let length = *distances.last().unwrap();
        let pitch = if normals.iter().all(|&(x, y)| x * y == 0.0) { spacing } else { (spacing - 2).max(1) };
        let steps = ((length / f64::from(pitch)).ceil() as usize).max(1);
        if steps >= super::native::LIMIT / 2 {
            return Err(FabError::Invalid("too many fence positions".into()));
        }
        let mut j = 0;
        for i in 0..=steps {
            let at = length * i as f64 / steps as f64;
            while j + 2 < row.len() && distances[j + 1] < at {
                j += 1;
            }
            let t = (at - distances[j]) / (distances[j + 1] - distances[j]).max(f64::EPSILON);
            let (x, y) = row[j];
            let (u, v) = row[j + 1];
            points.push(V2::new((x + (u - x) * t).round() as i32, (y + (v - y) * t).round() as i32));
        }
    }
    Ok(points)
}
