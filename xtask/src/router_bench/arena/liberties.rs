use std::collections::BTreeMap;

use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::track::{BoardTrack, ViaType};
use serde::Serialize;

use crate::route_bench::track_length;

#[derive(Serialize)]
pub(super) struct Liberties {
    narrower_than_original_mm: f64,
    vias_drilled_smaller_than_any_original: usize,
    blind_or_buried_vias_where_original_has_none: usize,
}

struct Vias {
    smallest_drill: i32,
    partial: usize,
}

impl Vias {
    fn of(board: &Board, smaller_than: i32) -> (Vias, usize) {
        let (mut found, mut smaller) = (Vias { smallest_drill: i32::MAX, partial: 0 }, 0);
        for track in &board.tracks {
            if let BoardTrack::Via(via) = track {
                let drill = via.padstack.drill.size.x;
                found.smallest_drill = found.smallest_drill.min(drill);
                found.partial += usize::from(via.via_type != ViaType::Through);
                smaller += usize::from(drill < smaller_than);
            }
        }
        (found, smaller)
    }
}

pub(super) fn of(original: &Board, result: &Board) -> Liberties {
    let mut narrowest: BTreeMap<&str, i32> = BTreeMap::new();
    for track in &original.tracks {
        if let BoardTrack::Track(track) = track {
            let width = narrowest.entry(&original.nets[track.net as usize]).or_insert(track.width);
            *width = track.width.min(*width);
        }
    }
    let narrower: f64 = result.tracks.iter().filter_map(|track| match track {
        BoardTrack::Track(line) => narrowest.get(result.nets[line.net as usize].as_str()).filter(|width| line.width < **width).map(|_| track_length(track)),
        BoardTrack::Via(_) => None,
    }).sum();
    let (theirs, _) = Vias::of(original, 0);
    let (ours, smaller) = Vias::of(result, if theirs.smallest_drill == i32::MAX { 0 } else { theirs.smallest_drill });
    Liberties {
        narrower_than_original_mm: narrower / 1e6,
        vias_drilled_smaller_than_any_original: smaller,
        blind_or_buried_vias_where_original_has_none: if theirs.partial == 0 { ours.partial } else { 0 },
    }
}
