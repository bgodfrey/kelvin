use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use kelvin_engine::core::Engine;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::connectivity::ConnectivityData;

pub(super) struct Joins {
    pub(super) open: usize,
    groups: Vec<BTreeSet<Kiid>>,
}

impl Joins {
    pub(super) fn of(file: &Path) -> Result<Joins, String> {
        let engine = Engine::open(file).map_err(|e| format!("open {}: {e}", file.display()))?;
        let mut board = engine.design().pcb().clone();
        let mut connectivity = ConnectivityData::build(&mut board);
        let open = connectivity.unconnected_count(false);
        let mut groups: BTreeMap<(i32, usize), BTreeSet<Kiid>> = BTreeMap::new();
        for ((footprint, pad), group) in connectivity.pad_clusters(&mut board) {
            let pad = &board.footprints[footprint as usize].pads[pad as usize];
            if pad.net > 0 {
                groups.entry((pad.net, group)).or_default().insert(pad.uuid);
            }
        }
        Ok(Joins { open, groups: groups.into_values().filter(|group| group.len() > 1).collect() })
    }

    pub(super) fn broken_in(&self, after: &Joins) -> usize {
        let home: BTreeMap<Kiid, usize> = after.groups.iter().enumerate().flat_map(|(at, group)| group.iter().map(move |pad| (*pad, at))).collect();
        self.groups.iter().filter(|group| {
            let homes: BTreeSet<Option<usize>> = group.iter().map(|pad| home.get(pad).copied()).collect();
            homes.len() > 1 || homes.contains(&None)
        }).count()
    }
}
