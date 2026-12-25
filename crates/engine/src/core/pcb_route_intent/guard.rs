use std::collections::{BTreeMap, BTreeSet, HashSet};

use serde_json::{Value, json};

use crate::core::pcb_route_limits::{replaced, written};
use crate::geom::{V2, rtree::RTree, seg::Seg};
use crate::pcb::board::Board;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::track::{BoardTrack, Track};
use crate::router::pns_kicad_iface::BoardChange;

use super::evidence::ANALOG_SOFT_FLOOR;
use super::{DesignIntent, NetIntent, NetRole};

const WIDTHS_APART: i64 = 3;
const MARGIN: i64 = 50_000;
const SAMPLE: i64 = 50_000;
const MOST_CLOSE: i64 = 5_000_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Victim,
    Aggressor,
}

fn side(row: &NetIntent, below_floor: bool) -> Option<Side> {
    match row.role {
        NetRole::AnalogSensitive if below_floor || row.confidence >= ANALOG_SOFT_FLOOR => Some(Side::Victim),
        NetRole::Clock | NetRole::SwitchNode => Some(Side::Aggressor),
        _ => None,
    }
}

struct Near {
    layer: PcbLayerId,
    seg: Seg,
    reach: i64,
}

pub(in crate::core) struct Guard {
    near: Vec<Near>,
    index: RTree<usize, i64>,
}

impl DesignIntent {
    pub(in crate::core) fn guard<'a, I: Iterator<Item = &'a BoardTrack>>(&self, net: i32, width: i32, copper: impl FnOnce() -> I) -> Option<Guard> {
        let own = side(self.get(net)?, false)?;
        if !self.nets.values().any(|row| side(row, false).is_some_and(|other| other != own)) {
            return None;
        }
        self.collect(own, width, copper(), false)
    }

    fn collect<'a>(&self, own: Side, width: i32, copper: impl Iterator<Item = &'a BoardTrack>, below_floor: bool) -> Option<Guard> {
        let mut near = Vec::new();
        let mut index = RTree::new();
        for item in copper {
            let BoardTrack::Track(track) = item else { continue };
            if track.mid.is_some() || self.get(track.net).and_then(|other| side(other, below_floor)).is_none_or(|other| other == own) {
                continue;
            }
            let victim = if own == Side::Victim { width } else { track.width };
            let reach = WIDTHS_APART * i64::from(victim) + (i64::from(width) + i64::from(track.width)) / 2 + MARGIN;
            let (x, y) = ([track.start.x, track.end.x].map(i64::from), [track.start.y, track.end.y].map(i64::from));
            index.insert([x[0].min(x[1]) - reach, y[0].min(y[1]) - reach], [x[0].max(x[1]) + reach, y[0].max(y[1]) + reach], near.len());
            near.push(Near { layer: track.layer, seg: Seg::new(track.start, track.end), reach: reach * reach });
        }
        (!near.is_empty()).then_some(Guard { near, index })
    }

    pub(in crate::core) fn analog_close(&self, base: &Board, changes: &[BoardChange]) -> Value {
        self.crowded(base, changes)
            .into_iter()
            .filter_map(|(net, nm)| {
                let row = self.get(net)?;
                Some(json!({
                    "net": base.net_name(net), "close_mm": nm as f64 / 1e6, "confidence": row.confidence,
                    "evidence": row.evidence, "guarded": side(row, false).is_some()
                }))
            })
            .collect()
    }

    pub(in crate::core) fn guarded_too_close(&self, base: &Board, changes: &[BoardChange]) -> BTreeSet<i32> {
        let guarded = |net: i32| self.get(net).is_some_and(|row| side(row, false).is_some());
        self.crowded(base, changes).into_iter().filter(|&(net, nm)| nm > MOST_CLOSE && guarded(net)).map(|(net, _)| net).collect()
    }

    fn crowded(&self, base: &Board, changes: &[BoardChange]) -> BTreeMap<i32, i64> {
        let gone: HashSet<_> = changes.iter().filter_map(replaced).collect();
        let after: Vec<&BoardTrack> = base.tracks.iter().filter(|track| !gone.contains(&track.uuid())).chain(changes.iter().filter_map(written)).collect();
        let mut close = BTreeMap::<i32, i64>::new();
        let mut guards = BTreeMap::new();
        for item in &after {
            let BoardTrack::Track(track) = item else { continue };
            if self.get(track.net).and_then(|row| side(row, true)) != Some(Side::Victim) {
                continue;
            }
            let guard = guards.entry(track.width).or_insert_with(|| self.collect(Side::Victim, track.width, after.iter().copied(), true));
            if let Some(guard) = guard {
                *close.entry(track.net).or_default() += guard.crowded_nm(track);
            }
        }
        close.retain(|_, nm| *nm > 0);
        close
    }
}

impl Guard {
    pub(in crate::core) fn crowds(&self, layer: PcbLayerId, at: V2) -> bool {
        let point = [i64::from(at.x), i64::from(at.y)];
        let mut crowded = false;
        self.index.search(point, point, |slot| {
            let near = &self.near[slot];
            crowded = near.layer == layer && near.seg.squared_distance(at) < near.reach;
            !crowded
        });
        crowded
    }

    pub(in crate::core) fn crowded_nm(&self, track: &Track) -> i64 {
        let delta = track.end - track.start;
        let length = delta.euclidean_norm() as i64;
        let steps = length / SAMPLE + 1;
        let crowded = (0..=steps)
            .filter(|&i| {
                let at = track.start + V2::new((i64::from(delta.x) * i / steps) as i32, (i64::from(delta.y) * i / steps) as i32);
                self.crowds(track.layer, at)
            })
            .count() as i64;
        crowded * length / (steps + 1)
    }
}
