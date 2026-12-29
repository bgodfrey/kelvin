use super::*;

#[derive(Clone, Copy)]
pub struct Facts {
    pub size: Option<V2>,
    pub front: usize,
    pub back: usize,
    pub pads: usize,
    pub tracks: usize,
    pub vias: usize,
    pub zones: usize,
    pub nets: usize,
}

impl Facts {
    pub(super) fn of(board: &Board, outline: Option<(V2, V2)>) -> Facts {
        let vias = board.tracks.iter().filter(|track| matches!(track, BoardTrack::Via(_))).count();
        let back = board.footprints.iter().filter(|footprint| footprint.layer == B_CU).count();
        Facts {
            size: outline.map(|(lo, hi)| hi - lo),
            front: board.footprints.len() - back,
            back,
            pads: board.footprints.iter().map(|footprint| footprint.pads.len()).sum(),
            tracks: board.tracks.len() - vias,
            vias,
            zones: board.zones.len(),
            nets: board.nets.iter().skip(1).filter(|name| !name.is_empty()).count(),
        }
    }
}
