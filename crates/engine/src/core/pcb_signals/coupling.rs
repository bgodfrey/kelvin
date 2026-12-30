use rayon::prelude::*;

use super::{BTreeMap, BTreeSet, BoardTrack, Report, Track, V2, ground};
use crate::pcb::crosstalk::{Drive, between};
use crate::pcb::layer::{B_CU, F_CU};

const MAX_GAP: f64 = 2e6;
const MIN_RUN: f64 = 5e6;

fn parallel(a: &Track, b: &Track) -> f64 {
    let len = a.start.distance(a.end);
    if len == 0.0 {
        return 0.0;
    }
    let dx = (f64::from(a.end.x) - f64::from(a.start.x)) / len;
    let dy = (f64::from(a.end.y) - f64::from(a.start.y)) / len;
    let project = |p: V2| {
        let x = f64::from(p.x) - f64::from(a.start.x);
        let y = f64::from(p.y) - f64::from(a.start.y);
        (dx * x + dy * y, dx * y - dy * x)
    };
    let (u, h) = project(b.start);
    let (v, k) = project(b.end);
    let half = (f64::from(a.width) + f64::from(b.width)) / 2.0;
    if (h - k).abs() > 0.01 * b.start.distance(b.end) || h.abs().min(k.abs()) > half + MAX_GAP {
        return 0.0;
    }
    (u.max(v).min(len) - u.min(v).max(0.0)).max(0.0)
}

pub(super) fn inspect(nets: &BTreeSet<i32>, report: &mut Report) {
    let board = report.board;
    let mut tracks: Vec<_> = board
        .tracks
        .iter()
        .filter_map(|item| match item {
            BoardTrack::Track(t) if t.net > 0 && t.mid.is_none() && matches!(t.layer, F_CU | B_CU) && !ground(board.net_name(t.net)) => Some(t),
            _ => None,
        })
        .collect();
    let left = |t: &Track| f64::from(t.start.x.min(t.end.x)) - f64::from(t.width) / 2.0;
    tracks.sort_by(|a, b| left(a).total_cmp(&left(b)));
    let mut pairs = BTreeMap::new();
    for (i, &a) in tracks.iter().enumerate() {
        let right = f64::from(a.start.x.max(a.end.x)) + f64::from(a.width) / 2.0 + MAX_GAP;
        for &b in &tracks[i + 1..] {
            if left(b) > right {
                break;
            }
            if a.layer != b.layer || a.net == b.net || !(nets.contains(&a.net) || nets.contains(&b.net)) {
                continue;
            }
            let overlap = parallel(a, b);
            if overlap > 0.0 {
                let pair = if nets.contains(&a.net) && (!nets.contains(&b.net) || a.net < b.net) { (a.net, b.net) } else { (b.net, a.net) };
                *pairs.entry(pair).or_insert(0.0) += overlap;
            }
        }
    }
    let drive = Drive::default();
    report.notes.insert("Crosstalk checks straight outer traces over a shared plane, within 2 mm for at least 5 mm. Warnings start at 1% of a 3.3 V step with a 1 ns rise.".into());
    let candidates: Vec<_> = pairs.into_iter().filter(|(_, length)| *length >= MIN_RUN).map(|(pair, _)| pair).collect();
    let estimates: Vec<_> = candidates
        .par_iter()
        .map(|&(a, b)| {
            let found = between(board, a, b).map_err(|_| "Some parallel runs fall outside the estimator's reach or lack a clear shared plane.")?;
            let length = found.totals().length_mm;
            if length < MIN_RUN / 1e6 {
                return Ok::<_, &str>(None);
            }
            let noise = found.noise(&drive).map_err(|_| "The noise estimate could not resolve every coupled section.")?;
            if noise.volts.abs() < 0.01 * drive.volts {
                return Ok(None);
            }
            Ok(found.sections.iter().max_by(|a, b| a.length_nm.total_cmp(&b.length_nm)).map(|section| {
                let [p, q] = section.aggressor;
                let at = V2::new(p.x.midpoint(q.x), p.y.midpoint(q.y));
                let message = format!("Estimated pickup is {:.0} mV over {length:.1} mm of parallel traces.", noise.volts.abs() * 1000.0);
                ([a, b], at, section.layer, message)
            }))
        })
        .collect();
    for estimate in estimates {
        match estimate {
            Ok(Some((nets, at, layer, message))) => report.warn("crosstalk", &nets, at, layer, message),
            Ok(None) => {}
            Err(note) => {
                report.notes.insert(String::from(note));
            }
        }
    }
}
