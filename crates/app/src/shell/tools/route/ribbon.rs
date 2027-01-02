use std::collections::BTreeSet;

use kelvin_engine::geom::V2;
use kelvin_engine::kiid::Kiid;
use kelvin_engine::pcb::board::Board;
use kelvin_engine::pcb::track::{BoardTrack, Track};
use serde_json::json;

use super::super::super::State;
use super::loan::start_lent;
use super::{at, route, step, Mode};

fn has_free_end(board: &Board, track: &Track) -> bool {
    [track.start, track.end].into_iter().any(|end| {
        let meets = |other: &BoardTrack| match other {
            BoardTrack::Track(other) => other.net == track.net && other.uuid != track.uuid && [other.start, other.end].contains(&end),
            BoardTrack::Via(via) => via.net == track.net && via.pos == end,
        };
        let covers = |pos: V2, size: V2| (f64::from(pos.x - end.x)).hypot(f64::from(pos.y - end.y)) <= f64::from(size.x.max(size.y)) / 2.0;
        let mut pads = board.footprints.iter().flat_map(|footprint| footprint.pads.iter()).filter(|pad| pad.net == track.net);
        !board.tracks.iter().any(meets) && !pads.any(|pad| covers(pad.pos, pad.size(kelvin_engine::pcb::layer::F_CU)))
    })
}

fn ends(s: &State) -> Option<Vec<Kiid>> {
    let board = s.board()?;
    let pads = board.footprints.iter().flat_map(|footprint| footprint.pads.iter()).map(|pad| (pad.uuid, pad.net)).filter(|(id, _)| s.selected.contains(id));
    let laid = board.tracks.iter().filter(|track| s.selected.contains(&track.uuid())).filter_map(|track| match track {
        BoardTrack::Via(via) => Some((via.uuid, via.net)),
        BoardTrack::Track(track) => has_free_end(board, track).then_some((track.uuid, track.net)),
    });
    let (ends, nets): (Vec<Kiid>, BTreeSet<i32>) = pads.chain(laid).filter(|(_, net)| *net > 0).unzip();
    (nets.len() > 1).then_some(ends)
}

pub(super) fn begin(s: &mut State) -> bool {
    let Some(ends) = ends(s) else { return false };
    let Some(&(cursor, _)) = route(s).and_then(|r| r.cursor.as_ref()) else { return false };
    let Some(layer) = s.doc.layer(s.doc.active_layer).map(|l| l.name.clone()) else { return false };
    let mode = if matches!(s.tools.router_mode, Mode::Shove | Mode::HugPush) { s.tools.router_mode } else { Mode::Walkaround };
    let args = json!({ "at": at(s, cursor), "items": ends.iter().map(Kiid::to_string).collect::<Vec<_>>(), "layer": layer, "mode": mode.name() });
    s.set_selection(Default::default());
    if !start_lent(s, vec![("route.start_ribbon", args.clone())], cursor) {
        step(s, "route.start_ribbon", args);
    }
    true
}
