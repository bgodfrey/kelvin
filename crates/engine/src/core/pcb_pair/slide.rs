use super::super::CommandError;
use super::super::job::Job;
use super::super::pcb_route::RouterInputs;
use super::super::pcb_route_verify::violations;
use super::plan::Laid;
use crate::geom::V2;
use crate::kiid::Kiid;
use crate::pcb::board::Board;
use crate::pcb::drc::code::DrcCode;
use crate::pcb::track::{BoardTrack, Track};
use std::collections::{BTreeMap, BTreeSet};

type Segment = (usize, usize);
type Gap = (Segment, Segment);

fn gaps(board: &Board, inputs: &RouterInputs, laid: &[Vec<BoardTrack>], job: &Job) -> BTreeSet<Gap> {
    let mut trial = board.clone();
    let owners: BTreeMap<Kiid, Segment> = laid.iter().enumerate().flat_map(|(i, c)| c.iter().enumerate().map(move |(j, t)| (t.uuid(), (i, j)))).collect();
    trial.tracks.extend(laid.iter().flatten().cloned());
    let codes = [DrcCode::DiffPairGapOutOfRange];
    let errors = violations(inputs.board_file(), inputs.project_file(), inputs.rules(), trial, Some(&codes), &[], job);
    errors
        .iter()
        .filter_map(|v| {
            let [a, b, ..] = v.items.as_slice() else { return None };
            let (a, b) = (*owners.get(a)?, *owners.get(b)?);
            (a.0 != b.0).then_some((a.min(b), a.max(b)))
        })
        .collect()
}
fn bend(items: &[BoardTrack], i: usize) -> Option<(&Track, V2)> {
    let [BoardTrack::Track(left), BoardTrack::Track(t), BoardTrack::Track(right)] = items.get(i.checked_sub(1)?..=i + 1)? else { return None };
    if left.net != t.net || right.net != t.net || left.layer != t.layer || right.layer != t.layer || left.end != t.start || t.end != right.start {
        return None;
    }
    let a = left.end - left.start;
    let b = right.end - right.start;
    let v = t.end - t.start;
    if a.cross(b) != 0 || a.dot(b) <= 0 || a.cross(v) == 0 || a.dot(v) <= 0 {
        return None;
    }
    let dir = V2::new(a.x.signum(), a.y.signum());
    (a.cross(dir) == 0).then_some((t, dir))
}
fn shifted(items: &[BoardTrack], i: usize, step: i32) -> Option<Vec<BoardTrack>> {
    let (track, dir) = bend(items, i)?;
    let v = track.end - track.start;
    let other = (1..items.len())
        .filter_map(|j| {
            let (t, d) = bend(items, j)?;
            let w = t.end - t.start;
            if t.net == track.net
                || t.layer != track.layer
                || dir != d
                || v.cross(w) != 0
                || v.dot(w) <= 0
                || v.dot(t.end - track.start) <= 0
                || v.dot(track.end - t.start) <= 0
            {
                return None;
            }
            Some((v.cross(t.start - track.start).abs(), j))
        })
        .min()?
        .1;
    let by = V2::new(dir.x * step, dir.y * step);
    let mut copper = items.to_vec();
    for index in [i, other] {
        let [BoardTrack::Track(left), BoardTrack::Track(t), BoardTrack::Track(right)] = &mut copper[index - 1..=index + 1] else { return None };
        t.start = t.start + by;
        t.end = t.end + by;
        if dir.dot(t.start - left.start) < i64::from(t.width) || dir.dot(right.end - t.end) < i64::from(t.width) {
            return None;
        }
        left.end = t.start;
        right.start = t.end;
    }
    Some(copper)
}
pub(super) fn ease(
    board: &Board,
    inputs: &RouterInputs,
    found: &mut [Result<Laid, &'static str>],
    mut laid: Vec<Vec<BoardTrack>>,
    check: impl Fn(&[Vec<BoardTrack>]) -> Result<BTreeSet<usize>, CommandError>,
    job: &Job,
) -> Result<(), CommandError> {
    let old = gaps(board, inputs, &laid, job);

    let mut left = old.clone();
    for gap in old {
        if job.cancelled() || !left.contains(&gap) {
            continue;
        }
        'sides: for (i, j) in [gap.0, gap.1] {
            let Some((t, _)) = bend(&laid[i], j) else { continue };
            let step = t.width / 2;
            for moves in [1, -1, 2, -2, 3, -3, 4, -4, 5, -5, 6, -6, 8, -8] {
                if job.cancelled() {
                    return Ok(());
                }
                let Some(new) = shifted(&laid[i], j, step * moves) else { continue };
                let old = std::mem::replace(&mut laid[i], new);
                let next = gaps(board, inputs, &laid, job);
                if next.len() < left.len() && next.is_subset(&left) && check(&laid)?.is_empty() {
                    if let Ok(c) = &mut found[i] {
                        c.copper = laid[i].clone();
                    }
                    left = next;
                    break 'sides;
                }
                laid[i] = old;
            }
        }
    }
    Ok(())
}
