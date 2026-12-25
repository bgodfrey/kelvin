use std::collections::BTreeMap;

use crate::geom::V2;
use crate::geom::shape_arc::ShapeArc;
use crate::pcb::board::Board;
use crate::pcb::drc::describe::track_length;
use crate::pcb::layer::PcbLayerId;
use crate::pcb::track::{BoardTrack, Track};

use super::super::pcb_escape::outline::point_to_segment;
use super::super::pcb_escape::problem::apart;

pub(super) struct Contacts {
    pads: BTreeMap<PcbLayerId, Vec<V2>>,
    ends: BTreeMap<PcbLayerId, Vec<V2>>,
}

fn far(track: &Track, at: V2) -> f64 {
    match track.mid {
        Some(mid) => apart(ShapeArc::new(track.start, mid, track.end, 0).nearest_point(at), at),
        None => point_to_segment(at, track.start, track.end),
    }
}

impl Contacts {
    pub(super) fn of(board: &Board, net: i32, layers: &[PcbLayerId]) -> Contacts {
        let pads = |layer: PcbLayerId| {
            let pads = board.footprints.iter().flat_map(|footprint| &footprint.pads).filter(move |pad| pad.net == net && pad.is_on_layer(layer));
            pads.map(|pad| pad.pos).collect()
        };
        let ends = |layer: PcbLayerId| {
            let ends = board.tracks.iter().filter(|item| item.net() == net).flat_map(move |item| match item {
                BoardTrack::Track(track) => [track.start, track.end].map(|end| (track.layer == layer).then_some(end)),
                BoardTrack::Via(via) => [Some(via.pos), None],
            });
            ends.flatten().collect()
        };
        Contacts { pads: layers.iter().map(|&layer| (layer, pads(layer))).collect(), ends: layers.iter().map(|&layer| (layer, ends(layer))).collect() }
    }

    pub(super) fn holds_pad(&self, track: &Track, end: V2) -> bool {
        self.pads.get(&track.layer).is_some_and(|pads| pads.iter().any(|&pad| apart(pad, end) <= f64::from(track.width / 2)))
    }

    pub(super) fn between<'a>(&'a self, track: &'a Track) -> impl Iterator<Item = V2> + 'a {
        let near = f64::from(track.width / 2);
        let reach = track_length(track) + near;
        let on_layer = [&self.pads, &self.ends].into_iter().filter_map(|held| held.get(&track.layer)).flatten().copied();
        on_layer.filter(move |&at| {
            let ends = [apart(track.start, at), apart(track.end, at)];
            ends.iter().all(|&end| end > near && end <= reach) && far(track, at) <= near
        })
    }
}
