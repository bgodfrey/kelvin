use std::collections::{BTreeMap, HashSet};

use crate::core::pcb_route_intent::{DesignIntent, NetRole};
use crate::geom::{V2, seg::Seg};
use crate::pcb::board::Board;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::track::BoardTrack;

use super::{CELL, PlaneMap};

const REACH: i32 = 500_000;

#[derive(Default)]
pub(super) struct Shade(BTreeMap<PcbLayerId, HashSet<(i32, i32)>>);

pub(super) fn needs_its_return_path(role: NetRole) -> bool {
    matches!(role, NetRole::Clock | NetRole::DiffPair | NetRole::RfProtected)
}

impl Shade {
    pub(super) fn of(map: &PlaneMap, board: &Board, intent: &DesignIntent) -> Shade {
        let mut shade = Shade::default();
        let stack = board.enabled_layers.cu_stack();
        for item in board.tracks.iter() {
            let BoardTrack::Track(track) = item else { continue };
            if !intent.get(track.net).is_some_and(|row| needs_its_return_path(row.role)) {
                continue;
            }
            let Some(own) = stack.iter().position(|&layer| layer == track.layer) else { continue };
            let beside = [own.checked_sub(1), Some(own + 1)].into_iter().flatten().filter(|&index| index < stack.len());
            let (inner, outer): (Vec<usize>, Vec<usize>) = beside.partition(|&index| index > 0 && index + 1 < stack.len());
            let run = Seg::new(track.start, track.end);
            let mut under = |index: usize| shade.lay(map, stack[index], &run);
            if !inner.into_iter().fold(false, |found, index| under(index) || found) {
                outer.into_iter().for_each(|index| _ = under(index));
            }
        }
        shade
    }

    fn lay(&mut self, map: &PlaneMap, layer: PcbLayerId, run: &Seg) -> bool {
        let Some(copper) = map.copper.get(&layer) else { return false };
        let cells = self.0.entry(layer).or_default();
        let before = cells.len();
        let span = |a: i32, b: i32| (a.min(b) - REACH).div_euclid(CELL)..=(a.max(b) + REACH).div_euclid(CELL);
        for x in span(run.a.x, run.b.x) {
            for y in span(run.a.y, run.b.y) {
                let at = V2::new(x * CELL + CELL / 2, y * CELL + CELL / 2);
                if run.distance(at) <= REACH && copper.covers(at) > 0 {
                    cells.insert((x, y));
                }
            }
        }
        cells.len() > before
    }

    pub(super) fn covers(&self, layer: PcbLayerId, at: V2) -> bool {
        self.0.get(&layer).is_some_and(|cells| cells.contains(&(at.x.div_euclid(CELL), at.y.div_euclid(CELL))))
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.values().all(HashSet::is_empty)
    }

    pub(super) fn squares(&self, layer: PcbLayerId) -> impl Iterator<Item = [V2; 4]> {
        self.0.get(&layer).into_iter().flatten().map(|&(x, y)| {
            let (x, y) = (x * CELL, y * CELL);
            [V2::new(x, y), V2::new(x + CELL, y), V2::new(x + CELL, y + CELL), V2::new(x, y + CELL)]
        })
    }
}
