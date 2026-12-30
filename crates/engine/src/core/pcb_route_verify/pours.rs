use super::*;
use crate::pcb::board_bbox::zone_bbox;
use crate::pcb::item_bbox::track_bbox;
use crate::pcb::zone::TeardropType;

const FILL_REACH: i32 = 5_000_000;

#[derive(Default)]
pub(super) struct Probe {
    zones: Vec<u32>,
    pending: BTreeMap<i32, (usize, Vec<BoardTrack>)>,
    cut: BTreeSet<i32>,
}

impl Probe {
    fn compare(&mut self, net: i32, file: &Path, base: &Board, fills: &mut BaseFills, inputs: &RouterInputs, job: &Job) -> bool {
        if let Some((missing, own)) = self.pending.remove(&net) {
            let before = fills.missing(file, base, &self.zones, own, inputs, job);
            if missing > before.get(&net).copied().unwrap_or(0) {
                self.cut.insert(net);
            }
        }
        self.cut.contains(&net)
    }
}

fn pours(zone: &Zone) -> bool {
    !zone.is_rule_area && zone.teardrop_type == TeardropType::None
}

pub(super) struct Pours {
    pub(super) cut: Vec<(i32, Vec<Kiid>)>,
    pub(super) filled: Board,
    pub(super) zones: Vec<u32>,
}

fn measure(file: &Path, base_board: &Board, log: &[Entry], fills: &mut BaseFills, inputs: &RouterInputs, job: &Job) -> Option<(Probe, Board, Vec<(u32, Vec<Kiid>)>)> {
    let new = new_items(log);
    let after = board_with(base_board, log);
    let laid: Vec<_> = after.tracks.iter().filter(|track| new.contains(&track.uuid())).map(|track| (track.clone(), track_bbox(&after, track))).collect();
    let near = |zone: &Zone| -> Vec<Kiid> {
        let mut area = zone_bbox(zone);
        area.inflate_by(FILL_REACH);
        laid.iter()
            .filter(|(track, bbox)| (track.net() != zone.net || matches!(track,BoardTrack::Via(_))) && area.intersects(bbox))
            .filter(|(track, _)| match track {
                BoardTrack::Track(track) => zone.layers.contains(track.layer),
                BoardTrack::Via(_) => true,
            })
            .map(|(track, _)| track.uuid())
            .collect()
    };
    let touched: Vec<(u32, Vec<Kiid>)> = base_board.zones.iter().enumerate().filter(|(_, zone)| pours(zone)).map(|(index, zone)| (index as u32, near(zone))).filter(|(_, items)| !items.is_empty()).collect();
    if touched.is_empty() {
        return None;
    }
    let mut zones: Vec<u32> = touched.iter().map(|&(zone, _)| zone).collect();
    loop {
        let above: Vec<u32> = base_board
            .zones
            .iter()
            .enumerate()
            .filter(|(index, zone)| pours(zone) && !zones.contains(&(*index as u32)))
            .filter(|(_, zone)| zones.iter().any(|&below| zone.priority > base_board.zones[below as usize].priority && zone_bbox(zone).intersects(&zone_bbox(&base_board.zones[below as usize]))))
            .map(|(index, _)| index as u32)
            .collect();
        if above.is_empty() {
            break;
        }
        zones.extend(above);
    }
    zones.sort_unstable();
    fills.refilled = true;
    let (is, filled) = fills.timing.refill(file, after, &zones, inputs, job);
    let mut pending = BTreeMap::new();
    for &(index, _) in &touched {
        let net = base_board.zones[index as usize].net;
        if net > 0 && let Some(&count) = is.get(&net) && count > 0 {
            pending.entry(net).or_insert_with(|| (count, Vec::new()));
        }
    }
    for (track, _) in laid {
        if let Some((_, own)) = pending.get_mut(&track.net()) {
            own.push(track);
        }
    }
    Some((Probe { zones, pending, cut: BTreeSet::new() }, filled, touched))
}

pub(super) fn pours_of(file: &Path, base_board: &Board, log: &[Entry], fills: &mut BaseFills, inputs: &RouterInputs, job: &Job) -> Option<Pours> {
    let (mut probe, filled, touched) = measure(file, base_board, log, fills, inputs, job)?;
    while let Some(&net) = probe.pending.keys().next() {
        probe.compare(net, file, base_board, fills, inputs, job);
    }
    let cut = probe.cut.into_iter()
        .map(|net| (net, touched.iter().filter(|&&(zone, _)| base_board.zones[zone as usize].net == net).flat_map(|(_, items)| items.iter().copied()).collect()))
        .collect();
    Some(Pours { cut, filled, zones: probe.zones })
}

pub(super) fn cuts_net(net: i32, file: &Path, base: &Board, log: &[Entry], fills: &mut BaseFills, inputs: &RouterInputs, job: &Job) -> bool {
    let mut probe = fills.prefix_cuts.remove(&log.len()).unwrap_or_else(|| {
        measure(file, base, log, fills, inputs, job).map_or_else(Probe::default, |(probe, _, _)| probe)
    });
    if job.stop() != Stop::Run {
        return true;
    }
    let cut = probe.compare(net, file, base, fills, inputs, job);
    if job.stop() != Stop::Run {
        return true;
    }
    fills.prefix_cuts.insert(log.len(), probe);
    cut
}
